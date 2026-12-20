//! Only the matching foreground operation can release the composer or discard its contents.
use super::*;
use crate::bridge::{NewSession, Recipient};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

type Reply = (String, String);

// Older local services only return Markdown. Keep a bounded fallback for those sessions.
#[derive(Default)]
pub(super) struct ReplyHistory(VecDeque<([u8; 32], Vec<usize>)>);

fn fingerprint(session: &str, message: &str) -> [u8; 32] {
    Sha256::new()
        .chain_update(session)
        .chain_update([0])
        .chain_update(message)
        .finalize()
        .into()
}

fn split_quote(message: &str) -> Option<(String, &str)> {
    let (quoted, rest) = message.split_once("\n\n")?;
    let lines = quoted
        .lines()
        .map(|s| s.strip_prefix("> "))
        .collect::<Option<Vec<_>>>()?;
    Some((lines.join("\n"), rest))
}

fn split_answers<'a>(mut message: &'a str, lengths: &[usize]) -> Option<(Vec<Reply>, &'a str)> {
    let mut replies = Vec::new();
    for &size in lengths {
        let (quote, rest) = split_quote(message)?;
        let (answer, tail) = rest.split_at_checked(size)?;
        replies.push((quote, answer.to_owned()));
        message = if tail.is_empty() {
            ""
        } else {
            tail.strip_prefix("\n\n")?
        };
    }
    Some((replies, message))
}

fn reply_lengths(value: &Value) -> Option<Vec<usize>> {
    let sizes = value.as_array().filter(|sizes| sizes.len() <= 1024)?;
    sizes
        .iter()
        .map(|n| usize::try_from(n.as_u64()?).ok().filter(|&n| n > 0))
        .collect()
}

impl ReplyHistory {
    fn remember(&mut self, session: &str, draft: &Draft) {
        if draft.replies.is_empty() && !draft.text.trim_start().starts_with("> ") {
            return;
        }
        if let Ok(message) = draft.message_text() {
            let sizes = draft.reply_bytes();
            self.0.push_back((fingerprint(session, &message), sizes));
            if self.0.len() > 128 {
                self.0.pop_front();
            }
        }
    }

    fn restore<'a>(&mut self, session: &str, body: &'a str, recorded: &Value) -> (Vec<Reply>, &'a str) {
        let key = fingerprint(session, body);
        if recorded.is_null() {
            if let Some(i) = self.0.iter().position(|(id, _)| *id == key)
                && let Some((_, lengths)) = self.0.remove(i)
                && let Some(parts) = split_answers(body, &lengths)
            {
                return parts;
            }
        } else if let Some(lengths) = reply_lengths(recorded)
            && let Some(parts) = split_answers(body, &lengths)
        {
            if let Some(i) = self.0.iter().position(|(id, sizes)| *id == key && *sizes == lengths) {
                self.0.remove(i);
            }
            return parts;
        }
        // Missing or malformed boundaries must not put private answer text into the plain draft file.
        if let Some((quote, answer)) = split_quote(body)
            && !answer.trim().is_empty()
        {
            return (vec![(quote, answer.to_owned())], "");
        }
        (Vec::new(), body)
    }
}

pub(super) enum Pending {
    Message(Vec<Returned>),
    Withdraw,
    Branch,
}

pub(super) struct Returned {
    texts: Value,
    images: Value,
    reply_bytes: Value,
}

