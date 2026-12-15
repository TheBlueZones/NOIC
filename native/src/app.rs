use crate::bridge::{Action, Bridge, Update};
use crate::chat::{Conversation, Message, rows, text};
use crate::diagram::{self, Drawing, Engine, Part};
use crate::drawings::{Drawings, SAMPLES};
use crate::workbench::Workbench;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui::{self, Button, Color32, Context, Frame, Key, RichText, ScrollArea, Stroke, TextEdit, Ui, vec2};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use serde_json::{Value, json};
use std::path::PathBuf;

struct Palette {
    base: Color32,
    side: Color32,
    surface: Color32,
    border: Color32,
    accent: Color32,
    tint: Color32,
    ink: Color32,
}

fn rgb(hex: u32) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    Color32::from_rgb(r, g, b)
}
impl Palette {
    fn new(dark: bool) -> Self {
        let [base, side, surface, border, accent, tint, ink] = if dark {
            [0x171c21, 0x12161b, 0x20272d, 0x303b43, 0x93dacf, 0x203b3b, 0xe1e9eb]
        } else {
            [0xfcfdfd, 0xf2f6f7, 0xffffff, 0xdce6e8, 0x1a7476, 0xe2f2ef, 0x22323c]
        }
        .map(rgb);
        Self {
            base,
            side,
            surface,
            border,
            accent,
            tint,
            ink,
        }
    }
}

fn install_fonts(ctx: &Context) {
    let mut fonts = egui::FontDefinitions::default();
    for path in [
        "/System/Library/Fonts/STHeiti Light.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("CJK".into(), egui::FontData::from_owned(bytes).into());
            for fallback in fonts.families.values_mut() {
                fallback.push("CJK".into());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);
}

fn style(ctx: &Context, dark: bool) -> Palette {
    let p = Palette::new(dark);
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = p.base;
    visuals.window_fill = p.surface;
    visuals.extreme_bg_color = p.side;
    visuals.faint_bg_color = p.tint;
    visuals.selection.bg_fill = p.tint;
    visuals.selection.stroke = Stroke::new(1., p.accent);
    visuals.hyperlink_color = p.accent;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1., p.ink);
    visuals.widgets.inactive.weak_bg_fill = p.side;
    visuals.widgets.hovered.weak_bg_fill = p.tint;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1., p.border);
    visuals.widgets.active.bg_stroke = Stroke::new(1., p.accent);
    ctx.set_visuals(visuals);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8., 8.);
        s.spacing.button_padding = vec2(10., 6.);
        s.spacing.interact_size = vec2(34., 28.);
        for (key, size) in [
            (egui::TextStyle::Body, 15.),
            (egui::TextStyle::Button, 14.),
            (egui::TextStyle::Small, 12.),
        ] {
            s.text_styles.insert(key, egui::FontId::proportional(size));
        }
    });
    p
}

#[derive(Default)]
struct Draft {
    text: String,
    images: Vec<PathBuf>,
}
impl Draft {
    fn payload(&self, auto: bool, queue: bool) -> Result<Value, String> {
        let mut files = Vec::new();
        for path in &self.images {
            if path.metadata().map_err(|_| "图片不可用")?.len() > 4 * 1024 * 1024 {
                return Err("每张图片最大 4 MiB".into());
            }
            let data = std::fs::read(path).map_err(|_| "无法读取图片")?;
            files.push(
                json!({"name":path.file_name().unwrap_or_default().to_string_lossy(),"data":STANDARD.encode(data)}),
            );
        }
        let prompt = self.text.trim();
        Ok(
            json!({"text":diagram::compose(prompt,auto && !prompt.is_empty()),"images":files,
            "mode":if queue{"queue"}else{"steer"}}),
        )
    }
}

#[cfg(feature = "window-test")]
#[path = "../tests/probe/window.rs"]
mod window;

