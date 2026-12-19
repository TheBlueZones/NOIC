//! A reply is immutable. Only a user-edited working copy gets a file under the NOIC profile.
use crate::chat::{Conversation, Message, text};
use crate::diagram::{Drawing, Engine, Part};
use crate::drawings::{Drawings, SAMPLES};
use crate::flow::{Graph, Layout};
use crate::highlight::Spot;
use crate::ripple::{self, bar, caption, palette, tool};
use crate::snippet;
use eframe::egui::{self, Frame, RichText, Stroke, Ui, vec2};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "prose.rs"]
mod prose;
pub use prose::markdown;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub struct Key([u8; 32]);
impl Key {
    pub fn new(session: &str, message: usize, block: usize, language: &str, source: &str) -> Self {
        let mut hash = Sha256::new();
        for item in [session, &message.to_string(), &block.to_string(), language, source] {
            hash.update((item.len() as u64).to_le_bytes());
            hash.update(item.as_bytes());
        }
        Self(hash.finalize().into())
    }
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
struct CopyState {
    source: String,
    layout: Layout,
}

impl CopyState {
    fn read(path: &Path, original: &str) -> Result<Self, String> {
        match std::fs::read(path) {
            Ok(data) => serde_json::from_slice(&data).map_err(|_| "工作副本已损坏，未覆盖原文件".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self {
                source: original.into(),
                ..Default::default()
            }),
            Err(_) => Err("无法读取本地工作副本".into()),
        }
    }
}

struct Card {
    original: String,
    saved: CopyState,
    copy: CopyState,
    undo: Vec<CopyState>,
    redo: Vec<CopyState>,
    path: PathBuf,
    lang: String,
    engine: Option<Engine>,
    show_source: bool,
    wrap: bool,
    error: String,
    render_at: Option<Instant>,
    preview_size: Option<egui::Vec2>,
}

fn renderer(lang: &str) -> Option<Engine> {
    Engine::parse(&lang.to_ascii_lowercase()).filter(|e| *e == Engine::Mermaid || e.kroki_path().is_some())
}

impl Card {
    fn load(dir: &Path, key: Key, lang: &str, original: &str) -> Self {
        let path = dir.join(format!("{:x}.json", sha2::digest::Output::<Sha256>::from(key.0)));
        let result = CopyState::read(&path, original);
        let error = result.as_ref().err().cloned().unwrap_or_default();
        let copy = result.unwrap_or_else(|_| CopyState {
            source: original.into(),
            ..Default::default()
        });
        Self {
            original: original.into(),
            saved: copy.clone(),
            copy,
            undo: vec![],
            redo: vec![],
            path,
            lang: lang.into(),
            engine: renderer(lang),
            show_source: false,
            wrap: true,
            error,
            render_at: None,
            preview_size: None,
        }
    }

    fn save(&mut self) -> Result<(), String> {
        if self.saved == self.copy {
            return Ok(());
        }
        let dir = self.path.parent().ok_or("工作目录不可用")?;
        std::fs::create_dir_all(dir).map_err(|_| "无法创建副本目录")?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| "无法写入工作副本")?;
        serde_json::to_writer(&mut tmp, &self.copy).map_err(|_| "保存失败，请复制源码")?;
        if CopyState::read(&self.path, &self.original)? != self.saved {
            return Err("其他窗口已修改此副本，请复制内容后重新打开".into());
        }
        tmp.persist(&self.path).map_err(|_| "无法保存，请先复制源码")?;
        self.saved = self.copy.clone();
        Ok(())
    }

