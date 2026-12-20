use crate::activity::Activity;
use crate::diagram::{self, Part};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Conversation {
    pub state: Value,
    pub messages: Vec<Message>,
    pub generation: u64,
    pub revision: u64,
    pub turns: Vec<Turn>,
    pub activity: String,
    reply: Reply,
    active_tool: Option<usize>,
}

// A provider item can end in the middle of one Markdown document. Keep that reply provisional
// until the call succeeds, so a retry can still replace every item in the attempt.
#[derive(Default)]
enum Reply {
    #[default]
    Settled,
    Writing,
    BetweenItems(Option<String>),
}

pub struct Turn {
    pub start: usize,
    pub number: Option<u64>,
    pub finished: bool,
    pub changes: Value,
}

pub enum Message {
    User(UserMessage),
    Assistant(String, Vec<Part>),
    Tools(Activity),
    Note(String),
}

#[derive(serde::Deserialize)]
pub struct Annotation {
    id: Option<String>,
    pub text: String,
    pub annotation: Option<String>,
}

#[derive(Default)]
pub struct UserMessage {
    pub text: String,
    pub annotations: Vec<Annotation>,
    pub pictures: Vec<String>,
    pub image_count: usize,
}

impl From<&str> for UserMessage {
    fn from(body: &str) -> Self {
        Self::imported(body).unwrap_or_else(|| Self {
            text: body.into(),
            ..Default::default()
        })
    }
}

impl UserMessage {
    // This is a display projection of imported Codex messages, not a transformation of the journal.
    fn imported(body: &str) -> Option<Self> {
        let body = body.trim_start().strip_prefix("# Response annotations:")?;
        let (instructions, data) = body.split_once("<response-annotations>")?;
        if !instructions.trim().is_empty()
            && !instructions
                .trim()
                .starts_with("Each item contains text selected from an earlier Codex response")
        {
            return None;
        }
        let (data, request) = data.split_once("</response-annotations>")?;
        let annotations = serde_json::from_str::<Vec<Annotation>>(data).ok()?;
        if annotations.is_empty() || annotations.iter().any(|a| a.text.trim().is_empty()) {
            return None;
        }
        let request = request.trim_start();
        let text = request
            .strip_prefix("## My request:")
            .unwrap_or(request)
            .trim_start()
            .to_owned();
        Some(Self {
            text,
            annotations,
            ..Default::default()
        })
    }
}

fn finish_reply(previous: &[Message], body: &mut String) -> Vec<Part> {
    if body.contains(":codex-annotation{")
        && let Some(Message::User(user)) = previous.iter().rev().find(|m| matches!(m, Message::User(_)))
        && !user.annotations.is_empty()
    {
        // Resolve only references to the preceding question, leaving literal code samples intact.
        for (index, selection) in user.annotations.iter().enumerate() {
            let n = index + 1;
            let id = selection
                .id
                .as_ref()
                .map(|id| format!(" id=\"{id}\""))
                .unwrap_or_default();
            let marker = format!(":codex-annotation{{index=\"{n}\"{id}}}");
            let mut code = false;
            let ranges = pulldown_cmark::Parser::new(body)
                .into_offset_iter()
                .filter_map(|(event, range)| {
                    use pulldown_cmark::{Event, Tag, TagEnd};
                    match event {
                        Event::Start(Tag::CodeBlock(_)) => code = true,
                        Event::End(TagEnd::CodeBlock) => code = false,
                        Event::Text(_) if !code && body[range.clone()].contains(&marker) => return Some(range),
                        _ => {}
                    }
                    None
                })
                .collect::<Vec<_>>();
            for range in ranges.into_iter().rev() {
                let text = body[range.clone()].replace(&marker, &format!("**批注 {n}** · "));
                body.replace_range(range, &text);
            }
        }
    }
    diagram::split(body)
}

impl Conversation {
    // Only the last streaming reply can still disappear on a retry or acquire parsed blocks.
    pub fn settled_len(&self) -> usize {
        self.messages
            .len()
            .saturating_sub(usize::from(!matches!(self.reply, Reply::Settled)))
    }

    pub fn busy(&self) -> bool {
        self.state["busy"] == true || self.state["elsewhere"] == true
    }

    pub fn end(&self, index: usize) -> usize {
        self.turns.get(index + 1).map_or(self.messages.len(), |next| next.start)
    }