pub struct App {
    #[cfg(feature = "window-test")]
    probe: window::Probe,
    bridge: Bridge,
    home: Value,
    chat: Conversation,
    settings: Value,
    key_service: String,
    key_input: String,
    archive: Value,
    show_archive: bool,
    workbench: Workbench,
    models: Value,
    project: Option<String>,
    drafts: std::collections::HashMap<String, Draft>,
    draft: Draft,
    query: String,
    results: Value,
    title: String,
    loading: bool,
    sending: bool,
    disconnected: bool,
    error: String,
    auto: bool,
    queue: bool,
    sidebar: bool,
    show_settings: bool,
    show_studio: bool,
    sample: Drawing,
    preview: Option<Drawing>,
    markdown: CommonMarkCache,
    drawings: Drawings,
    palette: Palette,
    dark: bool,
    mark: [egui::TextureHandle; 2],
}

impl App {
    pub fn new(ctx: &Context) -> Self {
        install_fonts(ctx);
        let mark = [
            include_bytes!("../../src/freehand/web/logo-on-light.svg").as_slice(),
            include_bytes!("../../src/freehand/web/logo-on-dark.svg").as_slice(),
        ]
        .map(|svg| {
            let image = crate::kroki::svg(svg, 2., None).expect("embedded wordmark");
            ctx.load_texture("NOIC Ripple", image, Default::default())
        });
        let mut bridge = Bridge::connect(ctx);
        bridge.go(Action::Home(None));
        let (_, engine, s) = SAMPLES[0];
        Self {
            bridge,
            #[cfg(feature = "window-test")]
            probe: window::Probe::default(),
            home: Value::Null,
            chat: Conversation::default(),
            settings: Value::Null,
            key_service: "openai".into(),
            key_input: String::new(),
            archive: Value::Null,
            show_archive: false,
            workbench: Workbench::default(),
            models: Value::Null,
            project: None,
            drafts: Default::default(),
            draft: Default::default(),
            query: String::new(),
            results: Value::Null,
            title: String::new(),
            loading: true,
            sending: false,
            disconnected: false,
            error: String::new(),
            auto: true,
            queue: false,
            sidebar: true,
            show_settings: false,
            show_studio: false,
            sample: Drawing {
                engine,
                source: s.into(),
            },
            preview: None,
            markdown: CommonMarkCache::default(),
            drawings: Drawings::new(ctx),
            palette: style(ctx, true),
            dark: true,
            mark,
        }
    }

    fn logo(&self, ui: &mut Ui, width: f32) {
        let image = &self.mark[self.dark as usize];
        ui.image((image.id(), vec2(width, width * 74. / 253.)));
    }

