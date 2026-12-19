//! Only a label, model and opaque scope cross the native switcher boundary.
use super::{Reply, Value, json};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
pub struct Connection {
    pub id: String,
    pub name: String,
    pub model: Option<String>,
    scope: String,
}

pub type Activation = Result<(), &'static str>;
const CHANGED: &str = "连接已更改，请核对后重新选择。";
const UNKNOWN: &str = "未能确认切换结果，请刷新连接状态。";

impl Connection {
    pub fn parse(row: &Value) -> Option<Self> {
        let entry = Self::deserialize(row).ok()?;
        (!entry.id.is_empty() && !entry.name.trim().is_empty() && !entry.scope.is_empty()).then_some(entry)
    }

    pub fn ready(&self) -> bool {
        self.model.as_ref().is_some_and(|name| !name.trim().is_empty())
    }

    fn request(&self) -> Value {
        json!({"operation":"activate", "id":self.id, "expected_choice":self})
    }

    fn verify(&self, receipt: &Reply, overview: &Reply) -> Activation {
        match receipt {
            Err(e) if e.starts_with("The saved connection changed") || e == "Connection not found." => Err(CHANGED),
            Err(e) if e.starts_with("Choose a default model") => Err("请先在网页版设置这个连接的默认模型。"),
            Ok(reply) if reply["ok"] == true && reply["id"] == self.id => {
                let data = overview.as_ref().map_err(|_| UNKNOWN)?;
                if data["connection"] == self.id
                    && crate::chat::rows(&data["connection_choices"])
                        .iter()
                        .any(|row| row["id"] == self.id && Self::parse(row).as_ref() == Some(self))
                {
                    Ok(())
                } else {
                    Err(CHANGED)
                }
            }
            _ => Err(UNKNOWN),
        }
    }
}

impl super::Worker {
    pub(super) fn activate(&mut self, choice: Connection) {
        // Read back the actual default, including after an interrupted acknowledgement. Only the matching
        // view may consume the overview, but the settings operation outlives navigation.
        let receipt = self.api.post("workbench/connection", &choice.request());
        let overview = self.overview();
        let outcome = choice.verify(&receipt, &overview);
        if let Ok(data) = overview {
            self.sink.send(super::Update::Overview(data));
        }
        self.sink.send_global(super::Update::Activated(choice.id, outcome));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_confirm_the_saved_choice_when_both_the_receipt_and_live_default_match() {
        let row = json!({"id":"a", "name":"Office", "model":"one", "scope":"one", "ignored":"not forwarded"});
        let choice = Connection::parse(&row).unwrap();
        assert!(choice.request()["expected_choice"].get("ignored").is_none());
        let receipt = Ok(json!({"ok":true,"id":"a"}));
        let home = Ok(json!({"connection":"a","connection_choices":[row]}));
        assert!(choice.verify(&receipt, &home).is_ok());
        assert_eq!(choice.verify(&Ok(json!({"ok":true,"id":"b"})), &home), Err(UNKNOWN));
        assert_eq!(
            choice.verify(&Err("Internal service detail".into()), &home),
            Err(UNKNOWN)
        );
        assert_eq!(choice.verify(&receipt, &Err("Offline".into())), Err(UNKNOWN));
        let replaced = Ok(json!({"connection":"a","connection_choices":[{"scope":"two","id":"a",
            "name":"Office","model":"one"}]}));
        assert_eq!(choice.verify(&receipt, &replaced), Err(CHANGED));
        assert_eq!(choice.verify(&receipt, &Ok(json!({"connection":"b"}))), Err(CHANGED));
    }
}
