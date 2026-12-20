//! An attachment exists only in a local draft until the user submits it.
use super::*;
use crate::attachments::{self, Attachment, Content, Input, Loader, MAX_IMAGES, MAX_ITEMS, Photo};
use std::collections::HashMap;
use std::sync::{Arc, mpsc};

impl Draft {
    pub(super) fn add(&mut self, loader: &Loader, inputs: Vec<Input>, budget: usize) -> Result<(), &'static str> {
        if self.attachments.len() + inputs.len() > MAX_ITEMS {
            return Err("一条消息最多添加 16 个附件，本次未添加");
        }
        for input in inputs {
            self.attachments.push(loader.submit(input, budget));
        }
        Ok(())
    }

    pub(super) fn images(&self) -> impl Iterator<Item = &Photo> {
        self.attachments.iter().filter_map(Attachment::image)
    }

    pub(super) fn check(&self) -> Result<(), &'static str> {
        if self.attachments.len() > MAX_ITEMS {
            return Err("退回后附件超过 16 个，请分开发送");
        }
        let mut size = 0;
        for file in &self.attachments {
            match &file.result {
                Some(Ok(Content::Text(s))) => size += s.len(),
                Some(Ok(Content::Image(_))) => (),
                Some(Err(e)) => return Err(e),
                None => return Err("正在处理附件…"),
            }
        }
        if self.images().count() > MAX_IMAGES {
            return Err("一条消息最多发送 8 张图片，请移除多余图片");
        }
        if size > crate::documents::TEXT_LIMIT {
            return Err("附件正文合计超过 1 MB，请分开发送");
        }
        Ok(())
    }

    pub(super) fn collect_long_pastes(ctx: &Context) -> Vec<Input> {
        let mut inputs = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                if let egui::Event::Paste(s) = e
                    && crate::paste::fold(s)
                {
                    inputs.push(Input::Text(s.clone()));
                    return false;
                }
                true
            })
        });
        inputs
    }
}

pub(super) enum Preview {
    Text(String, Arc<str>),
    Loading(mpsc::Receiver<Result<egui::TextureHandle, &'static str>>),
    Picture(egui::TextureHandle, f32),
    Error(&'static str),
}

impl Preview {
    fn picture(ctx: &Context, photo: &Photo) -> Self {
        let (tx, rx) = mpsc::channel();
        let (photo, ctx) = (photo.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(photo.preview(&ctx));
            ctx.request_repaint();
        });
        Self::Loading(rx)
    }

    pub(super) fn show(&mut self, ctx: &Context) -> bool {
        if let Self::Loading(rx) = self {
            match rx.try_recv() {
                Ok(Ok(tex)) => *self = Self::Picture(tex, 1.),
                Ok(Err(e)) => *self = Self::Error(e),
                Err(mpsc::TryRecvError::Disconnected) => *self = Self::Error("预览失败"),
                Err(_) => (),
            }
        }
        let height = (ctx.content_rect().height() - 190.).clamp(100., 780.);
        ripple::dialog(ctx, "paperclip", "附件预览", 960., |ui| match self {
            Self::Loading(_) => {
                // Reserve both the zoom bar and canvas before decoding moves work off the UI thread.
                ui.add_sized(vec2(ui.available_width(), 28.), egui::Spinner::new());
                ui.allocate_space(vec2(ui.available_width(), height));
            }
            Self::Error(e) => {
                ui.label(*e);
            }
            Self::Text(name, text) => {
                ui.add(egui::Label::new(name.as_str()).truncate())
                    .on_hover_text(name.as_str());
                ScrollArea::both().max_height(height).show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(text.as_ref()).monospace())
                            .extend()
                            .selectable(true),
                    );
                });
            }
            Self::Picture(tex, zoom) => {
                ui.horizontal(|ui| {
                    if tool(ui, "minus", "缩小") {
                        *zoom = (*zoom / 1.3).max(0.25);
                    }
                    if ui
                        .add(Button::new(format!("{:.0}%", *zoom * 100.)).min_size(vec2(65., 28.)))
                        .on_hover_text("适应窗口")
                        .clicked()
                    {
                        *zoom = 1.;
                    }
                    if tool(ui, "plus", "放大") {
                        *zoom = (*zoom * 1.3).min(12.);
                    }
                });
                let size = tex.size_vec2();
                let fit = (ui.available_width() / size.x).min(height / size.y).min(1.);
                let image = size * (fit * *zoom);
                let viewport = vec2(ui.available_width(), height);
                ScrollArea::both()
                    .id_salt(("preview", tex.id()))
                    .auto_shrink([false, false])
                    .min_scrolled_height(height)
                    .max_height(height)
                    .show(ui, |ui| {
                        let (rect, _) = ui.allocate_exact_size(viewport.max(image), egui::Sense::hover());
                        let bounds = egui::Rect::from_center_size(rect.center(), image);
                        ui.put(bounds, egui::Image::new((tex.id(), image)).alt_text("图片附件"));
                    });
            }
        })
    }
}

