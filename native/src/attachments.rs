//! Prepare immutable, send-ready copies. The original file may change between drop and send.
use crate::documents;
use eframe::egui::{self, ColorImage, Context, TextureHandle};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, imageops::FilterType};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

pub const MAX_INPUT: usize = 20_000_000;
pub const MAX_OUTPUT: usize = 4_000_000;
pub const MAX_IMAGES: usize = 8;
pub const MAX_ITEMS: usize = 16;
const TOO_BIG: &str = "单个文件不能超过 20 MB";
const INVALID: &str = "图片损坏或格式不支持";
const PIXELS: &str = "图片分辨率过大（上限 4000 万像素）";

pub enum Input {
    File(PathBuf),
    Bytes(String, Vec<u8>),
    Text(String),
    Error(&'static str),
}

impl Input {
    pub fn name(&self) -> String {
        let name = match self {
            Self::File(path) => path.file_name().and_then(|n| n.to_str()).unwrap_or("文件"),
            Self::Bytes(name, _) => name,
            Self::Text(_) => "粘贴的文本",
            Self::Error(_) => "附件",
        };
        name.rsplit(['/', '\\'])
            .next()
            .unwrap_or("文件")
            .replace(char::is_control, " ")
    }

    fn prepare(self, ctx: &Context, budget: usize) -> Result<Content, &'static str> {
        let name = self.name();
        let data = match self {
            Self::Error(message) => return Err(message),
            Self::Text(text) => return Ok(Content::Text(text.into())),
            Self::Bytes(_, bytes) => bytes,
            Self::File(path) => {
                let info = path.symlink_metadata().map_err(|_| "无法访问文件")?;
                if !info.is_file() {
                    return Err("请添加普通文件，不支持文件夹和符号链接");
                }
                if info.len() > MAX_INPUT as u64 {
                    return Err(TOO_BIG);
                }
                let mut data = Vec::new();
                std::fs::File::open(path)
                    .map_err(|_| "无法打开文件")?
                    .take(MAX_INPUT as u64 + 1)
                    .read_to_end(&mut data)
                    .map_err(|_| "文件读取失败")?;
                data
            }
        };
        if data.len() > MAX_INPUT {
            return Err(TOO_BIG);
        }
        let ext = Path::new(&name)
            .extension()
            .and_then(|t| t.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Ok(format) = image::guess_format(&data) {
            return picture(ctx, data, format, budget).map(Content::Image);
        }
        if matches!(
            ext.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "tiff" | "tif" | "webp" | "heic"
        ) {
            return Err(INVALID);
        }
        documents::extract(&ext, &data).map(|s| Content::Text(s.into()))
    }
}

#[derive(Clone)]
pub struct Photo {
    pub bytes: Arc<[u8]>,
    pub thumb: TextureHandle,
    pub size: [u32; 2],
}

#[derive(Clone)]
pub enum Content {
    Image(Photo),
    Text(Arc<str>),
}

type Prepared = Result<Content, &'static str>;

pub struct Attachment {
    pub name: String,
    pub result: Option<Prepared>,
    pending: Option<Preparation>,
}

enum Preparation {
    Waiting(Loader, Input, usize),
    Decoding(mpsc::Receiver<Prepared>),
}

impl Attachment {
    pub fn copy_ready(&self) -> Option<Self> {
        Some(Self {
            name: self.name.clone(),
            result: Some(self.result.clone()?),
            pending: None,
        })
    }

    pub fn from_photo(photo: Photo) -> Self {
        Self::prepared(String::new(), Content::Image(photo))
    }

    pub fn prepared(name: String, content: Content) -> Self {
        Self {
            name,
            result: Some(Ok(content)),
            pending: None,
        }
    }

    pub fn poll(&mut self) {
        match self.pending.take() {
            Some(Preparation::Waiting(loader, input, budget)) => *self = loader.submit(input, budget),
            Some(Preparation::Decoding(rx)) => match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.pending = Some(Preparation::Decoding(rx)),
                Err(_) => self.result = Some(Err("处理附件时出现错误")),
                Ok(result) => self.result = Some(result),
            },
            None => {}
        }
    }
}

