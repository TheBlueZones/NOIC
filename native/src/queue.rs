//! Keep the current draft until the server confirms withdrawal of a particular queued message.
use super::*;

pub(super) fn controls(ui: &mut Ui, chat: &Conversation, open: &mut bool) {
    let entries = rows(&chat.state["queued_messages"]);
    let queued = entries.iter().filter(|m| m["mode"] == "queue").count();
    for (count, mode) in [(queued, "排队"), (entries.len() - queued, "补充")] {
        if count == 0 {
            continue;
        }
        let label = RichText::new(format!("{count} 条{mode}"))
            .size(13.)
            .color(ripple::palette(ui).accent);
        let button = Button::new(label).frame_when_inactive(false).selected(*open);
        let control = ui.add(button).on_hover_text("查看或撤回待发送的消息");
        if control.clicked() {
            *open = !*open;
        }
        ui.ctx()
            .accesskit_node_builder(control.id, |node| node.set_expanded(*open));
    }
}

impl App {
    pub(super) fn pending_messages(&mut self, ui: &mut Ui) {
        let entries = rows(&self.chat.state["queued_messages"]);
        if entries.is_empty() {
            self.queue_open = false;
            return;
        }
        let compact = ui.ctx().content_rect().height() < 625.;
        if (!self.queue_open || compact) && (self.navigation.away || !self.chat.busy()) {
            ui.horizontal(|ui| controls(ui, &self.chat, &mut self.queue_open));
        }
        if self.queue_open && !compact {
            self.queue_list(ui, false);
        }
    }

    pub(super) fn queue_panel(&mut self, ctx: &Context) {
        if !self.queue_open || ctx.content_rect().height() >= 625. {
            return;
        }
        if ripple::dialog(ctx, "inbox", "待发送消息", 552., |ui| {
            self.queue_list(ui, true);
            if !self.error.is_empty() {
                ui.add(egui::Label::new(RichText::new(&self.error).color(ui.visuals().error_fg_color)).truncate())
                    .on_hover_text(&self.error);
            }
        }) {
            self.queue_open = false;
        }
    }

    fn queue_list(&mut self, ui: &mut Ui, sheet: bool) {
        let entries = rows(&self.chat.state["queued_messages"]);
        let p = self.palette;
        let mut take_back = None;
        Frame::new()
            .fill(p.side)
            .inner_margin(9)
            .corner_radius(11)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let h = ui.ctx().content_rect().height();
                let height = if sheet {
                    (h - 185.).max(90.)
                } else {
                    ui.horizontal(|ui| {
                        ui.weak("待发送");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if tool(ui, "close", "收起待发送消息") {
                                self.queue_open = false;
                            }
                        });
                    });
                    (h * 0.2).clamp(60., 160.)
                };
                ScrollArea::vertical()
                    .id_salt("pending-messages")
                    .max_height(height)
                    .show(ui, |ui| {
                        for (i, entry) in entries.iter().enumerate() {
                            let id = text(&entry["id"]);
                            let (prompt, documents) = attachments::split_text(clean_prompt(text(&entry["text"])));
                            let images = rows(&entry["images"]);
                            // An earlier message may be delivered between pointer down and pointer up.
                            ui.push_id(id, |ui| {
                                ui.horizontal_top(|ui| {
                                    let mode = if entry["mode"] == "queue" {
                                        "下一轮"
                                    } else {
                                        "补充本轮"
                                    };
                                    ui.add_sized(
                                        [64., 25.],
                                        egui::Label::new(RichText::new(mode).size(12.5).color(p.muted)),
                                    );
                                    ui.vertical(|ui| {
                                        ui.set_width((ui.available_width() - 96.).max(56.));
                                        if !prompt.is_empty() && (images.is_empty() || prompt != "(see the image)")
                                        {
                                            ui.add(egui::Label::new(prompt).wrap());
                                        }
                                        for name in documents
                                            .iter()
                                            .map(|(n, _)| *n)
                                            .chain(images.iter().map(|v| text(&v["name"])))
                                        {
                                            ui.add(
                                                egui::Label::new(RichText::new(name).size(12.).color(p.muted))
                                                    .truncate(),
                                            );
                                        }
                                    });
                                    let enabled = self.pending.is_none() && !self.disconnected && !id.is_empty();
                                    let button = Button::new("撤回编辑").frame_when_inactive(false);
                                    let action = ui.add_enabled(enabled, button);
                                    if entries.len() > 1 {
                                        let name = format!("撤回编辑，第 {} 条，{mode}", i + 1);
                                        ripple::name_control(&action, &name);
                                    }
                                    if action.clicked() {
                                        take_back = Some((entry.clone(), documents.len(), images.len()));
                                    }
                                })
                            });
                        }
                    });
            });
        if let Some((entry, docs, photos)) = take_back {
            if docs + photos + self.draft.attachments.len() > attachments::MAX_ITEMS
                || photos + self.draft.images().count() > attachments::MAX_IMAGES
            {
                self.error = "请先移除部分草稿附件，再撤回这条消息".into();
                return;
            }
            self.error.clear();
            self.pending = self.dispatch(Action::Unqueue(entry)).then_some(Pending::Withdraw);
        }
    }

    pub(super) fn withdrawn(&mut self, entry: Value, photos: Vec<(String, attachments::Photo)>) {
        // Other clients receive the same SSE update. Only the initiating client gets this acknowledgement.
        if let Some(entries) = self.chat.state["queued_messages"].as_array_mut() {
            entries.retain(|m| m["id"] != entry["id"]);
        }
        let mut files = Vec::with_capacity(photos.len());
        for (name, photo) in photos {
            let mut file = Attachment::from_photo(photo);
            file.name = name;
            files.push(file);
        }
        let text = if !files.is_empty() && entry["text"] == "(see the image)" {
            &[][..]
        } else {
            std::slice::from_ref(&entry["text"])
        };
        self.return_to_composer(text, files, std::slice::from_ref(&entry["reply_bytes"]));
        self.pending = None;
        self.queue_open = false;
        self.focus_chat();
    }
}