const PICTURE_SIDE: f32 = 128.;

pub(super) fn picture_width(ui: &Ui, message: &UserMessage) -> f32 {
    let count = message.image_count.max(message.pictures.len());
    PICTURE_SIDE * count as f32 + ui.spacing().item_spacing.x * count.saturating_sub(1) as f32
}

fn thumbnail(ui: &mut Ui, photo: &Photo, name: &str, side: f32) -> egui::Response {
    let size = photo.thumb.size_vec2();
    let image = egui::Image::new((photo.thumb.id(), size * (side / size.max_elem())))
        .corner_radius(8)
        .alt_text(format!("放大预览{name}，{} × {}", photo.size[0], photo.size[1]));
    ui.add(egui::Button::new(image).frame(false).min_size(vec2(side, side)))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "放大预览 · {} × {} · {} KB",
            photo.size[0],
            photo.size[1],
            photo.bytes.len().div_ceil(1000)
        ))
}

fn picture_slot(ui: &mut Ui, file: &mut Attachment, side: f32, preview: &mut Option<Preview>) {
    file.poll();
    if let Some(photo) = file.image() {
        if thumbnail(ui, photo, &file.name, side).clicked() {
            *preview = Some(Preview::picture(ui.ctx(), photo));
        }
    } else if file.result.is_some() {
        ui.weak("图片不可用");
    } else {
        ui.spinner();
    }
}

pub(super) fn strip(ui: &mut Ui, draft: &mut Draft, sending: bool, preview: &mut Option<Preview>) -> bool {
    if draft.attachments.is_empty() {
        return false;
    }
    let p = ripple::palette(ui);
    let mut remove = None;
    ScrollArea::horizontal().id_salt("chat-attachments").show(ui, |ui| {
        ui.horizontal(|ui| {
            for (i, file) in draft.attachments.iter_mut().enumerate() {
                file.poll();
                Frame::new()
                    .fill(p.tile)
                    .corner_radius(11)
                    .inner_margin(5)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_height(50.);
                            match &file.result {
                                Some(Ok(Content::Image(photo))) => {
                                    if thumbnail(ui, photo, &file.name, 50.).clicked() {
                                        *preview = Some(Preview::picture(ui.ctx(), photo));
                                    }
                                }
                                Some(Ok(Content::Text(text))) => {
                                    if document_button(ui, &file.name, text) {
                                        *preview = Some(Preview::Text(file.name.clone(), text.clone()));
                                    }
                                }
                                Some(Err(e)) => {
                                    ui.colored_label(ui.visuals().error_fg_color, *e)
                                        .on_hover_text(&file.name);
                                }
                                None => {
                                    ui.spinner().on_hover_text(&file.name);
                                }
                            }
                            ui.add_enabled_ui(!sending, |ui| {
                                if tool(ui, "close", &format!("移除附件 {}，{}", i + 1, file.name)) {
                                    remove = Some(i);
                                }
                            });
                        });
                    });
            }
        });
    });
    if let Some(i) = remove {
        draft.attachments.remove(i);
    }
    if draft.attachments.iter().all(Attachment::ready)
        && let Err(reason) = draft.check()
    {
        ui.colored_label(ui.visuals().error_fg_color, reason);
    }
    remove.is_some()
}