struct Job {
    input: Input,
    budget: usize,
    reply: mpsc::Sender<Prepared>,
}

#[derive(Clone)]
pub struct Loader(mpsc::SyncSender<Job>);

impl Loader {
    pub fn new(ctx: &Context) -> Self {
        let (tx, jobs) = mpsc::sync_channel::<Job>(MAX_ITEMS);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // Serial decoding bounds peak pixel memory when a whole set of images is dropped.
            for job in jobs {
                #[cfg(target_os = "macos")]
                let result = objc2::rc::autoreleasepool(|_| job.input.prepare(&ctx, job.budget));
                #[cfg(not(target_os = "macos"))]
                let result = job.input.prepare(&ctx, job.budget);
                let _ = job.reply.send(result);
                // Even a removed attachment releases a slot for another draft waiting to be decoded.
                ctx.request_repaint();
            }
        });
        Self(tx)
    }

    pub fn try_submit(&self, input: Input, budget: usize) -> Result<Attachment, Input> {
        let name = input.name();
        let mut attachment = Attachment {
            name,
            result: None,
            pending: None,
        };
        match input {
            Input::Text(t) if t.len() > documents::TEXT_LIMIT => {
                attachment.result = Some(Err("请将文本拆分为每段不超过 1 MB"));
            }
            Input::Text(t) => attachment.result = Some(Ok(Content::Text(t.into()))),
            Input::Error(e) => attachment.result = Some(Err(e)),
            input => {
                let (reply, rx) = mpsc::channel();
                match self.0.try_send(Job { input, budget, reply }) {
                    Ok(()) => attachment.pending = Some(Preparation::Decoding(rx)),
                    Err(mpsc::TrySendError::Full(job)) => return Err(job.input),
                    Err(mpsc::TrySendError::Disconnected(_)) => {
                        attachment.result = Some(Err("处理附件时出现错误"));
                    }
                }
            }
        }
        Ok(attachment)
    }

    pub fn submit(&self, input: Input, budget: usize) -> Attachment {
        self.try_submit(input, budget).unwrap_or_else(|input| Attachment {
            name: input.name(),
            result: None,
            pending: Some(Preparation::Waiting(self.clone(), input, budget)),
        })
    }
}

pub(crate) fn decode(data: &[u8], format: ImageFormat) -> Result<DynamicImage, &'static str> {
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256_000_000);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| INVALID)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 40_000_000 || decoder.total_bytes() > 256_000_000 {
        return Err(PIXELS);
    }
    let orientation = decoder.orientation().map_err(|_| INVALID)?;
    let mut pixels = DynamicImage::from_decoder(decoder).map_err(|_| INVALID)?;
    pixels.apply_orientation(orientation);
    Ok(pixels)
}

fn texture(ctx: &Context, img: &DynamicImage, side: u32) -> TextureHandle {
    let img = img.thumbnail(side.min(img.width()), side.min(img.height())).to_rgba8();
    let color = ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
    ctx.load_texture("attachment", color, egui::TextureOptions::LINEAR)
}

impl Photo {
    pub fn preview(&self, ctx: &Context) -> Result<TextureHandle, &'static str> {
        let img = decode(&self.bytes, image::guess_format(&self.bytes).map_err(|_| INVALID)?)?;
        Ok(texture(ctx, &img, ctx.input(|i| i.max_texture_side.min(4096) as u32)))
    }
}

pub fn picture(
    ctx: &Context,
    mut data: Vec<u8>,
    format: ImageFormat,
    budget: usize,
) -> Result<Photo, &'static str> {
    let mut img = decode(&data, format)?;
    let budget = budget.min(MAX_OUTPUT);
    if data.len() > budget || format == ImageFormat::Tiff {
        if budget < 1024 {
            return Err("当前模型的图片大小限制过低");
        }
        if img.width().max(img.height()) > 4096 {
            img = img.resize(4096, 4096, FilterType::Triangle);
        }
        for _ in 0..8 {
            data.clear();
            if format == ImageFormat::Jpeg {
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 90)
                    .encode_image(&img)
                    .map_err(|_| INVALID)?;
            } else {
                img.write_to(&mut Cursor::new(&mut data), ImageFormat::Png)
                    .map_err(|_| INVALID)?;
            }
            if data.len() <= budget {
                break;
            }
            let scale = ((budget as f64 / data.len() as f64).sqrt() * 0.96).min(0.9);
            let side = |v| ((f64::from(v) * scale) as u32).max(1);
            img = img.resize(side(img.width()), side(img.height()), FilterType::Triangle);
        }
        if data.len() > budget {
            return Err("压缩后仍超出模型的图片大小限制");
        }
    }
    Ok(Photo {
        bytes: data.into(),
        thumb: texture(ctx, &img, 180),
        size: [img.width(), img.height()],
    })
}

