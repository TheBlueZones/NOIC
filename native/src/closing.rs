//! A routine close with saved text needs no extra click. Attachments, quotes, disabled storage and
//! unresolved submissions can leave something that only this window still has.
use super::*;

#[derive(Default, PartialEq, Eq)]
pub(super) enum State {
    #[default]
    Idle,
    Review,
    Confirmed,
}

fn describe(draft: &Draft, unsaved: bool) -> String {
    let mut parts = Vec::new();
    if unsaved {
        parts.push("未暂存的正文".into());
    }
    if !draft.attachments.is_empty() {
        parts.push(format!("{} 个附件", draft.attachments.len()));
    }
    if !draft.replies.is_empty() {
        parts.push(format!("{} 条引用", draft.replies.len()));
    }
    parts.join(" · ")
}

fn item(ui: &mut Ui, title: &str, detail: &str, active: bool, enabled: bool) -> bool {
    let mut go = false;
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 96.).max(64.);
        ui.allocate_ui_with_layout(vec2(width, 40.), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(width);
            ui.add(egui::Label::new(title).truncate()).on_hover_text(title);
            ui.weak(detail);
        });
        if active {
            ui.weak("当前");
        } else {
            go = ui.add_enabled(enabled, Button::new("回到草稿")).clicked();
        }
    });
    go
}

impl App {
    pub(super) fn draft_title(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        let name = self
            .cwd
            .as_deref()
            .and_then(|dir| std::path::Path::new(dir).file_name()?.to_str());
        if !self.group.is_empty() {
            return format!("{} · {}", self.group, name.unwrap_or("新对话"));
        }
        name.unwrap_or(if self.chat.state.is_object() {
            "未命名会话"
        } else {
            "新对话"
        })
        .to_owned()
    }

    fn needs_close_review(&self) -> bool {
        self.pending.is_some()
            || self.export.saving()
            || !self.draft.attachments.is_empty()
            || !self.draft.replies.is_empty()
            || self.local.unsaved(&self.draft.text)
            || self.drafts.values().any(|held| !held.draft.is_empty())
    }

    pub(super) fn close_request(&mut self, ctx: &Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.closing == State::Confirmed {
                return;
            }
            if self.saving_copy() || self.workbench.prevent_leave() || !self.cards.close() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                return;
            }
            self.local.flush_on_close(&self.draft.text);
            if !self.needs_close_review() {
                return;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = State::Review;
        }
        if self.closing != State::Review {
            return;
        }
        let (mut close, mut cancel, mut back, mut save) = (false, false, None, false);
        let dismiss = ripple::dialog(ctx, "file", "关闭前检查", 504., |ui| {
            let pending = self.pending.is_some();
            let detail = describe(&self.draft, self.local.unsaved(&self.draft.text));
            let height = (ctx.content_rect().height() - 214.).clamp(86., 310.);
            ScrollArea::vertical()
                .id_salt("unsaved-drafts")
                .max_height(height)
                .show(ui, |ui| {
                    if self.export.saving() {
                        ui.weak("会话正在导出，关闭窗口可能会中断保存。");
                    }
                    if pending {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "操作尚未确认，重新打开后请先查看会话，避免重复发送。",
                        );
                    }
                    let mut held: Vec<_> = self.drafts.iter().filter(|(_, h)| !h.draft.is_empty()).collect();
                    held.sort_unstable_by(|(a, left), (b, right)| left.title.cmp(&right.title).then(a.cmp(b)));
                    if !detail.is_empty() || !held.is_empty() {
                        ui.label("关闭后，未保存的附件、引用或修改会丢失。");
                        if self.can_save_copies() {
                            save = ui.button("保存副本…").clicked();
                        }
                        if !detail.is_empty() {
                            ui.separator();
                            item(ui, &self.draft_title(), &detail, true, false);
                        }
                        for (_, entry) in held {
                            ui.separator();
                            let detail = describe(&entry.draft, entry.unsaved);
                            if item(ui, &entry.title, &detail, false, !pending && !self.disconnected) {
                                back = Some(entry.location.clone());
                            }
                        }
                    } else if !pending && !self.export.saving() {
                        ui.weak("已没有待处理的草稿。");
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                close = ui.button("仍然关闭").clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel = ripple::primary(ui, "继续编辑", true);
                });
            });
        });
        if close && !dismiss {
            self.closing = State::Confirmed;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if save && !dismiss {
            self.closing = State::Idle;
            self.review_window_copies(ctx);
        } else if let Some(location) = back {
            self.closing = State::Idle;
            self.preferences.open = false;
            self.example = None;
            self.hide_shelf();
            self.drawer = false;
            self.edit_group = None;
            self.go_back(location);
        } else if dismiss || cancel {
            self.closing = State::Idle;
        }
    }
}

#[test]
fn an_unfinished_export_is_kept_visible_when_the_window_closes() {
    let (mut app, _rx, _tx, _dir) = super::tests::test_app(&Context::default());
    assert!(!app.needs_close_review());
    app.export = export_ui::State::Saving;
    assert!(app.needs_close_review());
    app.export = export_ui::State::Saved("记录.md".into());
    assert!(!app.needs_close_review());
}
