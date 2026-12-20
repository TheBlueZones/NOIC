//! The editor borrows the current draft. Returning to chat is always separate from sending.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Page {
    Body,
    Replies,
    Files,
}

pub(super) struct Editor {
    page: Page,
    focus: bool,
    visited_text: bool,
    visited_replies: bool,
    new_reply: Option<usize>,
}

fn begin(page: Page) -> Editor {
    Editor {
        page,
        focus: true,
        visited_text: false,
        visited_replies: false,
        new_reply: None,
    }
}

// egui keeps the undo/redo buffer, selection and IME state under each widget's id.
fn forget(ctx: &Context, id: egui::Id) {
    ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(id));
}

fn move_field(ctx: &Context, from: egui::Id, to: egui::Id) {
    if let Some(state) = TextEdit::load_state(ctx, from) {
        TextEdit::store_state(ctx, to, state);
        forget(ctx, from);
    } else {
        forget(ctx, to);
    }
}

const INLINE: &str = "quote-reply";
const EXPANDED: &str = "draft-reply";

fn transfer_replies(ctx: &Context, count: usize, from: &str, to: &str) {
    for i in 0..count {
        move_field(ctx, egui::Id::new((from, i)), egui::Id::new((to, i)));
    }
}

pub(super) fn reset_history(ctx: &Context, count: usize) {
    for field in ["input-message", "expanded-message"] {
        forget(ctx, egui::Id::new(field));
    }
    for field in [INLINE, EXPANDED] {
        for index in 0..count {
            forget(ctx, egui::Id::new((field, index)));
        }
    }
}

impl Draft {
    pub(super) fn remove_reply(&mut self, ctx: &Context, index: usize) {
        self.replies.remove(index);
        for field in [INLINE, EXPANDED] {
            let id = |i: usize| egui::Id::new((field, i));
            for i in index..self.replies.len() {
                move_field(ctx, id(i + 1), id(i));
            }
            forget(ctx, id(self.replies.len()));
        }
    }
}

pub(super) fn remove_quote(button: egui::Response, index: usize) -> bool {
    let name = format!("移除引用 {}", index + 1);
    ripple::name_control(&button, &name);
    button.on_hover_text(name).clicked()
}

fn reply_list(ui: &mut Ui, draft: &mut Draft, focus: Option<usize>) {
    let mut remove = None;
    let last = draft.replies.len().saturating_sub(1);
    for (i, (quote, answer)) in draft.replies.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.weak(format!("引用 {}", i + 1));
            if remove_quote(ui.small_button("移除"), i) {
                remove = Some(i);
            }
        });
        ui.label(quote.as_str());
        let response = ui.add(
            TextEdit::multiline(answer)
                .id(egui::Id::new(("draft-reply", i)))
                .desired_width(f32::INFINITY)
                .desired_rows(2)
                .hint_text("回复这段引用…"),
        );
        ripple::name_control(&response, &format!("回复引用 {}", i + 1));
        if focus == Some(i) {
            response.request_focus();
            response.scroll_to_me(Some(egui::Align::Center));
        }
        if i != last {
            ui.separator();
        }
    }
    if let Some(i) = remove {
        draft.remove_reply(ui.ctx(), i);
    }
}

impl App {
    pub(super) fn reset_draft_history(&mut self) {
        self.reset_inputs = Some(self.reset_inputs.unwrap_or(0).max(self.draft.replies.len()));
    }

    pub(super) fn fold_extras(&self, ctx: &Context) -> bool {
        let h = ctx.content_rect().height();
        h < 510. || (h < 660. && self.draft.replies.len() + usize::from(!self.draft.attachments.is_empty()) > 1)
    }

    pub(super) fn add_quote(&mut self, ctx: &Context, text: String) {
        let index = self.draft.replies.len();
        self.draft.replies.push((text, String::new()));
        if self.fold_extras(ctx) {
            self.editor = Some(Editor {
                new_reply: Some(index),
                ..begin(Page::Replies)
            });
        } else {
            // The transcript runs after the composer. The new field joins the system tree on the next frame.
            self.restore_focus(egui::Id::new(("quote-reply", index)));
        }
        ctx.request_repaint();
    }

