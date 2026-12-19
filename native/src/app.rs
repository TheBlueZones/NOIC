use crate::attachments::{self, Attachment, Content, Input, Loader};
use crate::bridge::{Action, Bridge, Update};
use crate::cards::Cards;
use crate::chat::{Conversation, Message, UserMessage, rows, text};
use crate::diagram::{self, Part};
use crate::drawings::Drawings;
use crate::workbench::Workbench;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui::{self, Button, Context, Frame, Key, RichText, ScrollArea, Stroke, TextEdit, Ui, vec2};
use egui_commonmark::CommonMarkCache;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Instant;
#[path = "attachment_ui.rs"]
mod attachment_ui;
use attachment_ui::{Album, Preview};
#[path = "branch.rs"]
mod branch;
#[path = "draft_editor.rs"]
mod draft_editor;
#[path = "drafts.rs"]
mod drafts;
#[path = "library.rs"]
mod library;
#[path = "local_state.rs"]
mod local_state;
#[path = "navigation.rs"]
mod navigation;
#[path = "preferences.rs"]
mod preferences;
#[path = "queue.rs"]
mod queue;
#[path = "quote.rs"]
mod quote;
#[path = "search.rs"]
mod search;
#[path = "sidebar.rs"]
mod sidebar;
#[path = "signin.rs"]
mod signin;
#[path = "transcript.rs"]
mod transcript;
#[path = "turn_result.rs"]
mod turn_result;
#[path = "zoom.rs"]
mod zoom;
use search::Field;
use sidebar::{History, Projects};

const COLUMN: f32 = 760.;
const LOGIN_HINT: &str = "请先登录，草稿会保留。通过终端登录后请刷新。";
const RESTATE: &str = "请先用一两句话简要复述我的需求，再开始执行，包括调用工具。";

use crate::ripple::{self, Palette, caption, centered, style, tool};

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
    if let Ok(bytes) = std::fs::read("/System/Library/Fonts/Menlo.ttc") {
        fonts
            .font_data
            .insert("Menlo".into(), egui::FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "Menlo".into());
    }
    ctx.set_fonts(fonts);
}

