//! A sidebar operation stays attached to the reviewed conversation, even while the active chat receives events.
use super::*;
use crate::bridge::Trash;

#[derive(Default)]
pub(super) struct State {
    next: u64,
    review: Option<Review>,
    receipt: Option<Receipt>,
}

#[derive(Default)]
struct Review {
    pending: Option<Trash>,
    entry: Value,
    error: String,
    observed: bool,
}

struct Receipt {
    id: String,
    revision: String,
    waiting: bool,
    restored: bool,
}

impl App {
    pub(in crate::app) fn review_removal(&mut self, id: String) {
        if self.archive.open
            || self.pending.is_some()
            || self.cards.editing()
            || (self.chat.state["id"] == id && (self.chat.busy() || self.workbench.prevent_leave()))
        {
            return;
        }
        let state = &mut self.archive.removals;
        if state.receipt.as_ref().is_some_and(|r| r.waiting) {
            return;
        }
        state.next += 1;
        let op = Trash::Preview(id, state.next);
        state.review = Some(Review {
            pending: Some(op.clone()),
            ..Default::default()
        });
        self.archive.open = true;
        self.dispatch(Action::Trash(op));
    }

    // The stream often delivers deletion before the HTTP reply. Keep that reply in scope for the Undo receipt.
    pub(in crate::app) fn observed_removal(&mut self) {
        if let Some(review) = &mut self.archive.removals.review
            && let Some(Trash::Move(id, _)) = &review.pending
            && self.chat.state["id"] == *id
        {
            review.observed = true;
        } else {
            self.session_removed(true);
        }
    }

    pub(in crate::app) fn handle_trash(&mut self, op: Trash, reply: Reply) {
        let state = &mut self.archive.removals;
        match &op {
            Trash::List | Trash::Restore(..) => {
                if self.archive.trash.receive(op, reply) {
                    self.next_poll = Instant::now();
                    state.receipt = None;
                }
            }
            Trash::Undo(id, revision) => {
                let Some(receipt) = &mut state.receipt else { return };
                if !receipt.waiting || &receipt.id != id || &receipt.revision != revision {
                    return;
                }
                match reply {
                    Ok(done) if done["id"] == *id => {
                        self.next_poll = Instant::now();
                        receipt.waiting = false;
                        receipt.restored = true;
                    }
                    other => {
                        state.receipt = None;
                        self.error = other.err().unwrap_or_else(|| "恢复结果未确认，请刷新废纸篓。".into());
                    }
                }
            }
            Trash::Preview(id, _) | Trash::Move(id, _) => {
                let Some(review) = &mut state.review else { return };
                if review.pending.as_ref() != Some(&op) {
                    return;
                }
                review.pending = None;
                match reply {
                    Ok(entry)
                        if matches!(op, Trash::Preview(..))
                            && entry["id"] == *id
                            && !text(&entry["revision"]).is_empty() =>
                    {
                        review.entry = entry;
                    }
                    Ok(done)
                        if matches!(op, Trash::Move(..))
                            && done["ok"] == true
                            && done["trash"]["id"] == *id
                            && !text(&done["trash"]["revision"]).is_empty() =>
                    {
                        state.review = None;
                        self.archive.open = false;
                        if self.chat.state["id"] == *id {
                            self.session_removed(false);
                        }
                        self.next_poll = Instant::now();
                        self.archive.removals.receipt = Some(Receipt {
                            id: id.clone(),
                            revision: text(&done["trash"]["revision"]).into(),
                            waiting: false,
                            restored: false,
                        });
                    }
                    _ if review.observed => self.session_removed(true),
                    failed => {
                        review.entry = Value::Null;
                        review.error = failed
                            .err()
                            .unwrap_or_else(|| "未能确认会话状态，请关闭后刷新。".into());
                    }
                }
            }
        }
    }

    pub(super) fn removal_dialog(&mut self, ctx: &Context) -> bool {
        let Some(review) = &mut self.archive.removals.review else {
            return false;
        };
        let moving = matches!(review.pending, Some(Trash::Move(..)));
        let mut cancel = false;
        let mut confirm = false;
        let close = ripple::dialog(ctx, "trash", "移到废纸篓？", 390., |ui| {
            if review.pending.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if moving {
                        "正在移到废纸篓"
                    } else {
                        "正在核对会话"
                    });
                });
            } else if !review.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &review.error);
            } else {
                let name = conversation_name::display_name(&review.entry).trim();
                let id = text(&review.entry["id"]);
                let title = if name.is_empty() { id } else { name };
                let path = text(&review.entry["project"]);
                let project = if path.is_empty() { "独立工作区" } else { path };
                ui.add(egui::Label::new(RichText::new(title).strong()).truncate())
                    .on_hover_text(title);
                ui.add(egui::Label::new(RichText::new(project).weak()).truncate())
                    .on_hover_text(project);
                ui.add_space(6.);
                ui.label("可在「会话管理」的废纸篓中恢复。项目文件保持原样。");
            }
            ui.add_space(8.);
            if !moving {
                ui.horizontal(|ui| {
                    cancel = ui
                        .button(if review.error.is_empty() { "取消" } else { "知道了" })
                        .clicked();
                    if review.entry["id"].is_string() {
                        let enabled = self.chat.state["id"] != review.entry["id"] || !self.chat.busy();
                        let label = RichText::new("确认移入").color(ui.visuals().error_fg_color);
                        confirm = ui.add_enabled(enabled, Button::new(label)).clicked();
                    }
                });
            }
        });
        if !moving && (close || cancel) {
            self.archive.open = false;
            self.archive.removals.review = None;
        } else if confirm {
            let op = Trash::Move(text(&review.entry["id"]).into(), text(&review.entry["revision"]).into());
            review.pending = Some(op.clone());
            self.dispatch(Action::Trash(op));
        }
        true
    }

    pub(in crate::app) fn removal_notice(&mut self, ui: &mut Ui) {
        let Some(receipt) = &mut self.archive.removals.receipt else {
            return;
        };
        let mut undo = false;
        let mut open = false;
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            if receipt.waiting {
                ui.spinner();
                ui.weak("正在恢复会话");
                return;
            }
            if receipt.restored {
                ui.weak("已恢复会话");
                open = ui.small_button("打开会话").clicked();
            } else {
                ui.weak("已移到废纸篓");
                undo = ui.small_button("撤销").clicked();
            }
            close = ripple::tool(ui, "close", "关闭提示");
        });
        if undo {
            let request = Trash::Undo(receipt.id.clone(), receipt.revision.clone());
            receipt.waiting = true;
            self.dispatch(Action::Trash(request));
        } else if open {
            let id = receipt.id.clone();
            self.navigate(Action::Open(id));
        } else if close {
            self.archive.removals.receipt = None;
        }
    }
}