pub(super) fn file_list(ui: &mut Ui, draft: &mut Draft, preview: &mut Option<Preview>) {
    let mut remove = None;
    for (i, file) in draft.attachments.iter_mut().enumerate() {
        file.poll();
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                let button = ui.button("移除");
                ui.ctx().accesskit_node_builder(button.id, |node| {
                    node.set_label(format!("移除附件 {}，{}", i + 1, file.name));
                });
                if button.clicked() {
                    remove = Some(i);
                }
                match &file.result {
                    Some(Ok(Content::Image(photo))) => {
                        if thumbnail(ui, photo, &file.name, 52.).clicked() {
                            *preview = Some(Preview::picture(ui.ctx(), photo));
                        }
                        ui.weak(format!("{} × {}", photo.size[0], photo.size[1]));
                    }
                    Some(Ok(Content::Text(text))) => {
                        if document_button(ui, &file.name, text) {
                            *preview = Some(Preview::Text(file.name.clone(), text.clone()));
                        }
                        ui.weak(format!("{} B", text.len()));
                    }
                    Some(Err(reason)) => {
                        ui.colored_label(ui.visuals().error_fg_color, *reason);
                    }
                    None => {
                        ui.spinner();
                    }
                }
            });
            if !file.name.is_empty() && !matches!(file.result, Some(Ok(Content::Text(_)))) {
                ui.add(egui::Label::new(file.name.as_str()).truncate())
                    .on_hover_text(&file.name);
            }
            ui.separator();
        });
    }
    if let Some(i) = remove {
        draft.attachments.remove(i);
    }
    if draft.attachments.iter().all(Attachment::ready)
        && let Err(reason) = draft.check()
    {
        ui.colored_label(ui.visuals().error_fg_color, reason);
    }
}

pub(super) fn document_button(ui: &mut Ui, name: &str, text: &str) -> bool {
    let mut short = name.chars().take(15).collect::<String>();
    if short.len() < name.len() {
        short.push('…');
    }
    ui.add(caption(ui, "file", &short).frame_when_inactive(false))
        .on_hover_text(format!("{name} · {} B\n查看发送的文字", text.len()))
        .clicked()
}

const STORED_LIMIT: usize = 48;

enum Stored {
    Fetching,
    Deferred(Vec<u8>),
    Ready(Attachment),
}

struct CacheEntry {
    state: Stored,
    last_used: u64,
}

#[derive(Default)]
pub(super) struct Album {
    // Pictures have no stable file name until the next snapshot. Match only our own live echo.
    pub(super) outgoing: Option<(String, Vec<Photo>)>,
    pub(super) live: HashMap<usize, Vec<Attachment>>,
    stored: HashMap<String, CacheEntry>,
    tick: u64,
}

impl Album {
    #[cfg(feature = "window-test")]
    pub(super) fn stored_photo(&self, name: &str) -> Option<&Photo> {
        match &self.stored.get(name)?.state {
            Stored::Ready(file) => file.image(),
            _ => None,
        }
    }

    pub(super) fn reset_live(&mut self) {
        self.live.clear();
    }

    pub(super) fn tick_and_retry(&mut self, loader: &Loader) {
        self.tick = self.tick.saturating_add(1);
        for (name, entry) in &mut self.stored {
            if let Stored::Deferred(bytes) = &mut entry.state {
                let raw = std::mem::take(bytes);
                match loader.try_submit(Input::Bytes(name.clone(), raw), attachments::MAX_OUTPUT) {
                    Ok(file) => entry.state = Stored::Ready(file),
                    Err(Input::Bytes(_, raw)) => {
                        *bytes = raw;
                        break;
                    }
                    Err(_) => {
                        entry.state =
                            Stored::Ready(loader.submit(Input::Error("图片不可用"), attachments::MAX_OUTPUT));
                    }
                }
            }
        }
    }