#[derive(Default)]
struct Draft {
    text: String,
    attachments: Vec<Attachment>,
    replies: Vec<(String, String)>,
}
impl Draft {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.attachments.is_empty() && self.replies.is_empty()
    }

    fn payload(&self, auto: bool, queue: bool) -> Result<Value, String> {
        self.check()?;
        let mut files = Vec::new();
        for attachment in &self.attachments {
            if let Some(image) = attachment.image() {
                files.push(json!({"name":attachment.name,"data":STANDARD.encode(&image.bytes)}));
            }
        }
        let mut parts = Vec::new();
        for (quote, reply) in &self.replies {
            if reply.trim().is_empty() {
                return Err("请逐条回复引用，或移除不需要的引用".into());
            }
            let block = quote
                .lines()
                .map(|line| format!("> {line}"))
                .collect::<Vec<_>>()
                .join("\n");
            parts.push(format!("{block}\n\n{}", reply.trim()));
        }
        if !self.text.trim().is_empty() {
            parts.push(self.text.trim().to_string());
        }
        let mut prompt = parts.join("\n\n");
        for file in &self.attachments {
            if let Some(Ok(Content::Text(body))) = &file.result {
                attachments::append_text(&mut prompt, &file.name, body);
            }
        }
        if !prompt.is_empty() && !prompt.starts_with('/') {
            prompt.push_str("\n\n");
            prompt.push_str(RESTATE);
        }
        Ok(
            json!({"text":diagram::compose(&prompt,auto && !prompt.is_empty()),"images":files,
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
    signin: signin::SignIn,
    preferences: preferences::Preferences,
    zoom: zoom::Zoom,
    chat: Conversation,
    navigation: navigation::Navigation,
    archive: Value,
    show_archive: bool,
    workbench: Workbench,
    models: Value,
    cwd: Option<String>,
    group: String,
    linked: Option<String>,
    history: History,
    projects: Projects,
    sidebar_order: Option<sidebar::Order>,
    edit_group: Option<sidebar::ProjectDialog>,
    tasks: Value,
    task_error: String,
    next_poll: Instant,
    selection: quote::Picker,
    drafts: std::collections::HashMap<String, Draft>,
    local: drafts::Drafts,
    draft: Draft,
    editor: Option<draft_editor::Editor>,
    reset_inputs: Option<usize>,
    paste: crate::paste::Paste,
    loader: Loader,
    album: Album,
    preview: Option<Preview>,
    refocus_chat: bool,
    library: library::Library,
    title: String,
    loading: bool,
    sending: bool,
    queue_open: bool,
    branch: Option<usize>,
    disconnected: bool,
    error: String,
    sidebar: bool,
    drawer: bool,
    markdown: CommonMarkCache,
    drawings: Drawings,
    cards: Cards,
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
        let home = std::env::var_os("NOIC_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".noic"));
        let (projects, error) = match Projects::load(home.join("native-projects.json")) {
            Ok(projects) => (projects, String::new()),
            Err(e) => (Projects::default(), e),
        };
        let (history, error) = match History::load(home.join("native-recent.json")) {
            Ok(history) => (history, error),
            Err(e) => (History::default(), e.into()),
        };
        Self {
            bridge,
            #[cfg(feature = "window-test")]
            probe: window::Probe::default(),
            home: Value::Null,
            signin: Default::default(),
            preferences: Default::default(),
            chat: Conversation::default(),
            navigation: Default::default(),
            archive: Value::Null,
            show_archive: false,
            workbench: Workbench::default(),
            models: Value::Null,
            cwd: None,
            group: String::new(),
            linked: None,
            history,
            projects,
            sidebar_order: None,
            edit_group: None,
            tasks: Value::Null,
            task_error: String::new(),
            next_poll: Instant::now(),
            selection: Default::default(),
            drafts: Default::default(),
            zoom: zoom::Zoom::load(ctx, &home),
            local: drafts::Drafts::new(&home),
            draft: Default::default(),
            editor: None,
            reset_inputs: None,
            paste: crate::paste::Paste::new(ctx),
            loader: Loader::new(ctx),
            album: Album::default(),
            preview: None,
            refocus_chat: false,
            library: Default::default(),
            title: String::new(),
            loading: true,
            sending: false,
            queue_open: false,
            branch: None,
            disconnected: false,
            error,
            sidebar: true,
            drawer: false,
            markdown: CommonMarkCache::default(),
            drawings: Drawings::new(ctx),
            cards: Cards::new(home.join("native-cards")),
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
            .unwrap_or_else(|| format!("new:{:?}:{:?}:{:?}", self.group, self.cwd, self.linked))
    }

    fn new_chat(&mut self, group: String) {
        if self.navigate(Action::Home(None)) {
            self.linked = None;
            self.group = group;
        }
    }

    fn mark_offline(&mut self, err: String) {
        if self.sending {
            self.move_draft();
        }
        self.disconnected = true;
        self.signin = Default::default();
        self.preferences.refreshed(false);
        self.library.close();
        self.error = err;
        self.sending = false;
        self.loading = false;
        self.workbench.abort_write("连接已中断，请刷新确认操作是否生效");
    }

    pub(super) fn dispatch(&mut self, action: Action) -> bool {
        if self.bridge.go(action) {
            true
        } else {
            self.mark_offline("本地服务已断开，请重新连接".into());
            false
        }
    }

    fn reconnect(&mut self, ctx: &Context) {
        self.bridge = Bridge::connect(ctx);
        self.disconnected = false;
        self.error.clear();
        self.loading = true;
        self.workbench.abort_write("已重新连接，请刷新确认此前操作是否生效");
        let next = self.chat.state["id"]
            .as_str()
            .map(|id| Action::Open(id.into()))
            .unwrap_or_else(|| Action::Home(self.cwd.clone()));
        // Reattach the same session without disposing an open editor and its draft.
        self.dispatch(next);
    }

    fn restore_returned(&mut self, texts: &[Value], images: &[Value]) {
        let has_images = !images.is_empty();
        let returned = texts
            .iter()
            .filter_map(Value::as_str)
            .map(clean_prompt)
            .map(str::trim)
            .filter(|s| !s.is_empty() && (!has_images || *s != "(see the image)"))
            .collect::<Vec<_>>()
            .join("\n\n");
        if !returned.is_empty() {
            if self.draft.text.is_empty() {
                self.draft.text = returned;
            } else {
                self.draft.text = format!("{returned}\n\n{}", self.draft.text);
            }
            self.local.edited();
        }
        let room = attachments::MAX_ITEMS.saturating_sub(self.draft.attachments.len());
        if room == 0 || images.is_empty() {
            return;
        }
        let mut inputs = Vec::new();
        for img in images.iter().take(room) {
            let raw = img["data"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    img["url"]
                        .as_str()
                        .and_then(|u| u.strip_prefix("data:image/"))
                        .and_then(|u| u.split_once(";base64,"))
                        .map(|(_, b)| b)
                })
                .filter(|b| b.len() <= attachments::MAX_INPUT.div_ceil(3) * 4)
                .and_then(|b| STANDARD.decode(b).ok());
            if let Some(bytes) = raw {
                let name = img["name"].as_str().filter(|s| !s.is_empty()).unwrap_or("图片.png");
                inputs.push(Input::Bytes(name.into(), bytes));
            }
        }
        self.attach(inputs);
    }

    fn navigate(&mut self, action: Action) -> bool {
        if self.sending || self.disconnected || self.workbench.prevent_leave() || !self.cards.leave() {
            return false;
        }
        self.leave_draft();
        if let Action::Home(folder) = &action {
            self.cwd = folder.clone();
        }
        self.selection = Default::default();
        self.chat = Conversation::default();
        self.navigation = Default::default();
        self.queue_open = false;
        self.branch = None;
        self.album = Album::default();
        self.preview = None;
        self.editor = None;
        self.refocus_chat = false;
        self.models = Value::Null;
        self.drawings.clear();
        self.markdown = Default::default();
        self.title.clear();
        self.error.clear();
        self.library.close();
        self.workbench = Workbench::default();
        self.show_archive = false;
        self.loading = true;
        self.dispatch(action)
    }

    fn send(&mut self, mode: Submit) {
        match self
            .draft
            .payload(self.home["native_diagram_guide"] != false, mode == Submit::Queue)
        {
            Ok(body) => {
                self.error.clear();
                let photos = self.draft.images().cloned().collect::<Vec<_>>();
                self.album.outgoing = (!photos.is_empty()).then(|| (text(&body["text"]).into(), photos));
                self.local.flush(&self.draft.text);
                self.sending = true;
                self.dispatch(Action::Send(body));
            }
            Err(e) => self.error = e,
        }
    }

    fn updates(&mut self, ctx: &Context) {
        self.drawings.poll(ctx);
        self.album.tick_and_retry(&self.loader);
        while let Some(msg) = self.bridge.next() {
            match msg {
                Update::Overview(data) => {
                    self.preferences.refreshed(true);
                    if data["ready"] == true
                        && (self.error == LOGIN_HINT || self.error.starts_with("Not signed in"))
                    {
                        self.error.clear();
                    }
                    self.home = data;
                    self.next_poll = Instant::now();
                    if self.loading {
                        self.loading = false;
                        self.restore_draft();
                    }
                }
                Update::Tasks(Ok(data)) => {
                    self.sync_projects();
                    self.refresh_draft();
                    if self.tasks.is_null()
                        && self.chat.state.is_null()
                        && self.group.is_empty()
                        && self.cwd.is_none()
                        && self.draft.is_empty()
                        && !self.sending
                        && let Some(name) = self.projects.first_group(&data)
                    {
                        self.group = name.to_owned();
                        self.restore_draft();
                    }
                    if self.linked.is_some()
                        && !rows(&data["development"])
                            .iter()
                            .any(|t| t["id"].as_str() == self.linked.as_deref())
                    {
                        self.linked = None;
                    }
                    let visible = if ctx.input(|i| i.focused) {
                        &self.chat.state["id"]
                    } else {
                        &Value::Null
                    };
                    if let Err(err) = self.history.observe(rows(&data["items"]), visible) {
                        self.error = err.into();
                    }
                    self.library.refresh_recents(&data, &self.projects);
                    self.sidebar_order = None;
                    self.tasks = data;
                    self.task_error.clear();
                }
                Update::Tasks(Err(e)) => self.task_error = e,
                Update::SignIn(op, reply) => self.signin_reply(ctx, op, reply),
                Update::DefaultsFailed => {
                    self.preferences.refreshed(false);
                    self.error = "未能读取新的连接设置，请刷新".into();
                }
                Update::Snapshot(data) => {
                    let id = text(&data["state"]["id"]);
                    if self.sending
                        && self.chat.state.is_null()
                        && !self.group.is_empty()
                        && let Err(e) = self.projects.assign(id, &self.group)
                    {
                        self.error = e;
                    }
                    let group = self.projects.group(id);
                    self.group = group.into();
                    if self.linked.is_some()
                        && !self.sending
                        && !rows(&self.tasks["development"]).iter().any(|ticket| {
                            ticket["id"].as_str() == self.linked.as_deref()
                                && rows(&ticket["sessions"]).contains(&data["state"]["id"])
                        })
                    {
                        self.linked = None;
                    }
                    self.album.reset_live();
                    self.chat.restore(&data);
                    self.cwd = self.chat.state["project"].as_str().map(str::to_owned);
                    self.title = text(&self.chat.state["title"]).into();
                    self.next_poll = Instant::now();
                }
                Update::Picture(name, result) => self.album.loaded(&self.loader, name, result),
                Update::Event(data) => {
                    match text(&data["type"]) {
                        "user" => self.album.incoming(&self.chat, &data, &self.loader),
                        "external" => {
                            self.branch = None;
                            self.navigation = Default::default();
                            self.album.reset_live();
                        }
                        _ => {}
                    }
                    self.chat.apply(&data);
                    match text(&data["type"]) {
                        "title" => self.title = text(&data["title"]).into(),
                        "idle" => {
                            self.dispatch(Action::Refresh);
                            if !ctx.input(|i| i.focused) {
                                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                                    egui::UserAttentionType::Informational,
                                ));
                            }
                        }
                        "turn_end" if matches!(text(&data["status"]), "error" | "interrupted") => {
                            self.restore_returned(rows(&data["give_back"]), rows(&data["returned_images"]));
                        }
                        "returned" => {
                            self.restore_returned(rows(&data["texts"]), rows(&data["images"]));
                        }
                        "deleted" => {
                            self.leave_draft();
                            self.loading = true;
                            self.chat = Conversation::default();
                            self.navigation = Default::default();
                            self.queue_open = false;
                            self.branch = None;
                            self.album = Album::default();
                            self.preview = None;
                            self.editor = None;
                            self.models = Value::Null;
                            self.title.clear();
                            self.group.clear();
                            self.linked = None;
                            self.cwd = None;
                            self.sending = false;
                            if !self.workbench.prevent_leave() {
                                self.workbench = Workbench::default();
                            }
                            let _ = self.cards.leave();
                            self.error = "该会话已在其他窗口中被删除".into();
                            self.dispatch(Action::Home(None));
                        }
                        _ => {}
                    }
                }
                Update::State(state) => self.chat.state = state,
                #[cfg(feature = "window-test")]
                Update::Settings(data) => self.probe.settings = data,
                Update::Archived(data) => self.archive = data,
                Update::Models(data) => self.models = data,
                Update::Inspection(page, result) => self.workbench.loaded(page, result),
                Update::Written(reply) => self.workbench.written(reply, &mut self.bridge),
                Update::Search(generation, reply) => {
                    self.library.receive(generation, reply, &self.tasks, &self.projects)
                }
                Update::Branched(id) => self.open_branch(id),
                Update::Withdrawn(entry, photos) => self.withdrawn(entry, photos),
                Update::Sent => {
                    self.sending = false;
                    self.next_poll = Instant::now();
                    // A newly created session has already replaced the blank view by this point.
                    self.local.flush("");
                    self.reset_draft_history();
                    self.draft = Draft::default();
                    self.restore_draft();
                }
                Update::Offline(err) => self.mark_offline(err),
                Update::Error(err) => {
                    if self.sending {
                        self.move_draft();
                    }
                    self.album.outgoing = None;
                    self.error = match err.as_str() {
                        "The model has read it already." => "模型已读取这条消息，无法撤回".into(),
                        "Take back the newest matching message first." => "请先撤回内容相同的最新一条补充".into(),
                        _ => err,
                    };
                    self.sending = false;
                    self.loading = false;
                }
            }
        }
        self.apply_appearance(ctx);
        self.cards.index(&self.chat);
    }

    fn toggle_theme(&mut self) {
        let theme = if self.dark { "light" } else { "dark" };
        self.dispatch(Action::Global("settings", json!({"key":"web_theme","value":theme})));
    }

    fn workspace(&mut self, ctx: &Context) {
        if let Some(count) = self.reset_inputs.take() {
            draft_editor::reset_history(ctx, count);
        }
        let narrow = sidebar::narrow(ctx);
        if !narrow || self.cards.editing() {
            self.drawer = false;
        }
        if ctx.memory(|m| m.top_modal_layer().is_none()) || self.drawer && !egui::Popup::is_any_open(ctx) {
            let shortcut = |key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key));
            if shortcut(Key::N) {
                self.drawer = false;
                self.start_here();
            }
            if shortcut(Key::B) {
                if narrow {
                    self.drawer = !self.drawer && !self.cards.editing();
                } else {
                    self.sidebar = !self.sidebar;
                }
            }
            if shortcut(Key::K) {
                self.drawer = false;
                self.library.begin(ctx, &self.tasks, &self.projects);
            }
        }
        if !narrow
            && self.sidebar
            && (!self.cards.editing() || (self.cards.is_graph() && ctx.content_rect().width() > 1300.))
        {
            self.sidebar(ctx);
        }
        if !self.cards.show(ctx, &mut self.drawings) {
            self.header(ctx);
            if !self.chat.messages.is_empty() || self.chat.busy() {
                self.footer(ctx);
            }
            self.content(ctx);
        }
        if self.drawer {
            self.sidebar(ctx);
        }
        self.panels(ctx);
        self.library_panel(ctx);
    }

    fn header(&mut self, ctx: &Context) {
        let short = ctx.content_rect().height() < 510.;
        egui::TopBottomPanel::top("header")
            .exact_height(if short { 50. } else { 62. })
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(self.palette.base)
                    .inner_margin(egui::Margin::symmetric(24, if short { 4 } else { 10 })),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let hint = if cfg!(target_os = "macos") {
                        "展开侧栏  ⌘B"
                    } else {
                        "展开侧栏  Ctrl+B"
                    };
                    if (sidebar::narrow(ctx) || !self.sidebar) && tool(ui, "side", hint) {
                        if sidebar::narrow(ctx) {
                            self.drawer = true;
                        } else {
                            self.sidebar = true;
                        }
                    }
                    let title = if self.title.is_empty() {
                        "新对话"
                    } else {
                        &self.title
                    };
                    ui.set_height(42.);
                    let actions = if self.chat.turns.len() > 1 { 270. } else { 196. };
                    let width = (ui.available_width() - actions).max(24.);
                    ui.allocate_ui_with_layout(vec2(width, 40.), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 2.;
                        if self.group.is_empty() {
                            ui.add_space(10.);
                        } else {
                            ui.add(
                                egui::Label::new(RichText::new(&self.group).size(11.).color(self.palette.muted))
                                    .truncate(),
                            )
                            .on_hover_text(&self.group);
                        }
                        ui.add(egui::Label::new(RichText::new(title).size(14.)).truncate())
                            .on_hover_text(title);
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.style_mut().visuals.button_frame = false;
                        ui.menu_button(RichText::new("•••").color(self.palette.muted), |ui| {
                            ui.style_mut().visuals.button_frame = true;
                            ui.set_max_width(265.);
                            if ui.button("刷新").clicked() {
                                self.dispatch(Action::Refresh);
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(self.can_attach(), caption(ui, "paperclip", "添加图片或文件"))
                                .clicked()
                            {
                                ui.close();
                                self.choose_files();
                            }
                            self.directory(ui);
                            self.draft_settings(ui);
                            if self.home["ready"] == false {
                                login_command(ui, text(&self.home["login_method"]));
                            }
                            if ui.add(caption(ui, "flow", "离线画布")).clicked() {
                                self.cards.open_studio(0);
                                ui.close();
                            }
                            ui.small("普通消息会附加「先复述再执行」偏好").on_hover_text(RESTATE);
                            ui.menu_button("模型与思考", |ui| {
                                ui.set_min_width(180.);
                                ui.set_max_width(260.);
                                self.models_menu(ui);
                            });
                            if self.chat.state["id"].is_string() {
                                ui.separator();
                                ui.label("会话名称");
                                ui.text_edit_singleline(&mut self.title);
                                if ui.button("保存名称").clicked() {
                                    self.dispatch(Action::Session("title", json!({"title":self.title})));
                                    ui.close();
                                }
                                let id = text(&self.chat.state["id"]);
                                if let Some(line) = crate::api::cli_line(Some(id))
                                    && ui.button("复制 CLI 实时接续命令").on_hover_text(&line).clicked()
                                {
                                    ui.ctx().copy_text(line);
                                    ui.close();
                                }
                                let pinned = self.chat.state["pinned"] == true;
                                if ui.button(if pinned { "取消置顶" } else { "置顶" }).clicked() {
                                    self.dispatch(Action::Session("flag", json!({"name":"pinned","on":!pinned})));
                                    ui.close();
                                }
                                let archived = self.chat.state["archived"] == true;
                                if ui.button(if archived { "移出归档" } else { "归档" }).clicked() {
                                    self.dispatch(Action::Session(
                                        "flag",
                                        json!({"name":"archived","on":!archived}),
                                    ));
                                    ui.close();
                                }
                            }
                        });
                        if self.chat.state["id"].is_string()
                            && ui
                                .add(caption(ui, "panel", "工作台").frame_when_inactive(false))
                                .clicked()
                        {
                            self.workbench.open(&mut self.bridge);
                        }
                        if tool(ui, if self.dark { "sun" } else { "moon" }, "切换深浅主题") {
                            self.toggle_theme();
                        }
                        self.navigation.controls(ui, &self.chat);
                    });
                });
            });
        self.navigation.bar(ctx, &self.chat);
    }

    fn can_attach(&self) -> bool {
        !self.sending && !self.loading && self.draft.attachments.len() < attachments::MAX_ITEMS
    }

    fn choose_files(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().pick_files() {
            self.attach(paths.into_iter().map(Input::File).collect());
            self.refocus_chat = true;
        }
    }

    fn directory(&mut self, ui: &mut Ui) {
        if self.chat.state.is_object() {
            ui.add(egui::Label::new(RichText::new(text(&self.chat.state["cwd"])).small().weak()).truncate());
            return;
        }
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!self.loading && !self.sending && !self.disconnected, |ui| {
                let mut next = self.cwd.clone();
                if ui.small_button("工作目录…").clicked()
                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                {
                    next = Some(folder.to_string_lossy().into_owned());
                }
                if self.cwd.is_some() && ui.small_button("清除").clicked() {
                    next = None;
                }
                if self.cwd != next {
                    self.navigate(Action::Home(next));
                }
            });
            let folder = self.cwd.as_deref().unwrap_or("独立工作区");
            ui.add(egui::Label::new(RichText::new(folder).small().weak()).truncate())
                .on_hover_text(folder);
        });
    }

    fn footer(&mut self, ctx: &Context) {
        let short = ctx.content_rect().height() < 510.;
        egui::TopBottomPanel::bottom("input")
            .default_height(if short { 120. } else { 168. })
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(self.palette.base)
                    .inner_margin(egui::Margin::symmetric(22, if short { 5 } else { 12 })),
            )
            .show(ctx, |ui| {
                centered(ui, COLUMN, |ui| {
                    self.navigation.recovery(ui);
                    self.pending_messages(ui);
                    self.composer(ui);
                })
            });
    }

    fn composer(&mut self, ui: &mut Ui) {
        if !self.error.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let auth_hint = self.error == LOGIN_HINT || self.error.starts_with("Not signed in");
                if self.error == LOGIN_HINT {
                    ui.weak(signin::hint(text(&self.home["login_method"])));
                    login_command(ui, text(&self.home["login_method"]));
                } else {
                    show_error(ui, &self.error);
                }
                if auth_hint && ui.small_button("刷新").clicked() {
                    self.dispatch(Action::Refresh);
                }
                if self.disconnected && ui.button("重新连接").clicked() {
                    self.reconnect(ui.ctx());
                }
                if !self.disconnected && ui.small_button("关闭").clicked() {
                    self.error.clear();
                }
            });
        }
        if self.chat.state["id"].is_string()
            && let Some(row) = rows(&self.tasks["items"])
                .iter()
                .find(|t| t["id"] == self.chat.state["id"])
            && let Some(count) = row["active_peers"].as_u64().filter(|n| *n > 0)
        {
            let note = format!("同一目录还有 {count} 个会话在运行");
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(note).color(ui.visuals().warn_fg_color).size(12.5))
                    .on_hover_text("并行编辑可能发生冲突。需要隔离改动时，请使用独立的 Git 工作树。");
                if ui.small_button("查看工作树").clicked() {
                    self.workbench.show_worktrees(&mut self.bridge);
                }
            });
        }
        if self.cwd.is_some() && self.chat.state.is_null() {
            self.directory(ui);
        }
        let needs_trust = self.cwd.is_some() && self.chat.state.is_null() && self.home["trust"].is_null();
        if needs_trust && !self.loading {
            ui.label(format!(
                "加载此项目的指令和技能？  {}",
                self.cwd.as_deref().unwrap_or_default()
            ));
            ui.horizontal(|ui| {
                for (name, trusted) in [("信任并加载", true), ("不加载", false)] {
                    if ui.button(name).clicked() {
                        self.dispatch(Action::Global("trust", json!({"cwd":self.cwd,"trusted":trusted})));
                    }
                }
            });
        }
        let keys = if self.chat.busy() {
            if cfg!(target_os = "macos") {
                "Enter 补充 · ⌘Enter 排队 · Shift+Enter 换行"
            } else {
                "Enter 补充 · Ctrl+Enter 排队 · Shift+Enter 换行"
            }
        } else {
            "Enter 发送 · Shift+Enter 换行"
        };
        let input_id = egui::Id::new("input-message");
        let screen_height = ui.ctx().content_rect().height();
        let short = screen_height < 510.;
        let focused = ui.memory(|m| m.has_focus(input_id));
        let border = if focused {
            self.palette.faint
        } else {
            self.palette.border
        };
        Frame::new()
            .fill(self.palette.surface)
            .stroke(Stroke::new(1_f32, border))
            .corner_radius(16)
            .inner_margin(egui::Margin {
                left: 10,
                right: 10,
                top: if short { 7 } else { 14 },
                bottom: if short { 5 } else { 8 },
            })
            .show(ui, |ui| {
                let mut shortcut = None;
                let fold = self.fold_extras(ui.ctx());
                if !fold && !self.draft.replies.is_empty() {
                    ScrollArea::vertical()
                        .stick_to_bottom(true)
                        .id_salt("quoted-replies")
                        .max_height(132.)
                        .show(ui, |ui| {
                            let mut remove = None;
                            for (i, (quote, answer)) in self.draft.replies.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    if ui.add_enabled(!self.sending, Button::new("×")).clicked() {
                                        remove = Some(i);
                                    }
                                    let title =
                                        format!("引用 {} · {}", i + 1, quote.lines().next().unwrap_or_default());
                                    ui.add(egui::Label::new(RichText::new(title).weak()).truncate())
                                        .on_hover_text(quote.as_str());
                                });
                                let id = egui::Id::new(("quote-reply", i));
                                let active = ui.memory(|m| m.has_focus(id));
                                shortcut = composer_enter(ui.ctx(), id, active).or(shortcut);
                                ui.add_enabled(
                                    !self.sending,
                                    TextEdit::multiline(answer)
                                        .id(id)
                                        .desired_rows(1)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("回复这段引用…"),
                                );
                            }
                            if let Some(i) = remove {
                                self.draft.remove_reply(ui.ctx(), i);
                            }
                        });
                }
                if focused && self.editor.is_none() && !self.sending && !self.loading {
                    self.attach(Draft::collect_long_pastes(ui.ctx()));
                }
                if !fold && attachment_ui::strip(ui, &mut self.draft, self.sending, &mut self.preview) {
                    self.refocus_chat = true;
                    ui.ctx().request_repaint();
                }
                shortcut = composer_enter(ui.ctx(), input_id, focused).or(shortcut);
                let login = self.home["ready"] == false && self.chat.state.is_null();
                let editable = !self.sending && !self.loading && self.editor.is_none();
                let busy = self.chat.state["busy"] == true;
                let hint = if busy {
                    "补充当前任务…"
                } else if self.chat.messages.is_empty() {
                    "描述一个任务，或直接粘贴代码…"
                } else {
                    "继续提问，或描述下一个任务…"
                };
                ScrollArea::vertical()
                    .max_height(if short { 50. } else { 155. })
                    .min_scrolled_height(25.)
                    .id_salt("edit-scroll")
                    .show(ui, |ui| {
                        let edit = ui.add_enabled(
                            editable,
                            TextEdit::multiline(&mut self.draft.text)
                                .id(input_id)
                                .desired_width(f32::INFINITY)
                                .desired_rows(1)
                                .min_size(vec2(0., if short { 23. } else { 32. }))
                                .margin(egui::Margin::symmetric(6, 3))
                                .frame(false)
                                .hint_text(RichText::new(hint).color(self.palette.faint)),
                        );
                        if edit.changed() {
                            self.local.edited();
                        }
                    });
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding = vec2(5., 4.);
                    let attach = Button::image(ripple::icon(ui, "attach", self.palette.muted, 17.))
                        .min_size(vec2(28., 28.))
                        .frame_when_inactive(false);
                    if ui
                        .add_enabled(self.can_attach(), attach)
                        .on_hover_text("添加图片或文件")
                        .clicked()
                    {
                        self.choose_files();
                    }
                    self.draft_buttons(ui, fold);
                    let has_content = !self.draft.text.trim().is_empty()
                        || !self.draft.attachments.is_empty()
                        || !self.draft.replies.is_empty();
                    let can_send =
                        has_content && editable && !self.disconnected && !needs_trust && self.draft.check().is_ok();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if busy {
                            let enabled = editable && !self.disconnected && self.chat.state["stopping"] != true;
                            if composer_button(ui, enabled, true)
                                .on_hover_text("停止当前任务")
                                .clicked()
                            {
                                self.dispatch(Action::Session("interrupt", json!({})));
                            }
                        }
                        if !busy || has_content {
                            let label = if login { "登录后发送" } else { keys };
                            if composer_button(ui, can_send, false).on_hover_text(label).clicked() {
                                shortcut = Some(Submit::Steer);
                            }
                        }
                        if !self.loading {
                            if login {
                                self.signin_button(ui);
                            } else {
                                self.model_chip(ui);
                            }
                        }
                        if can_send && let Some(mode) = shortcut {
                            if login {
                                self.error = LOGIN_HINT.into();
                            } else {
                                self.send(mode);
                            }
                        }
                    });
                });
            });
        let hint = match self.local.hint(&self.draft.text) {
            Some(status) => format!("{status}　·　{keys}"),
            None => keys.to_owned(),
        };
        let state = &self.chat.state;
        let used = state["context_tokens"].as_u64().unwrap_or_default();
        let window = state["context_window"].as_u64().unwrap_or_default();
        ui.horizontal(|ui| {
            let info = used > 0 && window > 0;
            let width = (ui.available_width() - if info { 98. } else { 0. }).max(1.);
            ui.allocate_ui(vec2(width, 15.), |ui| {
                if self
                    .local
                    .conflict_link(ui, &self.draft.text, !self.sending && !self.loading)
                {
                    return;
                }
                ui.add(egui::Label::new(RichText::new(&hint).size(11.5).color(self.palette.muted)).truncate())
                    .on_hover_text(hint);
            });
            if info {
                let percent = (u128::from(used) * 100 / u128::from(window)).min(100);
                let tone = if percent >= 90 {
                    ui.visuals().warn_fg_color
                } else {
                    self.palette.muted
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let usage = if percent == 0 {
                        "<1%".into()
                    } else {
                        format!("{percent}%")
                    };
                    ui.label(RichText::new(format!("上下文 {usage}")).size(11.5).color(tone))
                        .on_hover_text(format!("上次请求使用 {used} / {window} 个 token"));
                });
            }
        });
        if !self.drawings.note.is_empty() && ui.small_button(format!("{}  ×", self.drawings.note)).clicked() {
            self.drawings.note.clear();
        }
    }

    fn model_chip(&mut self, ui: &mut Ui) {
        let scope = if self.chat.state.is_null() {
            &self.home
        } else {
            &self.chat.state
        };
        let name = text(&scope["model"]);
        if name.is_empty() {
            return;
        }
        let connection = text(&self.home["connection_names"][text(&scope["connection"])]);
        let source = if connection.is_empty() {
            text(&scope["service"])
        } else {
            connection
        };
        let mut label = egui::text::LayoutJob::default();
        let mut append = |value: &str, size, color| {
            RichText::new(value).size(size).color(color).append_to(
                &mut label,
                ui.style(),
                egui::FontSelection::Default,
                egui::Align::Center,
            );
        };
        append(name, 12.5, self.palette.ink);
        for detail in [source, text(&scope["reasoning_effort"])] {
            if !detail.is_empty() {
                append(&format!(" · {detail}"), 11.5, self.palette.muted);
            }
        }
        let button = Button::new((label, ripple::icon(ui, "chevron", self.palette.faint, 14.)))
            .frame_when_inactive(false)
            .truncate();
        egui::containers::menu::MenuButton::from_button(button)
            .ui(ui, |ui| {
                ui.set_min_width(180.);
                ui.set_max_width(260.);
                self.models_menu(ui);
            })
            .0
            .on_hover_text("模型与思考");
    }

    fn models_menu(&mut self, ui: &mut Ui) {
        let mut pending = None;
        let scope = if self.chat.state.is_null() {
            &self.home
        } else {
            &self.chat.state
        };

        if self.loading {
            ui.spinner();
            ui.weak("正在连接本机服务");
        } else if scope["model"].is_string() {
            let label = text(&scope["model"]);
            if self.chat.state.is_null() {
                ui.add(egui::Label::new(RichText::new(label).small()).truncate())
                    .on_hover_text(label);
            } else {
                ui.menu_button(
                    RichText::new(label.chars().take(20).collect::<String>()).size(13.),
                    |ui| {
                        if ui.button("获取模型列表").clicked() {
                            pending = Some(Action::Models);
                        }
                        for model in rows(&self.models["models"]) {
                            if ui.selectable_label(model == label, text(model)).clicked() {
                                pending = Some(Action::Session("config", json!({"key":"model","value":model})));
                                ui.close();
                            }
                        }
                    },
                );
            }
            let effort = text(&scope["reasoning_effort"]);
            if !self.chat.state.is_null() && !effort.is_empty() {
                ui.menu_button(format!("思考 · {effort}"), |ui| {
                    for name in rows(&scope["efforts"]) {
                        if ui.selectable_label(name == effort, text(name)).clicked() {
                            pending = Some(Action::Session(
                                "config",
                                json!({"key":"reasoning_effort","value":name}),
                            ));
                            ui.close();
                        }
                    }
                });
            }
            if ui.available_width() > 175. {
                ui.small(text(&scope["cost"]));
            }
        }
        if let Some(action) = pending {
            self.dispatch(action);
        }
    }

    fn welcome(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        ScrollArea::vertical()
            .id_salt("new-chat")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(((h - 220.) * 0.45).max(8.));
                centered(ui, COLUMN, |ui| {
                    ui.vertical_centered(|ui| {
                        self.logo(ui, 200_f32.min(ui.available_width() * 0.65));
                    });
                    ui.add_space(22.);
                    self.composer(ui);
                });
            });
    }

    fn content(&mut self, ctx: &Context) {
        let mut quote = None;
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(self.palette.base)
                    .inner_margin(egui::Margin::symmetric(
                        22,
                        if ctx.content_rect().height() < 510. { 6 } else { 22 },
                    )),
            )
            .show(ctx, |ui| {
                if self.chat.messages.is_empty() && !self.chat.busy() {
                    self.welcome(ui);
                    return;
                }
                let resume = self.navigation.layout.sync(ctx, &self.chat);
                let latest = std::mem::take(&mut self.navigation.latest);
                let jump = self.navigation.jump.take();
                let target = jump
                    .filter(|i| *i < self.chat.messages.len())
                    .map(|i| (i, self.navigation.layout.jump(i)))
                    .or(if latest { None } else { resume });
                let mut scroll = ScrollArea::vertical()
                    .id_salt(self.chat.state["id"].as_str())
                    .animated(false)
                    .stick_to_bottom(target.is_none());
                if let Some((_, y)) = target {
                    scroll = scroll.vertical_scroll_offset(y);
                } else if latest {
                    scroll = scroll.vertical_scroll_offset(self.navigation.layout.height());
                }
                let log = scroll.auto_shrink([false, false]).show_viewport(ui, |ui, viewport| {
                    centered(ui, COLUMN, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.;
                        let mut window = self.navigation.layout.begin(ui, viewport, target.map(|(i, _)| i));
                        let mut turn = self
                            .chat
                            .turns
                            .partition_point(|t| t.start <= window.first)
                            .saturating_sub(1);
                        let mut last_answer = branch::last_answer(&self.chat, turn);
                        let mut reveal = None;
                        for (i, item) in self.chat.messages.iter().enumerate().skip(window.first) {
                            if !window.includes(ui, i) {
                                break;
                            }
                            let mut mark = search::Mark::new(&self.navigation.search, i, jump == Some(i));
                            let row = ui.push_id(i, |ui| match item {
                                Message::User(body) => {
                                    let gap = if ui.available_width() >= 480. { 14. } else { 6. };
                                    if i > 0 {
                                        ui.add_space(gap);
                                    }
                                    user_bubble(ui, body, &mut self.preview, &mut mark, |ui, preview| {
                                        self.album.pictures(ui, body, i, &mut self.bridge, preview);
                                    });
                                    ui.add_space(gap);
                                }
                                Message::Assistant(raw, parts) => {
                                    let mut regions = Vec::new();
                                    let body = ui
                                        .scope(|ui| {
                                            if parts.is_empty() {
                                                let line = ui.scope(|ui| mark.label(ui, Field::Body, raw));
                                                regions.push(line.response.rect);
                                            }
                                            for (n, part) in parts.iter().enumerate() {
                                                let hit = mark.spot(Field::Part(n));
                                                let area = ui.push_id(n, |ui| match part {
                                                    Part::Markdown(body) => {
                                                        let block = ui.scope(|ui| {
                                                            crate::cards::markdown(
                                                                ui,
                                                                &mut self.markdown,
                                                                body,
                                                                hit,
                                                            )
                                                        });
                                                        regions.push(block.response.rect);
                                                        block.inner
                                                    }
                                                    _ => {
                                                        let key = self.cards.block(i, n);
                                                        self.cards.inline(ui, &mut self.drawings, key, hit);
                                                        None
                                                    }
                                                });
                                                if hit.is_some() {
                                                    mark.location = Some(area.inner.unwrap_or(area.response.rect));
                                                }
                                            }
                                        })
                                        .response
                                        .rect;
                                    self.selection.observe(ui, i, body, &regions, body.left());
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 2.;
                                        if tool(ui, "copy", "复制回复") {
                                            ctx.copy_text(raw.clone());
                                        }
                                        if !self.sending && tool(ui, "chat", "引用全文") {
                                            quote = Some(raw.clone());
                                        }
                                        if last_answer == Some(i) && branch::button(ui, &self.chat, self.sending) {
                                            self.branch = Some(turn);
                                        }
                                    });
                                }
                                Message::Tools(group) => {
                                    let (paragraph, header_end) = group.show(ui);
                                    self.selection.observe(ui, i, paragraph, &[paragraph], header_end);
                                }
                                Message::Note(message) => {
                                    mark.label(ui, Field::Body, RichText::new(message).weak());
                                }
                            });
                            if mark.reveal {
                                reveal = mark.location;
                            }
                            self.navigation.mark(ui, i, row.response.rect);
                            if turn < self.chat.turns.len() && i + 1 == self.chat.end(turn) {
                                ui.push_id(("result", self.chat.turns[turn].number, turn), |ui| {
                                    turn_result::show(ui, &self.chat, turn, &mut self.bridge, &mut self.workbench);
                                });
                                if last_answer.is_none()
                                    && self.chat.turns[turn].number.is_some()
                                    && !self.chat.busy()
                                    && branch::button(ui, &self.chat, self.sending)
                                {
                                    self.branch = Some(turn);
                                }
                                turn += 1;
                                last_answer = branch::last_answer(&self.chat, turn);
                            }
                            ui.add_space(6.);
                            window.measure(ui, &mut self.navigation.layout, i);
                        }
                        window.finish(ui, &mut self.navigation.layout, reveal.is_some());
                        if self.chat.busy() && !self.disconnected {
                            turn_status(ui, &self.chat, &mut self.queue_open);
                        }
                        if let Some(rect) = reveal {
                            ui.scroll_to_rect(rect.expand2(vec2(0., 34.)), Some(egui::Align::Min));
                            ui.ctx().request_discard("bring find result into view");
                        } else if latest {
                            ui.scroll_to_cursor(Some(egui::Align::Max));
                        }
                    });
                    viewport
                });
                if (log.state.offset.y - log.inner.min.y).abs() > log.inner.height() || latest {
                    ctx.request_discard("land on the destination before painting the transcript");
                }
                let first = self.navigation.layout.at(log.state.offset.y + 40.);
                self.navigation.current = self
                    .chat
                    .turns
                    .partition_point(|turn| turn.start <= first)
                    .saturating_sub(1);
                let away = log.content_size.y - log.inner_rect.height() - log.state.offset.y > 48.;
                self.navigation
                    .layout
                    .remember(ctx, &self.chat, log.state.offset.y, away);
                if self.navigation.away != away {
                    self.navigation.away = away;
                    ctx.request_repaint();
                }
            });
        if !self.sending
            && let Some(text) = quote.or_else(|| self.selection.show(ctx))
        {
            self.selection = Default::default();
            self.add_quote(ctx, text);
        }
    }

    fn panels(&mut self, ctx: &Context) {
        self.queue_panel(ctx);
        self.draft_panel(ctx);
        self.draft_review_panel(ctx);
        self.preferences_panel(ctx);
        self.signin_panel(ctx);
        self.project_dialog(ctx);
        self.branch_dialog(ctx);
        if self.show_archive {
            let mut open = None;
            let close = ripple::dialog(ctx, "inbox", "已归档会话", 470., |ui| {
                if self.archive.is_null() {
                    ui.spinner();
                } else if rows(&self.archive["hits"]).is_empty() {
                    ui.weak("暂无归档会话");
                } else {
                    ui.weak("打开后可从右上角「•••」菜单移出归档。");
                    ScrollArea::vertical()
                        .max_height(ctx.content_rect().height() * 0.55)
                        .show(ui, |ui| {
                            for row in rows(&self.archive["hits"]) {
                                if session_row(ui, row, &self.chat.state) {
                                    open = Some(Action::Open(text(&row["id"]).into()));
                                }
                            }
                        });
                }
            });
            if close {
                self.show_archive = false;
            }
            if let Some(action) = open {
                self.navigate(action);
            }
        }
        self.workbench.show(ctx, &mut self.bridge);
        if let Some(folder) = self.workbench.take_folder()
            && self.navigate(Action::Home(Some(folder)))
        {
            self.linked = None;
        }
        if self.preview.as_mut().is_some_and(|p| p.show(ctx)) {
            self.preview = None;
            // egui still excludes background widgets from focus on the frame after a modal closes.
            self.refocus_chat = self.editor.is_none();
            ctx.request_repaint();
        }
    }
}

