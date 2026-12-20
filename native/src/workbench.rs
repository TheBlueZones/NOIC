//! All reads and writes use the active session's workbench. A preview is never an editable buffer.
mod assets;
mod editor;
mod files;
mod find;
mod git;
#[cfg(test)]
#[path = "../tests/probe/git.rs"]
mod git_tests;
mod links;
mod merge;
#[cfg(feature = "window-test")]
#[path = "../tests/probe/panel.rs"]
mod panel;
mod reader;
mod review;
use crate::api::{Api, Reply};
use crate::bridge::{Action, Bridge};
use crate::chat::{rows, text};
use crate::ripple;
pub use assets::{LoadedImage, Picture};
use editor::Editor;
use eframe::egui::{self, ScrollArea, Ui};
use files::{Files, Folder};
use git::GitPanel;
pub use links::{Reference, clicked};
use reader::Reader;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone)]
pub enum Page {
    Changes,
    Turn(usize, String, String),
    Check(usize, String),
    Folder(Folder),
    Preview(String),
    Reference(Reference),
    Extracted(String),
    Document(String),
    Revision(String),
    Git,
    Commit(String),
    Diff {
        path: String,
        staged: bool,
        untracked: bool,
    },
}

impl Page {
    pub fn load(&self, api: &Api, id: &str) -> Reply {
        let session = ("session", id);
        match self {
            Self::Check(_, key) => api.query(&format!("sessions/{id}/check-changes"), &[("id", key)]),
            Self::Turn(_, start, end) => {
                api.query(&format!("sessions/{id}/changes"), &[("commit", start), ("to", end)])
            }
            Self::Changes => api.get(&format!("sessions/{id}/changes")),
            Self::Folder(folder) => folder.load(api, id),
            Self::Preview(path) => assets::lookup(api, id, &path.replace('%', "%25")),
            Self::Reference(link) => assets::lookup(api, id, &link.address),
            Self::Extracted(path) => assets::extract(api, id, path),
            Self::Document(path) | Self::Revision(path) => {
                api.query("workbench/document", &[session, ("path", path)])
            }
            Self::Git => api.query("workbench/git", &[session, ("guard", "1")]),
            Self::Commit(id) => api.query("workbench/git-commit", &[session, ("commit", id)]),
            Self::Diff {
                path,
                staged,
                untracked,
            } => api.query(
                "workbench/git-diff",
                &[
                    session,
                    ("path", path),
                    ("staged", if *staged { "1" } else { "0" }),
                    ("untracked", if *untracked { "1" } else { "0" }),
                ],
            ),
        }
    }
}

#[derive(Clone)]
pub struct Write {
    route: &'static str,
    label: &'static str,
    body: Value,
    detail: String,
}

impl Write {
    pub fn apply(mut self, api: &Api, id: &str) -> Reply {
        if self.route == "file-action" {
            return api.post(&format!("sessions/{id}/file-action"), &self.body);
        }
        self.body["session"] = json!(id);
        if self.route == "git" {
            if !self.body["guard"].is_string() {
                return Err("会话服务版本过旧，请等待任务结束后重启客户端".into());
            }
            self.body["confirm"] = json!(!self.detail.is_empty());
        }
        api.post(&format!("workbench/{}", self.route), &self.body)
    }
}

enum ActionUi {
    Visit(Page),
    NewChat(String),
    Create(String),
    Parent(String),
    DropDraft,
    LocalCopy,
    Compare,
    Write(Write),
}

fn parent(path: &str) -> Option<ActionUi> {
    let folder = Path::new(path).parent()?.to_str()?;
    Some(ActionUi::Parent(folder.into()))
}

fn external(ui: &mut Ui, path: &str) -> Option<ActionUi> {
    let mut next = None;
    ui.menu_button("外部编辑器", |ui| {
        for (name, editor) in [
            ("VS Code", "code"),
            ("Cursor", "cursor"),
            ("Windsurf", "windsurf"),
            ("Zed", "zed"),
        ] {
            if ui.button(name).clicked() {
                next = Some(ActionUi::Write(Write {
                    route: "editor",
                    label: "打开编辑器",
                    detail: String::new(),
                    body: json!({"editor":editor, "path":path}),
                }));
                ui.close();
            }
        }
    });
    next
}

