//! Only the matching foreground operation can release the composer or discard its contents.
use super::*;

pub(super) enum Pending {
    Message(Vec<Returned>),
    Withdraw,
    Branch,
}

pub(super) struct Returned {
    texts: Value,
    images: Value,
}

impl App {
    pub(super) fn send(&mut self, mode: Submit) {
        if self.pending.is_some() || self.loading || self.disconnected {
            return;
        }
        match self
            .draft
            .payload(self.home["native_diagram_guide"] != false, mode == Submit::Queue)
        {
            Ok(body) => {
                self.error.clear();
                let photos = self.draft.images().cloned().collect::<Vec<_>>();
                self.album.outgoing = (!photos.is_empty()).then(|| (text(&body["text"]).into(), photos));
                self.local.flush(&self.draft.text);
                self.pending = Some(Pending::Message(Vec::new()));
                self.dispatch(Action::Send(body));
            }
            Err(e) => self.error = e,
        }
    }

    pub(super) fn return_event(&mut self, mut event: Value, texts: &str, images: &str) {
        if rows(&event[texts]).is_empty() && rows(&event[images]).is_empty() {
            return;
        }
        // The event stream and the POST reply use separate connections. The draft still displays
        // the outgoing message until the POST completes; keep incoming returns out of that buffer.
        if let Some(Pending::Message(waiting)) = &mut self.pending {
            waiting.push(Returned {
                texts: event[texts].take(),
                images: event[images].take(),
            });
        } else {
            self.restore_returned(rows(&event[texts]), rows(&event[images]));
        }
    }

    pub(super) fn sent(&mut self) {
        if !matches!(self.pending, Some(Pending::Message(_))) {
            return;
        }
        self.next_poll = Instant::now();
        // A newly created session has already replaced the blank view by this point.
        self.local.flush("");
        self.reset_draft_history();
        self.draft = Draft::default();
        self.restore_draft();
        self.release_pending();
    }

    pub(super) fn reject_pending(&mut self) {
        if matches!(self.pending, Some(Pending::Message(_))) {
            self.move_draft();
            self.album.outgoing = None;
        }
        self.release_pending();
    }

    fn release_pending(&mut self) {
        if let Some(Pending::Message(waiting)) = self.pending.take() {
            for returned in waiting {
                self.restore_returned(rows(&returned.texts), rows(&returned.images));
            }
        }
    }

    pub(super) fn restore_returned(&mut self, texts: &[Value], images: &[Value]) {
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
}