fn folder_error(message: &str) -> Option<(&str, &'static str)> {
    for (suffix, description) in [
        (" does not exist.", "原工作目录已不存在"),
        (" is not a folder.", "原工作路径不是文件夹"),
    ] {
        if let Some(path) = message.strip_suffix(suffix)
            && std::path::Path::new(path).is_absolute()
        {
            return Some((path, description));
        }
    }
    None
}

fn show_error(ui: &mut Ui, message: &str) {
    if let Some((path, reason)) = folder_error(message) {
        ui.horizontal_wrapped(|ui| {
            ui.add(ripple::icon(ui, "folder", ripple::palette(ui).muted, 16.));
            ui.label(reason);
            ui.weak("可新建对话并重新选择目录。");
            ui.small("查看路径").on_hover_text(path);
        });
    } else {
        ui.colored_label(ui.visuals().error_fg_color, message);
    }
}

fn clean_prompt(text: &str) -> &str {
    let prompt = text
        .strip_suffix(diagram::GUIDE)
        .and_then(|s| s.strip_suffix("\n\n"))
        .unwrap_or(text);
    prompt
        .strip_suffix(RESTATE)
        .and_then(|s| s.strip_suffix("\n\n"))
        .unwrap_or(prompt)
}

fn login_command(ui: &mut Ui, method: &str) {
    // Never interpolate a service response into a shell command.
    let suffix = match method {
        "" | "chatgpt" => "",
        "openai" => " openai",
        "anthropic" => " anthropic",
        "copilot" => " copilot",
        _ => return,
    };
    let Some(mut line) = crate::api::cli_line(None) else {
        ui.weak(format!("请在终端运行 noic login{suffix}"));
        return;
    };
    line.push_str(suffix);
    let id = ui.id().with(("copied-login", method));
    let now = ui.input(|i| i.time);
    let copied = ui.data(|d| d.get_temp::<f64>(id)).is_some_and(|until| now < until);
    let label = if copied {
        "已复制登录命令"
    } else {
        "复制登录命令"
    };
    if ui.small_button(label).on_hover_text(&line).clicked() {
        ui.ctx().copy_text(line);
        ui.data_mut(|d| d.insert_temp(id, now + 2.));
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
    }
}