fn sheet_note(data: &Value) -> Option<&'static str> {
    if data["cut"] != true {
        return None;
    }
    Some(match (data["cut_rows"] == true, data["cut_columns"] == true) {
        (true, true) => "仅显示前 1,000 行和前 100 列 · 编辑时加载全文",
        (false, true) => "仅显示前 100 列 · 编辑时加载全文",
        _ => "仅显示前 1,000 行 · 编辑时加载全文",
    })
}

fn preview(
    ui: &mut Ui,
    path: &str,
    data: &Value,
    mut reader: Option<&mut Reader>,
    picture: Option<&mut LoadedImage>,
) -> Option<ActionUi> {
    let mut next = None;
    ui.horizontal_wrapped(|ui| {
        if ui.button("返回所在目录").clicked() {
            next = parent(path);
        }
        if data["kind"] == "extracted" {
            if ui.button("返回原文件").clicked() {
                next = Some(ActionUi::Visit(Page::Preview(path.into())));
            }
            ui.weak("提取文字 · 只读");
        } else {
            if reader.is_some() && ui.button("编辑文本").clicked() {
                next = Some(ActionUi::Visit(Page::Document(path.into())));
            }
            if reader.is_some()
                && let Some(action) = external(ui, path)
            {
                next = Some(action);
            }
            if let Some(action) = assets::tools(ui, path, data) {
                next = Some(action);
            }
        }
        if let Some(r) = &mut reader {
            r.tools(ui);
        }
    });
    let file = Path::new(path);
    ui.horizontal(|ui| {
        let name = file.file_name().and_then(|s| s.to_str()).unwrap_or(path);
        ui.add(egui::Label::new(egui::RichText::new(name).strong()).truncate())
            .on_hover_text(path);
        if let Some(folder) = file.parent().and_then(|p| p.to_str()) {
            ui.add(egui::Label::new(egui::RichText::new(folder).weak().small()).truncate())
                .on_hover_text(path);
        }
    });
    if let Some(reader) = reader {
        if let Some(note) = sheet_note(data) {
            ui.weak(note);
        }
        reader.show(ui);
    } else {
        next = assets::show(ui, path, data, picture).or(next);
    }
    next
}

fn patch(ui: &mut Ui, page: &Page, data: &Value, reader: Option<&mut Reader>) -> Option<ActionUi> {
    let mut next = None;
    if let Page::Turn(n, ..) | Page::Check(n, ..) = page {
        if matches!(page, Page::Check(..)) {
            ui.strong(format!("第 {n} 轮 · 测试开始时与当前文件"));
            let n = rows(&data["files"]).len();
            let status = match text(&data["status"]) {
                "same" if n == 0 => "本次核对未发现文件差异".into(),
                "different" if n > 0 => format!("本次核对有 {n} 个文件不同，建议复测"),
                "during" => "测试前后文件不同，无法确认测试所用版本，建议复测".into(),
                _ => "无法确认文件状态".into(),
            };
            ui.label(status);
            ui.small("仅比较快照覆盖的文件，忽略项和环境变化不在内。未重新执行测试，编辑后请刷新。");
        } else {
            ui.strong(format!("第 {n} 轮 · 文件变更"));
        }
        if rows(&data["files"]).is_empty() && matches!(page, Page::Check(..)) {
            return None;
        }
        ScrollArea::vertical()
            .max_height(110.)
            .id_salt("changed-files")
            .show(ui, |ui| {
                for row in rows(&data["files"]) {
                    ui.horizontal(|ui| {
                        if row["binary"] == true {
                            ui.weak("二进制");
                        } else {
                            ui.weak(format!("+{}  −{}", row["added"], row["deleted"]));
                        }
                        ui.add(egui::Label::new(text(&row["path"])).truncate())
                            .on_hover_text(text(&row["path"]));
                    });
                }
            });
        ui.separator();
    } else if !matches!(page, Page::Changes) && ui.button("返回 Git").clicked() {
        next = Some(ActionUi::Visit(Page::Git));
    }
    if let Page::Diff { path, staged, .. } = page {
        ui.strong(format!("{} · {path}", if *staged { "暂存区" } else { "工作区" }));
    }
    if let Some(reader) = reader {
        ui.horizontal_wrapped(|ui| {
            reader.tools(ui);
            if data["cut"] == true {
                ui.weak("仅显示部分内容");
            }
        });
        reader.show(ui);
    } else {
        ui.weak(data["off"].as_str().unwrap_or("没有可用的变更"));
    }
    next
}

