//! Jump by question or search within the current transcript. No query is sent to a model.
use super::*;

#[derive(Default)]
pub(super) struct Navigation {
    pub(super) layout: transcript::Layout,
    open: bool,
    query: String,
    pub(super) search: search::Search,
    pub(super) jump: Option<usize>,
    pub(super) away: bool,
    pub(super) unread: Option<(usize, &'static str)>,
    pub(super) announcement: Option<&'static str>,
    pub(super) latest: bool,
    pub(super) current: usize,
    focus: bool,
    previous_focus: Option<egui::Id>,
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

impl Navigation {
    pub(super) fn finding(&self) -> bool {
        self.open
    }

    pub(super) fn find(&mut self, term: String) {
        self.open = true;
        self.focus = true;
        self.query = term;
        self.previous_focus = Some(egui::Id::new("input-message"));
        self.search.clear();
    }

    fn close_find(&mut self, ctx: &Context) {
        self.open = false;
        self.search.clear();
        if let Some(id) = self.previous_focus.take() {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
    }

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
            if !self.open {
                self.previous_focus = ui.memory(|memory| memory.focused());
            }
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
                            self.search.clear();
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
            self.close_find(ctx);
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
                            .char_limit(1024)
                            .hint_text("查找当前对话")
                            .margin(egui::Margin::symmetric(9, 6))
                            .desired_width((ui.available_width() - 195.).max(72.));
                        let response = ui.add(control);
                        ripple::name_control(&response, "查找当前对话");
                        // A toolbar click is outside this field. Let TextEdit handle it before claiming focus.
                        if std::mem::take(&mut self.focus) {
                            response.request_focus();
                            if let Some(mut state) = TextEdit::load_state(ctx, id) {
                                let end = egui::text::CCursor::new(self.query.chars().count());
                                state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                                    egui::text::CCursor::new(0),
                                    end,
                                )));
                                TextEdit::store_state(ctx, id, state);
                            }
                        }
                        let first = self.search.sync(chat, &self.query);
                        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        let count = self.search.count();
                        ui.small(format!("{} / {count}", self.search.current()));
                        let previous = tool(ui, "up", "上一个  Shift+Enter");
                        let next = tool(ui, "down", "下一个  Enter");
                        if enter || previous || next {
                            let reverse = previous || (enter && ui.input(|i| i.modifiers.shift));
                            self.search.step(chat, reverse);
                            response.request_focus();
                        }
                        if first || enter || previous || next {
                            self.jump = self.search.row();
                        }
                        if tool(ui, "close", "关闭查找  Esc") {
                            self.close_find(ctx);
                        }
                    });
                    self.search.preview(ui, chat);
                })
            });
    }

    pub(super) fn mark(&self, ui: &Ui, index: usize, rect: egui::Rect) {
        if self.open && self.search.row() == Some(index) {
            let x = rect.left() - 7.;
            ui.painter()
                .vline(x, rect.y_range(), Stroke::new(2_f32, ripple::palette(ui).accent));
        }
    }

    pub(super) fn recovery(&mut self, ui: &mut Ui) {
        if self.away {
            let p = ripple::palette(ui);
            ui.vertical_centered(|ui| {
                let latest = RichText::new("回到最新 ↓").size(12.5).color(p.soft);
                let button = if let Some((_, status)) = self.unread {
                    Button::new((RichText::new(status).size(12.5).color(p.accent), latest))
                } else {
                    Button::new(latest)
                }
                .fill(p.surface)
                .stroke(Stroke::new(1_f32, p.border));
                if ui.add(button).clicked() {
                    self.latest = true;
                    self.open = false;
                    self.search.clear();
                    self.jump = None;
                    ui.ctx().request_repaint();
                }
            });
        }
    }
}