fn turn_status(ui: &mut Ui, chat: &Conversation, queue_open: &mut bool) {
    let p = ripple::palette(ui);
    let status = if chat.activity.is_empty() {
        "处理中"
    } else {
        &chat.activity
    };
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(14.).color(p.accent));
        queue::controls(ui, chat, queue_open);
        if let Some(duration) = sidebar::elapsed(&chat.state) {
            ui.label(RichText::new(duration).size(12.).color(p.muted));
        }
        ui.add(egui::Label::new(RichText::new(status).size(13.).color(p.muted)).truncate());
    });
}

const SEND_SIDE: f32 = 30.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Submit {
    Steer,
    Queue,
}

fn composer_enter(ctx: &Context, input: egui::Id, focused: bool) -> Option<Submit> {
    use egui::{Event, ImeEvent, Modifiers};
    let ime = input.with("preedit");
    if !focused {
        ctx.data_mut(|d| d.remove::<bool>(ime));
        return None;
    }
    // The Enter that commits a candidate can arrive with the commit or one frame earlier.
    let mut composing = ctx.data(|d| d.get_temp::<bool>(ime)).unwrap_or(false);
    let mut blocked = composing || egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.top_modal_layer().is_some());
    let mut submit = None;
    ctx.input_mut(|i| {
        i.events.retain(|event| {
            match event {
                Event::Ime(event) => {
                    composing = matches!(event, ImeEvent::Preedit(mark) if !mark.is_empty());
                    blocked |= composing || matches!(event, ImeEvent::Commit(_));
                }
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } if modifiers.matches_exact(Modifiers::NONE) || modifiers.matches_exact(Modifiers::COMMAND) => {
                    if !repeat {
                        submit = Some(if modifiers.command {
                            Submit::Queue
                        } else {
                            Submit::Steer
                        });
                    }
                    return false;
                }
                _ => {}
            }
            true
        });
    });
    ctx.data_mut(|d| d.insert_temp(ime, composing));
    submit.filter(|_| !blocked)
}

