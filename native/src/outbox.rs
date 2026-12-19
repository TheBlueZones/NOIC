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

    fn restore_returned(&mut self, texts: &[Value], images: &[Value]) {
        let budget = self.image_budget();
        let mut photos = Vec::with_capacity(images.len());
        for img in images {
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
                .filter(|b| !b.is_empty() && b.len() <= attachments::MAX_INPUT.div_ceil(3) * 4)
                .and_then(|b| STANDARD.decode(b).ok());
            let name = img["name"].as_str().filter(|s| !s.is_empty()).unwrap_or("图片.png");
            let photo = match raw {
                Some(bytes) => self.loader.submit(Input::Bytes(name.into(), bytes), budget),
                None => {
                    let mut file = self.loader.submit(Input::Error("退回图片不可用，请重新添加"), budget);
                    file.name = name.replace(char::is_control, " ");
                    file
                }
            };
            photos.push(photo);
        }
        self.return_to_composer(texts, photos);
    }

    pub(super) fn return_to_composer(&mut self, texts: &[Value], photos: Vec<Attachment>) {
        let mut parts = Vec::new();
        let mut files = Vec::new();
        for message in texts.iter().filter_map(Value::as_str) {
            // Split before trimming: trailing whitespace belongs to the last length-delimited file.
            let (body, documents) = attachments::split_text(clean_prompt(message));
            let body = body.trim();
            if !body.is_empty() && (photos.is_empty() || body != "(see the image)") {
                parts.push(body);
            }
            for (name, text) in documents {
                let mut file = self.loader.submit(Input::Text(text.into()), attachments::MAX_OUTPUT);
                file.name = name.into();
                files.push(file);
            }
        }
        if !parts.is_empty() {
            if !self.draft.text.is_empty() {
                parts.push(&self.draft.text);
            }
            self.draft.text = parts.join("\n\n");
            self.local.edited();
        }
        // Returning several queued messages may exceed a single submission. Keep every file in memory
        // and enforce limits on send, where the user can still inspect and split the attachments.
        files.extend(photos);
        self.draft.attachments.splice(0..0, files);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;

    #[test]
    fn returning_a_document_keeps_the_attachment_body_out_of_the_local_text_file() {
        let ctx = Context::default();
        let (mut app, _rx, tx, dir) = test_app(&ctx);
        app.chat.state = json!({"id":"one"});
        app.restore_draft();
        app.draft.text = "already typing".into();
        let mut prompt = "Compare these records".to_owned();
        attachments::append_text(&mut prompt, "一.txt", "private\ntext 📎  \n");
        attachments::append_text(&mut prompt, "二.txt", "more details");
        tx.send((
            0,
            Update::Event(json!({
                "type":"returned", "texts":[format!("{prompt}\n\n{RESTATE}")],
            })),
        ))
        .unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.text, "Compare these records\n\nalready typing");
        assert_eq!(app.draft.attachments.len(), 2);
        assert_eq!(app.draft.attachments[0].name, "一.txt");
        assert!(
            matches!(&app.draft.attachments[0].result,Some(Ok(Content::Text(t))) if &**t=="private\ntext 📎  \n")
        );
        app.local.flush(&app.draft.text);
        for entry in std::fs::read_dir(dir.path().join("native-drafts")).unwrap().flatten() {
            if entry.path().extension().is_some_and(|s| s == "txt") {
                assert_eq!(std::fs::read_to_string(entry.path()).unwrap(), app.draft.text);
            }
        }
    }

    #[test]
    fn a_full_composer_keeps_returned_files_and_requires_splitting_before_send() {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = test_app(&ctx);
        for _ in 0..attachments::MAX_ITEMS {
            app.attach(vec![Input::Text("in progress".into())]);
        }
        let mut prompt = String::new();
        attachments::append_text(&mut prompt, "notes.txt", "returned body");
        let img = image::RgbImage::from_pixel(2, 2, image::Rgb([0, 20, 10]));
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let b64 = STANDARD.encode(png.into_inner());
        tx.send((
            0,
            Update::Event(json!({
                "type":"turn_end", "status":"interrupted", "give_back":[prompt,"(see the image)"],
                "returned_images":[{"name":"kept.png","data":b64}]
            })),
        ))
        .unwrap();
        app.updates(&ctx);
        assert!(app.draft.text.is_empty());
        assert_eq!(app.draft.attachments.len(), attachments::MAX_ITEMS + 2);
        assert!(app.draft.attachments.iter().any(|f| f.name == "kept.png"));
        assert!(app.draft.attachments.iter().any(|f| f.name == "notes.txt"));
        assert!(app.draft.check().unwrap_err().contains("16"));
        app.send(Submit::Steer);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn malformed_or_missing_images_do_not_disappear_or_become_a_text_only_send() {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = test_app(&ctx);
        tx.send((
            0,
            Update::Event(json!({"type":"returned", "texts":["compare"],
            "images":[{"name":"missing.png","data":"!"},{}]})),
        ))
        .unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.attachments.len(), 2);
        assert_eq!(app.draft.attachments[0].name, "missing.png");
        assert!(app.draft.check().is_err());
        app.send(Submit::Steer);
        assert!(rx.try_recv().is_err());
    }
}