    fn draft_key(&self) -> String {
        self.chat.state["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("new:{:?}", self.project))
    }

    fn navigate(&mut self, action: Action) {
        if self.sending || self.disconnected || self.workbench.prevent_leave() {
            return;
        }
        let draft = std::mem::take(&mut self.draft);
        if !draft.text.is_empty() || !draft.images.is_empty() {
            self.drafts.insert(self.draft_key(), draft);
        }
        if let Action::Home(folder) = &action {
            self.project = folder.clone();
        }
        self.chat = Conversation::default();
        self.models = Value::Null;
        self.drawings.clear();
        self.markdown = Default::default();
        self.title.clear();
        self.error.clear();
        self.query.clear();
        self.results = Value::Null;
        self.workbench = Workbench::default();
        self.show_archive = false;
        self.loading = true;
        self.bridge.go(action);
    }

    fn send(&mut self) {
        match self.draft.payload(self.auto, self.queue) {
            Ok(body) => {
                self.error.clear();
                self.sending = true;
                self.bridge.go(Action::Send(body));
            }
            Err(e) => self.error = e,
        }
    }

    fn updates(&mut self, ctx: &Context) {
        self.drawings.poll(ctx);
        while let Some(msg) = self.bridge.next() {
            match msg {
                Update::Overview(data) => {
                    let dark = match text(&data["theme"]) {
                        "light" => false,
                        "system" => ctx.system_theme() != Some(egui::Theme::Light),
                        _ => true,
                    };
                    if dark != self.dark {
                        self.dark = dark;
                        self.palette = style(ctx, dark);
                    }
                    self.home = data;
                    if self.loading {
                        self.loading = false;
                        self.draft = self.drafts.remove(&self.draft_key()).unwrap_or_default();
                    }
                }
                Update::Snapshot(data) => {
                    self.chat.restore(&data);
                    self.project = self.chat.state["project"].as_str().map(str::to_owned);
                    self.title = text(&self.chat.state["title"]).into();
                }
                Update::Event(data) => {
                    self.chat.apply(&data);
                    match text(&data["type"]) {
                        "title" => self.title = text(&data["title"]).into(),
                        "idle" => {
                            self.bridge.go(Action::Refresh);
                            if !ctx.input(|i| i.focused) {
                                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                                    egui::UserAttentionType::Informational,
                                ));
                            }
                        }
                        "turn_end" if data["status"] == "error" => {
                            if self.draft.text.is_empty()
                                && let Some(msg) = data["give_back"][0].as_str()
                            {
                                self.draft.text = clean_prompt(msg).into();
                            }
                        }
                        _ => {}
                    }
                }
                Update::State(state) => self.chat.state = state,
                Update::Settings(data) => self.settings = data,
                Update::Archived(data) => self.archive = data,
                Update::Models(data) => self.models = data,
                Update::Inspection(page, result) => self.workbench.loaded(page, result),
                Update::Written(reply) => self.workbench.written(reply, &mut self.bridge),
                Update::Search(q, data) => {
                    if q == self.query {
                        self.results = data;
                    }
                }
                Update::Sent => {
                    self.sending = false;
                    self.draft = Draft::default();
                }
                Update::Offline(err) => {
                    self.disconnected = true;
                    self.error = err;
                    self.sending = false;
                    self.loading = false;
                }
                Update::Error(err) => {
                    self.error = err;
                    self.sending = false;
                    self.loading = false;
                }
            }
        }
    }

    fn sidebar(&mut self, ctx: &Context) {
        let mut open = None;
        egui::SidePanel::left("projects")
            .default_width(254.)
            .width_range(205.0..=385.)
            .frame(Frame::new().fill(self.palette.side).inner_margin(15))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    self.logo(ui, 95.);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("＋").on_hover_text("添加项目文件夹").clicked()
                            && let Some(folder) = rfd::FileDialog::new().pick_folder()
                        {
                            let path = folder.to_string_lossy().to_string();
                            self.bridge.go(Action::Global("projects", json!({"path":path})));
                            self.navigate(Action::Home(Some(path)));
                        }
                    });
                });
                ui.add_space(9.);
                if ui
                    .add_sized(
                        [ui.available_width(), 35.],
                        Button::new(RichText::new("＋  新会话").color(self.palette.accent))
                            .fill(self.palette.tint)
                            .corner_radius(8),
                    )
                    .clicked()
                {
                    self.navigate(Action::Home(self.project.clone()));
                }
                let search = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text("搜索历史消息，回车确认")
                        .desired_width(f32::INFINITY),
                );
                if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.query.is_empty() {
                    self.bridge.go(Action::Search(self.query.clone()));
                }
                if search.changed() {
                    self.results = Value::Null;
                }
                ui.add_space(5.);
                let space = (ui.available_height() - 88.).max(60.);
                ScrollArea::vertical()
                    .max_height(space)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if !self.results.is_null() {
                            ui.weak("搜索结果");
                            for row in rows(&self.results["hits"]) {
                                if session_row(ui, row, &self.chat.state) {
                                    open = Some(Action::Open(text(&row["id"]).into()));
                                }
                            }
                            if rows(&self.results["hits"]).is_empty() {
                                ui.label("没有匹配的会话");
                            }
                        } else {
                            for group in rows(&self.home["projects"])
                                .iter()
                                .chain(std::iter::once(&self.home["no_project"]))
                            {
                                if group.is_null() {
                                    continue;
                                }
                                let path = group["path"].as_str();
                                let label = if path.is_some() {
                                    text(&group["name"])
                                } else {
                                    "未关联项目"
                                };
                                let active = path == self.project.as_deref();
                                ui.push_id(path, |ui| {
                                    let color = if active { self.palette.accent } else { self.palette.ink };
                                    if ui
                                        .add(
                                            Button::new(RichText::new(label).strong().color(color))
                                                .frame(false)
                                                .truncate(),
                                        )
                                        .on_hover_text(path.unwrap_or("不加载项目指令"))
                                        .clicked()
                                    {
                                        open = Some(Action::Home(path.map(str::to_owned)));
                                    }
                                    for row in rows(&group["sessions"]) {
                                        if session_row(ui, row, &self.chat.state) {
                                            open = Some(Action::Open(text(&row["id"]).into()));
                                        }
                                    }
                                    let count = group["count"].as_u64().unwrap_or_default() as usize;
                                    if count > rows(&group["sessions"]).len()
                                        && ui.small_button("显示全部会话").clicked()
                                    {
                                        self.bridge.go(Action::More(path.map(str::to_owned)));
                                    }
                                    if group["archived"].as_u64().unwrap_or_default() > 0
                                        && ui.small_button("已归档").clicked()
                                    {
                                        self.show_archive = true;
                                        self.archive = Value::Null;
                                        self.bridge.go(Action::Archived(path.map(str::to_owned)));
                                    }
                                    ui.add_space(6.);
                                });
                            }
                        }
                    });
                ui.separator();
                if ui
                    .button("本地图表")
                    .on_hover_text("无需账号，离线绘制 PlantUML 和 D2")
                    .clicked()
                {
                    self.show_studio = true;
                }
                ui.horizontal(|ui| {
                    if ui.button("设置").clicked() {
                        self.show_settings = true;
                        self.bridge.go(Action::Settings);
                    }
                    ui.weak(format!("NOIC  {}", env!("CARGO_PKG_VERSION")));
                });
            });
        if let Some(action) = open {
            self.navigate(action);
        }
    }

    fn header(&mut self, ctx: &Context) {
        egui::TopBottomPanel::top("header")
            .frame(Frame::new().fill(self.palette.base).inner_margin(14))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("☰").on_hover_text("切换侧栏").clicked() {
                        self.sidebar = !self.sidebar;
                    }
                    ui.allocate_ui_with_layout(
                        vec2((ui.available_width() - 245.).max(100.), 32.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            let title = if self.title.is_empty() {
                                "新会话"
                            } else {
                                &self.title
                            };
                            ui.add(egui::Label::new(RichText::new(title).strong().size(16.)).truncate());
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(if self.dark { "浅色" } else { "深色" }).clicked() {
                            let theme = if self.dark { "light" } else { "dark" };
                            self.bridge
                                .go(Action::Global("settings", json!({"key":"web_theme","value":theme})));
                        }
                        if self.chat.state["id"].is_string() {
                            ui.menu_button("会话", |ui| {
                                ui.label("会话名称");
                                ui.text_edit_singleline(&mut self.title);
                                if ui.button("保存名称").clicked() {
                                    self.bridge.go(Action::Session("title", json!({"title":self.title})));
                                    ui.close();
                                }
                                let pinned = self.chat.state["pinned"] == true;
                                if ui.button(if pinned { "取消置顶" } else { "置顶" }).clicked() {
                                    self.bridge
                                        .go(Action::Session("flag", json!({"name":"pinned","on":!pinned})));
                                    ui.close();
                                }
                                let archived = self.chat.state["archived"] == true;
                                if ui.button(if archived { "移出归档" } else { "归档" }).clicked() {
                                    self.bridge
                                        .go(Action::Session("flag", json!({"name":"archived","on":!archived})));
                                    ui.close();
                                }
                            });
                            if ui.button("工作台").clicked() {
                                self.workbench.open(&mut self.bridge);
                            }
                        }
                        if ui.button("刷新").clicked() {
                            self.bridge.go(Action::Refresh);
                        }
                    });
                });
            });
    }

    fn footer(&mut self, ctx: &Context) {
        egui::TopBottomPanel::bottom("input")
            .frame(
                Frame::new()
                    .fill(self.palette.base)
                    .inner_margin(egui::Margin::symmetric(24, 16)),
            )
            .show(ctx, |ui| {
                if !self.error.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(ui.visuals().error_fg_color, &self.error);
                        if self.disconnected && ui.button("重新连接").clicked() {
                            self.bridge = Bridge::connect(ctx);
                            self.disconnected = false;
                            let next = self.chat.state["id"]
                                .as_str()
                                .map(|id| Action::Open(id.into()))
                                .unwrap_or_else(|| Action::Home(self.project.clone()));
                            // Reattach the same session without disposing an open editor and its draft.
                            self.bridge.go(next);
                        }
                        if !self.disconnected && ui.small_button("关闭").clicked() {
                            self.error.clear();
                        }
                    });
                }
                let needs_trust =
                    self.project.is_some() && self.chat.state.is_null() && self.home["trust"].is_null();
                if needs_trust && !self.loading {
                    ui.label(format!(
                        "加载此项目的指令和技能？  {}",
                        self.project.as_deref().unwrap_or_default()
                    ));
                    ui.horizontal(|ui| {
                        for (name, trusted) in [("信任并加载", true), ("不加载", false)] {
                            if ui.button(name).clicked() {
                                self.bridge
                                    .go(Action::Global("trust", json!({"cwd":self.project,"trusted":trusted})));
                            }
                        }
                    });
                }
                if self.chat.busy() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if self.chat.activity.is_empty() {
                            "处理中"
                        } else {
                            &self.chat.activity
                        });
                        let n = rows(&self.chat.state["queued_messages"]).len();
                        if n > 0 {
                            ui.weak(format!("排队 {n}"));
                        }
                        if self.chat.state["busy"] == true && ui.button("停止").clicked() {
                            self.bridge.go(Action::Session("interrupt", json!({})));
                        }
                    });
                }
                let can_send = !self.loading && !self.disconnected && !self.sending && !needs_trust;
                Frame::new()
                    .fill(self.palette.surface)
                    .stroke(Stroke::new(1., self.palette.border))
                    .corner_radius(14)
                    .inner_margin(12)
                    .show(ui, |ui| {
                        if !self.draft.images.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                self.draft.images.retain(|path| {
                                    !ui.small_button(format!(
                                        "{}  ×",
                                        path.file_name().unwrap_or_default().to_string_lossy()
                                    ))
                                    .clicked()
                                });
                            });
                        }
                        let input_id = egui::Id::new("input-message");
                        let shortcut = ui.memory(|m| m.has_focus(input_id))
                            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Enter));
                        ScrollArea::vertical()
                            .id_salt("edit-scroll")
                            .max_height(155.)
                            .show(ui, |ui| {
                                ui.add_enabled(
                                    !self.sending && !self.loading,
                                    TextEdit::multiline(&mut self.draft.text)
                                        .id(input_id)
                                        .desired_width(f32::INFINITY)
                                        .desired_rows(3)
                                        .frame(false)
                                        .hint_text("描述任务，或让 NOIC 画一张图…"),
                                );
                            });
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(!self.sending && self.draft.images.len() < 6, Button::new("＋ 图片"))
                                .clicked()
                                && let Some(path) = rfd::FileDialog::new()
                                    .add_filter("图片", &["png", "jpeg", "jpg", "webp"])
                                    .pick_file()
                            {
                                self.draft.images.push(path);
                            }
                            ui.checkbox(&mut self.auto, "智能绘图")
                                .on_hover_text(format!("发送时附加以下说明：\n{}", diagram::GUIDE));
                            if self.chat.busy() {
                                ui.checkbox(&mut self.queue, "排队");
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let can_send = can_send
                                    && (!self.draft.text.trim().is_empty() || !self.draft.images.is_empty());
                                let label = if self.sending {
                                    "发送中"
                                } else if self.chat.busy() && self.queue {
                                    "排队"
                                } else {
                                    "发送 ↑"
                                };
                                let send = ui.add_enabled(
                                    can_send,
                                    Button::new(RichText::new(label).strong().color(self.palette.base))
                                        .fill(self.palette.accent)
                                        .corner_radius(9)
                                        .min_size(vec2(74., 31.)),
                                );
                                if send.clicked() || (can_send && shortcut) {
                                    self.send();
                                }
                                ui.weak(if cfg!(target_os = "macos") {
                                    "⌘ Enter"
                                } else {
                                    "Ctrl Enter"
                                });
                            });
                        });
                    });
                let scope = if self.chat.state.is_null() {
                    &self.home
                } else {
                    &self.chat.state
                };
                ui.horizontal_wrapped(|ui| {
                    if self.loading {
                        ui.spinner();
                        ui.weak("正在连接本机服务");
                    } else if scope["model"].is_string() {
                        let label = text(&scope["model"]);
                        if self.chat.state.is_null() {
                            ui.weak(label);
                        } else {
                            ui.menu_button(label, |ui| {
                                if ui.button("获取模型列表").clicked() {
                                    self.bridge.go(Action::Models);
                                }
                                for model in rows(&self.models["models"]) {
                                    if ui.selectable_label(model == label, text(model)).clicked() {
                                        self.bridge
                                            .go(Action::Session("config", json!({"key":"model","value":model})));
                                        ui.close();
                                    }
                                }
                            });
                        }
                        let effort = text(&scope["reasoning_effort"]);
                        if !self.chat.state.is_null() && !effort.is_empty() {
                            ui.menu_button(effort, |ui| {
                                for name in rows(&scope["efforts"]) {
                                    if ui.selectable_label(name == effort, text(name)).clicked() {
                                        self.bridge.go(Action::Session(
                                            "config",
                                            json!({"key":"reasoning_effort","value":name}),
                                        ));
                                        ui.close();
                                    }
                                }
                            });
                        }
                        ui.weak(text(&scope["cost"]));
                    }
                    if self.home["ready"] == false && self.chat.state.is_null() {
                        ui.weak("请先连接模型，离线绘图可直接使用");
                    }
                    if !self.drawings.note.is_empty()
                        && ui.small_button(format!("{}  ×", self.drawings.note)).clicked()
                    {
                        self.drawings.note.clear();
                    }
                });
            });
    }
    fn content(&mut self, ctx: &Context) {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(self.palette.base).inner_margin(22))
            .show(ctx, |ui| {
                if self.chat.messages.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space((ui.available_height() * 0.32).max(10.));
                        self.logo(ui, 193.);
                        ui.add_space(13.);
                        let subject = self
                            .project
                            .as_deref()
                            .and_then(|s| std::path::Path::new(s).file_name())
                            .and_then(|s| s.to_str());
                        let hint = subject
                            .map(|s| format!("在 {s} 中开始新会话"))
                            .unwrap_or_else(|| "从一个问题开始".into());
                        ui.label(RichText::new(hint).size(18.).color(self.palette.ink));
                        ui.add_space(14.);
                        if ui.button("打开离线绘图台  →").clicked() {
                            self.show_studio = true;
                        }
                    });
                    return;
                }
                ScrollArea::vertical()
                    .id_salt(self.chat.state["id"].as_str())
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width() - 8.);
                        for (i, item) in self.chat.messages.iter().enumerate() {
                            ui.push_id(i, |ui| match item {
                                Message::User(body) => {
                                    Frame::new()
                                        .fill(self.palette.tint)
                                        .inner_margin(12)
                                        .corner_radius(12)
                                        .show(ui, |ui| {
                                            ui.label(clean_prompt(body));
                                        });
                                }
                                Message::Assistant(raw, parts) => {
                                    ui.horizontal(|ui| {
                                        ui.image((self.mark[self.dark as usize].id(), vec2(54., 15.8)));
                                        if ui.small_button("复制回复").clicked() {
                                            ctx.copy_text(raw.clone());
                                        }
                                    });
                                    if parts.is_empty() {
                                        ui.label(raw);
                                    }
                                    for (n, part) in parts.iter().enumerate() {
                                        ui.push_id(n, |ui| match part {
                                            Part::Markdown(body) => {
                                                CommonMarkViewer::new().explicit_image_uri_scheme(true).show(
                                                    ui,
                                                    &mut self.markdown,
                                                    body,
                                                );
                                            }
                                            Part::Drawing(d) => self.drawings.inline(ui, d, 340.),
                                        });
                                    }
                                }
                                Message::Tool { title, output } => {
                                    ui.collapsing(title, |ui| {
                                        ScrollArea::vertical().max_height(220.).show(ui, |ui| {
                                            ui.monospace(output);
                                        });
                                    });
                                }
                                Message::Note(message) => {
                                    ui.weak(message);
                                }
                            });
                            ui.add_space(10.);
                        }
                    });
            });
    }

    fn studio(&mut self, ctx: &Context) {
        egui::Window::new("离线绘图台")
            .default_size(vec2(740., ctx.content_rect().height() - 100.))
            .default_pos([257., 56.])
            .open(&mut self.show_studio)
            .constrain(true)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label("载入示例，或粘贴自己的源码。此处不会调用模型。");
                ui.horizontal_wrapped(|ui| {
                    for &(label, engine, source) in SAMPLES {
                        if ui.button(label).clicked() {
                            self.sample = Drawing {
                                engine,
                                source: source.to_string(),
                            };
                            self.preview = Some(self.sample.clone());
                        }
                    }
                });
                ui.add(
                    TextEdit::multiline(&mut self.sample.source)
                        .code_editor()
                        .desired_rows(6)
                        .desired_width(f32::INFINITY)
                        .char_limit(65536),
                );
                ui.horizontal(|ui| {
                    for lang in [Engine::PlantUml, Engine::D2] {
                        ui.selectable_value(&mut self.sample.engine, lang, lang.label());
                    }
                    if ui.button("在本机渲染").clicked() {
                        self.drawings.request(&self.sample);
                        self.preview = Some(self.sample.clone());
                    }
                });
                if let Some(d) = &self.preview
                    && d == &self.sample
                {
                    let height = (ctx.content_rect().height() - 460.).clamp(180., 320.);
                    self.drawings.inline(ui, d, height);
                }
            });
        self.drawings.zoom_window(ctx);
    }

    fn panels(&mut self, ctx: &Context) {
        let mut open = None;
        egui::Window::new("已归档会话")
            .open(&mut self.show_archive)
            .vscroll(true)
            .show(ctx, |ui| {
                if self.archive.is_null() {
                    ui.spinner();
                    return;
                }
                ui.label("打开后，可在「会话」菜单中移出归档。");
                for row in rows(&self.archive["hits"]) {
                    if session_row(ui, row, &self.chat.state) {
                        open = Some(Action::Open(text(&row["id"]).into()));
                    }
                }
            });
        if let Some(action) = open {
            self.navigate(action);
        }
        self.workbench.show(ctx, &mut self.bridge);
        egui::Window::new("设置")
            .open(&mut self.show_settings)
            .default_width(490.)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.strong("本地图表  ·  Kroki");
                ui.checkbox(&mut self.auto, "发送时附加绘图偏好");
                ui.label(diagram::GUIDE);
                ui.weak("只有渲染在本机完成。与模型对话时，消息仍发往所选模型服务。");
                ui.separator();
                ui.strong("模型连接");
                if self.settings.is_null() {
                    ui.spinner();
                    return;
                }
                ui.label(format!(
                    "{}  /  {}",
                    text(&self.settings["provider"]),
                    text(&self.settings["model"])
                ));
                for row in rows(&self.settings["credentials"])
                    .iter()
                    .filter(|row| row["present"] == true)
                {
                    let active = self.settings["current"] == row["id"];
                    if ui.selectable_label(active, text(&row["label"])).clicked() && !active {
                        self.bridge.go(Action::Global("provider", json!({"service":row["id"]})));
                    }
                }
                ui.weak("沿用已有模型连接。切换连接对新建会话生效。");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("使用 ChatGPT 登录").clicked() {
                        self.bridge.go(Action::Global("login", json!({"service":"chatgpt"})));
                    }
                    if ui.button("刷新连接").clicked() {
                        self.bridge.go(Action::Settings);
                        self.bridge.go(Action::Refresh);
                    }
                });
                let signin = &self.settings["signin"];
                if signin["error"].is_string() {
                    ui.label("上次登录未完成，请重试。");
                } else if let Some(url) = login_url(signin) {
                    ui.hyperlink_to("打开 OpenAI 授权页", url);
                    ui.label("在浏览器中完成授权，再点「刷新连接」选择 ChatGPT。");
                }
                ui.collapsing("添加 API Key", |ui| {
                    ui.label("保存在本机现有凭据库，作为新会话的默认连接。");
                    egui::ComboBox::from_id_salt("credential")
                        .selected_text(&self.key_service)
                        .show_ui(ui, |ui| {
                            for row in rows(&self.settings["credentials"]) {
                                if text(&row["label"]).ends_with(" API key") {
                                    ui.selectable_value(
                                        &mut self.key_service,
                                        text(&row["id"]).to_owned(),
                                        text(&row["label"]),
                                    );
                                }
                            }
                        });
                    ui.add(
                        TextEdit::singleline(&mut self.key_input)
                            .password(true)
                            .hint_text("API Key"),
                    );
                    if ui
                        .add_enabled(!self.key_input.trim().is_empty(), Button::new("保存并使用"))
                        .clicked()
                    {
                        let key = std::mem::take(&mut self.key_input);
                        self.bridge.go(Action::Global(
                            "login",
                            json!({"service":self.key_service,"key":key,"default":true}),
                        ));
                    }
                });
                ui.separator();
                ui.strong("会话目录");
                ui.label(text(&self.settings["paths"]["sessions"]));
            });
        if !self.show_settings {
            self.key_input.clear();
        }
    }
}

