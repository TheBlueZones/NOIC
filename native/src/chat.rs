use crate::diagram::{self, Part};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Conversation {
    pub state: Value,
    pub messages: Vec<Message>,
    pub activity: String,
    streaming: bool,
}

pub enum Message {
    User(String),
    Assistant(String, Vec<Part>),
    Tool { title: String, output: String },
    Note(String),
}

impl Conversation {
    pub fn busy(&self) -> bool {
        self.state["busy"] == true || self.state["elsewhere"] == true
    }

    pub fn restore(&mut self, snapshot: &Value) {
        *self = Self::default();
        for item in rows(&snapshot["history"]) {
            self.apply(item);
        }
        self.state = snapshot["state"].clone();
        self.activity.clear();
    }

    pub fn apply(&mut self, event: &Value) {
        let kind = text(&event["type"]);
        if self.streaming
            && matches!(
                kind,
                "block_end" | "turn_end" | "tool_start" | "idle" | "model_call" | "user"
            )
        {
            if let Some(Message::Assistant(body, parts)) = self.messages.last_mut() {
                *parts = diagram::split(body);
            }
            self.streaming = false;
        }
        if event["state"].is_object() {
            self.state = event["state"].clone()
        }
        let body = text(&event["text"]);
        match kind {
            "external" => self.restore(event),
            "user" => self.messages.push(Message::User(body.into())),
            "assistant" => self
                .messages
                .push(Message::Assistant(body.into(), diagram::split(body))),
            "model_call" => {
                self.state["busy"] = json!(true);
                self.activity = "正在思考".into()
            }
            "text" => {
                if !self.streaming {
                    self.messages.push(Message::Assistant(String::new(), Vec::new()));
                }
                self.streaming = true;
                if let Some(Message::Assistant(buf, _)) = self.messages.last_mut() {
                    buf.push_str(text(&event["delta"]));
                }
                self.activity = "正在回复".into();
            }
            "tool" | "tool_start" => {
                let title = event["args"]["description"].as_str().unwrap_or(text(&event["name"]));
                self.messages.push(Message::Tool {
                    title: title.into(),
                    output: text(&event["output"]).into(),
                });
                self.activity = title.to_owned();
            }
            "tool_end" => {
                if let Some(Message::Tool { output, .. }) = self
                    .messages
                    .iter_mut()
                    .rev()
                    .find(|m| matches!(m, Message::Tool { .. }))
                {
                    *output = text(&event["output"]).into();
                }
                self.activity.clear();
            }
            "turn_end" if !text(&event["summary"]).is_empty() => {
                self.messages.push(Message::Note(text(&event["summary"]).into()));
            }
            "title" => self.state["title"] = event["title"].clone(),
            "retry" | "transport_fallback" => {
                if self.streaming {
                    self.messages.pop();
                    self.streaming = false;
                }
                self.activity = "正在重新连接模型".into();
            }
            "idle" => self.activity.clear(),
            "stopping" => self.activity = "正在停止".into(),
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
    fn user_input_and_tool_output_are_not_automatically_executed() {
        let mut chat = Conversation::default();
        chat.apply(&json!({"type":"user","text":"```d2\na -> b\n```"}));
        chat.apply(&json!({"type":"tool_start","name":"bash","args":{"description":"检查文件"}}));
        chat.apply(&json!({"type":"tool_end","output":"```d2\nx -> y\n```"}));
        chat.apply(&json!({"type":"idle","state":{"busy":false}}));
        assert!(matches!(&chat.messages[..], [Message::User(_), Message::Tool { .. }]));
        assert!(!chat.busy());
    }
}