    pub(super) fn draft_buttons(&mut self, ui: &mut Ui, folded: bool) {
        let enabled = self.pending.is_none() && !self.loading;
        let quotes = self.draft.replies.len();
        if quotes > 0 {
            let mut label = RichText::new(format!("{quotes} 条引用")).size(12.5);
            if self.draft.replies.iter().any(|(_, answer)| answer.trim().is_empty()) {
                label = label.color(ui.visuals().warn_fg_color);
            }
            if ui
                .add_enabled(enabled, Button::new(label))
                .on_hover_text("查看或回复引用")
                .clicked()
            {
                self.editor = Some(begin(Page::Replies));
            }
        }
        // A horizontal strip can hide the last attachment and its remove button even at normal window height.
        if folded || self.draft.attachments.len() > 1 {
            for file in &mut self.draft.attachments {
                file.poll();
            }
            let files = self.draft.attachments.len();
            if files > 0 {
                let mut label = RichText::new(format!("{files} 个附件")).size(12.5);
                let hint = if let Err(reason) = self.draft.check() {
                    label = label.color(ui.visuals().warn_fg_color);
                    reason
                } else {
                    "查看附件"
                };
                if ui
                    .add_enabled(enabled, Button::new(label))
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.editor = Some(begin(Page::Files));
                }
            }
        }
        if enabled
            && (self.draft.text.len() > 150 || self.draft.text.contains('\n'))
            && tool(ui, "expand", "展开编辑草稿")
        {
            self.editor = Some(begin(Page::Body));
        }
    }

    pub(super) fn draft_panel(&mut self, ctx: &Context) {
        let Some(mut editor) = self.editor.take() else { return };
        let mut done = false;
        let input = egui::Id::new("input-message");
        let expanded = egui::Id::new("expanded-message");
        let dismiss = ripple::dialog(ctx, "expand", "编辑草稿", 716., |ui| {
            let replies = self.draft.replies.len();
            let files = self.draft.attachments.len();
            if editor.page == Page::Files && files == 0 || editor.page == Page::Replies && replies == 0 {
                editor = Editor {
                    page: Page::Body,
                    focus: true,
                    ..editor
                };
            }
            let initial = editor.page;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut editor.page, Page::Body, "正文");
                if replies > 0 {
                    ui.selectable_value(&mut editor.page, Page::Replies, format!("引用 ({replies})"));
                }
                if files > 0 {
                    ui.selectable_value(&mut editor.page, Page::Files, format!("附件 ({files})"));
                }
            });
            let focus = std::mem::take(&mut editor.focus) || initial != editor.page;
            let height = (ctx.content_rect().height() - 218.).clamp(94., 510.);
            ScrollArea::vertical()
                .id_salt(("draft-page", editor.page))
                // Reserve the final height on the sizing pass so the centered sheet stays under the pointer.
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .max_height(height)
                .show(ui, |ui| match editor.page {
                    Page::Files => attachment_ui::file_list(ui, &mut self.draft, &mut self.preview),
                    Page::Replies => {
                        if !editor.visited_replies {
                            transfer_replies(ctx, replies, INLINE, EXPANDED);
                            editor.visited_replies = true;
                        }
                        // Review jumps to the first unanswered quote. Adding a new one always
                        // targets the new field, even if an earlier reply is still empty.
                        let target = focus.then(|| {
                            editor
                                .new_reply
                                .take()
                                .or_else(|| {
                                    self.draft
                                        .replies
                                        .iter()
                                        .position(|(_, answer)| answer.trim().is_empty())
                                })
                                .unwrap_or_else(|| replies.saturating_sub(1))
                        });
                        reply_list(ui, &mut self.draft, target);
                    }
                    Page::Body => {
                        if !editor.visited_text {
                            move_field(ctx, input, expanded);
                            editor.visited_text = true;
                        }
                        let edit = ui.add(
                            TextEdit::multiline(&mut self.draft.text)
                                .id(expanded)
                                .desired_rows(1)
                                .desired_width(f32::INFINITY)
                                .min_size(vec2(1., height - 6.))
                                .margin(egui::Margin::symmetric(9, 9))
                                .hint_text("输入正文…"),
                        );
                        ripple::name_control(&edit, "编辑草稿正文");
                        if focus {
                            edit.request_focus();
                        }
                        if edit.changed() {
                            self.local.edited();
                        }
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                ui.weak("Enter 换行，返回对话后再发送。");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    done = ripple::primary(ui, "完成编辑", true);
                });
            });
        });
        if dismiss || done {
            if editor.visited_text {
                move_field(ctx, expanded, input);
            }
            if editor.visited_replies {
                transfer_replies(ctx, self.draft.replies.len(), EXPANDED, INLINE);
            }
            self.focus_chat();
            ctx.request_repaint();
        } else {
            self.editor = Some(editor);
        }
    }
}
