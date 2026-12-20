use super::{
    ActionUi, Page, Reply, Write,
    find::Find,
    parent,
    review::{Decision, Review},
    ripple,
};
use crate::chat::text;
use eframe::egui::{self, Button, Key, Modifiers, Ui};
use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub(super) struct FileFormat {
    eol: &'static str,
    bom: bool,
}

impl FileFormat {
    pub(super) fn read(doc: &Value) -> Self {
        let eol = match doc["eol"].as_str() {
            Some("\r\n") => "\r\n",
            Some("\r") => "\r",
            _ => "\n",
        };
        Self {
            eol,
            bom: doc["bom"] == true,
        }
    }
}

pub(super) fn save_error(message: String) -> String {
    match message.as_str() {
        e if e.starts_with("The file changed on disk.") => {
            "磁盘上的文件已变化，草稿已保留。点「查看修改」核对两个版本。"
        }
        "This file already exists. Choose a different name." => "同名文件已存在，未覆盖。请换一个文件名。",
        "The original file is no longer available." => "原文件已移走或删除，可将草稿另存为新文件。",
        "The file is read-only." => "原文件只读，可将草稿另存为新文件。",
        "Text editing is limited to 2 MB." => "文件超过 2 MB，请精简后再保存。",
        _ => return message,
    }
    .into()
}

fn destination(path: &str, name: &str) -> Option<String> {
    let name = name.trim();
    if !super::files::filename(name) {
        return None;
    }
    let copy = std::path::Path::new(path).parent()?.join(name);
    (copy != std::path::Path::new(path)).then(|| copy.to_string_lossy().into())
}

pub(super) struct Editor {
    pub path: String,
    pub body: String,
    base: String,
    base_digest: std::cell::OnceCell<String>,
    revision: Option<String>,
    fresh: bool,
    find: Find,
    colors: crate::snippet::Coloring,
    review: Option<Review>,
    format: FileFormat,
    copy: Option<String>,
}

fn field() -> egui::Id {
    egui::Id::new("project-file")
}

impl Editor {
    pub fn new_file(path: String) -> Self {
        Self {
            path,
            body: String::new(),
            base: String::new(),
            base_digest: Default::default(),
            revision: None,
            format: FileFormat { eol: "\n", bom: false },
            copy: None,
            fresh: true,
            find: Find::default(),
            colors: Default::default(),
            review: None,
        }
    }

    pub fn load(data: &Value) -> Result<Self, String> {
        let body = data["text"].as_str().ok_or("缺少完整文件内容")?.to_owned();
        Ok(Self {
            path: text(&data["path"]).to_owned(),
            base: body.clone(),
            base_digest: Default::default(),
            format: FileFormat::read(data),
            copy: None,
            fresh: true,
            find: Find::default(),
            colors: Default::default(),
            review: None,
            body,
            revision: Some(data["revision"].as_str().ok_or("未收到文件版本")?.to_owned()),
        })
    }

    pub fn reveal(&mut self, line: usize) {
        self.colors.reveal(line);
    }

    pub fn name(&self) -> &str {
        std::path::Path::new(&self.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&self.path)
    }

    pub fn dirty(&self) -> bool {
        self.revision.is_none() || self.body != self.base
    }

    pub(super) fn original_digest(&self) -> &str {
        use sha2::{Digest, Sha256};
        // The restore preview repaints on hover. Only hash the original once per revision.
        self.base_digest
            .get_or_init(|| format!("{:x}", Sha256::digest(&self.base)))
    }

    pub(super) fn local_copy(&self) -> Option<(&str, &str, &str)> {
        (self.review.is_none() && self.copy.is_none()).then_some((&self.path, &self.body, &self.base))
    }

    pub(super) fn restore_copy(&mut self, ctx: &egui::Context, path: &str, base: &str, body: String) -> bool {
        if self.local_copy().is_none() || self.path != path || self.base != base || self.body != self.base {
            return false;
        }
        self.checkpoint(ctx);
        self.body = body;
        self.find.invalidate();
        true
    }

    fn checkpoint(&self, ctx: &egui::Context) {
        // egui groups rapid edits until the user pauses. A save must end that group even when
        // the user immediately jumps to another match and starts typing.
        if let Some(mut state) = egui::TextEdit::load_state(ctx, field())
            && let Some(range) = state.cursor.char_range()
        {
            let mut undo = state.undoer();
            undo.add_undo(&(range, self.body.clone()));
            state.set_undoer(undo);
            state.store(ctx, field());
        }
    }