impl App {
    pub(super) fn send(&mut self, mode: Submit) {
        if self.pending.is_some() || self.loading || self.opening.is_some() || self.disconnected || self.recovering
        {
            return;
        }
        if self.chat.state.is_null() && self.preferences.picker.busy() {
            self.error = "正在切换默认连接，请核对后再发送。".into();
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
                let recipient = match self.chat.state["id"].as_str() {
                    Some(id) => Recipient::Session(id.into()),
                    None => Recipient::New(NewSession {
                        scope: text(&self.home["models_scope"]).into(),
                        picked: self.models.first.clone(),
                    }),
                };
                self.dispatch(Action::Send(body, recipient));
            }
            Err(e) => self.error = e,
        }
    }

    pub(super) fn return_event(&mut self, mut event: Value, texts: &str, images: &str) {
        if rows(&event[texts]).is_empty() && rows(&event[images]).is_empty() {
            return;
        }
        if !rows(&event[images]).is_empty() {
            // Older services flattened the batch without identifying which text went with which image.
            let marked = event["image_only_indices"].take();
            if let Some(items) = event[texts].as_array_mut() {
                if let Some(indices) = marked.as_array() {
                    for index in indices.iter().filter_map(Value::as_u64) {
                        if let Some(item) = items.get_mut(index as usize)
                            && item == "(see the image)"
                        {
                            *item = Value::Null;
                        }
                    }
                } else {
                    items.retain(|item| item != "(see the image)");
                }
            }
        }
        // The event stream and the POST reply use separate connections. The draft still displays
        // the outgoing message until the POST completes; keep incoming returns out of that buffer.
        let returned = Returned {
            texts: event[texts].take(),
            images: event[images].take(),
            reply_bytes: event["reply_bytes_by_message"].take(),
        };
        if let Some(Pending::Message(waiting)) = &mut self.pending {
            waiting.push(returned);
        } else {
            self.restore_returned(returned);
        }
    }

    pub(super) fn sent(&mut self, ctx: &Context) {
        if !matches!(self.pending, Some(Pending::Message(_))) {
            return;
        }
        self.next_poll = Instant::now();
        // A newly created session has already replaced the blank view by this point.
        self.local.flush("");
        self.reply_history.remember(&self.draft_key(), &self.draft);
        self.reset_draft_history();
        self.draft = Draft::default();
        self.restore_draft();
        self.release_pending();
        self.focus_after_receipt(ctx);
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
                self.restore_returned(returned);
            }
        }
    }

    fn restore_returned(&mut self, returned: Returned) {
        let images = rows(&returned.images);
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
        self.return_to_composer(rows(&returned.texts), photos, rows(&returned.reply_bytes));
    }

    pub(super) fn return_to_composer(&mut self, texts: &[Value], photos: Vec<Attachment>, sizes: &[Value]) {
        let mut parts = Vec::new();
        let mut files = Vec::new();
        for (i, item) in texts.iter().enumerate() {
            let Some(message) = item.as_str() else { continue };
            // Split before trimming: trailing whitespace belongs to the last length-delimited file.
            let clean = clean_prompt(message);
            let (body, documents) = attachments::split_text(clean);
            let mut body = body.trim();
            if clean.len() != message.len() && body.starts_with("> ") {
                let recorded = sizes.get(i).unwrap_or(&Value::Null);
                let (replies, text) = self.reply_history.restore(&self.draft_key(), body, recorded);
                self.draft.replies.extend(replies);
                body = text;
            }
            if !body.is_empty() {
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
    fn a_first_message_always_names_the_connection_shown_before_submit() {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = test_app(&ctx);
        app.home = json!({"ready":true, "model":"test", "models_scope":"shown"});
        app.restore_draft();
        app.draft.text = "只在已选连接上发送".into();
        app.send(Submit::Steer);
        let (_, Action::Send(body, Recipient::New(target))) = rx.recv().unwrap() else {
            panic!("missing recipient");
        };
        assert_eq!(target.scope, "shown");
        assert!(body["expected_models_scope"].is_null());
        tx.send((0, Update::Rejected("连接已更改".into()))).unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.text, "只在已选连接上发送");
        assert!(app.chat.state.is_null() && app.pending.is_none());
    }

    #[test]
    fn a_quoted_submission_is_recovered_as_distinct_answers_without_autosaving_quotes() {
        for (withdraw, guide) in [(false, true), (true, false)] {
            let ctx = Context::default();
            let (mut app, rx, tx, dir) = test_app(&ctx);
            app.home = json!({"ready":true,"native_diagram_guide":guide});
            app.chat.state = json!({"id":"one","busy":true});
            app.restore_draft();
            let pairs = vec![
                ("第一句\n下一行".to_owned(), "批注一\n\n另一段 📎".to_owned()),
                ("Question".to_owned(), "Answer".to_owned()),
            ];
            app.draft.replies = pairs.clone();
            app.draft.text = "只保存这段".into();
            app.attach(vec![Input::Text("private document".into())]);
            app.send(Submit::Queue);
            let (_, Action::Send(body, _)) = rx.recv().unwrap() else {
                panic!("expected send")
            };
            if withdraw {
                tx.send((0, Update::Sent)).unwrap();
                app.updates(&ctx);
                app.pending = Some(Pending::Withdraw);
                tx.send((0, Update::Withdrawn(json!({"text":body["text"],"id":"q1"}), vec![])))
                    .unwrap();
            } else {
                tx.send((0, Update::Event(json!({"type":"returned","texts":[body["text"]]}))))
                    .unwrap();
                tx.send((0, Update::Sent)).unwrap();
            }
            app.updates(&ctx);
            assert_eq!(app.draft.replies, pairs);
            assert_eq!(app.draft.text, "只保存这段");
            assert_eq!(app.draft.attachments.len(), 1);
            assert_eq!(app.draft.payload(guide, true).unwrap(), body);
            app.local.flush(&app.draft.text);
            let path = std::fs::read_dir(dir.path().join("native-drafts"))
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|ext| ext == "txt"))
                .unwrap();
            assert_eq!(std::fs::read_to_string(path).unwrap(), "只保存这段");
        }
    }

    #[test]
    fn another_window_can_withdraw_an_exact_structured_or_typed_markdown_twin() {
        let ctx = Context::default();
        let pairs = vec![
            ("第一句\n下一行".to_owned(), "回答一\n\n第二段 📎".to_owned()),
            ("问题二".to_owned(), "回答二".to_owned()),
        ];
        let draft = Draft {
            replies: pairs.clone(),
            text: "补充说明".into(),
            ..Default::default()
        };
        let typed = Draft {
            text: draft.message_text().unwrap(),
            ..Default::default()
        };
        let first = draft.payload(true, true).unwrap();
        let second = typed.payload(true, true).unwrap();
        assert_eq!(first["text"], second["text"]);
        assert_eq!(first["reply_bytes"], json!([pairs[0].1.len(), pairs[1].1.len()]));
        assert_eq!(second["reply_bytes"], json!([]));

        for (body, expected, other) in [(first, &draft, &typed), (second, &typed, &draft)] {
            let (mut app, _rx, tx, _dir) = test_app(&ctx);
            app.chat.state = json!({"id":"one","busy":true});
            app.restore_draft();
            // A local entry with identical text is less specific than this queue ID.
            app.reply_history.remember(&app.draft_key(), other);
            app.pending = Some(Pending::Withdraw);
            tx.send((0, Update::Withdrawn(body.clone(), vec![]))).unwrap();
            app.updates(&ctx);
            assert_eq!(app.draft.replies, expected.replies);
            assert_eq!(app.draft.text, expected.text);
            assert_eq!(app.draft.payload(true, true).unwrap(), body);
        }
    }

    #[test]
    fn an_early_stop_keeps_quote_boundaries_aligned_across_image_only_items() {
        let ctx = Context::default();
        let (mut app, _rx, tx, _dir) = test_app(&ctx);
        app.chat.state = json!({"id":"one"});
        app.restore_draft();
        app.pending = Some(Pending::Message(Vec::new()));
        let returned = format!("> 先确认\n\n已确认\n\n> 还有吗\n\n没有\n\n另外核对\n\n{RESTATE}");
        let typed = format!("> plain\n\nbody\n\n{RESTATE}");
        tx.send((
            0,
            Update::Event(json!({
                "type":"turn_end","status":"interrupted","summary":"",
                "give_back":["(see the image)",returned,typed],
                "reply_bytes_by_message":[null,[9,6],[]],"image_only_indices":[0],
                "returned_images":[{"name":"picture.png","data":"!"}]
            })),
        ))
        .unwrap();
        tx.send((0, Update::Sent)).unwrap();
        app.updates(&ctx);
        assert_eq!(
            app.draft.replies,
            vec![("先确认".into(), "已确认".into()), ("还有吗".into(), "没有".into())]
        );
        assert_eq!(app.draft.text, "另外核对\n\n> plain\n\nbody");
        assert_eq!(app.draft.attachments.len(), 1);
    }

    #[test]
    fn a_malformed_remote_reply_boundary_cannot_lose_text_or_autosave_private_answers() {
        let ctx = Context::default();
        for invalid in [json!([0]), json!([1]), json!([99999]), json!(["oops"])] {
            let (mut app, _rx, tx, _dir) = test_app(&ctx);
            app.chat.state = json!({"id":"one"});
            let prompt = format!("> 引用\n\n整个回答\n\n下一段\n\n{RESTATE}");
            tx.send((
                0,
                Update::Event(json!({"type":"returned","texts":[prompt],
                                           "reply_bytes_by_message":[invalid]})),
            ))
            .unwrap();
            app.updates(&ctx);
            assert_eq!(app.draft.replies, vec![("引用".into(), "整个回答\n\n下一段".into())]);
            assert!(app.draft.text.is_empty());
            assert_eq!(app.draft.payload(false, true).unwrap()["text"], prompt);
        }
    }

    #[test]
    fn reply_boundaries_are_limited_to_this_session_and_do_not_reclassify_typed_markdown() {
        let mut history = ReplyHistory::default();
        let markdown = "> reference\n\nnotes\n\nparagraph";
        let draft = Draft {
            text: markdown.into(),
            ..Default::default()
        };
        history.remember("one", &draft);
        let (replies, body) = history.restore("two", markdown, &Value::Null);
        assert_eq!(replies.len(), 1);
        assert!(body.is_empty());
        assert_eq!(history.restore("one", markdown, &Value::Null), (Vec::new(), markdown));
    }

    #[test]
    fn a_native_quote_returned_to_another_window_retains_the_original_wording_without_persisting_it() {
        let ctx = Context::default();
        let (mut app, _rx, _tx, _dir) = test_app(&ctx);
        let prompt = format!("> quoted\n> second line\n\nsome thoughts\n\nmore thoughts\n\n{RESTATE}");
        app.return_to_composer(&[json!(prompt)], Vec::new(), &[]);
        assert_eq!(app.draft.replies.len(), 1);
        assert!(app.draft.text.is_empty());
        assert_eq!(app.draft.payload(false, true).unwrap()["text"], prompt);
        // Ordinary Markdown from another client is kept verbatim.
        let plain = "> ordinary markdown\n\nan answer";
        app.return_to_composer(&[json!(plain)], Vec::new(), &[]);
        assert_eq!(app.draft.text, plain);
    }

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
    fn a_returned_photo_does_not_hide_another_questions_literal_placeholder() {
        let ctx = Context::default();
        let (mut app, rx, _tx, _dir) = test_app(&ctx);
        for deferred in [false, true] {
            app.draft = Draft::default();
            if deferred {
                app.pending = Some(Pending::Message(Vec::new()));
            }
            app.return_event(
                json!({"texts":["(see the image)", "(see the image)", "another"],
                       "image_only_indices":[1], "images":[{"name":"shot.png","data":"!"}]}),
                "texts",
                "images",
            );
            if deferred {
                assert!(app.draft.is_empty());
                app.sent(&ctx);
            }
            assert_eq!(app.draft.text, "(see the image)\n\nanother");
            assert_eq!(app.draft.attachments.len(), 1);
            assert_eq!(app.draft.attachments[0].name, "shot.png");
        }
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
