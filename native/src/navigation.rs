//! Jump by question or search within the current transcript. No query is sent to a model.
use super::*;

#[derive(Default)]
pub(super) struct Navigation {
    pub(super) layout: transcript::Layout,
    open: bool,
    query: String,
    found: Option<usize>,
    pub(super) jump: Option<usize>,
    pub(super) away: bool,
    pub(super) latest: bool,
    pub(super) current: usize,
    focus: bool,
}

pub(super) fn question(user: &UserMessage) -> &str {
    let (body, files) = attachments::split_text(clean_prompt(&user.text));
    if !body.trim().is_empty() {
        return body.trim();
    }
    if let Some((name, _)) = files.first() {
        return name;
    }
    if let Some(first) = user.annotations.first() {
        return first.annotation.as_deref().unwrap_or(&first.text);
    }
    if user.image_count > 0 || !user.pictures.is_empty() {
        "图片"
    } else {
        "提问"
    }
}

fn matches(item: &Message, query: &str) -> bool {
    let contains = |s: &str| s.to_lowercase().contains(query);
    match item {
        Message::User(user) => {
            contains(clean_prompt(&user.text))
                || user
                    .annotations
                    .iter()
                    .any(|part| contains(&part.text) || part.annotation.as_deref().is_some_and(contains))
        }
        Message::Assistant(s, _) | Message::Note(s) => contains(s),
        Message::Tools(_) => false,
    }
}

impl Navigation {
    pub(super) fn controls(&mut self, ui: &mut Ui, chat: &Conversation) {
        if chat.messages.is_empty() {
            return;
        }
        let mac = cfg!(target_os = "macos");
        let shortcut = if mac {
            "在当前对话中查找  ⌘F"
        } else {
            "在当前对话中查找  Ctrl+F"
        };
        if tool(ui, "search", shortcut)
            || (ui.memory(|m| m.top_modal_layer().is_none())
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F)))
        {
            self.open = true;
            self.focus = true;
        }
        if chat.turns.len() < 2 {
            return;
        }
        let label = format!("{} 轮", chat.turns.len());
        let button = Button::image_and_text(ripple::icon(ui, "chevron", ripple::palette(ui).muted, 13.), label)
            .frame_when_inactive(false);
        let menu = ui.add(button).on_hover_text("按提问跳转");
        egui::Popup::menu(&menu).show(|ui| {
            ui.set_width((ui.ctx().content_rect().width() - 90.).clamp(160., 360.));
            ui.weak("按提问跳转");
            let h = (ui.ctx().content_rect().height() * 0.55).clamp(90., 450.);
            ScrollArea::vertical()
                .max_height(h)
                .id_salt("questions")
                .show(ui, |ui| {
                    for (n, turn) in chat.turns.iter().enumerate() {
                        let Some(Message::User(user)) = chat.messages.get(turn.start) else {
                            continue;
                        };
                        let name = question(user).lines().next().unwrap_or_default();
                        let preview = name.chars().take(120).collect::<String>();
                        let text = format!("{}　{}", n + 1, preview);
                        let action = Button::selectable(n == self.current, (text, egui::Atom::grow()))
                            .min_size(vec2(ui.available_width(), 30.))
                            .truncate();
                        if ui.add(action).on_hover_text(&preview).clicked() {
                            self.jump = Some(turn.start);
                            self.found = None;
                            self.open = false;
                            ui.close();
                        }
                    }
                });
        });
    }

    pub(super) fn bar(&mut self, ctx: &Context, chat: &Conversation) {
        if !self.open || chat.messages.is_empty() {
            return;
        }
        if ctx.memory(|m| m.top_modal_layer().is_none())
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.open = false;
            self.found = None;
            return;
        }
        egui::TopBottomPanel::top("find-in-chat")
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(Palette::new(ctx.style().visuals.dark_mode).base)
                    .inner_margin(egui::Margin::symmetric(22, 5)),
            )
            .show(ctx, |ui| {
                centered(ui, COLUMN, |ui| {
                    ui.horizontal(|ui| {
                        let id = egui::Id::new("find-message");
                        let control = TextEdit::singleline(&mut self.query)
                            .id(id)
                            .hint_text("查找当前对话")
                            .margin(egui::Margin::symmetric(9, 6))
                            .desired_width((ui.available_width() - 195.).max(72.));
                        let response = ui.add(control);
                        // A toolbar click is outside this field. Let TextEdit handle it before claiming focus.
                        if std::mem::take(&mut self.focus) {
                            response.request_focus();
                        }
                        let term = self.query.trim().to_lowercase();
                        let hits: Vec<_> = if term.is_empty() {
                            vec![]
                        } else {
                            chat.messages
                                .iter()
                                .enumerate()
                                .filter_map(|(i, m)| matches(m, &term).then_some(i))
                                .collect()
                        };
                        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        let count = hits.len();
                        let mut choice = if response.changed() {
                            0
                        } else {
                            self.found
                                .and_then(|target| hits.iter().position(|n| *n == target))
                                .unwrap_or(0)
                        };
                        ui.small(format!("{} / {count}", if count == 0 { 0 } else { choice + 1 }));
                        let previous = tool(ui, "up", "上一个  Shift+Enter");
                        let next = tool(ui, "down", "下一个  Enter");
                        if enter || previous || next {
                            response.request_focus();
                        }
                        if count == 0 {
                            self.found = None;
                        } else if response.changed() || self.found.is_none() || enter || previous || next {
                            if previous || (enter && ui.input(|i| i.modifiers.shift)) {
                                choice = (choice + count - 1) % count;
                            } else if next || enter {
                                choice = (choice + 1) % count;
                            }
                            self.found = Some(hits[choice]);
                            self.jump = self.found;
                        }
                        if tool(ui, "close", "关闭查找  Esc") {
                            self.open = false;
                            self.found = None;
                        }
                    });
                })
            });
    }

    pub(super) fn mark(&self, ui: &Ui, index: usize, rect: egui::Rect) {
        if self.open && self.found == Some(index) {
            let x = rect.left() - 7.;
            ui.painter()
                .vline(x, rect.y_range(), Stroke::new(2_f32, ripple::palette(ui).accent));
        }
    }

    pub(super) fn recovery(&mut self, ui: &mut Ui) {
        if self.away {
            let p = ripple::palette(ui);
            ui.vertical_centered(|ui| {
                let button = Button::new(RichText::new("回到最新 ↓").size(12.5).color(p.soft))
                    .fill(p.surface)
                    .stroke(Stroke::new(1_f32, p.border));
                if ui.add(button).clicked() {
                    self.latest = true;
                    self.open = false;
                    self.found = None;
                    self.jump = None;
                    ui.ctx().request_repaint();
                }
            });
        }
    }
}