    fn normalized(&self) -> String {
        self.body.replace("\r\n", "\n").replace('\r', "\n")
    }

    pub fn save(&self) -> Write {
        let source = self.normalized();
        Write {
            route: "document",
            label: "保存文件",
            body: json!({"path":self.path,"text":source,"revision":self.revision,"create":self.revision.is_none()}),
            detail: String::new(),
        }
    }

    pub fn save_as(&self, name: &str) -> Option<Write> {
        let path = destination(&self.path, name)?;
        let mut op = self.save();
        op.body["path"] = json!(path);
        op.body["create"] = json!(true);
        op.body["revision"] = Value::Null;
        op.body["eol"] = json!(self.format.eol);
        op.body["bom"] = json!(self.format.bom);
        op.label = "另存为";
        Some(op)
    }

    pub fn saved(&mut self, request: &Write, reply: &Value) -> Result<(), String> {
        let uncertain = "保存结果不明，请重新检查文件";
        let path = request.body["path"].as_str().ok_or(uncertain)?;
        let sent = request.body["text"].as_str().ok_or(uncertain)?;
        let revision = reply["revision"].as_str().filter(|v| !v.is_empty()).ok_or(uncertain)?;
        if reply["path"] != path {
            return Err(uncertain.into());
        }
        if self.path != path {
            let name = std::path::Path::new(path)
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or(uncertain)?;
            if request.body["create"] != true || destination(&self.path, name).as_deref() != Some(path) {
                return Err(uncertain.into());
            }
            self.path = path.into();
            self.copy = None;
            self.fresh = true;
            self.find = Find::default();
        }
        self.revision = Some(revision.to_owned());
        self.base_digest.take();
        if self.normalized() == sent {
            self.base.clone_from(&self.body);
        } else {
            self.base = sent.into();
        }
        Ok(())
    }

    pub fn reviewing(&self) -> bool {
        self.review.is_some()
    }

    pub fn begin_review(&mut self) -> bool {
        self.review = Some(Review::new(
            &self.path,
            &self.base,
            self.revision.clone(),
            self.normalized(),
        ));
        self.revision.is_some()
    }

    pub fn received(&mut self, reply: Reply) {
        if let Some(review) = &mut self.review {
            review.received(&self.path, reply);
        }
    }

    fn resume(&mut self, ctx: &egui::Context) {
        self.review = None;
        ctx.memory_mut(|m| m.request_focus(field()));
    }

    pub fn apply_review(&mut self, ctx: &egui::Context) {
        if let Some(review) = &self.review
            && let Some((base, new)) = review.applied(self.revision.as_deref(), &self.normalized())
        {
            self.checkpoint(ctx);
            self.body = new;
            self.base = base.text;
            self.base_digest.take();
            self.format = base.format;
            self.revision = Some(base.revision);
            self.find.invalidate();
        }
        self.resume(ctx);
    }