    pub(super) fn loaded(&mut self, loader: &Loader, name: String, data: Result<Vec<u8>, &'static str>) {
        if let Some(entry) = self.stored.get_mut(&name) {
            entry.state = match data {
                Ok(bytes) => match loader.try_submit(Input::Bytes(name, bytes), attachments::MAX_OUTPUT) {
                    Ok(file) => Stored::Ready(file),
                    Err(Input::Bytes(_, bytes)) => Stored::Deferred(bytes),
                    Err(_) => Stored::Ready(loader.submit(Input::Error("图片不可用"), attachments::MAX_OUTPUT)),
                },
                Err(error) => Stored::Ready(loader.submit(Input::Error(error), attachments::MAX_OUTPUT)),
            };
        }
    }

    fn evict_lru(&mut self) {
        if self.stored.len() < STORED_LIMIT {
            return;
        }
        if let Some(oldest) = self
            .stored
            .iter()
            .filter(|(_, e)| e.last_used < self.tick)
            .min_by_key(|(_, e)| e.last_used)
            .map(|(k, _)| k.clone())
        {
            self.stored.remove(&oldest);
        }
    }

    pub(super) fn incoming(&mut self, chat: &Conversation, data: &Value, loader: &Loader) {
        if !rows(&data["pictures"]).is_empty() {
            return;
        }
        let index = chat.messages.len();
        let pics = rows(&data["pics"]);
        // Queue deliveries can arrive after another draft was sent. Prefer the core's bytes over a text match.
        if !pics.is_empty() {
            let files = pics
                .iter()
                .take(MAX_IMAGES)
                .map(|pic| {
                    let input = text(pic)
                        .strip_prefix("data:image/")
                        .and_then(|url| url.split_once(";base64,"))
                        .filter(|(_, body)| body.len() <= attachments::MAX_INPUT.div_ceil(3) * 4)
                        .and_then(|(_, body)| STANDARD.decode(body).ok())
                        .map(|bytes| Input::Bytes("图片.png".into(), bytes))
                        .unwrap_or(Input::Error("图片不可用"));
                    loader.submit(input, attachments::MAX_OUTPUT)
                })
                .collect();
            self.live.insert(index, files);
        } else if let Some((prompt, photos)) = &self.outgoing
            && data["images"].as_u64() == Some(photos.len() as u64)
            && (data["text"] == *prompt || (prompt.is_empty() && data["text"] == "(see the image)"))
            && let Some((_, photos)) = self.outgoing.take()
        {
            self.live
                .insert(index, photos.into_iter().map(Attachment::from_photo).collect());
        }
    }

    pub(super) fn pictures(
        &mut self,
        ui: &mut Ui,
        message: &UserMessage,
        index: usize,
        bridge: &mut Bridge,
        preview: &mut Option<Preview>,
    ) {
        if message.pictures.is_empty() && message.image_count == 0 {
            return;
        }
        let side = PICTURE_SIDE.min(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            if let Some(photos) = self.live.get_mut(&index) {
                for file in photos {
                    picture_slot(ui, file, side, preview);
                }
                return;
            }
            for name in &message.pictures {
                // Reserve the same space even off screen; don't decode a whole chat while scrolling.
                ui.allocate_ui(vec2(side, side), |ui| {
                    ui.set_min_size(vec2(side, side));
                    if !ui.is_rect_visible(ui.max_rect()) {
                        return;
                    }
                    if !self.stored.contains_key(name) {
                        self.evict_lru();
                        bridge.go(Action::Picture(name.clone()));
                        self.stored.insert(
                            name.clone(),
                            CacheEntry {
                                state: Stored::Fetching,
                                last_used: self.tick,
                            },
                        );
                    }
                    if let Some(entry) = self.stored.get_mut(name) {
                        entry.last_used = self.tick;
                        match &mut entry.state {
                            Stored::Ready(file) => picture_slot(ui, file, side, preview),
                            Stored::Fetching | Stored::Deferred(_) => {
                                ui.spinner();
                            }
                        }
                    }
                });
            }
            if message.image_count > message.pictures.len() {
                ui.weak(format!("图片 × {}", message.image_count));
            }
        });
    }
}