    fn apply(&mut self, next: CopyState) {
        if next == self.copy {
            return;
        }
        let limit = (4_000_000 / self.copy.source.len().max(1)).clamp(1, 64);
        while self.undo.len() >= limit {
            self.undo.remove(0);
        }
        self.undo.push(std::mem::replace(&mut self.copy, next));
        self.redo.clear();
        self.changed();
    }
    fn changed(&mut self) {
        self.preview_size = None;
        self.error.clear();
        self.render_at = Some(Instant::now() + Duration::from_millis(320));
    }
    fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.copy, prev));
            self.changed();
        }
    }
    fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.copy, next));
            self.changed();
        }
    }
    fn graph(&self) -> Option<Graph> {
        if self.engine != Some(Engine::Mermaid) {
            return None;
        }
        Graph::parse(&self.copy.source)
    }
    fn prepare(&self, dark: bool) -> Option<(Drawing, Option<egui::Vec2>)> {
        let engine = self.engine?;
        if let Some(graph) = self.graph() {
            let scene = graph.scene(&self.copy.layout, dark);
            let drawing = Drawing {
                engine: Engine::Canvas,
                source: scene.xml,
            };
            Some((drawing, Some(scene.view.size())))
        } else {
            let drawing = Drawing {
                engine,
                source: self.copy.source.clone(),
            };
            Some((drawing, None))
        }
    }
    fn drawing(&self, dark: bool) -> Option<Drawing> {
        self.prepare(dark).map(|(drawing, _)| drawing)
    }
    fn preview_drawing(&mut self, dark: bool, drawings: &Drawings) -> Option<Drawing> {
        let (drawing, size) = self.prepare(dark)?;
        // Editable flows have a layout before rasterization. Remember other engines' measurements across
        // texture eviction, so scrolling back to a diagram doesn't collapse and expand it again.
        if let Some(size) = size.or_else(|| drawings.image(&drawing).map(|image| image.pixels.source_size)) {
            self.preview_size = Some(size);
        }
        Some(drawing)
    }
    fn preview_height(&self, width: f32, window: f32) -> f32 {
        let max = (0.62 * window).clamp(220., 640.);
        let natural = self.preview_size.map_or((width * 0.34).clamp(185., 316.), |size| {
            size.y * ((width - 28.).max(1.) / size.x).min(1.) + 18.
        });
        natural.clamp(144., max).ceil()
    }
}
#[path = "canvas.rs"]
mod canvas;
use canvas::Canvas;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Canvas,
    Split,
    Source,
}

struct Editor {
    key: Key,
    sample: Option<usize>,
    full: bool,
    mode: Mode,
    canvas: Canvas,
    colors: snippet::Coloring,
    original: bool,
    diff: String,
}

fn code_source(part: &Part) -> Option<(&str, &str)> {
    match part {
        Part::Code { source, language } => Some((language, source)),
        Part::Drawing(d) => Some((d.engine.label(), &d.source)),
        Part::Markdown(_) => None,
    }
}

#[derive(Default)]
struct Catalog {
    generation: u64,
    indexed: usize,
    replies: usize,
    blocks: HashMap<(usize, usize), Key>,
    deferred: HashMap<Key, (String, String)>,
}

pub struct Cards {
    catalog: Catalog,
    dir: PathBuf,
    items: HashMap<Key, Card>,
    order: Vec<Key>,
    active: Option<Editor>,
}

fn right(ui: &mut Ui, show: impl FnOnce(&mut Ui)) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), show);
}

