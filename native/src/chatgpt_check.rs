//! An explicit, one-question check of the new-conversation default, independent of the open draft.
use super::*;
use crate::api::Reply;
use std::time::Duration;

#[derive(Default)]
pub(super) enum Check {
    #[default]
    Idle,
    Confirm(Value),
    Waiting(Value, Instant),
    Done(Value, String),
}

fn proposal(home: &Value) -> Option<&Value> {
    let offer = &home["chatgpt_check"];
    (home["ready"] == true
        && home["login_method"] == "chatgpt"
        && offer["question"] == "请只回复 OK。"
        && !text(&offer["id"]).is_empty()
        && !text(&offer["model"]).is_empty()
        && offer["model"] == home["model"])
        .then_some(offer)
}

fn outcome(reply: Reply) -> String {
    let Ok(data) = reply else {
        return "未能取得验证结果，请刷新连接状态。".into();
    };
    let status = text(&data["status"]);
    if let ("ok", Some(ms)) = (status, data["elapsed_ms"].as_u64()) {
        return format!("已收到 OK · {:.2} 秒", ms as f64 / 1000.);
    }
    match status {
        "unauthorized" => "登录已失效，请重新登录 ChatGPT。",
        "forbidden" => "当前账号无权访问，请检查订阅和模型权限。",
        "refresh" => "登录刷新失败，请检查网络后重试。",
        "unavailable" | "changed" => "登录或默认连接已变更，请刷新连接状态。",
        "limit" => "已达到使用限制，请稍后重试或检查额度。",
        "model" => "该模型暂不可用，请检查默认模型。",
        "timeout" => "等待回复超时，请稍后重试。",
        "network" => "无法连接到 ChatGPT，请检查网络。",
        "busy" => "已有验证在进行，请稍后重试。",
        "cooldown" => "刚刚已验证过，请稍等几秒再试。",
        "unexpected" => "没有收到完整的 OK 回复，请稍后重试。",
        "service" => "ChatGPT 服务暂不可用，请稍后重试。",
        _ => "暂时无法验证，请检查登录与网络。",
    }
    .into()
}

impl Check {
    pub(super) fn busy(&self) -> bool {
        matches!(self, Self::Waiting(..))
    }

    pub(super) fn cancel(&mut self) {
        if matches!(self, Self::Confirm(_)) {
            *self = Self::Idle;
        }
    }

    pub(super) fn sync(&mut self, home: &Value) {
        let previous = match self {
            Self::Idle => return,
            Self::Confirm(p) | Self::Waiting(p, _) | Self::Done(p, _) => p,
        };
        if Some(&*previous) != proposal(home) {
            *self = Self::Idle;
        }
    }

    pub(super) fn finish(&mut self, offer: &Value, result: Reply) {
        if matches!(self, Self::Waiting(p, _) if p == offer) {
            *self = Self::Done(offer.clone(), outcome(result));
        }
    }

    pub(super) fn controls(&mut self, ui: &mut Ui, home: &Value, enabled: bool) -> Option<Value> {
        self.sync(home);
        let offer = proposal(home)?;
        match self {
            Self::Confirm(_) => {
                if ui.button("取消").clicked() {
                    *self = Self::Idle;
                } else if ripple::primary(ui, "发送一次", enabled) {
                    *self = Self::Waiting(offer.clone(), Instant::now());
                    return Some(offer.clone());
                }
            }
            Self::Waiting(_, started) => {
                ui.label(format!("等待 ChatGPT 回复 · {} 秒", started.elapsed().as_secs()));
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
            _ => {
                if ui.add_enabled(enabled, Button::new("验证 ChatGPT 回复…")).clicked() {
                    *self = Self::Confirm(offer.clone());
                }
            }
        }
        None
    }

    pub(super) fn message(&self, ui: &mut Ui) {
        match self {
            Self::Confirm(offer) => {
                ui.label(format!("仅向 {} 发送「请只回复 OK。」", text(&offer["model"])));
                ui.weak("会使用 ChatGPT 额度。不附带对话、项目文件或工具。");
            }
            Self::Done(_, message) => {
                ui.label(message);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chatgpt_check_uses_only_recognized_fields_and_requires_a_complete_result() {
        for result in [
            Err("private".into()),
            Ok(json!({"status":"ok"})),
            Ok(json!({"status":"private"})),
            Ok(json!({"status":"unauthorized","error":"private"})),
        ] {
            let message = outcome(result);
            assert!(!message.contains("private") && !message.contains("已收到 OK"));
        }
        assert!(outcome(Ok(json!({"status":"limit"}))).contains("额度"));
    }
}