fn composer_button(ui: &mut Ui, enabled: bool, stop: bool) -> egui::Response {
    let p = ripple::palette(ui);
    // A release over the newly swapped control must not trigger the opposite action.
    let label = if stop { "停止" } else { "发送" };
    let response = ui
        .push_id(label, |ui| {
            ui.add_enabled(
                enabled,
                Button::new(()).frame(false).min_size(vec2(SEND_SIDE, SEND_SIDE)),
            )
        })
        .inner;
    let (fill, ink) = if !response.enabled() {
        (p.surface.lerp_to_gamma(p.ink, 0.28), p.surface)
    } else if response.is_pointer_button_down_on() {
        (p.ink.lerp_to_gamma(p.surface, 0.25), p.base)
    } else if response.hovered() || response.has_focus() {
        (p.ink.lerp_to_gamma(p.surface, 0.15), p.base)
    } else {
        (p.ink, p.base)
    };
    ui.painter().rect_filled(response.rect, 9, fill);
    let center = response.rect.center();
    if stop {
        ui.painter()
            .rect_filled(egui::Rect::from_center_size(center, vec2(8., 8.)), 1, ink);
    } else {
        let icon = egui::Rect::from_center_size(center, vec2(19., 19.));
        ripple::icon(ui, "send", ink, 19.).paint_at(ui, icon);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn user_bubble(
    ui: &mut Ui,
    message: &UserMessage,
    preview: &mut Option<Preview>,
    mark: &mut search::Mark<'_>,
    pictures: impl FnOnce(&mut Ui, &mut Option<Preview>),
) -> egui::Response {
    let palette = ripple::palette(ui);
    let frame = Frame::new()
        .fill(if ui.visuals().dark_mode {
            palette.surface
        } else {
            palette.side
        })
        .stroke(Stroke::new(1_f32, palette.border))
        .inner_margin(egui::Margin::symmetric(14, 10))
        .corner_radius(20);
    let (body, documents) = attachments::split_text(clean_prompt(&message.text));
    let mut bounds = ui.available_rect_before_wrap();
    let width = bounds.width();
    // Match the web bubble. Keep a readable measure when a sidebar or small window narrows the column.
    let limit = (0.81 * width).max(320_f32.min(0.93 * width));
    let padding = frame.total_margin().sum().x;
    let paragraph = (!body.is_empty()).then(|| {
        egui::WidgetText::from(RichText::new(body).line_height(Some(20.))).into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            (limit - padding).max(1.),
            egui::TextStyle::Body,
        )
    });
    // Lay text out once. Anchor the frame on the right without reversing attachments or text selection.
    let bubble_width = if documents.is_empty() && message.annotations.is_empty() {
        let text_width = paragraph.as_ref().map_or(0., |p| p.size().x);
        (text_width.max(attachment_ui::picture_width(ui, message)) + padding).min(limit)
    } else {
        limit
    };
    bounds.min.x = bounds.right() - bubble_width;
    ui.scope_builder(egui::UiBuilder::new().max_rect(bounds), |ui| {
        frame
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 7.;
                pictures(ui, preview);
                for (name, text) in documents {
                    if attachment_ui::document_button(ui, name, text) {
                        *preview = Some(Preview::Text(name.into(), text.into()));
                    }
                }
                for (i, part) in message.annotations.iter().enumerate() {
                    Frame::new()
                        .inner_margin(10)
                        .fill(palette.base)
                        .corner_radius(8)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(RichText::new(format!("引用 {}", i + 1)).color(palette.accent).small());
                            mark.label(ui, Field::Quote(i), RichText::new(&part.text).color(palette.muted));
                        });
                    if let Some(comment) = &part.annotation {
                        mark.label(ui, Field::Comment(i), comment);
                    }
                }
                if let Some(paragraph) = paragraph {
                    let response = ui.label(paragraph.clone());
                    if let Some(spot) = mark.spot(Field::Body) {
                        mark.location = spot.paint(ui, &paragraph, response.rect.min);
                    }
                }
            })
            .response
    })
    .inner
}