    pub fn keys(&mut self, ctx: &egui::Context) {
        if let Some(review) = self.review.as_mut() {
            if review.keys(ctx) {
                self.resume(ctx);
            }
        } else if self.copy.is_some() {
            ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F));
        } else {
            self.find.keys(ctx, field(), &self.body);
        }
    }

    fn begin_copy(&mut self, ctx: &egui::Context) {
        self.find.dismiss(ctx, field());
        let id = field().with("copy");
        if self.copy.is_none() {
            self.copy = Some(String::new());
            ctx.data_mut(|d| {
                d.remove::<egui::text_edit::TextEditState>(id);
                d.remove::<bool>(id.with("preedit"));
            });
        }
        ctx.memory_mut(|m| m.request_focus(id));
    }

    fn copy_bar(&mut self, ui: &mut Ui, save: bool) -> bool {
        let Some(name) = &mut self.copy else { return false };
        let id = field().with("copy");
        let focused = ui.is_enabled() && ui.memory(|m| m.has_focus(id));
        let enter = crate::input::enter(ui.ctx(), id, focused) == Some(crate::input::Enter::Plain);
        let mut cancel = ui.is_enabled() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut ready = false;
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(name)
                    .id(id)
                    .desired_width((ui.available_width() - 185.).max(108.))
                    .hint_text("同目录的新文件名"),
            );
            let valid = destination(&self.path, name).is_some();
            ready = ui.add_enabled(valid, Button::new("保存副本")).clicked() || valid && (enter || save);
            cancel |= ui.button("取消").clicked();
        });
        ui.weak("只新建文件，保存成功后转到副本。");
        if cancel {
            self.copy = None;
            ui.memory_mut(|m| m.request_focus(field()));
        }
        !cancel && ready
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<ActionUi> {
        if let Some(review) = self.review.as_mut() {
            match review.show(ui)? {
                Decision::Back => self.resume(ui.ctx()),
                Decision::Retry => return Some(ActionUi::Compare),
                Decision::Apply => self.apply_review(ui.ctx()),
            }
            return None;
        }
        // A new load owns a new undo stack, even after discarding and reopening the same path.
        // Reuse one slot so inactive files do not each leave a full edit history in egui.
        if std::mem::take(&mut self.fresh) {
            if self.copy.is_none() && !self.find.is_open() {
                ui.memory_mut(|m| m.request_focus(field()));
            }
            ui.ctx().data_mut(|d| {
                for id in [field(), field().with("find")] {
                    d.remove::<egui::text_edit::TextEditState>(id);
                }
            });
        }
        let mut next = None;
        let dirty = self.dirty();
        if ui.is_enabled() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S)) {
            self.begin_copy(ui.ctx());
        }
        let mut save = ui.is_enabled() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
        if self.copy.is_some() {
            save = self.copy_bar(ui, save);
        } else {
            ui.horizontal_wrapped(|ui| {
                if ui.button("返回目录").clicked() {
                    next = parent(&self.path);
                }
                if ripple::tool(
                    ui,
                    "search",
                    if cfg!(target_os = "macos") {
                        "查找当前文件  ⌘F"
                    } else {
                        "查找当前文件  Ctrl+F"
                    },
                ) {
                    self.find.begin(ui.ctx(), field(), &self.body);
                }
                if ui.button("复制全文").clicked() {
                    ui.ctx().copy_text(self.body.clone());
                }
                if dirty && ui.button("查看修改").clicked() {
                    next = Some(ActionUi::Compare);
                }
                if dirty && ui.button("放弃修改…").clicked() {
                    next = Some(ActionUi::DropDraft);
                }
                let label = if cfg!(target_os = "macos") {
                    "保存  ⌘S"
                } else {
                    "保存  Ctrl+S"
                };
                save |= ui.add_enabled(dirty, Button::new(label)).clicked();
                ui.weak(if dirty { "未保存" } else { "已与保存版本一致" });
            });
        }
        if self.copy.is_none()
            && ui
                .horizontal(|ui| {
                    let tip = if cfg!(target_os = "macos") {
                        "⇧⌘S"
                    } else {
                        "Ctrl+Shift+S"
                    };
                    let show = ui.button("另存为…").on_hover_text(tip).clicked();
                    if self.body != self.base
                        && ui
                            .button("保存到草稿…")
                            .on_hover_text("在本机保留一份可恢复的编辑，不会写入原文件")
                            .clicked()
                    {
                        next = Some(ActionUi::LocalCopy);
                    }
                    ui.add(egui::Label::new(egui::RichText::new(self.name()).monospace()).truncate())
                        .on_hover_text(&self.path);
                    show
                })
                .inner
        {
            self.begin_copy(ui.ctx());
            save = false;
        }

        self.find.bar(ui, field(), &self.body);
        let language = std::path::Path::new(&self.path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let p = ripple::palette(ui);
        egui::Frame::new()
            .fill(p.code)
            .stroke(egui::Stroke::new(1_f32, p.border))
            .corner_radius(10)
            .inner_margin(9)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                let changed = ui
                    .push_id(("document", &self.path), |ui| {
                        self.colors
                            .edit(ui, &mut self.body, language, field(), self.find.spot())
                    })
                    .inner;
                if changed {
                    self.find.invalidate();
                    ui.ctx().request_repaint();
                }
            });
        // Apply all typing/IME events before capturing this frame's save request.
        if save {
            self.checkpoint(ui.ctx());
            if let Some(name) = &self.copy {
                return self.save_as(name).map(ActionUi::Write);
            }
            if self.dirty() {
                return Some(ActionUi::Write(self.save()));
            }
        }
        next
    }

    pub fn discard_target(&self) -> Option<ActionUi> {
        if self.revision.is_none() {
            parent(&self.path)
        } else {
            Some(ActionUi::Visit(Page::Document(self.path.clone())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, editor: &mut Editor, events: Vec<egui::Event>) {
        edit_after(ctx, editor, events, 2.);
    }

    fn edit_after(ctx: &egui::Context, editor: &mut Editor, events: Vec<egui::Event>, dt: f64) {
        ctx.memory_mut(|m| m.request_focus(field()));
        let input = egui::RawInput {
            time: Some(ctx.input(|i| i.time) + dt),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                editor.show(ui);
            });
        });
    }

    fn shortcut(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }
    }

    fn undo() -> egui::Event {
        shortcut(Key::Z)
    }

    #[test]
    fn discarding_and_reopening_the_same_path_starts_a_fresh_edit_history() {
        let ctx = egui::Context::default();
        let doc = json!({"text":"original","revision":"1","path":"/repo/note"});
        let mut editor = Editor::load(&doc).unwrap();
        frame(&ctx, &mut editor, vec![]);
        frame(&ctx, &mut editor, vec![egui::Event::Text(" private".into())]);
        assert_eq!(editor.body, "original private");
        let mut reopened = Editor::load(&json!({"text":"fresh","revision":"2","path":"/repo/note"})).unwrap();
        frame(&ctx, &mut reopened, vec![]);
        frame(&ctx, &mut reopened, vec![undo()]);
        assert_eq!(reopened.body, "fresh");
        assert!(!reopened.dirty());
    }

    #[test]
    fn recreating_a_discarded_file_cannot_undo_to_the_old_draft() {
        let ctx = egui::Context::default();
        let mut editor = Editor::new_file("/repo/note".into());
        frame(&ctx, &mut editor, vec![]);
        frame(&ctx, &mut editor, vec![egui::Event::Text("secret".into())]);
        frame(&ctx, &mut editor, vec![]);
        let mut reopened = Editor::new_file(editor.path);
        frame(&ctx, &mut reopened, vec![]);
        frame(&ctx, &mut reopened, vec![undo()]);
        assert!(reopened.body.is_empty());
    }

    #[test]
    fn saving_preserves_undo_for_the_same_editor() {
        let ctx = egui::Context::default();
        let mut editor = Editor::load(&json!({"text":"text","revision":"1","path":"/repo/note"})).unwrap();
        frame(&ctx, &mut editor, vec![]);
        frame(&ctx, &mut editor, vec![egui::Event::Text(" edit".into())]);
        editor
            .saved(&editor.save(), &json!({"path":"/repo/note","revision":"2"}))
            .unwrap();
        assert!(!editor.dirty());
        frame(&ctx, &mut editor, vec![undo()]);
        assert_eq!(editor.body, "text");
        assert!(editor.dirty());
        assert_eq!(editor.save().body["revision"], "2");
    }

    #[test]
    fn undo_after_a_quick_save_stops_at_the_saved_text_even_before_the_idle_timer() {
        let ctx = egui::Context::default();
        let mut editor = Editor::new_file("notes.md".into());
        frame(&ctx, &mut editor, vec![]);
        edit_after(&ctx, &mut editor, vec![egui::Event::Text("first".into())], 0.05);
        edit_after(&ctx, &mut editor, vec![shortcut(Key::S)], 0.05);
        editor
            .saved(&editor.save(), &json!({"path":"notes.md","revision":"1"}))
            .unwrap();
        edit_after(&ctx, &mut editor, vec![egui::Event::Text(" second".into())], 0.05);
        edit_after(&ctx, &mut editor, vec![undo()], 0.05);
        assert_eq!(editor.body, "first");
        assert!(!editor.dirty());
        edit_after(&ctx, &mut editor, vec![undo()], 0.05);
        assert!(editor.body.is_empty() && editor.dirty());
    }

    #[test]
    fn select_all_paste_and_undo_cross_every_layout_block_in_one_edit() {
        let ctx = egui::Context::default();
        let source = "\n甲乙丙 🌊\tvalue\n".repeat(8400);
        let mut editor = Editor::load(&json!({"text":source,"revision":"1","path":"/repo/note"})).unwrap();
        frame(&ctx, &mut editor, vec![]);
        frame(
            &ctx,
            &mut editor,
            vec![shortcut(Key::A), egui::Event::Paste("你好\n".into())],
        );
        assert!(editor.dirty() && editor.body == "你好\n");
        frame(&ctx, &mut editor, vec![undo()]);
        assert!(!editor.dirty() && editor.save().body["text"] == source);
        frame(&ctx, &mut editor, vec![egui::Event::Paste(" end".into())]);
        assert!(editor.dirty());
        frame(&ctx, &mut editor, vec![undo()]);
        assert!(!editor.dirty() && editor.body == source);
    }

    #[test]
    fn copy_preview_uses_the_last_saved_text_even_when_typing_continues() {
        let mut editor = Editor::new_file("/repo/note".into());
        let blank = editor.original_digest().to_owned();
        editor.body = "sent".into();
        let sent = editor.save();
        editor.body = "edited again".into();
        assert_eq!(editor.original_digest(), blank);
        editor
            .saved(&sent, &json!({"path":"/repo/note","revision":"1"}))
            .unwrap();
        let saved = Editor::load(&json!({"path":"/repo/note","revision":"1","text":"sent"})).unwrap();
        assert_eq!(editor.original_digest(), saved.original_digest());
        assert_ne!(editor.original_digest(), blank);
        let current = editor.save();
        editor
            .saved(&current, &json!({"path":"/repo/note","revision":"2"}))
            .unwrap();
        assert_ne!(editor.original_digest(), saved.original_digest());
    }

    #[test]
    fn applying_a_review_is_an_undoable_edit_and_keeps_the_latest_revision_guard() {
        let ctx = egui::Context::default();
        let doc = json!({"path":"/log","revision":"v1","text":"a\nb\nc"});
        let mut editor = Editor::load(&doc).unwrap();
        frame(&ctx, &mut editor, vec![]);
        edit_after(&ctx, &mut editor, vec![egui::Event::Text("d".into())], 0.05);
        assert!(editor.begin_review());
        editor.received(Ok(json!({"path":"/log","revision":"v2","text":"A\nb\nc"})));
        assert_eq!(editor.save().body["revision"], "v1");
        assert_eq!(editor.body, "a\nb\ncd");
        let before = editor.original_digest().to_owned();
        editor.apply_review(&ctx);
        assert_ne!(editor.original_digest(), before);
        assert!(editor.dirty());
        assert_eq!(editor.body, "A\nb\ncd");
        assert_eq!(editor.save().body["revision"], "v2");
        edit_after(&ctx, &mut editor, vec![], 0.05);
        edit_after(&ctx, &mut editor, vec![undo()], 0.05);
        assert_eq!(editor.body, "a\nb\ncd");
        assert_eq!(editor.save().body["revision"], "v2");
        assert!(editor.dirty());
    }

    #[test]
    fn a_late_mismatched_or_incomplete_review_never_advances_the_revision() {
        let ctx = egui::Context::default();
        let mut editor = Editor::load(&json!({"path":"/a","revision":"1","text":"a\nb"})).unwrap();
        editor.body = "a\nB".into();
        let data = json!({"path":"/a","revision":"2","text":"A\nb"});
        assert!(editor.begin_review());
        editor.resume(&ctx);
        editor.received(Ok(data.clone()));
        assert!(editor.review.is_none());
        for result in [
            Ok(json!({"path":"/b","revision":"2","text":"A\nb"})),
            Ok(json!({"path":"/a","revision":"2"})),
            Err("unavailable".into()),
        ] {
            assert!(editor.begin_review());
            editor.received(result);
            editor.apply_review(&ctx);
            assert_eq!(editor.body, "a\nB");
            assert_eq!(editor.save().body["revision"], "1");
        }
        assert!(editor.begin_review());
        editor.received(Ok(data.clone()));
        editor.body.push('!');
        editor.apply_review(&ctx);
        assert_eq!(editor.body, "a\nB!");
        assert_eq!(editor.save().body["revision"], "1");
        let mut new = Editor::new_file("/a".into());
        assert!(!new.begin_review());
        new.received(Ok(data));
        new.apply_review(&ctx);
        assert_eq!(new.save().body["create"], true);
    }

    #[test]
    fn save_as_waits_for_a_new_name_and_never_saves_the_original_while_an_ime_candidate_is_committing() {
        let ctx = egui::Context::default();
        let doc = json!({"path":"/repo/log.txt","revision":"v1","text":"a\n","eol":"\r\n","bom":true});
        let mut editor = Editor::load(&doc).unwrap();
        frame(&ctx, &mut editor, vec![]);
        editor.body = "b\n".into();
        let input = |editor: &mut Editor, events| {
            let mut request = None;
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    editor.keys(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if let Some(ActionUi::Write(op)) = editor.show(ui) {
                            request = Some(op);
                        }
                    });
                },
            );
            request
        };
        let mut open = shortcut(Key::S);
        if let egui::Event::Key { modifiers, .. } = &mut open {
            *modifiers |= Modifiers::SHIFT;
        }
        assert!(input(&mut editor, vec![open]).is_none());
        assert!(input(&mut editor, vec![shortcut(Key::S)]).is_none());
        let mut enter = shortcut(Key::Enter);
        if let egui::Event::Key { modifiers, .. } = &mut enter {
            *modifiers = Modifiers::NONE;
        }
        let ime = |e| egui::Event::Ime(e);
        input(&mut editor, vec![ime(egui::ImeEvent::Enabled)]);
        input(&mut editor, vec![ime(egui::ImeEvent::Preedit("jilu".into()))]);
        let commit = ime(egui::ImeEvent::Commit("记录.txt".into()));
        assert!(input(&mut editor, vec![commit, enter.clone()]).is_none());
        assert_eq!(editor.copy.as_deref(), Some("记录.txt"));
        assert!(ctx.memory(|m| m.has_focus(field().with("copy"))));
        let mut release = enter.clone();
        if let egui::Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        input(&mut editor, vec![release, ime(egui::ImeEvent::Disabled)]);
        let op = input(&mut editor, vec![enter]).expect("save the copy");
        assert_eq!(op.body["path"], "/repo/记录.txt");
        assert_eq!(op.body["text"], "b\n");
        assert_eq!(op.body["eol"], "\r\n");
        assert_eq!(op.body["bom"], true);
        assert!(op.body["create"] == true && op.body["revision"].is_null());
        assert_eq!(editor.path, "/repo/log.txt");
        assert!(editor.dirty());
        editor
            .saved(&op, &json!({"path":"/repo/记录.txt","revision":"v2"}))
            .unwrap();
        assert_eq!(editor.path, "/repo/记录.txt");
        assert!(!editor.dirty());
        assert_eq!(editor.save().body["revision"], "v2");
    }

    #[test]
    fn save_shortcut_includes_input_from_the_same_frame() {
        let ctx = egui::Context::default();
        let mut editor = Editor::new_file("notes.md".into());
        ctx.memory_mut(|m| m.request_focus(field()));
        let input = egui::RawInput {
            events: vec![
                egui::Event::Text("最后一行".into()),
                egui::Event::Key {
                    key: Key::S,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                },
            ],
            ..Default::default()
        };
        let mut request = None;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(ActionUi::Write(op)) = editor.show(ui) {
                    request = Some(op);
                }
            });
        });
        assert_eq!(editor.body, "最后一行");
        assert_eq!(request.unwrap().body["text"], editor.body);
    }
}

#[cfg(test)]
mod recovery {
    use super::*;

    #[test]
    fn restoring_a_local_copy_is_an_unsaved_edit_that_keeps_the_disk_guard() {
        let ctx = egui::Context::default();
        let mut editor = Editor::load(&json!({"path":"doc.md","revision":"checked","text":"first"})).unwrap();
        assert!(!editor.restore_copy(&ctx, "elsewhere.md", "first", "draft".into()));
        assert!(!editor.restore_copy(&ctx, "doc.md", "older", "draft".into()));
        assert!(editor.restore_copy(&ctx, "doc.md", "first", "manual draft".into()));
        assert!(editor.dirty());
        assert_eq!(editor.body, "manual draft");
        assert_eq!(editor.revision.as_deref(), Some("checked"));
        assert!(!editor.restore_copy(&ctx, "doc.md", "first", "overwritten".into()));
        assert_eq!(editor.body, "manual draft");
        editor.begin_review();
        assert!(!editor.restore_copy(&ctx, "doc.md", "first", "overwritten".into()));
    }
}