impl Cards {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            catalog: Catalog::default(),
            items: Default::default(),
            order: vec![],
            active: None,
        }
    }

    pub fn is_graph(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|e| !e.full && self.items[&e.key].engine.is_some())
    }
    pub fn editing(&self) -> bool {
        self.active.is_some()
    }

    pub fn leave(&mut self) -> bool {
        if !self.close() {
            return false;
        }
        self.items.clear();
        self.order.clear();
        self.catalog = Catalog::default();
        true
    }

    pub fn close(&mut self) -> bool {
        if let Some(editor) = self.active.as_ref() {
            let card = self.items.get_mut(&editor.key).unwrap();
            if let Err(e) = card.save() {
                card.error = e;
                return false;
            }
        }
        self.active = None;
        true
    }

    fn open(&mut self, key: Key, full: bool) {
        if !self.close() {
            return;
        }
        self.load(key);
        let card = &self.items[&key];
        let mode = if card.engine.is_none() {
            Mode::Source
        } else if full {
            Mode::Canvas
        } else {
            Mode::Split
        };
        self.active = Some(Editor {
            key,
            sample: None,
            full,
            mode,
            canvas: Canvas::default(),
            colors: snippet::Coloring::default(),
            original: false,
            diff: snippet::changes(&card.original, &card.copy.source),
        });
    }

    pub fn open_studio(&mut self, index: usize) {
        let (title, engine, source) = SAMPLES[index];
        let key = Key::new("offline-studio", 0, 0, title, source);
        // Samples are local documents, not tabs belonging to the current conversation.
        self.items
            .entry(key)
            .or_insert_with(|| Card::load(&self.dir, key, engine.label(), source));
        self.open(key, true);
        if let Some(editor) = self.active.as_mut()
            && editor.key == key
        {
            editor.sample = Some(index);
            editor.mode = Mode::Split;
        }
    }

    pub fn conversation_links(&mut self, ui: &mut Ui) {
        if self.order.is_empty() {
            return;
        }
        let p = palette(ui);
        let mut selected = None;
        ui.indent("blocks", |ui| {
            for (i, key) in self.order.iter().enumerate().skip(self.order.len().saturating_sub(5)) {
                let lang = self.language(key);
                let active = self.active.as_ref().is_some_and(|e| e.key == *key);
                let icon = if renderer(lang).is_some() { "flow" } else { "code" };
                let text = RichText::new(format!("{:02}   {}", i + 1, lang)).monospace().size(12.);
                let button = egui::Button::image_and_text(ripple::icon(ui, icon, p.accent, 15.), text)
                    .frame_when_inactive(false)
                    .selected(active)
                    .truncate();
                if ui.add(button).on_hover_text("打开对话中的工作副本").clicked() {
                    selected = Some(*key);
                }
            }
        });
        if let Some(key) = selected {
            self.open(key, false);
        }
    }

    pub fn index(&mut self, chat: &Conversation) {
        if self.catalog.generation != chat.generation || self.catalog.indexed > chat.settled_len() {
            // A reconnect can replace history while the user is editing a working copy.
            self.order.clear();
            self.items
                .retain(|key, _| self.active.as_ref().is_some_and(|editor| editor.key == *key));
            self.catalog = Catalog {
                generation: chat.generation,
                ..Default::default()
            };
        }
        // Editing and sidebar order rely on the ordinal among replies, not the order of scrolling.
        let session = text(&chat.state["id"]);
        while self.catalog.indexed < chat.settled_len() {
            let message = self.catalog.indexed;
            self.catalog.indexed += 1;
            if let Message::Assistant(_, parts) = &chat.messages[message] {
                for (n, part) in parts.iter().enumerate() {
                    let Some((language, source)) = code_source(part) else {
                        continue;
                    };
                    let key = Key::new(session, self.catalog.replies, n, language, source);
                    self.register(key, language, source);
                    self.catalog.blocks.insert((message, n), key);
                }
                self.catalog.replies += 1;
            }
        }
    }

    pub fn block(
        &mut self,
        ui: &mut Ui,
        drawings: &mut Drawings,
        index: (usize, usize),
        part: &Part,
        spot: Option<Spot<'_>>,
    ) {
        if let Some(&key) = self.catalog.blocks.get(&index) {
            self.inline(ui, drawings, key, spot);
        } else if let Some((language, source)) = code_source(part) {
            // Between output items a fence can already be complete, but the provider may append or retry.
            // Display its source without opening an editable copy or rendering a diagram that can disappear.
            let p = palette(ui);
            Frame::new()
                .corner_radius(10)
                .fill(p.code)
                .stroke(Stroke::new(1_f32, p.border))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add(egui::Label::new(RichText::new(language).monospace().size(12.).weak()).truncate());
                    ui.set_max_height(390.);
                    snippet::read_marked(ui, source, language, true, spot);
                });
        }
    }

    fn register(&mut self, key: Key, language: &str, source: &str) {
        self.order.push(key);
        if !self.items.contains_key(&key) {
            self.catalog
                .deferred
                .insert(key, (language.to_owned(), source.to_owned()));
        }
    }

    fn language(&self, key: &Key) -> &str {
        if let Some((language, _)) = self.catalog.deferred.get(key) {
            language
        } else {
            &self.items[key].lang
        }
    }

    fn load(&mut self, key: Key) {
        if let Some((language, source)) = self.catalog.deferred.remove(&key) {
            self.items.insert(key, Card::load(&self.dir, key, &language, &source));
        }
    }

    pub fn inline(&mut self, ui: &mut Ui, drawings: &mut Drawings, key: Key, spot: Option<Spot<'_>>) {
        self.load(key);
        let card = self.items.get_mut(&key).unwrap();
        let p = palette(ui);
        let mut open = None;
        let drawing = card.preview_drawing(ui.visuals().dark_mode, drawings);
        let diagram = drawing.is_some();
        let width = ui.available_width();
        let frame = Frame::new()
            .corner_radius(10)
            .fill(if diagram && !card.show_source { p.grid } else { p.code })
            .stroke(Stroke::new(1_f32, p.border));
        frame.show(ui, |ui| {
            ui.set_width((width - 2.).max(50.));
            ui.spacing_mut().item_spacing.y = 0.;
            let radius = egui::CornerRadius {
                nw: 9,
                ne: 9,
                ..Default::default()
            };
            let fill = if diagram { p.tile } else { p.code };
            Frame::new().corner_radius(radius).fill(fill).show(ui, |ui| {
                bar(ui, egui::Color32::TRANSPARENT, |ui| {
                    if diagram {
                        ui.add(ripple::icon(ui, "flow", p.muted, 15.));
                    }
                    let max_width = (width - if diagram { 276. } else { 190. }).max(58.);
                    ui.allocate_ui(vec2(max_width, 28.), |ui| {
                        let title = if card.copy.source != card.original || card.copy.layout != Layout::default() {
                            format!("{}  ·  工作副本", card.lang)
                        } else if !diagram && Engine::parse(&card.lang.to_ascii_lowercase()).is_some() {
                            format!("{}  ·  仅源码，未内置渲染器", card.lang)
                        } else {
                            card.lang.clone()
                        };
                        ui.add(egui::Label::new(RichText::new(title).monospace().size(12.).weak()).truncate());
                    });
                    right(ui, |ui| {
                        if ui
                            .add(caption(ui, "pencil", "编辑").frame_when_inactive(false))
                            .clicked()
                        {
                            open = Some(false);
                        }
                        if tool(ui, "expand", "放大编辑") {
                            open = Some(true);
                        }
                        if let Some(image) = &drawing
                            && !card.show_source
                        {
                            if tool(ui, "copy", "复制图片") {
                                card.copy_image(ui, drawings, image);
                            }
                        } else if tool(ui, "copy", "复制源码") {
                            ui.ctx().copy_text(card.copy.source.clone());
                            drawings.note = "已复制源码".into();
                        }
                        if diagram {
                            ui.separator();
                            ui.selectable_value(&mut card.show_source, true, RichText::new("源码").size(12.));
                            ui.selectable_value(&mut card.show_source, false, RichText::new("图形").size(12.));
                        } else if tool(ui, "wrap", "切换自动换行") {
                            card.wrap = !card.wrap;
                        }
                    });
                });
            });
            if let Some(d) = &drawing
                && !card.show_source
            {
                let width = ui.available_width();
                let size = vec2(width, card.preview_height(width, ui.ctx().content_rect().height()));
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("放大 {} 图表", card.lang))
                });
                if ui.is_rect_visible(rect) {
                    canvas::grid(ui, rect);
                    card.preview(ui, rect, drawings, d);
                }
                if response.on_hover_cursor(egui::CursorIcon::ZoomIn).clicked() {
                    open = Some(true);
                }
            } else {
                let padding = egui::Margin {
                    left: 14,
                    right: 14,
                    top: 2,
                    bottom: 12,
                };
                Frame::new().inner_margin(padding).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    // The centered reply has no intrinsic height. Give the inner scroller room to shrink to fit.
                    ui.set_max_height(390.);
                    let mark = spot.filter(|_| card.original == card.copy.source);
                    snippet::read_marked(ui, &card.copy.source, &card.lang, card.wrap, mark);
                });
            }
            if !card.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &card.error);
            }
        });
        if let Some(full) = open {
            self.open(key, full);
        }
    }

    // Geometry is based on the remaining viewport. Never let an inspector push the composer out of view.
    pub fn show(&mut self, ctx: &egui::Context, drawings: &mut Drawings) -> bool {
        let Some(active) = &self.active else {
            return false;
        };
        let key = active.key;
        let diagram = self.items[&key].engine.is_some();
        let available = ctx.available_rect().width();
        let full = active.full || available < 940.;
        let mut close = false;
        let mut switch = None;
        let mut sample = None;
        let tabs: Vec<_> = self
            .order
            .iter()
            .enumerate()
            .map(|(i, k)| (*k, format!("{} · {}", i + 1, self.language(k))))
            .collect();
        let editor = self.active.as_mut().unwrap();
        let card = self.items.get_mut(&key).unwrap();
        let mut panel = |ui: &mut Ui| {
            ui.push_id(key, |ui| {
                let p = palette(ui);
                ui.spacing_mut().item_spacing.y = 0.;
                bar(ui, p.base, |ui| {
                    ui.set_min_height(43.);
                    ui.add(ripple::icon(ui, if diagram { "flow" } else { "code" }, p.accent, 17.));
                    if let Some(current) = editor.sample {
                        let title = format!("离线画布  /  {}", SAMPLES[current].0);
                        ui.menu_button((title, ripple::icon(ui, "down", p.muted, 15.)), |ui| {
                            ui.weak("切换示例 · 各自保存，不发送给模型");
                            for (i, (title, engine, _)) in SAMPLES.iter().enumerate() {
                                let name = format!("{title}    ·    {}", engine.label());
                                if ui.selectable_label(i == current, name).clicked() {
                                    sample = Some(i);
                                    ui.close();
                                }
                            }
                        });
                    } else {
                        ui.strong(card.lang.chars().take(15).collect::<String>());
                    }
                    right(ui, |ui| {
                        if tool(ui, "close", "保存副本并关闭") {
                            close = true;
                        }
                        if editor.sample.is_none()
                            && available >= 940.
                            && tool(
                                ui,
                                if full { "shrink" } else { "expand" },
                                if full { "返回分屏" } else { "全屏" },
                            )
                        {
                            editor.full = !editor.full;
                            if diagram {
                                editor.mode = if editor.full { Mode::Canvas } else { Mode::Split };
                            }
                        }
                        ui.separator();
                        let d = card.drawing(ui.visuals().dark_mode);
                        if let Some(d) = d.as_ref()
                            && let Some(image) = drawings.image(d)
                        {
                            ui.menu_button("导出", |ui| {
                                if ui.button("复制图片").clicked() {
                                    ui.ctx().copy_image(image.pixels.clone());
                                    ui.close();
                                }
                                if ui.button("保存 PNG").clicked() {
                                    if let Some(path) = rfd::FileDialog::new().set_file_name("NOIC.png").save_file()
                                    {
                                        card.error = crate::drawings::save_png(&image.pixels, &path)
                                            .err()
                                            .map(|e| e.to_string())
                                            .unwrap_or_default();
                                    }
                                    ui.close();
                                }
                                if let Some(xml) = &image.vector
                                    && ui.button("保存 SVG").clicked()
                                {
                                    if let Some(path) = rfd::FileDialog::new().set_file_name("NOIC.svg").save_file()
                                    {
                                        card.error = std::fs::write(path, xml)
                                            .err()
                                            .map(|e| e.to_string())
                                            .unwrap_or_default();
                                    }
                                    ui.close();
                                }
                            });
                        }
                        if tool(ui, "copy", "复制源码") {
                            ui.ctx().copy_text(card.copy.source.clone());
                        }
                    });
                });
                if !diagram && tabs.len() > 1 {
                    bar(ui, p.side, |ui| {
                        egui::ScrollArea::horizontal().id_salt("blocks").show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (id, title) in &tabs {
                                    if ui
                                        .selectable_label(*id == key, RichText::new(title).monospace().size(12.))
                                        .clicked()
                                    {
                                        switch = Some(*id);
                                    }
                                }
                            });
                        });
                    });
                }
                let before = card.copy.clone();
                let mut next = before.clone();
                let mut history = false;
                bar(ui, p.tile, |ui| {
                    if diagram {
                        for (mode, name) in [(Mode::Canvas, "画布"), (Mode::Split, "分屏"), (Mode::Source, "源码")]
                        {
                            ui.selectable_value(&mut editor.mode, mode, RichText::new(name).size(13.));
                        }
                    } else {
                        ui.weak("代码工作台");
                    }
                    right(ui, |ui| {
                        if ui.add(caption(ui, "check", "完成").fill(p.tint)).clicked() {
                            close = true;
                        }
                        if tool(ui, "refresh", "恢复原始内容（可撤销）") {
                            next = CopyState {
                                source: card.original.clone(),
                                ..Default::default()
                            };
                            editor.canvas = Canvas::default();
                        }
                        ui.separator();
                        if tool(ui, "redo", "重做") {
                            card.redo();
                            history = true;
                        }
                        if tool(ui, "undo", "撤销") {
                            card.undo();
                            history = true;
                        }
                    });
                });
                if !card.error.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(ui.visuals().error_fg_color, &card.error);
                        if ui.small_button("放弃未保存修改并退出").clicked() {
                            card.copy = card.saved.clone();
                            card.changed();
                            close = true;
                            history = true;
                        }
                    });
                }
                if history {
                    next = card.copy.clone();
                    editor.canvas = Canvas::default();
                }
                let height = ui.available_height();
                let bottom = ui.available_rect_before_wrap().bottom();
                let language = card.lang.clone();
                let mut draw_source = |ui: &mut Ui, source: &mut String, height: f32| {
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_size(ui.available_size());
                            Frame::new().fill(p.code).inner_margin(12).show(ui, |ui| {
                                ui.set_min_size(ui.available_size());
                                editor
                                    .colors
                                    .edit(ui, source, &language, egui::Id::new((key, "source")), None);
                            });
                        },
                    );
                };
                let area = (height - 42.).max(80.);
                if diagram {
                    let canvas_height = match editor.mode {
                        Mode::Split => area * 0.60,
                        Mode::Canvas => area,
                        Mode::Source => 0.,
                    };
                    if editor.mode != Mode::Source {
                        editor.canvas.ui(ui, card, drawings, &mut next, canvas_height, full);
                    }
                    if editor.mode != Mode::Canvas {
                        if editor.mode == Mode::Split {
                            bar(ui, p.tile, |ui| {
                                ui.small("源码");
                                ui.separator();
                                ui.small(&card.lang);
                            });
                        }
                        draw_source(ui, &mut next.source, (bottom - ui.cursor().top() - 42.).max(60.));
                    }
                } else {
                    let h = (area * 0.25).clamp(80., 210.);
                    draw_source(ui, &mut next.source, (area - h - 44.).max(90.));
                    bar(ui, p.tile, |ui| {
                        ui.strong("修改预览");
                    });
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            Frame::new().fill(p.code).inner_margin(12).show(ui, |ui| {
                                ui.set_min_size(ui.available_size());
                                if editor.diff.is_empty() {
                                    ui.weak("尚无修改。编辑后可在此对照原始回复。");
                                } else {
                                    snippet::read(ui, &editor.diff, "diff", true);
                                }
                            });
                        },
                    );
                }
                if !history {
                    card.apply(next);
                }
                if !diagram && before.source != card.copy.source {
                    editor.diff = snippet::changes(&card.original, &card.copy.source);
                }
                bar(ui, p.tile, |ui| {
                    ui.add(ripple::icon(ui, "checkCircle", p.accent, 15.));
                    ui.small(if card.saved != card.copy {
                        "完成后保存为本地副本"
                    } else if editor.sample.is_some() {
                        "仅保存在本机 · 无需模型"
                    } else {
                        "工作副本 · 已保留原始回复"
                    });
                    right(ui, |ui| {
                        if ui.small_button("查看原文").clicked() {
                            editor.original = true;
                        }
                    });
                });
                if editor.original
                    && ripple::dialog(ctx, "code", "原始内容 · 源码", 580., |ui| {
                        // set_max_height resets the cursor, so constrain the code child, not the sheet header.
                        Frame::new()
                            .fill(p.code)
                            .corner_radius(10)
                            .inner_margin(14)
                            .show(ui, |ui| {
                                ui.set_max_height((ctx.content_rect().height() - 222.).clamp(96., 390.));
                                snippet::read(ui, &card.original, &card.lang, true);
                            });
                        ui.add_space(8.);
                        ui.horizontal(|ui| {
                            right(ui, |ui| {
                                if ui.add(caption(ui, "copy", "复制原文")).clicked() {
                                    ctx.copy_text(card.original.clone());
                                }
                            })
                        });
                    })
                {
                    editor.original = false;
                }
            });
        };
        if full {
            egui::CentralPanel::default().frame(Frame::NONE).show(ctx, &mut panel);
        } else {
            let side = if diagram {
                egui::SidePanel::right("graph-view")
            } else {
                egui::SidePanel::left("code-view")
            };
            side.default_width(available * if diagram { 0.515 } else { 0.59 })
                .width_range(428.0..=available - 415.)
                .frame(Frame::NONE)
                .show(ctx, panel);
        }
        if close {
            self.close();
        } else if let Some(index) = sample {
            self.open_studio(index);
        } else if let Some(id) = switch {
            self.open(id, full);
        }
        full
    }
}