impl App {
    pub(super) fn image_budget(&self) -> usize {
        self.chat.state["image_max_bytes"]
            .as_u64()
            .or_else(|| self.home["image_max_bytes"].as_u64())
            .unwrap_or(attachments::MAX_OUTPUT as u64) as usize
    }

    pub(super) fn attach(&mut self, inputs: Vec<Input>) {
        if inputs.is_empty() {
            return;
        }
        if let Err(e) = self.draft.add(&self.loader, inputs, self.image_budget()) {
            self.error = e.into();
        }
    }

    pub(super) fn accepts_composer_input(&self, ctx: &Context) -> bool {
        self.pending.is_none() && self.viewing_conversation(ctx)
    }

    pub(super) fn viewing_conversation(&self, ctx: &Context) -> bool {
        !self.loading
            && self.opening.is_none()
            && !self.workbench.is_open()
            && self.preview.is_none()
            && !self.archive.open
            && !self.library.open
            && !self.queue_open
            && self.branch.is_none()
            && self.folders.is_none()
            && !self.preferences.open
            && self.example.is_none()
            && !self.drawer
            && self.editor.is_none()
            && self.edit_group.is_none()
            && !self.cards.editing()
            && !egui::Popup::is_any_open(ctx)
            && ctx.memory(|m| m.top_modal_layer().is_none())
    }

    pub(super) fn files(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        let mut inputs = self.paste.drain(raw);
        if !self.accepts_composer_input(ctx) {
            return;
        }
        for file in raw.dropped_files.drain(..) {
            inputs.push(if let Some(path) = file.path {
                Input::File(path)
            } else if let Some(bytes) = file.bytes
                && bytes.len() <= attachments::MAX_INPUT
            {
                Input::Bytes(file.name, bytes.to_vec())
            } else {
                Input::Error("不能读取拖入的文件")
            });
        }
        if !inputs.is_empty() {
            self.attach(inputs);
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("input-message")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png() -> Vec<u8> {
        let img = image::RgbImage::from_pixel(4, 4, image::Rgb([40, 120, 160]));
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
        buf.into_inner()
    }

    #[test]
    fn album_retries_when_loader_queue_is_full_and_evicts_lru_only() {
        let ctx = Context::default();
        let loader = Loader::new(&ctx);
        let bytes = tiny_png();
        let mut album = Album::default();
        // Saturate the bounded sync_channel(16) with more than 16 simultaneous picture deliveries.
        for i in 0..24 {
            let name = format!("{i:04}.png");
            album.stored.insert(
                name.clone(),
                CacheEntry {
                    state: Stored::Fetching,
                    last_used: 1,
                },
            );
            album.loaded(&loader, name, Ok(bytes.clone()));
        }
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        loop {
            album.tick_and_retry(&loader);
            let mut ready = 0;
            for entry in album.stored.values_mut() {
                if let Stored::Ready(file) = &mut entry.state {
                    file.poll();
                    if file.image().is_some() {
                        ready += 1;
                    }
                }
            }
            if ready == 24 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "deferred images did not finish: ready={ready}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        // Fill up to STORED_LIMIT with varying access ticks; evict_lru drops only the oldest entry.
        let mut cache = Album {
            tick: 100,
            ..Default::default()
        };
        for i in 0..STORED_LIMIT {
            cache.stored.insert(
                format!("{i:04}.png"),
                CacheEntry {
                    state: Stored::Fetching,
                    last_used: if i == 3 { 1 } else { 100 },
                },
            );
        }
        cache.evict_lru();
        assert_eq!(cache.stored.len(), STORED_LIMIT - 1);
        assert!(!cache.stored.contains_key("0003.png"));
        assert!(cache.stored.contains_key("0000.png"));
    }
}