fn session_title(row: &Value) -> String {
    let title = text(&row["title"]);
    let prefix = if row["busy"] == true {
        "●  "
    } else if row["pinned"] == true {
        "★  "
    } else {
        ""
    };
    let title = if title.is_empty() { "新会话" } else { title };
    format!("{prefix}{title}")
}

fn session_row(ui: &mut Ui, row: &Value, state: &Value) -> bool {
    ui.push_id(text(&row["id"]), |ui| {
        let title = session_title(row);
        let button = Button::selectable(row["id"] == state["id"], (title.as_str(), egui::Atom::grow()))
            .min_size(vec2(ui.available_width(), 30.))
            .truncate();
        ui.add(button).on_hover_text(title).clicked()
    })
    .inner
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut egui::RawInput) {
        #[cfg(feature = "window-test")]
        self.probe.tour.input(input);
        self.files(ctx, input);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.local.flush(&self.draft.text);
    }

    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.updates(ctx);
        self.preference_keys(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && (self.workbench.prevent_leave() || !self.cards.close())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if self.refocus_chat {
            if ctx.memory(|m| m.top_modal_layer().is_some()) {
                ctx.request_repaint();
            } else {
                self.refocus_chat = false;
                if self.accepts_drop(ctx) {
                    ctx.memory_mut(|m| m.request_focus(egui::Id::new("input-message")));
                }
            }
        }
        self.poll_sessions(ctx);
        self.workspace(ctx);
        self.local.tick(ctx, &self.draft.text);
        let input_id = egui::Id::new("input-message");
        self.paste
            .enable(self.accepts_drop(ctx) && ctx.memory(|m| m.has_focus(input_id)));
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
    fn composer_only_sends_focused_nonrepeated_enter_outside_ime() {
        use egui::{Event, Id, ImeEvent, Modifiers, RawInput};
        let ctx = Context::default();
        let input = Id::new("input-message");
        let enter = |modifiers, pressed| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let mut draft = String::new();
        let mut frame = |focused, events| {
            let mut sent = None;
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if focused {
                            ui.memory_mut(|m| m.request_focus(input));
                        }
                        sent = composer_enter(ctx, input, focused);
                        if focused {
                            ui.add(TextEdit::multiline(&mut draft).id(input));
                        }
                    });
                },
            );
            (sent, draft.clone())
        };
        let plain = || enter(Modifiers::NONE, true);
        let up = || enter(Modifiers::NONE, false);
        assert!(frame(false, vec![plain(), up()]).0.is_none());
        assert_eq!(
            frame(true, vec![Event::Text("A".into()), enter(Modifiers::SHIFT, true), up()]),
            (None, "A\n".into())
        );
        assert_eq!(
            frame(true, vec![Event::Text("B".into()), plain(), up()]),
            (Some(Submit::Steer), "A\nB".into())
        );
        let immediate = frame(true, vec![plain(), up()]).0;
        let queued = frame(true, vec![enter(Modifiers::COMMAND, true)]).0;
        assert_eq!(immediate, Some(Submit::Steer));
        assert_eq!(queued, Some(Submit::Queue));
        assert!(frame(true, vec![plain(), up()]).0.is_none());
        frame(
            true,
            vec![
                Event::Ime(ImeEvent::Enabled),
                Event::Ime(ImeEvent::Preedit("ni".into())),
            ],
        );
        assert!(frame(true, vec![plain(), up()]).0.is_none());
        let (sent, text) = frame(true, vec![Event::Ime(ImeEvent::Commit("你".into())), plain(), up()]);
        assert!(sent.is_none());
        assert!(text.ends_with('你'));
        assert_eq!(frame(true, vec![plain(), up()]).0, Some(Submit::Steer));
    }

    #[test]
    fn outgoing_messages_hug_the_right_edge_without_indenting_replies() {
        for width in [290., 360., 480., COLUMN] {
            let ctx = Context::default();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ScrollArea::vertical().show(ui, |ui| {
                        centered(ui, width, |ui| {
                            let left = ui.max_rect().left();
                            let right = ui.max_rect().right();
                            let selections = json!([
                                {"text": "quoted text ".repeat(40), "annotation": "批注一"},
                                {"text": "二".repeat(95), "annotation": "X".repeat(200)}
                            ]);
                            let annotated = format!(
                                "# Response annotations:\n<response-annotations>{selections}</response-annotations>\n\
                                 ## My request:\n"
                            );
                            let file = "核对附件\n\n【附件 · 会议纪要.txt · 5 字节】\nnotes";
                            for body in [
                                "OK".into(),
                                "长中文消息".repeat(64),
                                "x".repeat(1200),
                                annotated,
                                file.into(),
                            ] {
                                let message = body.as_str().into();
                                let mut mark = Default::default();
                                let row = user_bubble(ui, &message, &mut None, &mut mark, |_, _| {}).rect;
                                assert!((row.right() - right).abs() < 1., "misaligned bubble: {row:?}");
                                assert!(row.left() - left >= width * 0.06);
                                if body == "OK" {
                                    assert!(row.width() < 90. && row.height() < 65.);
                                } else if width >= 480. {
                                    assert!(row.width() <= width * 0.82);
                                } else if body.starts_with('x') {
                                    assert!(row.width() > width * 0.86, "too narrow: {row:?}");
                                }
                                let next = ui.label("next reply").rect;
                                assert!((next.left() - left).abs() < 1.);
                                assert!((0.0..=18.0).contains(&(next.top() - row.bottom())));
                                assert!(ui.max_rect().width() <= width + 1.);
                            }
                        });
                    });
                });
            });
        }
    }

    #[test]
    fn photo_only_bubbles_reserve_the_thumbnail_width_before_loading() {
        let ctx = Context::default();
        let (mut bridge, _rx, _tx) = Bridge::fake();
        let mut album = Album::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                centered(ui, COLUMN, |ui| {
                    let right = ui.max_rect().right();
                    for count in [1, 2, 6] {
                        let message = UserMessage {
                            pictures: (0..count).map(|i| format!("{i}.png")).collect(),
                            image_count: count,
                            ..Default::default()
                        };
                        let row = user_bubble(ui, &message, &mut None, &mut Default::default(), |ui, preview| {
                            album.pictures(ui, &message, count, &mut bridge, preview);
                        })
                        .rect;
                        assert!((row.right() - right).abs() < 1.);
                        if count <= 2 {
                            assert!(row.width() < count as f32 * 130. + 40., "wasted space: {row:?}");
                            assert!(row.height() < 165.);
                        } else {
                            assert!(row.height() > 250. && row.width() <= COLUMN * 0.82);
                        }
                    }
                });
            });
        });
    }

    #[test]
    fn session_titles_start_at_the_same_inset_and_truncate() {
        let ctx = Context::default();
        let viewport = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(222., 160.))),
            ..Default::default()
        };
        let output = ctx.run(viewport, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for title in ["short".to_string(), "long ".repeat(30)] {
                    ui.horizontal(|ui| {
                        session_row(ui, &json!({"title":title,"id":title}), &Value::Null);
                    });
                }
            });
        });
        let labels = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(labels.len(), 2);
        assert!(labels[1].galley.size().x <= 206. && labels[1].galley.elided);
        assert!((labels[0].pos.x - labels[1].pos.x).abs() < 1.);
    }

    #[test]
    fn missing_project_path_is_only_shown_on_demand() {
        let dir = std::env::temp_dir().join("missing workspace");
        let path = dir.to_str().unwrap();
        assert_eq!(
            folder_error(&format!("{path} does not exist.")),
            Some((path, "原工作目录已不存在"))
        );
        assert_eq!(
            folder_error(&format!("{path} is not a folder.")),
            Some((path, "原工作路径不是文件夹"))
        );
        assert_eq!(folder_error("The model does not exist."), None);
        assert_eq!(folder_error(&format!("{path} permission denied.")), None);
    }

    #[test]
    fn project_categories_refresh_from_another_window_without_discarding_an_unsent_reply() {
        let ctx = Context::default();
        let (mut app, _requests, tx, dir) = test_app(&ctx);
        let mut other = Projects::load(dir.path().join("native-projects.json")).unwrap();
        let refresh = |app: &mut App| {
            tx.send((0, Update::Tasks(Ok(json!({"items":[{"id":"first","title":"Review"}]})))))
                .unwrap();
            app.updates(&ctx);
        };
        app.chat.state = json!({"id":"first"});
        app.restore_draft();
        app.draft.text = "still drafting".into();
        other.rename("", "Design").unwrap();
        other.assign("first", "Design").unwrap();
        refresh(&mut app);
        assert_eq!(app.group, "Design");
        assert_eq!(app.projects.group("first"), "Design");
        other.rename("Design", "Layout").unwrap();
        refresh(&mut app);
        assert_eq!(app.group, "Layout");
        other.delete("Layout").unwrap();
        refresh(&mut app);
        assert_eq!(app.group, "");
        assert_eq!(app.draft.text, "still drafting");
        assert_eq!(app.chat.state["id"], "first");
    }

    #[test]
    fn removed_category_keeps_a_new_composer_bound_to_its_text() {
        let ctx = Context::default();
        let (mut app, _requests, tx, dir) = test_app(&ctx);
        app.projects.rename("", "Active").unwrap();
        app.group = "Active".into();
        app.restore_draft();
        app.draft.text = "A new message".into();
        app.local.flush(&app.draft.text);
        let mut other = Projects::load(dir.path().join("native-projects.json")).unwrap();
        other.delete("Active").unwrap();
        tx.send((0, Update::Tasks(Ok(json!({"items":[]}))))).unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.text, "A new message");
        assert!(app.group.is_empty());
        app.leave_draft();
        app.restore_draft();
        assert_eq!(app.draft.text, "A new message");
    }

    #[test]
    fn a_stale_project_edit_explains_the_conflict_and_can_be_retried_without_restarting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("native-projects.json");
        let mut one = Projects::load(path.clone()).unwrap();
        one.rename("", "A").unwrap();
        let mut two = Projects::load(path.clone()).unwrap();
        one.assign("x", "A").unwrap();
        assert!(two.assign("y", "A").is_err());
        assert_eq!(two.group("x"), "A");
        two.assign("y", "A").unwrap();
        let merged = Projects::load(path).unwrap();
        assert_eq!(merged.group("x"), "A");
        assert_eq!(merged.group("y"), "A");
    }

    #[test]
    fn categorization_survives_reopen_without_changing_workdirs() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("native-projects.json");
        let mut groups = Projects::load(file.clone()).unwrap();
        groups.rename("", " 学习 ").unwrap();
        groups.rename("", "开发").unwrap();
        assert!(groups.rename("", "学习").is_err());
        assert!(groups.rename("开发", "  ").is_err());
        groups.assign("a", "学习").unwrap();
        groups.assign("b", "学习").unwrap();
        groups.assign("a", "开发").unwrap();
        groups.rename("开发", "个人开发").unwrap();
        let mut saved = Projects::load(file.clone()).unwrap();
        assert_eq!(saved.group("a"), "个人开发");
        assert_eq!(saved.group("b"), "学习");
        saved.delete("学习").unwrap();
        assert_eq!(saved.group("b"), "");
        assert_eq!(saved.group("a"), "个人开发");
        assert!(groups.assign("a", "学习").is_err());
        assert_eq!(Projects::load(file).unwrap().group("a"), "个人开发");
    }

    #[test]
    fn damaged_index_is_not_silently_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("native-projects.json");
        std::fs::write(&file, "invalid").unwrap();
        assert!(Projects::load(file.clone()).is_err());
        assert_eq!(std::fs::read_to_string(file).unwrap(), "invalid");
    }

    #[test]
    fn replies_pair_each_multiline_quote_and_hide_only_composer_preferences() {
        let mut draft = Draft::default();
        draft.replies.push(("第一段\n继续".into(), "保留".into()));
        draft.replies.push(("第二段".into(), "".into()));
        assert!(draft.payload(true, false).is_err());
        draft.replies[1].1 = "重写".into();
        let body = draft.payload(true, false).unwrap();
        assert_eq!(
            clean_prompt(text(&body["text"])),
            "> 第一段\n> 继续\n\n保留\n\n> 第二段\n\n重写"
        );
        assert!(text(&body["text"]).contains("复述"));
        assert!(text(&body["text"]).ends_with(diagram::GUIDE));
    }

    #[test]
    fn image_only_prompts_and_commands_are_not_rewritten() {
        let mut draft = Draft::default();
        assert_eq!(draft.payload(true, false).unwrap()["text"], "");
        draft.text = "/review".into();
        assert_eq!(draft.payload(true, false).unwrap()["text"], draft.text);
        draft.text = "画调用链".into();
        let plain = draft.payload(false, true).unwrap();
        assert!(text(&plain["text"]).ends_with(RESTATE));
        assert_eq!(clean_prompt(text(&plain["text"])), draft.text);
        let body = draft.payload(true, true).unwrap();
        assert_eq!(clean_prompt(text(&body["text"])), draft.text);
        assert_eq!(body["mode"], "queue");
    }

    pub(super) fn test_app(
        ctx: &Context,
    ) -> (
        App,
        crate::bridge::TestRequests,
        crate::bridge::TestUpdates,
        tempfile::TempDir,
    ) {
        test_app_in(ctx, tempfile::tempdir().unwrap())
    }

    fn test_app_in(
        ctx: &Context,
        dir: tempfile::TempDir,
    ) -> (
        App,
        crate::bridge::TestRequests,
        crate::bridge::TestUpdates,
        tempfile::TempDir,
    ) {
        let (bridge, requests, replies) = Bridge::fake();
        let mark = [
            include_bytes!("../../src/freehand/web/logo-on-light.svg").as_slice(),
            include_bytes!("../../src/freehand/web/logo-on-dark.svg").as_slice(),
        ]
        .map(|svg| {
            let image = crate::kroki::svg(svg, 2., None).unwrap();
            ctx.load_texture("NOIC Ripple", image, Default::default())
        });
        let app = App {
            bridge,
            #[cfg(feature = "window-test")]
            probe: window::Probe::default(),
            home: Value::Null,
            signin: Default::default(),
            preferences: Default::default(),
            chat: Conversation::default(),
            navigation: Default::default(),
            archive: Value::Null,
            show_archive: false,
            workbench: Workbench::default(),
            models: Value::Null,
            cwd: None,
            group: String::new(),
            linked: None,
            history: History::default(),
            projects: Projects::load(dir.path().join("native-projects.json")).unwrap(),
            sidebar_order: None,
            edit_group: None,
            tasks: Value::Null,
            task_error: String::new(),
            next_poll: Instant::now(),
            selection: Default::default(),
            drafts: Default::default(),
            zoom: zoom::Zoom::load(ctx, dir.path()),
            local: drafts::Drafts::new(dir.path()),
            draft: Default::default(),
            editor: None,
            reset_inputs: None,
            paste: crate::paste::Paste::new(ctx),
            loader: Loader::new(ctx),
            album: Album::default(),
            preview: None,
            refocus_chat: false,
            library: Default::default(),
            title: String::new(),
            loading: false,
            sending: false,
            queue_open: false,
            branch: None,
            disconnected: false,
            error: String::new(),
            sidebar: true,
            drawer: false,
            markdown: CommonMarkCache::default(),
            drawings: Drawings::new(ctx),
            cards: Cards::new(dir.path().join("native-cards")),
            palette: style(ctx, true),
            dark: true,
            mark,
        };
        (app, requests, replies, dir)
    }

    fn open_draft(app: &mut App, ctx: &Context, tx: &crate::bridge::TestUpdates, view: u64, id: &str) {
        assert!(app.navigate(Action::Open(id.into())));
        tx.send((view, Update::Snapshot(json!({"state":{"id":id}})))).unwrap();
        tx.send((view, Update::Overview(json!({"ready":true})))).unwrap();
        app.updates(ctx);
    }

    #[test]
    fn text_draft_survives_navigation_restart_and_rejected_send_without_auto_submitting() {
        let ctx = Context::default();
        let (mut app, _rx, tx, dir) = test_app(&ctx);
        open_draft(&mut app, &ctx, &tx, 1, "first");
        app.draft.text = "  还没写完\n/keep  ".into();
        app.draft.replies.push(("引用".into(), "仅在内存".into()));
        open_draft(&mut app, &ctx, &tx, 2, "second");
        assert!(app.draft.is_empty());
        app.draft.text = "发出失败".into();
        app.send(Submit::Steer);
        tx.send((2, Update::Error("offline".into()))).unwrap();
        app.updates(&ctx);
        eframe::App::on_exit(&mut app, None);
        drop(app);

        let (mut app, rx, tx, dir) = test_app_in(&ctx, dir);
        open_draft(&mut app, &ctx, &tx, 1, "first");
        assert_eq!(app.draft.text, "  还没写完\n/keep  ");
        assert!(app.draft.replies.is_empty());
        open_draft(&mut app, &ctx, &tx, 2, "second");
        assert_eq!(app.draft.text, "发出失败");
        assert!(rx.try_iter().all(|(_, request)| matches!(request, Action::Open(_))));
        app.send(Submit::Queue);
        tx.send((2, Update::Sent)).unwrap();
        app.updates(&ctx);
        drop(app);

        let (mut app, _rx, tx, _dir) = test_app_in(&ctx, dir);
        open_draft(&mut app, &ctx, &tx, 1, "second");
        assert!(app.draft.is_empty());
        open_draft(&mut app, &ctx, &tx, 2, "first");
        assert_eq!(app.draft.text, "  还没写完\n/keep  ");
    }

    #[test]
    fn text_draft_rejected_after_session_creation_moves_to_its_new_key() {
        let ctx = Context::default();
        let (mut app, _rx, tx, dir) = test_app(&ctx);
        app.new_chat("出货".into());
        tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
        app.updates(&ctx);
        app.draft.text = "留在这个会话".into();
        app.send(Submit::Steer);
        tx.send((1, Update::Snapshot(json!({"state":{"id":"created"}}))))
            .unwrap();
        tx.send((1, Update::Error("not ready".into()))).unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.text, "留在这个会话");
        eframe::App::on_exit(&mut app, None);
        drop(app);
        let (mut app, _rx, tx, _dir) = test_app_in(&ctx, dir);
        open_draft(&mut app, &ctx, &tx, 1, "created");
        assert_eq!(app.draft.text, "留在这个会话");
        app.new_chat("出货".into());
        tx.send((2, Update::Overview(json!({"ready":true})))).unwrap();
        app.updates(&ctx);
        assert!(app.draft.is_empty());
    }

    #[test]
    fn text_draft_for_a_new_chat_is_scoped_and_cleared_even_when_snapshot_precedes_ack() {
        let ctx = Context::default();
        let (mut app, _rx, tx, dir) = test_app(&ctx);
        app.new_chat("出货".into());
        tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
        app.updates(&ctx);
        app.draft.text = "订单边界".into();
        eframe::App::on_exit(&mut app, None);
        drop(app);

        let (mut app, _rx, tx, dir) = test_app_in(&ctx, dir);
        app.new_chat("库存".into());
        tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
        app.updates(&ctx);
        assert!(app.draft.is_empty());
        app.new_chat("出货".into());
        tx.send((2, Update::Overview(json!({"ready":true})))).unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.text, "订单边界");
        app.send(Submit::Steer);
        tx.send((2, Update::Snapshot(json!({"state":{"id":"created"}}))))
            .unwrap();
        tx.send((2, Update::Sent)).unwrap();
        app.updates(&ctx);
        drop(app);

        let (mut app, _rx, tx, _dir) = test_app_in(&ctx, dir);
        app.new_chat("出货".into());
        tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
        app.updates(&ctx);
        assert!(app.draft.is_empty());
        open_draft(&mut app, &ctx, &tx, 2, "created");
        assert!(app.draft.is_empty());
    }

    #[test]
    fn interrupt_and_returned_events_restore_multiple_messages_and_images() {
        let ctx = Context::default();
        let (mut app, _rx, tx, _dir) = test_app(&ctx);
        let img = image::RgbImage::from_pixel(4, 4, image::Rgb([10, 20, 30]));
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let b64 = STANDARD.encode(png.into_inner());
        let first = format!("第一条\n\n{RESTATE}");
        let second = format!("第二条\n\n{RESTATE}\n\n{}", diagram::GUIDE);
        tx.send((
            0,
            Update::Event(json!({
                "type": "turn_end",
                "status": "interrupted",
                "give_back": [first, second],
                "returned_images": [{"name": "clip.png", "data": b64}]
            })),
        ))
        .unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.text, "第一条\n\n第二条");
        assert_eq!(app.draft.attachments.len(), 1);
        assert_eq!(app.draft.attachments[0].name, "clip.png");

        // A "returned" event preserves already-typed draft text and restores image data URLs too.
        app.draft = Draft {
            text: "正在输入".into(),
            ..Default::default()
        };
        tx.send((
            0,
            Update::Event(json!({
                "type": "returned",
                "texts": ["排队的任务"],
                "images": [{"name": "q.png", "url": format!("data:image/png;base64,{b64}")}]
            })),
        ))
        .unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.text, "排队的任务\n\n正在输入");
        assert_eq!(app.draft.attachments.len(), 1);
    }

    #[test]
    fn signed_out_error_is_shown_on_existing_session_and_cleared_when_ready() {
        let ctx = Context::default();
        let (mut app, _rx, tx, _dir) = test_app(&ctx);
        app.chat.state = json!({"id": "sess-1"});
        app.error = "Not signed in with GitHub Copilot. Run `noic login copilot`.".into();
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.composer(ui));
        });
        let texts: Vec<String> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t.contains("Not signed in with GitHub Copilot")));
        assert!(texts.iter().any(|t| t == "刷新"));

        tx.send((0, Update::Overview(json!({"ready": true, "theme": "dark"}))))
            .unwrap();
        app.updates(&ctx);
        assert!(app.error.is_empty());
    }

    #[test]
    fn deleted_event_and_disconnected_channel_detach_cleanly() {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = test_app(&ctx);
        app.chat.state = json!({"id": "gone-1", "busy": true});
        app.title = "旧会话".into();
        tx.send((0, Update::Event(json!({"type": "deleted"})))).unwrap();
        app.updates(&ctx);
        assert!(app.chat.state.is_null());
        assert!(app.title.is_empty());
        assert!(app.error.contains("删除"));
        assert!(matches!(rx.try_recv(), Ok((1, Action::Home(None)))));

        // Dropping the bridge receiver marks the app offline when dispatching and unblocks workbench writes.
        app.workbench.set_writing_for_test();
        assert!(app.workbench.prevent_leave());
        drop(rx);
        assert!(!app.dispatch(Action::Refresh));
        assert!(app.disconnected);
        assert!(!app.error.is_empty());
        assert!(!app.workbench.prevent_leave());

        // Overview refresh does not overwrite a non-empty draft typed before/across reconnect.
        app.draft.text = "保留中的草稿".into();
        tx.send((
            1,
            Update::Overview(json!({"ready": true, "drafts": {"": "旧草稿"}, "theme": "dark"})),
        ))
        .unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.text, "保留中的草稿");
    }
}

#[cfg(test)]
#[path = "../tests/probe/paste_test.rs"]
mod paste_test;

#[cfg(test)]
#[path = "../tests/probe/interactions.rs"]
mod interactions;