#[derive(Default)]
pub struct Workbench {
    open: bool,
    result: Option<(Page, Reply)>,
    inspection: Option<Page>,
    generation: u64,
    files: Files,
    editor: Option<Editor>,
    reader: Option<Reader>,
    linked: Option<links::Lines>,
    picture: Option<LoadedImage>,
    git: GitPanel,
    confirm: Option<ActionUi>,
    new_chat: Option<String>,
    copy_requested: bool,
    writing: Option<(u64, Write)>,
    write_ticket: u64,
    error: String,
    notice: String,
}

impl Workbench {
    pub fn shortcuts(&mut self, ctx: &egui::Context) {
        if !self.open
            || self.writing.is_some()
            || self.confirm.is_some()
            || ctx.memory(|m| m.top_modal_layer().is_some())
            || egui::Popup::is_any_open(ctx)
        {
            return;
        }
        if let Some(editor) = &mut self.editor {
            editor.keys(ctx);
        } else if let Some(reader) = &mut self.reader {
            reader.keys(ctx);
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            match &self.result {
                Some((Page::Folder(_), Ok(_))) => self.files.focus = true,
                Some((Page::Git, Ok(_))) => self.git.focus_filter(),
                _ => (),
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn local_copy(&self) -> Option<(&str, &str, &str)> {
        if !self.open || self.writing.is_some() || self.confirm.is_some() || self.inspection.is_some() {
            return None;
        }
        self.editor.as_ref()?.local_copy()
    }

    pub(crate) fn original_matches(&self, expected: &str) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.original_digest() == expected)
    }

    pub(crate) fn restore_copy(&mut self, ctx: &egui::Context, path: &str, base: &str, body: String) -> bool {
        self.local_copy().is_some()
            && self
                .editor
                .as_mut()
                .is_some_and(|e| e.restore_copy(ctx, path, base, body))
    }

    pub fn abort_requests(&mut self, message: &str) {
        if self.inspection.is_some() {
            self.receive(self.generation, Err(message.into()));
        }
        if self.writing.take().is_some() {
            self.error = message.into();
        }
    }

    #[cfg(test)]
    pub(crate) fn set_writing_for_test(&mut self) {
        self.writing = Some((0, Editor::new_file("test".into()).save()));
    }

    pub fn prevent_leave(&mut self) -> bool {
        if self.writing.is_some() || self.editor.as_ref().is_some_and(Editor::dirty) {
            self.open = true;
            if self.writing.is_none() {
                self.error = "请先保存文件或明确放弃修改".into();
            }
            return true;
        }
        false
    }

    pub fn open(&mut self, bridge: &mut Bridge) {
        if !self.open {
            self.open = true;
            if let Some((page, _)) = &self.result
                && !matches!(page, Page::Turn(..) | Page::Check(..))
            {
                self.visit(page.clone(), bridge);
            } else {
                self.visit(Page::Changes, bridge);
            }
        }
    }

    pub fn follow(&mut self, target: Reference, bridge: &mut Bridge) {
        self.open = true;
        self.visit(Page::Reference(target), bridge);
    }

    pub fn show_turn(&mut self, n: usize, start: &str, end: &str, bridge: &mut Bridge) {
        self.open = true;
        self.visit(Page::Turn(n, start.to_owned(), end.to_owned()), bridge);
    }

    pub fn show_check(&mut self, n: usize, key: &str, bridge: &mut Bridge) {
        self.open = true;
        self.visit(Page::Check(n, key.to_owned()), bridge);
    }

    pub fn show_worktrees(&mut self, bridge: &mut Bridge) {
        self.open = true;
        self.git.select_worktrees();
        self.visit(Page::Git, bridge);
    }

    pub fn take_copy_request(&mut self) -> bool {
        std::mem::take(&mut self.copy_requested)
    }

    pub fn take_folder(&mut self) -> Option<String> {
        self.new_chat.take()
    }

    fn visit(&mut self, page: Page, bridge: &mut Bridge) {
        if self.prevent_leave() {
            return;
        }
        if !matches!((&self.result,&page),
            (Some((Page::Preview(a), _)), Page::Preview(b) | Page::Document(b)) if a == b)
        {
            self.linked = None;
        }
        self.editor = None;
        self.reader = None;
        self.picture = None;
        self.result = None;
        self.notice.clear();
        self.error.clear();
        self.inspect(page, bridge);
    }

    fn inspect(&mut self, page: Page, bridge: &mut Bridge) {
        self.generation = self.generation.wrapping_add(1);
        self.inspection = Some(page.clone());
        if !bridge.go(Action::Inspect(self.generation, page)) {
            self.receive(self.generation, Err("本地服务已关闭，请重新连接。".into()));
        }
    }

    pub fn receive(&mut self, generation: u64, reply: Reply) {
        // A slow previous page can finish after the window has been closed and reopened.
        if generation == self.generation
            && let Some(page) = self.inspection.take()
        {
            self.loaded(page, reply);
        }
    }

    pub fn picture(&mut self, ticket: u64, result: LoadedImage) {
        if self.open
            && self.generation == ticket
            && matches!(&self.result, Some((Page::Preview(_), Ok(data))) if data["kind"] == "image")
        {
            self.picture = Some(result);
        }
    }

    fn loaded(&mut self, mut page: Page, mut reply: Reply) {
        if let Page::Revision(path) = page {
            if let Some(editor) = &mut self.editor
                && editor.path == path
            {
                editor.received(reply);
            }
            return;
        }
        if let Page::Reference(link) = &page
            && let Ok(data) = &reply
        {
            if let Some(resolved) = data["path"].as_str().filter(|s| !s.is_empty()) {
                self.linked = link.lines;
                page = Page::Preview(resolved.into());
            } else {
                reply = Err("未收到项目文件路径".into());
            }
        }
        if matches!(page, Page::Document(_)) {
            reply = reply.and_then(|data| {
                let mut editor = Editor::load(&data)?;
                if let Some(range) = self.linked.take() {
                    editor.reveal(range.start);
                }
                self.editor = Some(editor);
                Ok(Value::Null)
            });
        }
        if let (Page::Folder(_), Ok(data)) = (&page, &reply) {
            self.files.loaded(data);
        }
        if let (Page::Git, Ok(data)) = (&page, &reply) {
            self.git.sync(data);
        }
        self.reader = reply.as_mut().ok().and_then(|data| Reader::load(&page, data));
        if let (Some(reader), Some(range)) = (&mut self.reader, self.linked) {
            reader.locate(range);
        }
        self.result = Some((page, reply));
    }

    pub fn written(&mut self, ticket: u64, reply: Reply, bridge: &mut Bridge) {
        let Some((_, request)) = self.writing.take_if(|(current, _)| *current == ticket) else {
            return;
        };
        let (route, label) = (request.route, request.label);
        if route == "git" {
            self.git.finished(text(&request.body["action"]), reply.is_ok());
            self.visit(Page::Git, bridge);
        }
        match reply {
            Err(e) if route == "document" => self.error = editor::save_error(e),
            Err(e) => self.error = e,
            Ok(data) => {
                if route == "document"
                    && let Some(editor) = &mut self.editor
                {
                    let previous = editor.path.clone();
                    if let Err(e) = editor.saved(&request, &data) {
                        self.error = e;
                        return;
                    }
                    if editor.path != previous {
                        self.result = Some((Page::Document(editor.path.clone()), Ok(Value::Null)));
                        self.notice = "副本已保存，正在编辑新文件".into();
                        return;
                    }
                }
                let info = data["path"]
                    .as_str()
                    .or_else(|| data["url"].as_str())
                    .unwrap_or(text(&data["output"]));
                self.notice = if route == "document" {
                    "文件已保存".into()
                } else if data["created"] == false && data["url"].is_string() {
                    format!("尚未创建 PR，请在比对页面完成：{info}")
                } else {
                    format!("{label}成功  {}", info.trim().chars().take(320).collect::<String>())
                };
            }
        }
    }

    fn act(&mut self, action: ActionUi, bridge: &mut Bridge, confirmed: bool) {
        if self.writing.is_some() {
            return;
        }
        match action {
            ActionUi::Visit(page) => self.visit(page, bridge),
            ActionUi::Parent(path) => self.visit(Page::Folder(self.files.resume(path)), bridge),
            ActionUi::NewChat(path) => {
                let root = Path::new(&path);
                if root.join(".git").exists() && !root.is_symlink() {
                    self.new_chat = Some(path);
                } else {
                    self.error = "该工作树已不可用，请刷新后重试。".into();
                }
            }
            ActionUi::Create(path) => {
                self.error.clear();
                self.notice.clear();
                self.result = Some((Page::Document(path.clone()), Ok(Value::Null)));
                self.files.name.clear();
                self.editor = Some(Editor::new_file(path));
            }
            ActionUi::LocalCopy => self.copy_requested = true,
            ActionUi::Compare => {
                self.error.clear();
                self.notice.clear();
                if let Some(editor) = &mut self.editor
                    && editor.begin_review()
                {
                    let path = editor.path.clone();
                    self.inspect(Page::Revision(path), bridge);
                }
            }
            ActionUi::DropDraft => {
                if !confirmed {
                    self.confirm = Some(ActionUi::DropDraft);
                    return;
                }
                if let Some(target) = self.editor.take().and_then(|e| e.discard_target()) {
                    self.act(target, bridge, false);
                }
            }
            ActionUi::Write(op) => {
                if !confirmed && !op.detail.is_empty() {
                    self.confirm = Some(ActionUi::Write(op));
                    return;
                }
                // Keep the exact submission until acknowledgement. A delayed or duplicate reply
                // must not clear a newer operation, even if both targeted the same path.
                self.write_ticket = self.write_ticket.wrapping_add(1);
                self.writing = Some((self.write_ticket, op.clone()));
                self.notice.clear();
                self.error.clear();
                if !bridge.go(Action::Write(self.write_ticket, op)) {
                    self.writing = None;
                    self.error = "未发送操作，请重新连接。".into();
                }
            }
        }
    }

    fn panel(&mut self, ui: &mut Ui) -> Option<ActionUi> {
        let Some((page, reply)) = &self.result else {
            ui.spinner();
            return None;
        };
        let mut nav = None;
        ui.horizontal_wrapped(|ui| {
            let changes = matches!(page, Page::Changes | Page::Turn(..) | Page::Check(..));
            let git = matches!(page, Page::Git | Page::Diff { .. } | Page::Commit(_));
            for (active, name, dest) in [
                (changes, "会话变更", Page::Changes),
                (!changes && !git, "项目文件", Page::Folder(".".into())),
                (git, "Git", Page::Git),
            ] {
                if ui.selectable_label(active, name).clicked() {
                    nav = Some(ActionUi::Visit(dest));
                }
            }
            let editing = self.editor.as_ref().is_some_and(Editor::dirty);
            if ui.add_enabled(!editing, egui::Button::new("刷新")).clicked() {
                nav = Some(ActionUi::Visit(page.clone()));
            }
            if let Some(editor) = self.editor.as_ref().filter(|e| e.reviewing()) {
                ui.add(egui::Label::new(egui::RichText::new(editor.name()).weak()).truncate())
                    .on_hover_text(&editor.path);
            }
        });
        ui.separator();
        let data = match reply {
            Err(msg) => {
                ui.colored_label(ui.visuals().error_fg_color, msg);
                if let Page::Extracted(path) = page
                    && ui.button("返回原文件").clicked()
                {
                    return Some(ActionUi::Visit(Page::Preview(path.clone())));
                }
                if let Page::Preview(path) = page
                    && ui.button("返回所在目录").clicked()
                {
                    return parent(path);
                }
                return nav;
            }
            Ok(data) => data,
        };
        nav.or_else(|| match page {
            Page::Folder(_) => self.files.folder(ui, data),
            Page::Preview(path) | Page::Extracted(path) => {
                preview(ui, path, data, self.reader.as_mut(), self.picture.as_mut())
            }
            Page::Document(_) => self.editor.as_mut()?.show(ui),
            Page::Git => self.git.show(ui, data),
            _ => patch(ui, page, data, self.reader.as_mut()),
        })
    }

    pub fn show(&mut self, ctx: &egui::Context, bridge: &mut Bridge) {
        if !self.open {
            return;
        }
        let mut open = true;
        let mut action = None;
        // A previously dragged window can otherwise snap flush to an edge after the viewport shrinks.
        let compact = ctx.content_rect().height() < 500.;
        let bounds = ctx.content_rect().shrink(if compact { 7. } else { 15. });
        let frame = ripple::sheet_frame(ctx).inner_margin(if compact { 10 } else { 22 });
        let padding = frame.total_margin().sum();
        let max = bounds.size() - padding;
        let size = egui::vec2(820., 570.).min(max);
        egui::Window::new("项目工作台")
            .frame(frame)
            .title_bar(false)
            .fade_in(false)
            .constrain_to(bounds)
            .default_pos(bounds.center() - (size + padding) * 0.5)
            .default_size(size)
            .max_size(max)
            .min_width(400.)
            .show(ctx, |ui| {
                if compact {
                    ui.spacing_mut().item_spacing = egui::vec2(5., 4.);
                    ui.spacing_mut().button_padding = egui::vec2(6., 3.);
                    ui.spacing_mut().interact_size.y = 24.;
                }
                ui.set_min_size(ui.available_size().min(max));
                if ripple::sheet_header(ui, "panel", "项目工作台") {
                    open = false;
                }
                if let Some((_, request)) = &self.writing {
                    let label = request.label;
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("正在{label}…"));
                    });
                }
                if !self.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.error);
                }
                if !self.notice.is_empty() && !self.editor.as_ref().is_some_and(Editor::dirty) {
                    ui.colored_label(ui.visuals().hyperlink_color, &self.notice);
                }
                ui.add_enabled_ui(self.writing.is_none() && self.confirm.is_none(), |ui| {
                    action = self.panel(ui);
                });
            });
        if !open && !self.prevent_leave() {
            self.open = false;
            self.picture = None;
            self.confirm = None;
            return;
        }
        if let Some(next) = action {
            self.act(next, bridge, false);
        }
        if let Some(waiting) = &self.confirm {
            let (label, detail) = match waiting {
                ActionUi::Write(op) => (op.label, op.detail.as_str()),
                _ => ("放弃修改", "未保存的文字将丢失，磁盘上的文件不会被修改。"),
            };
            let (mut yes, mut no) = (false, false);
            let closed = ripple::dialog(ctx, "panel", &format!("确认{label}"), 430., |ui| {
                let height = (ctx.content_rect().height() - 165.).clamp(64., 280.);
                ScrollArea::vertical().max_height(height).show(ui, |ui| {
                    ui.label(detail);
                });
                (yes, no) = ripple::confirm_row(ui, label, true);
            });
            if yes {
                let action = self.confirm.take().unwrap();
                self.act(action, bridge, true);
            } else if no || closed {
                self.confirm = None;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn truncated_tables_distinguish_hidden_columns_and_rows_even_with_old_services() {
        assert_eq!(sheet_note(&json!({})), None);
        assert_eq!(sheet_note(&json!({"cut": false})), None);
        for (rows, columns) in [(true, false), (false, true), (true, true)] {
            let note = sheet_note(&json!({"cut":true, "cut_rows":rows, "cut_columns":columns})).unwrap();
            assert_eq!(note.contains("行"), rows);
            assert_eq!(note.contains("列"), columns);
        }
        assert!(sheet_note(&json!({"cut":true})).is_some());
    }

    #[test]
    fn an_interrupted_inspection_leaves_a_retryable_page_instead_of_a_spinner() {
        let mut panel = Workbench::default();
        let (mut bridge, _requests, _updates) = Bridge::fake();
        panel.open(&mut bridge);
        assert!(panel.result.is_none());
        panel.abort_requests("disconnected");
        assert!(matches!(&panel.result, Some((Page::Changes, Err(e))) if e == "disconnected"));
        assert!(!panel.prevent_leave());
    }

    #[test]
    fn a_late_inspection_cannot_replace_an_open_editor_even_after_revisiting_the_same_file() {
        let mut panel = Workbench::default();
        let (mut bridge, rx, _updates) = Bridge::fake();
        let page = Page::Document("/repo/note".into());
        panel.visit(page.clone(), &mut bridge);
        panel.visit(page, &mut bridge);
        let (0, Action::Inspect(first, _)) = rx.try_recv().unwrap() else {
            panic!()
        };
        let (0, Action::Inspect(second, _)) = rx.try_recv().unwrap() else {
            panic!()
        };
        let reply = |value| Ok(json!({"path":"/repo/note","revision":"v1","text":value}));
        panel.receive(first, reply("stale"));
        assert!(panel.editor.is_none() && panel.result.is_none());
        panel.receive(second, reply("fresh"));
        let editor = panel.editor.as_mut().unwrap();
        assert_eq!(editor.body, "fresh");
        editor.body.push('!');
        panel.receive(first, reply("stale"));
        panel.receive(second, reply("duplicate"));
        assert_eq!(panel.editor.as_ref().unwrap().body, "fresh!");
        assert!(panel.prevent_leave());
    }

    #[test]
    fn disk_checks_leave_the_editor_in_place_and_stale_checks_cannot_approve_an_old_version() {
        let mut panel = Workbench::default();
        let (mut bridge, rx, _) = Bridge::fake();
        let source = |v, body| Ok(json!({"path":"/note", "revision":v, "text":body}));
        panel.loaded(Page::Document("/note".into()), source("v1", "a\nb\nc"));
        panel.editor.as_mut().unwrap().body = "a\nb\nC".into();
        panel.act(ActionUi::Compare, &mut bridge, false);
        let (0, Action::Inspect(old, Page::Revision(_))) = rx.try_recv().unwrap() else {
            panic!()
        };
        panel.abort_requests("offline");
        assert!(panel.editor.as_ref().unwrap().reviewing());
        panel.act(ActionUi::Compare, &mut bridge, false);
        let (0, Action::Inspect(current, Page::Revision(_))) = rx.try_recv().unwrap() else {
            panic!()
        };
        panel.receive(old, source("v2", "OLD\nb\nc"));
        panel.receive(current, source("v3", "A\nb\nc"));
        assert!(matches!(panel.result, Some((Page::Document(_), Ok(_)))));
        let editor = panel.editor.as_mut().unwrap();
        editor.apply_review(&egui::Context::default());
        assert_eq!(editor.body, "A\nb\nC");
        assert_eq!(editor.save().body["revision"], "v3");
        assert!(editor.dirty() && panel.prevent_leave() && rx.try_recv().is_err());
    }

    #[test]
    fn editor_guards_navigation_and_keeps_draft_on_conflict() {
        let mut panel = Workbench::default();
        panel.loaded(
            Page::Document("a.txt".into()),
            Ok(json!({"path":"a.txt","text":"first","revision":"v1"})),
        );
        assert!(!panel.prevent_leave());
        let editor = panel.editor.as_mut().unwrap();
        editor.body = "next".into();
        assert_eq!(editor.save().body["revision"], "v1");
        assert!(panel.prevent_leave());
        assert!(panel.open);
        assert!(panel.editor.as_ref().unwrap().dirty());
        let editor = panel.editor.as_mut().unwrap();
        editor
            .saved(&editor.save(), &json!({"path":"a.txt","revision":"v2"}))
            .unwrap();
        assert!(!panel.prevent_leave());
        assert_eq!(panel.editor.as_ref().unwrap().save().body["revision"], "v2");
        panel.editor = Some(Editor::new_file("new.txt".into()));
        assert!(panel.prevent_leave());
        assert_eq!(panel.editor.as_ref().unwrap().save().body["create"], true);
    }

    #[test]
    fn unstaging_a_rename_includes_both_paths_but_only_stages_the_new_name() {
        let view = json!({"files":[{"path":"new.txt","from":"previous.txt","index":"R","worktree":"M"}]});
        let mut panel = GitPanel::default();
        panel.chosen.insert("new.txt".into());
        assert_eq!(panel.paths(&view, "stage"), ["new.txt"]);
        assert_eq!(panel.paths(&view, "unstage"), ["new.txt", "previous.txt"]);
        assert_eq!(panel.paths(&view, "discard"), ["new.txt"]);
    }

    #[test]
    fn push_dialog_confirms_only_the_reviewed_destination_in_a_fork() {
        let view = json!({"branch":"work","upstream":"origin/work","push_to":"fork/work","guard":"snapshot",
            "remotes":["origin","fork"], "files":[{"path":"change.md","index":"M","worktree":" "}]});
        let request = GitPanel::default().commit(&view, "commit-push");
        assert!(request.detail.contains("fork/work"));
        assert!(!request.detail.contains("origin/work"));
        assert_eq!(request.body["guard"], "snapshot");
    }

    #[test]
    fn selection_never_discards_untracked_files_and_commit_is_index_only() {
        let view = json!({"branch":"main","guard":"g","files":[
            {"path":"new","index":"?","worktree":"?"},
            {"path":"changed","index":" ","worktree":"M"},
            {"path":"staged","index":"M","worktree":" "}
        ]});
        let mut panel = GitPanel::default();
        panel.chosen.extend(["new".into(), "changed".into(), "staged".into()]);
        assert_eq!(panel.paths(&view, "discard"), ["changed"]);
        assert_eq!(panel.paths(&view, "stage"), ["new", "changed"]);
        assert_eq!(panel.paths(&view, "unstage"), ["staged"]);
        panel.message = "reviewed only".into();
        let request = panel.commit(&view, "commit");
        assert_eq!(request.body["guard"], "g");
        assert_eq!(request.body["action"], "commit");
        assert_eq!(request.body["message"], panel.message);
        assert!(request.detail.contains("staged") && !request.detail.contains("changed"));
        assert!(request.body["paths"].is_null());
    }

    #[test]
    fn a_save_acknowledgement_covers_only_the_text_in_the_request() {
        let mut panel = Workbench::default();
        let (mut bridge, rx, _) = Bridge::fake();
        panel.loaded(
            Page::Document("/doc".into()),
            Ok(json!({"path":"/doc","revision":"v1","text":"a"})),
        );
        let editor = panel.editor.as_mut().unwrap();
        editor.body = "ab".into();
        let write = editor.save();
        panel.act(ActionUi::Write(write), &mut bridge, false);
        let (0, Action::Write(ticket, _)) = rx.try_recv().unwrap() else {
            panic!()
        };
        panel.editor.as_mut().unwrap().body.push('c');
        panel.written(ticket, Ok(json!({"path":"/doc","revision":"v2"})), &mut bridge);
        let editor = panel.editor.as_mut().unwrap();
        assert!(editor.dirty() && editor.body == "abc");
        assert_eq!(editor.save().body["revision"], "v2");
        editor.body.pop();
        assert!(!editor.dirty());
    }

    #[test]
    fn an_old_or_mismatched_write_reply_never_releases_another_save_or_changes_its_revision() {
        let mut panel = Workbench::default();
        let (mut bridge, rx, _) = Bridge::fake();
        panel.loaded(
            Page::Document("/doc".into()),
            Ok(json!({"path":"/doc","revision":"v1","text":"a"})),
        );
        panel.editor.as_mut().unwrap().body.push('b');
        let submit = |panel: &mut Workbench, bridge: &mut Bridge| {
            let write = panel.editor.as_ref().unwrap().save();
            panel.act(ActionUi::Write(write), bridge, false);
            let (0, Action::Write(ticket, _)) = rx.try_recv().unwrap() else {
                panic!()
            };
            ticket
        };
        let old = submit(&mut panel, &mut bridge);
        panel.abort_requests("offline");
        let current = submit(&mut panel, &mut bridge);
        panel.written(old, Ok(json!({"path":"/doc","revision":"v2"})), &mut bridge);
        assert!(panel.writing.is_some());
        panel.written(current, Ok(json!({"path":"/other","revision":"v3"})), &mut bridge);
        assert!(panel.writing.is_none() && !panel.error.is_empty());
        let editor = panel.editor.as_ref().unwrap();
        assert!(editor.dirty() && editor.body == "ab");
        assert_eq!(editor.save().body["revision"], "v1");
    }

    #[test]
    fn only_a_confirmed_save_as_moves_the_current_page_or_changes_its_guard() {
        let mut panel = Workbench::default();
        let (mut bridge, rx, _) = Bridge::fake();
        panel.loaded(
            Page::Document("/doc".into()),
            Ok(json!({"path":"/doc","revision":"v1","text":"a"})),
        );
        let editor = panel.editor.as_mut().unwrap();
        editor.body.push('b');
        for invalid in [
            "", ".", "..", "doc", " .GiT ", "../copy", "/copy", "a/b", "a\\b", "a\0b",
        ] {
            assert!(editor.save_as(invalid).is_none());
        }
        let copy = editor.save_as("副本.txt").unwrap();
        panel.act(ActionUi::Write(copy.clone()), &mut bridge, false);
        let (0, Action::Write(first, _)) = rx.try_recv().unwrap() else {
            panic!()
        };
        panel.written(first, Err("already exists".into()), &mut bridge);
        let editor = panel.editor.as_ref().unwrap();
        assert_eq!(editor.path, "/doc");
        assert!(editor.dirty() && editor.body == "ab");
        assert_eq!(editor.save().body["revision"], "v1");
        panel.act(ActionUi::Write(copy), &mut bridge, false);
        let (0, Action::Write(second, _)) = rx.try_recv().unwrap() else {
            panic!()
        };
        panel.written(second, Ok(json!({"path":"/副本.txt","revision":"v2"})), &mut bridge);
        assert!(matches!(&panel.result, Some((Page::Document(p), _)) if p == "/副本.txt"));
        let editor = panel.editor.as_ref().unwrap();
        assert_eq!(editor.path, "/副本.txt");
        assert!(!editor.dirty());
        assert_eq!(editor.save().body["revision"], "v2");
    }

    #[test]
    fn abort_write_unblocks_leave_and_records_error() {
        let mut panel = Workbench {
            writing: Some((1, git::git(&json!({}), "push", "推送", json!({}), String::new()))),
            ..Default::default()
        };
        assert!(panel.prevent_leave());
        panel.abort_requests("连接已中断，请刷新确认操作是否生效");
        assert!(!panel.prevent_leave());
        assert_eq!(panel.error, "连接已中断，请刷新确认操作是否生效");
        panel.abort_requests("ignored when idle");
        assert_eq!(panel.error, "连接已中断，请刷新确认操作是否生效");
    }
}