impl Card {
    fn copy_image(&self, ui: &Ui, drawings: &mut Drawings, d: &Drawing) {
        if let Some(image) = drawings.image(d) {
            ui.ctx().copy_image(image.pixels.clone());
            drawings.note = "已复制图片".into();
        } else {
            drawings.note = "尚未生成图片，可切换到源码复制".into();
        }
    }

    fn preview(&self, ui: &mut Ui, rect: egui::Rect, drawings: &mut Drawings, d: &Drawing) {
        self.paint(ui, rect, drawings, d, 1., egui::Vec2::ZERO);
    }

    fn paint(
        &self,
        ui: &mut Ui,
        rect: egui::Rect,
        drawings: &mut Drawings,
        d: &Drawing,
        zoom: f32,
        pan: egui::Vec2,
    ) -> Option<egui::Rect> {
        let painter = ui.painter_at(rect);
        let waiting = if let Some(deadline) = self.render_at
            && deadline > Instant::now()
            && !drawings.ready(d)
        {
            ui.ctx()
                .request_repaint_after(deadline.saturating_duration_since(Instant::now()));
            true
        } else {
            false
        };
        let status = match if waiting { Ok(None) } else { drawings.texture(d) } {
            Ok(Some(texture)) => {
                let size = texture.size_vec2();
                let scale = ((rect.width() - 28.) / size.x)
                    .min((rect.height() - 18.) / size.y)
                    .min(1.)
                    * zoom;
                let target = egui::Rect::from_center_size(rect.center() + pan, size * scale);
                painter.image(
                    texture.id(),
                    target,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
                return Some(target);
            }
            Ok(None) => "正在绘制…".to_string(),
            Err(message) => {
                let retry = egui::Rect::from_center_size(rect.center() + vec2(0., 34.), vec2(88., 26.));
                if ui.put(retry, egui::Button::new("重新绘制")).clicked() {
                    drawings.request(d);
                }
                message
            }
        };
        let text = painter.layout(
            status,
            egui::FontId::proportional(13.),
            palette(ui).muted,
            (rect.width() - 20.).max(1.),
        );
        painter.galley(rect.center() - text.size() / 2., text, palette(ui).muted);
        None
    }
}

#[cfg(feature = "window-test")]
#[path = "../tests/probe/cards.rs"]
mod probe;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexing_a_working_copy_waits_for_open_and_preserves_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let mut cards = Cards::new(dir.path().to_owned());
        let key = Key::new("chat", 1, 0, "python", "n = 0");
        cards.register(key, "python", "n = 0");
        assert_eq!(cards.order, vec![key]);
        assert!(
            cards.items.is_empty(),
            "indexing should not load a working copy from disk"
        );
        cards.open(key, false);
        assert_eq!(cards.items[&key].original, "n = 0");
        cards.close();
        cards.open(key, false);
        assert_eq!(cards.order, vec![key]);
    }

    #[test]
    fn source_only_diagrams_open_as_code_instead_of_an_empty_canvas() {
        let root = tempfile::tempdir().unwrap();
        let mut cards = Cards::new(root.path().to_owned());
        let key = Key::new("chat", 1, 2, "bpmn", "sample");
        cards.register(key, "bpmn", "sample");
        cards.open(key, true);
        assert!(cards.items[&key].drawing(true).is_none());
        assert!(matches!(cards.active.unwrap().mode, Mode::Source));
    }

    #[test]
    fn standalone_studio_is_editable_and_not_part_of_the_conversation() {
        let root = tempfile::tempdir().unwrap();
        let mut cards = Cards::new(root.path().to_owned());
        cards.open_studio(0);
        let key = cards.active.as_ref().unwrap().key;
        assert!(cards.items[&key].graph().is_some());
        let card = cards.items.get_mut(&key).unwrap();
        let mut edited = card.copy.clone();
        edited.layout.hide_arrows = true;
        card.apply(edited);
        cards.open_studio(2);
        assert!(cards.order.is_empty());
        assert_eq!(
            cards.items[&cards.active.as_ref().unwrap().key].engine,
            Some(Engine::D2)
        );
        assert!(cards.leave());
        cards.open_studio(0);
        assert!(cards.items[&key].copy.layout.hide_arrows);
    }

    #[test]
    fn code_preview_has_a_theme_background_in_split_and_fullscreen() {
        let dir = tempfile::tempdir().unwrap();
        for dark in [false, true] {
            for full in [false, true] {
                let ctx = egui::Context::default();
                let colors = ripple::style(&ctx, dark);
                let mut cards = Cards::new(dir.path().to_owned());
                let mut drawings = Drawings::new(&ctx);
                let key = Key::new("preview", 0, 0, "java", "int i;");
                cards.register(key, "java", "int i;");
                cards.open(key, full);
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1152., 776.));
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| {
                    cards.show(ctx, &mut drawings);
                });
                // Empty space below the preview label must not expose the renderer's clear color.
                let sample = egui::pos2(220., 660.);
                let background = output.shapes.iter().rev().find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect)
                        if shape.clip_rect.contains(sample)
                            && rect.rect.contains(sample)
                            && rect.fill.is_opaque() =>
                    {
                        Some(rect.fill)
                    }
                    _ => None,
                });
                assert_eq!(background, Some(colors.code), "dark={dark}, full={full}");
            }
        }
    }

    #[test]
    fn flowcharts_reserve_room_for_readable_labels_before_the_worker_returns() {
        let measure = |orientation: &str, height: f32| {
            let ctx = egui::Context::default();
            let dir = tempfile::tempdir().unwrap();
            let mut cards = Cards::new(dir.path().to_owned());
            let mut drawings = Drawings::new(&ctx);
            let chain = "A[查询预约记录] --> B[检查发送任务] --> C[核对渠道回执] --> D[确认重复原因]";
            let source = format!("flowchart {orientation}\n{chain}");
            let key = Key::new("height", 0, 0, "mermaid", &source);
            cards.register(key, "mermaid", &source);
            let size = vec2(820., height);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            let mut used = 0.;
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        let start = ui.cursor().top();
                        cards.inline(ui, &mut drawings, key, None);
                        used = ui.cursor().top() - start;
                    });
                });
            });
            used
        };
        let portrait = measure("TD", 960.);
        let compact = measure("TD", 515.);
        let horizontal = measure("LR", 960.);
        assert!((440.0..=465.).contains(&portrait), "full-height labels, got {portrait}");
        assert!(
            (330.0..=395.).contains(&compact),
            "leave room in small windows, got {compact}"
        );
        assert!(
            horizontal < 220.,
            "avoid empty bands around horizontal flows, got {horizontal}"
        );
    }

    #[test]
    fn code_card_sizes_to_short_programs_inside_the_chat_scroll_area() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut cards = Cards::new(dir.path().to_owned());
        let mut drawings = Drawings::new(&ctx);
        let source = "int amount = 1;\n".repeat(8);
        let key = Key::new("height", 0, 0, "java", &source);
        cards.register(key, "java", &source);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ripple::centered(ui, 820., |ui| {
                        let start = ui.cursor().top();
                        cards.inline(ui, &mut drawings, key, None);
                        let h = ui.cursor().top() - start;
                        assert!((210.0..300.).contains(&h), "eight lines plus toolbar, got {h}");
                    });
                });
            });
        });
    }

    #[test]
    fn edits_and_redo_are_local_to_a_specific_message_and_survive_restart() {
        let root = tempfile::tempdir().unwrap();
        let original = "flowchart LR\nA --> B\n";
        let key = Key::new("session", 1, 0, "mermaid", original);
        let mut card = Card::load(root.path(), key, "mermaid", original);
        let mut changed = card.copy.clone();
        changed.source.push_str("B --> C\n");
        changed.layout.nodes.entry("C".into()).or_default().at = Some([25., 80.]);
        card.apply(changed.clone());
        card.undo();
        assert_eq!(card.copy.source, original);
        card.redo();
        card.save().unwrap();
        let loaded = Card::load(root.path(), key, "mermaid", original);
        assert_eq!(loaded.copy, changed);
        assert_eq!(loaded.original, original);
        assert_ne!(key, Key::new("session", 2, 0, "mermaid", original));
        assert_ne!(key, Key::new("another", 1, 0, "mermaid", original));
        assert_ne!(key, Key::new("session", 1, 0, "mermaid", "new"));
    }
    #[test]
    fn stale_save_or_corrupt_copy_never_overwrites_other_window() {
        let root = tempfile::tempdir().unwrap();
        let k = Key::new("one", 0, 1, "java", "original");
        let mut a = Card::load(root.path(), k, "java", "original");
        let mut b = Card::load(root.path(), k, "java", "original");
        a.copy.source = "first".into();
        a.save().unwrap();
        b.copy.source = "second".into();
        assert!(b.save().is_err());
        assert_eq!(b.copy.source, "second");
        std::fs::write(&b.path, "broken").unwrap();
        let mut c = Card::load(root.path(), k, "java", "original");
        c.copy.source = "another".into();
        assert!(c.save().is_err());
        assert_eq!(std::fs::read_to_string(&b.path).unwrap(), "broken");
    }
}
