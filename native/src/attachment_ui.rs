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
                ui.spinner();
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
                        .small_button(format!("{:.0}%", *zoom * 100.))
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
                ScrollArea::both().max_height(height).show(ui, |ui| {
                    ui.image((tex.id(), size * (fit * *zoom)));
                });
            }
        })
    }
}

fn thumbnail(ui: &mut Ui, photo: &Photo, side: f32) -> egui::Response {
    let size = photo.thumb.size_vec2();
    let image = egui::Image::new((photo.thumb.id(), size * (side / size.max_elem()))).corner_radius(8);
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
        if thumbnail(ui, photo, side).clicked() {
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
                                    if thumbnail(ui, photo, 50.).clicked() {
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
                                if tool(ui, "close", "移除附件") {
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

pub(super) fn document_button(ui: &mut Ui, name: &str, text: &str) -> bool {
    let mut short = name.chars().take(15).collect::<String>();
    if short.len() < name.len() {
        short.push('…');
    }
    ui.add(caption(ui, "file", &short).frame_when_inactive(false))
        .on_hover_text(format!("{name} · {} B\n查看发送的文字", text.len()))
        .clicked()
}

#[derive(Default)]
pub(super) struct Album {
    // Pictures have no stable file name until the next snapshot. Match only our own live echo.
    pub(super) outgoing: Option<(String, Vec<Photo>)>,
    pub(super) live: HashMap<usize, Vec<Attachment>>,
    stored: HashMap<String, Option<Attachment>>,
}

impl Album {
    pub(super) fn reset_live(&mut self) {
        self.live.clear();
    }
    pub(super) fn loaded(&mut self, loader: &Loader, name: String, data: Result<Vec<u8>, &'static str>) {
        if let Some(slot) = self.stored.get_mut(&name) {
            let input = match data {
                Ok(bytes) => Input::Bytes(name, bytes),
                Err(error) => Input::Error(error),
            };
            *slot = Some(loader.submit(input, attachments::MAX_OUTPUT));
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
        let side = 128.0_f32.min(ui.available_width());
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
                        if self.stored.len() >= 48 {
                            self.stored.clear();
                        }
                        bridge.go(Action::Picture(name.clone()));
                        self.stored.insert(name.clone(), None);
                    }
                    if let Some(Some(file)) = self.stored.get_mut(name) {
                        picture_slot(ui, file, side, preview);
                    } else {
                        ui.spinner();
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
    pub(super) fn attach(&mut self, inputs: Vec<Input>) {
        if inputs.is_empty() {
            return;
        }
        let limit = self.chat.state["image_max_bytes"]
            .as_u64()
            .or_else(|| self.home["image_max_bytes"].as_u64())
            .unwrap_or(attachments::MAX_OUTPUT as u64);
        if let Err(e) = self.draft.add(&self.loader, inputs, limit as usize) {
            self.error = e.into();
        }
    }

    pub(super) fn accepts_drop(&self, ctx: &Context) -> bool {
        !self.loading
            && !self.sending
            && !self.workbench.is_open()
            && self.preview.is_none()
            && !self.show_archive
            && self.quoting.is_none()
            && self.edit_group.is_none()
            && !self.cards.editing()
            && !egui::Popup::is_any_open(ctx)
            && ctx.memory(|m| m.top_modal_layer().is_none())
    }

    pub(super) fn files(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        let mut inputs = self.paste.drain(raw);
        if !self.accepts_drop(ctx) {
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