fn login_url(signin: &Value) -> Option<&str> {
    let url = signin["url"].as_str()?;
    let base = url.split('?').next()?;
    (signin["done"] != true && base == "https://auth.openai.com/api/accounts/authorize").then_some(url)
}

fn clean_prompt(text: &str) -> &str {
    text.strip_suffix(diagram::GUIDE)
        .and_then(|s| s.strip_suffix("\n\n"))
        .unwrap_or(text)
}

fn session_row(ui: &mut Ui, row: &Value, state: &Value) -> bool {
    let title = text(&row["title"]);
    let prefix = if row["busy"] == true {
        "●  "
    } else if row["pinned"] == true {
        "★  "
    } else {
        ""
    };
    let title = if title.is_empty() { "新会话" } else { title };
    ui.push_id(text(&row["id"]), |ui| {
        let button = Button::selectable(row["id"] == state["id"], format!("{prefix}{title}"))
            .min_size(vec2(ui.available_width(), 30.))
            .truncate();
        ui.add(button).on_hover_text(title).clicked()
    })
    .inner
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.updates(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && self.workbench.prevent_leave() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::N)) {
            self.navigate(Action::Home(self.project.clone()));
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::B)) {
            self.sidebar = !self.sidebar;
        }
        if self.sidebar {
            self.sidebar(ctx);
        }
        self.header(ctx);
        self.footer(ctx);
        self.content(ctx);
        self.panels(ctx);
        self.studio(ctx);
        #[cfg(feature = "window-test")]
        self.probe(ctx);
        // Never let model-authored Markdown open a local executable or a custom URL handler.
        ctx.output_mut(|o| {
            o.commands.retain(|c| match c {
                egui::OutputCommand::OpenUrl(url) => {
                    url.url.starts_with("https://") || url.url.starts_with("http://")
                }
                _ => true,
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_only_offers_the_core_authorization_page() {
        let expected = "https://auth.openai.com/api/accounts/authorize";
        assert!(login_url(&json!({"url":expected,"done":false})).is_some());
        assert!(login_url(&json!({"url":expected,"done":true})).is_none());
        for url in [
            "http://auth.openai.com/api/accounts/authorize",
            "https://auth.openai.com.example.org/",
            "file:///noic",
            "https://auth.openai.com/other",
        ] {
            assert!(login_url(&json!({"url":url})).is_none());
        }
    }

    #[test]
    fn image_only_prompts_and_commands_are_not_rewritten() {
        let mut draft = Draft::default();
        assert_eq!(draft.payload(true, false).unwrap()["text"], "");
        draft.text = "/review".into();
        assert_eq!(draft.payload(true, false).unwrap()["text"], draft.text);
        draft.text = "画调用链".into();
        assert_eq!(draft.payload(false, true).unwrap()["text"], draft.text);
        let body = draft.payload(true, true).unwrap();
        assert_eq!(clean_prompt(text(&body["text"])), draft.text);
        assert_eq!(body["mode"], "queue");
    }
}
