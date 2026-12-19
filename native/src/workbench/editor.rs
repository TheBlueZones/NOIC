use super::{ActionUi, Page, Write, find::Find, parent, ripple};
use crate::chat::text;
use eframe::egui::{self, Button, Key, Modifiers, Ui};
use serde_json::{Value, json};

pub(super) struct Editor {
    pub path: String,
    pub body: String,
    base: String,
    revision: Option<String>,
    fresh: bool,
    find: Find,
    colors: crate::snippet::Coloring,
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
            revision: None,
            fresh: true,
            find: Find::default(),
            colors: Default::default(),
        }
    }

    pub fn load(data: &Value) -> Result<Self, String> {
        let body = data["text"].as_str().ok_or("缺少完整文件内容")?.to_owned();
        Ok(Self {
            path: text(&data["path"]).to_owned(),
            base: body.clone(),
            fresh: true,
            find: Find::default(),
            colors: Default::default(),
            body,
            revision: Some(data["revision"].as_str().ok_or("未收到文件版本")?.to_owned()),
        })
    }

    pub fn dirty(&self) -> bool {
        self.revision.is_none() || self.body != self.base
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

    pub fn save(&self) -> Write {
        let source = self.body.replace("\r\n", "\n").replace('\r', "\n");
        Write {
            route: "document",
            label: "保存文件",
            body: json!({"path":self.path,"text":source,"revision":self.revision,"create":self.revision.is_none()}),
            detail: String::new(),
        }
    }

    pub fn saved(&mut self, reply: &Value) -> Result<(), String> {
        self.revision = Some(reply["revision"].as_str().ok_or("保存结果不明，请重新检查文件")?.into());
        self.base.clone_from(&self.body);
        Ok(())
    }

    pub fn keys(&mut self, ctx: &egui::Context) {
        self.find.keys(ctx, field(), &self.body);
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<ActionUi> {
        // A new load owns a new undo stack, even after discarding and reopening the same path.
        // Reuse one slot so inactive files do not each leave a full edit history in egui.
        if std::mem::take(&mut self.fresh) {
            ui.ctx().data_mut(|d| {
                for id in [field(), field().with("find")] {
                    d.remove::<egui::text_edit::TextEditState>(id);
                }
            });
        }
        let mut next = None;
        let dirty = self.dirty();
        let mut save = ui.is_enabled() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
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
        let name = std::path::Path::new(&self.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&self.path);
        ui.add(egui::Label::new(egui::RichText::new(name).monospace()).truncate())
            .on_hover_text(&self.path);
        self.find.bar(ui, field(), &self.body);
        let language = std::path::Path::new(name)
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
        if save && self.dirty() {
            self.checkpoint(ui.ctx());
            return Some(ActionUi::Write(self.save()));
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
        editor.saved(&json!({"revision":"2"})).unwrap();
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
        editor.saved(&json!({"revision":"1"})).unwrap();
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