    pub fn restore(&mut self, snapshot: &Value) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Self::default()
        };
        for item in rows(&snapshot["history"]) {
            self.apply(item);
        }
        self.state = snapshot["state"].clone();
        if self.active_tool.is_none() {
            self.activity.clear();
        }
        if let Some(delta) = snapshot["streamed_text"].as_str().filter(|text| !text.is_empty()) {
            self.append_text(delta);
        }
    }

    fn append_text(&mut self, delta: &str) {
        let before = std::mem::replace(&mut self.reply, Reply::Writing);
        if matches!(before, Reply::Settled) {
            self.messages.push(Message::Assistant(String::new(), Vec::new()));
        }
        if let Some(Message::Assistant(buf, parts)) = self.messages.last_mut() {
            if let Reply::BetweenItems(original) = before {
                parts.clear();
                if let Some(source) = original {
                    *buf = source;
                }
            }
            buf.push_str(delta);
        }
        self.activity = "正在回复".into();
    }

    fn reply_boundary(&mut self, kind: &str, event: &Value) {
        if matches!(self.reply, Reply::Settled) {
            return;
        }
        let failed = kind == "turn_end"
            && matches!(
                text(&event["status"]),
                "error" | "stopped_usage_limit" | "stopped_refusal" | "context_full"
            );
        if failed || matches!(kind, "retry" | "transport_fallback") {
            self.messages.pop();
            self.reply = Reply::Settled;
            return;
        }
        let next_item = kind == "block_end";
        if !next_item
            && !matches!(
                kind,
                "turn_end"
                    | "tool_start"
                    | "idle"
                    | "model_call"
                    | "user"
                    | "deleted"
                    | "interrupt"
                    | "assistant"
                    | "tool"
                    | "shared"
            )
        {
            return;
        }
        if matches!(self.reply, Reply::Writing)
            && let Some((Message::Assistant(body, parts), previous)) = self.messages.split_last_mut()
        {
            // Only imported annotation markers are rewritten by finish_reply. Keep their source for later deltas.
            let source = (next_item && body.contains(":codex-annotation{")).then(|| body.clone());
            *parts = finish_reply(previous, body);
            if next_item {
                self.reply = Reply::BetweenItems(source);
            }
        }
        if !next_item {
            self.reply = Reply::Settled;
        }
    }

    pub fn apply(&mut self, event: &Value) {
        let kind = text(&event["type"]);
        self.revision = self.revision.wrapping_add(1);
        self.reply_boundary(kind, event);
        if event["state"].is_object() {
            self.state = event["state"].clone()
        }
        // The core runs tools serially, but a user correction may land before the result.
        if matches!(
            kind,
            "tool_output" | "tool_end" | "interrupt" | "idle" | "turn_end" | "tool_start" | "deleted"
        ) && let Some(index) = self.active_tool
            && let Some(Message::Tools(group)) = self.messages.get_mut(index)
        {
            if kind == "tool_output" {
                group.preview(text(&event["delta"]));
            } else {
                group.finish(event);
                self.active_tool = None;
            }
        }
        if let Some(turn) = self.turns.last_mut() {
            if kind == "changes" {
                turn.changes = event.clone();
            }
            if kind == "checks" {
                let records = rows(&event["items"])
                    .iter()
                    .filter_map(|r| Some((r["call"].as_u64()?, r)))
                    .collect();
                let mut call = 0;
                for message in &mut self.messages[turn.start..] {
                    if let Message::Tools(group) = message {
                        group.bind_checks(&mut call, &records);
                    }
                }
            }
            if matches!(kind, "turn_end" | "idle" | "interrupt") {
                turn.finished = true;
            }
        }
        let body = text(&event["text"]);
        match kind {
            "external" => self.restore(event),
            "user" => {
                if !event["state"].is_object()
                    && let Some(qid) = event["queue_id"].as_str()
                    && let Some(list) = self.state["queued_messages"].as_array_mut()
                {
                    list.retain(|item| item["id"].as_str() != Some(qid));
                }
                // A steering correction belongs to the turn already running. Only top-level prompts
                // have a server-issued number suitable for branching and a new set of checkpoints.
                if event["queued"] != true {
                    self.turns.push(Turn {
                        start: self.messages.len(),
                        number: event["n"].as_u64(),
                        finished: false,
                        changes: Value::Null,
                    });
                }
                let mut message = UserMessage::from(body);
                message.pictures = rows(&event["pictures"])
                    .iter()
                    .filter_map(Value::as_str)
                    .take(crate::attachments::MAX_IMAGES)
                    .map(str::to_owned)
                    .collect();
                message.image_count = event["images"]
                    .as_u64()
                    .unwrap_or(0)
                    .min(crate::attachments::MAX_IMAGES as u64) as usize;
                if message.image_count > 0 && body == "(see the image)" {
                    message.text.clear();
                }
                self.messages.push(Message::User(message));
            }
            "assistant" => {
                let mut body = body.to_owned();
                let parts = finish_reply(&self.messages, &mut body);
                self.messages.push(Message::Assistant(body, parts));
            }
            "model_call" => {
                self.state["busy"] = json!(true);
                self.activity = "正在思考".into()
            }
            "text" => self.append_text(text(&event["delta"])),
            "tool" | "tool_start" => {
                if !matches!(self.messages.last(), Some(Message::Tools(_))) {
                    self.messages.push(Message::Tools(Activity::default()));
                }
                if let Some(Message::Tools(group)) = self.messages.last_mut()
                    && let Some(title) = group.start(event)
                {
                    self.activity = title.to_owned();
                    self.active_tool = Some(self.messages.len() - 1);
                }
            }
            "tool_end" => self.activity.clear(),
            "turn_end" if !text(&event["summary"]).is_empty() => {
                self.messages.push(Message::Note(text(&event["summary"]).into()));
            }
            "title" => {
                self.state["title"] = event["title"].clone();
                self.state["image_title"] = event["image_title"].clone();
            }
            "retry" | "transport_fallback" => self.activity = "正在重新连接模型".into(),
            "idle" => self.activity.clear(),
            "stopping" => {
                self.state["stopping"] = json!(true);
                self.activity = "正在停止".into();
            }
            "deleted" => {
                self.state["busy"] = json!(false);
                self.state["stopping"] = json!(false);
                self.activity.clear();
                self.messages.push(Message::Note("该会话已被删除".into()));
            }
            "interrupt" => self.messages.push(Message::Note("已停止".into())),
            "shared" => self.messages.push(Message::Note(body.into())),
            _ => {}
        }
    }
}

pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imported_annotations_are_paired_and_assistant_references_are_readable() {
        let selections = json!([
            {"id":"sel-one","text":"First line\ncontinued","annotation":"First comment",
             "source":{"messageId":"internal","startOffset":3}},
            {"text":"Second selection"}
        ]);
        let body = format!(
            "# Response annotations:\nEach item contains text selected from an earlier Codex response.\n\
                            <response-annotations>\n{selections}\n</response-annotations>\n\n## My request:\nnext step"
        );
        let reply =
            ":codex-annotation{index=\"1\" id=\"sel-one\"} First reply\n\n:codex-annotation{index=\"2\"} More";
        let mut chat = Conversation::default();
        chat.restore(&json!({"history":[{"type":"user","text":body},{"type":"assistant","text":reply}]}));
        let Message::User(msg) = &chat.messages[0] else {
            panic!()
        };
        assert_eq!(msg.text, "next step");
        assert_eq!(msg.annotations.len(), 2);
        assert_eq!(msg.annotations[0].text, "First line\ncontinued");
        assert_eq!(msg.annotations[0].annotation.as_deref(), Some("First comment"));
        assert!(msg.annotations[1].annotation.is_none());
        let Message::Assistant(answer, _) = &chat.messages[1] else {
            panic!()
        };
        assert!(!answer.contains("codex-annotation") && answer.contains("批注 1") && answer.contains("批注 2"));
        assert!(answer.contains("First reply") && answer.contains("More"));
        chat.apply(&json!({"type":"user","text":body}));
        chat.apply(&json!({"type":"text","delta":reply}));
        chat.apply(&json!({"type":"block_end"}));
        assert!(matches!(&chat.messages[3],Message::Assistant(a,_) if !a.contains("codex-annotation")));
    }

    #[test]
    fn a_live_snapshot_continues_one_reply_and_can_still_restart_or_finish_it() {
        let mut chat = Conversation::default();
        let snapshot = json!({"state": {"busy":true}, "seq":750,
            "history":[{"type":"user","text":"潮水何时上涨"}], "streamed_text":"潮位 📈\n\n**今天 "});
        chat.restore(&snapshot);
        assert!(matches!(chat.reply, Reply::Writing) && chat.activity == "正在回复");
        chat.apply(&json!({"type":"text","delta":"下午**"}));
        chat.apply(&json!({"type":"block_end"}));
        assert!(matches!(chat.reply, Reply::BetweenItems(_)));
        assert_eq!(chat.messages.len(), 2);
        assert!(matches!(&chat.messages[1], Message::Assistant(a,_) if a == "潮位 📈\n\n**今天 下午**"));
        chat.restore(&snapshot);
        chat.apply(&json!({"type":"retry"}));
        chat.apply(&json!({"type":"text","delta":"新答案"}));
        chat.apply(&json!({"type":"idle"}));
        assert_eq!(chat.messages.len(), 2);
        assert!(matches!(&chat.messages[1], Message::Assistant(a,_) if a == "新答案"));
        assert!(matches!(chat.reply, Reply::Settled) && chat.activity.is_empty());
    }

    #[test]
    fn annotation_code_examples_and_references_to_other_messages_are_literal() {
        let mut chat = Conversation::default();
        let question = "# Response annotations:\n<response-annotations>\n\
                        [{\"id\":\"first\",\"text\":\"quote\",\"annotation\":\"question\"}]\n\
                        </response-annotations>\n\n## My request:\n";
        let marker = r#":codex-annotation{index="1" id="first"}"#;
        let other = r#":codex-annotation{index="1" id="other"}"#;
        let reply = format!("{marker} Reply\n\n`{marker}`\n\n```text\n{marker}\n```\n\n{other}");
        chat.apply(&json!({"type":"user","text":question}));
        chat.apply(&json!({"type":"assistant","text":reply}));
        assert!(matches!(&chat.messages[0], Message::User(u) if u.text.is_empty() && u.annotations.len() == 1));
        let Message::Assistant(answer, _) = &chat.messages[1] else {
            panic!()
        };
        assert_eq!(answer.matches(marker).count(), 2);
        assert!(answer.starts_with("**批注 1**") && answer.contains(other));
    }

    #[test]
    fn unrelated_text_and_incomplete_envelopes_display_verbatim() {
        let mut chat = Conversation::default();
        for body in [
            r#"[{"text":"example","annotation":"example"}]"#,
            "# Response annotations:\n<response-annotations>bad data</response-annotations>",
            "example: <response-annotations>[]</response-annotations>",
        ] {
            chat.apply(&json!({"type":"user","text":body}));
            assert!(
                matches!(chat.messages.last(),Some(Message::User(s)) if s.text==body && s.annotations.is_empty())
            );
        }
        let reply = ":codex-annotation{index=\"1\"} example";
        chat.apply(&json!({"type":"assistant","text":reply}));
        assert!(matches!(chat.messages.last(),Some(Message::Assistant(a,_)) if a==reply));
    }

    #[test]
    fn one_reply_can_span_multiple_provider_items_and_markdown_fences() {
        let mut chat = Conversation::default();
        chat.apply(&json!({"type":"user","text":"说明架构"}));
        chat.apply(&json!({"type":"model_call"}));
        for delta in ["**结果", "如下**\n\n", "```d2\na ->", " b\n```"] {
            chat.apply(&json!({"type":"text","delta":delta}));
            chat.apply(&json!({"type":"block_end"}));
            chat.apply(&json!({"type":"block_end"}));
            assert_eq!(chat.messages.len(), 2);
            assert_eq!(chat.settled_len(), 1, "the provider can still retry this reply");
        }
        chat.apply(&json!({"type":"turn_end","status":"replied"}));
        assert_eq!(chat.settled_len(), 2);
        let Message::Assistant(answer, parts) = &chat.messages[1] else {
            panic!()
        };
        assert_eq!(answer, "**结果如下**\n\n```d2\na -> b\n```");
        assert!(matches!(parts.last(), Some(Part::Drawing(_))));
    }

    #[test]
    fn a_retry_discards_only_the_uncommitted_reply_even_after_a_block_boundary() {
        for failure in [
            json!({"type":"retry"}),
            json!({"type":"transport_fallback"}),
            json!({"type":"turn_end","status":"error"}),
            json!({"type":"turn_end","status":"stopped_usage_limit"}),
        ] {
            let mut chat = Conversation::default();
            chat.apply(&json!({"type":"assistant","text":"已保存"}));
            chat.apply(&json!({"type":"tool_start","name":"bash","args":{}}));
            chat.apply(&json!({"type":"tool_end","name":"bash","ok":true}));
            chat.apply(&json!({"type":"model_call"}));
            chat.apply(&json!({"type":"text","delta":"丢弃的第一段"}));
            chat.apply(&json!({"type":"block_end"}));
            chat.apply(&json!({"type":"text","delta":"未提交的第二段"}));
            chat.apply(&json!({"type":"block_end"}));
            chat.apply(&failure);
            assert!(matches!(chat.messages.as_slice(),[Message::Assistant(a,_), Message::Tools(_)] if a=="已保存"));
            chat.apply(&json!({"type":"text","delta":"保留中断前的内容"}));
            chat.apply(&json!({"type":"block_end"}));
            chat.apply(&json!({"type":"turn_end","status":"interrupted","kept":true}));
            assert_eq!(chat.settled_len(), 3);
        }
    }

    #[test]
    fn live_and_replayed_drawings_match() {
        let mut chat = Conversation::default();
        chat.apply(&json!({"type":"user","text":"画一下架构"}));
        chat.apply(&json!({"type":"text","delta":"```d2\na ->"}));
        chat.apply(&json!({"type":"text","delta":" b\n```"}));
        assert!(matches!(&chat.messages[1],Message::Assistant(_,parts) if parts.is_empty()));
        chat.apply(&json!({"type":"block_end"}));
        assert!(matches!(&chat.messages[1],Message::Assistant(_,parts) if matches!(parts[0],Part::Drawing(_))));
        chat.restore(&json!({"state":{"busy":false},"history":[{"type":"assistant","text":"```d2\na -> b\n```"}]}));
        assert!(matches!(&chat.messages[..],[Message::Assistant(_,parts)] if matches!(parts[0],Part::Drawing(_))));
        assert!(!chat.busy());
    }
    #[test]
    fn group_consecutive_tools_in_both_event_stream_and_history() {
        let mut chat = Conversation::default();
        for title in ["核对工作目录", "检查项目索引", "检查项目索引"] {
            chat.apply(&json!({"type":"tool_start","name":"bash","args":{"description":title}}));
            chat.apply(&json!({"type":"tool_end","name":"bash","ok":true,"output":"OK"}));
        }
        assert_eq!(chat.messages.len(), 1, "one paragraph, not three disclosures");
        chat.apply(&json!({"type":"text","delta":"先看这里"}));
        chat.apply(&json!({"type":"tool_start","name":"bash","args":{"description":"检查改动"}}));
        assert_eq!(chat.messages.len(), 3, "preserve assistant text between operations");
        chat.restore(&json!({"history":[
            {"type":"tool","name":"bash","args":{"description":"读取文件"},"done":true,"ok":true},
            {"type":"tool","name":"bash","args":{"description":"检查文件"},"done":true,"ok":false},
            {"type":"user","text":"换个位置"},
            {"type":"tool","name":"bash","args":{},"done":false,"status":"stopped"}
        ]}));
        assert_eq!(chat.messages.len(), 3, "never merge across user corrections");
    }

    #[test]
    fn user_input_and_tool_output_are_not_automatically_executed() {
        let mut chat = Conversation::default();
        chat.apply(&json!({"type":"user","text":"```d2\na -> b\n```"}));
        chat.apply(&json!({"type":"tool_start","name":"bash","args":{"description":"检查文件"}}));
        chat.apply(&json!({"type":"tool_end","output":"```d2\nx -> y\n```"}));
        chat.apply(&json!({"type":"idle","state":{"busy":false}}));
        assert!(matches!(&chat.messages[..], [Message::User(_), Message::Tools(_)]));
        assert!(!chat.busy());
    }

    #[test]
    fn queued_user_event_decrements_queue_and_stopping_or_deleted_updates_state() {
        let mut chat = Conversation::default();
        chat.apply(&json!({
            "type": "queue_changed",
            "state": {
                "busy": true,
                "queued_messages": [
                    {"id": "q1", "mode": "queue"},
                    {"id": "q2", "mode": "queue"}
                ]
            }
        }));
        // Even without an attached state snapshot, queue_id removes the delivered item.
        chat.apply(&json!({"type": "user", "text": "first queued", "queue_id": "q1"}));
        assert_eq!(rows(&chat.state["queued_messages"]).len(), 1);
        assert_eq!(chat.state["queued_messages"][0]["id"], "q2");
        // When state is included by the backend, it replaces the queue cleanly.
        chat.apply(&json!({
            "type": "user",
            "text": "second queued",
            "queue_id": "q2",
            "state": {"busy": true, "queued_messages": []}
        }));
        assert!(rows(&chat.state["queued_messages"]).is_empty());

        chat.apply(&json!({"type": "stopping"}));
        assert_eq!(chat.state["stopping"], true);
        assert_eq!(chat.activity, "正在停止");

        chat.apply(&json!({"type": "deleted"}));
        assert!(!chat.busy());
        assert_eq!(chat.state["stopping"], false);
        assert!(matches!(chat.messages.last(), Some(Message::Note(n)) if n.contains("删除")));
    }
}