impl Attachment {
    pub fn ready(&self) -> bool {
        matches!(self.result, Some(Ok(_)))
    }

    pub fn image(&self) -> Option<&Photo> {
        match self.result.as_ref()? {
            Ok(Content::Image(photo)) => Some(photo),
            _ => None,
        }
    }
}

// Text attachments travel as plain user content through the existing message protocol. A byte length
// makes boundaries unambiguous even when the attachment itself contains Markdown or another attachment.
pub fn append_text(prompt: &mut String, name: &str, text: &str) {
    if !prompt.is_empty() {
        prompt.push_str("\n\n");
    }
    prompt.push_str(&format!("【附件 · {name} · {} 字节】\n", text.len()));
    prompt.push_str(text);
}

pub fn split_text(prompt: &str) -> (&str, Vec<(&str, &str)>) {
    const START: &str = "【附件 · ";
    for (i, _) in prompt.match_indices(START) {
        let prefix = &prompt[..i];
        if (i == 0 || prefix.ends_with("\n\n"))
            && let Some(parts) = documents_at(&prompt[i..], START)
        {
            return (prefix.strip_suffix("\n\n").unwrap_or(prefix), parts);
        }
    }
    (prompt, vec![])
}

fn documents_at<'a>(mut rest: &'a str, marker: &str) -> Option<Vec<(&'a str, &'a str)>> {
    let mut parts = Vec::new();
    while !rest.is_empty() && parts.len() < MAX_ITEMS {
        let (header, content) = rest.strip_prefix(marker)?.split_once('\n')?;
        let (name, size) = header.strip_suffix(" 字节】")?.rsplit_once(" · ")?;
        let (body, tail) = content.split_at_checked(size.parse().ok()?)?;
        parts.push((name, body));
        rest = tail.strip_prefix("\n\n").unwrap_or(tail);
    }
    rest.is_empty().then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_decoder_defers_the_attachment_without_losing_the_source_or_blocking_the_frame() {
        let (tx, rx) = mpsc::sync_channel(1);
        let loader = Loader(tx);
        let mut first = loader.submit(Input::Bytes("one.png".into(), vec![1]), 42);
        let mut second = loader.submit(Input::Bytes("two.png".into(), vec![2]), 43);
        second.poll();
        assert!(second.result.is_none());
        rx.try_recv().unwrap().reply.send(Err("one")).unwrap();
        first.poll();
        assert!(matches!(first.result, Some(Err("one"))));
        second.poll();
        let item = rx.try_recv().unwrap();
        assert!(matches!(item.input,Input::Bytes(_, bytes) if bytes==[2]));
        assert_eq!(item.budget, 43);
        item.reply.send(Err("two")).unwrap();
        second.poll();
        assert!(matches!(second.result, Some(Err("two"))));
    }

    #[test]
    fn an_example_attachment_header_in_the_message_does_not_hide_real_documents_after_it() {
        let body = "说明【附件 · 名称】的写法。\n\n【附件 · 示例】\n这不是实际文件。";
        let mut prompt = String::from(body);
        append_text(&mut prompt, "first.txt", "正文\n\n【附件 · example · 2 字节】\n42");
        append_text(&mut prompt, "last.rs", "fn main() {}\n");
        let (text, docs) = split_text(&prompt);
        assert_eq!(text, body);
        assert_eq!(
            docs,
            [
                ("first.txt", "正文\n\n【附件 · example · 2 字节】\n42"),
                ("last.rs", "fn main() {}\n")
            ]
        );
    }
}
