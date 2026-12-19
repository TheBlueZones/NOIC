//! A draft's explicit selection is only applied once the user submits it.
//! Route it through the same configuration endpoint as an open conversation.

use super::{Reply, Value, text};

pub enum Recipient {
    Session(String),
    New(NewSession),
}

pub struct NewSession {
    pub scope: String,
    pub picked: Option<FirstModel>,
}

impl NewSession {
    pub(super) fn apply(
        &self,
        state: &mut Value,
        configure: impl FnMut(&str, &str) -> Reply,
    ) -> Result<(), String> {
        if self.scope.is_empty() || state["models_scope"] != self.scope {
            return Err("默认连接已更改，请检查当前连接".into());
        }
        self.picked
            .as_ref()
            .map_or(Ok(()), |picked| picked.apply(state, configure))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstModel {
    pub scope: String,
    pub model: String,
    pub effort: Option<String>,
}

impl FirstModel {
    pub(super) fn apply(
        &self,
        state: &mut Value,
        mut configure: impl FnMut(&str, &str) -> Reply,
    ) -> Result<(), String> {
        if self.scope.is_empty() || state["models_scope"] != self.scope {
            return Err("连接已更改，请重新选择模型".into());
        }
        let id = text(&state["id"]).to_owned();
        for (key, choice) in [
            ("model", Some(self.model.as_str())),
            ("reasoning_effort", self.effort.as_deref()),
        ] {
            let Some(value) = choice else { continue };
            if state[key] == value {
                continue;
            }
            let updated = configure(key, value)?["state"].clone();
            if updated["id"] != id || updated[key] != value || updated["model"] != self.model {
                return Err("服务未确认所选模型或思考强度，请检查设置".into());
            }
            *state = updated;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn choice() -> FirstModel {
        FirstModel {
            scope: "local".into(),
            model: "blue".into(),
            effort: Some("low".into()),
        }
    }

    #[test]
    fn defaults_are_rechecked_even_if_no_explicit_model_was_selected() {
        let new = NewSession {
            scope: "visible".into(),
            picked: None,
        };
        let mut state = json!({"models_scope":"other"});
        assert!(new.apply(&mut state, |_, _| panic!("must not configure")).is_err());
        state["models_scope"] = json!("visible");
        new.apply(&mut state, |_, _| panic!("nothing was picked")).unwrap();
    }

    #[test]
    fn apply_model_first_and_recheck_the_new_effort_before_any_second_change() {
        let mut state = json!({"id":"1","models_scope":"local","model":"red","reasoning_effort":"low"});
        let mut writes = Vec::new();
        choice()
            .apply(&mut state, |key, value| {
                writes.push(format!("{key}={value}"));
                let effort = if key == "model" { "high" } else { value };
                Ok(json!({"state":{"id":"1","model":"blue","reasoning_effort":effort,"models_scope":"local"}}))
            })
            .unwrap();
        assert_eq!(writes, ["model=blue", "reasoning_effort=low"]);
        assert_eq!(state["reasoning_effort"], "low");
        choice().apply(&mut state, |_, _| panic!("already configured")).unwrap();
    }

    #[test]
    fn changed_connection_rejected_configuration_or_unconfirmed_model_must_stop_before_sending() {
        let mut state = json!({"id":"1","models_scope":"other","model":"red"});
        assert!(choice().apply(&mut state, |_, _| panic!("wrong connection")).is_err());
        state["models_scope"] = json!("local");
        for bad in [
            Ok(json!({"state":{"id":"1","model":"red"}})),
            Ok(json!({"state":{"id":"2","model":"blue"}})),
            Ok(Value::Null),
            Err("offline".into()),
        ] {
            assert!(choice().apply(&mut state, |_, _| bad.clone()).is_err());
            assert_eq!(state["model"], "red");
        }
    }
}
