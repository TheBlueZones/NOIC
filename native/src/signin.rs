//! ChatGPT browser sign-in. Credentials stay in the local service and never enter this UI.
use super::*;
use crate::bridge::Login;

use std::time::Duration;

const CHECK_INTERVAL: Duration = Duration::from_millis(1500);

pub(super) fn hint(method: &str) -> &'static str {
    match method {
        "" | "chatgpt" => LOGIN_HINT,
        "openai" => "当前连接需要 OpenAI API 密钥。请在终端配置后刷新。",
        "anthropic" => "当前连接需要 Anthropic API 密钥。请在终端配置后刷新。",
        "copilot" => "请在终端登录 GitHub Copilot，然后刷新。",
        "google" => "请在终端运行 gcloud auth application-default login，然后刷新。",
        _ => "请检查当前连接的配置和密钥，完成后刷新。草稿会保留。",
    }
}

fn official_link(value: &str) -> bool {
    use reqwest::Url;
    let Ok(link) = Url::parse(value) else { return false };
    if link.scheme() != "https"
        || link.host_str() != Some("auth.openai.com")
        || link.port().is_some()
        || !link.username().is_empty()
        || link.password().is_some()
        || link.fragment().is_some()
        || link.path() != "/api/accounts/authorize"
    {
        return false;
    }
    let mut redirects = link.query_pairs().filter(|(name, _)| name == "redirect_uri");
    let Some((_, target)) = redirects.next() else {
        return false;
    };
    let Ok(callback) = Url::parse(&target) else {
        return false;
    };
    redirects.next().is_none()
        && callback.scheme() == "http"
        && callback.host_str() == Some("127.0.0.1")
        && callback.port().is_some_and(|p| p > 0)
        && callback.username().is_empty()
        && callback.password().is_none()
        && callback.query().is_none()
        && callback.fragment().is_none()
        && callback.path() == "/auth/callback"
}

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Starting,
    Waiting,
    Cancelling,
    Complete,
    Cancelled,
    Failed(&'static str),
}

#[derive(Default)]
pub(super) struct SignIn {
    open: bool,
    phase: Phase,
    request: Option<Login>,
    attempt: Option<u64>,
    link: Option<String>,
    next: Option<Instant>,
    failures: u8,
}

impl SignIn {
    pub(super) fn busy(&self) -> bool {
        self.request.is_some() || self.attempt.is_some()
    }

    fn finish(&mut self, phase: Phase) {
        *self = Self {
            phase,
            open: self.open,
            ..Default::default()
        };
    }

    fn open_browser(&self, ctx: &Context) {
        if self.open
            && let Some(link) = self.link.as_ref()
        {
            ctx.open_url(egui::OpenUrl::new_tab(link));
        }
    }
}

impl App {
    pub(super) fn begin_signin(&mut self) {
        if self.preferences.picker.busy() {
            self.error = "正在切换默认连接，请稍后再登录。".into();
            return;
        }
        self.preferences.open = false;
        self.signin.open = true;
        if self.signin.request.is_some() || self.signin.attempt.is_some() {
            return;
        }
        self.signin.finish(Phase::Starting);
        self.request_signin(Login::Start);
    }

    fn request_signin(&mut self, op: Login) {
        if self.dispatch(Action::SignIn(op)) {
            self.signin.request = Some(op);
        }
    }

    fn cancel_signin(&mut self) {
        if let Some(attempt) = self.signin.attempt {
            self.signin.phase = Phase::Cancelling;
            self.signin.link = None;
            self.request_signin(Login::Cancel(attempt));
        }
    }

    pub(super) fn signin_reply(&mut self, ctx: &Context, op: Login, reply: crate::api::Reply) {
        let flow = &mut self.signin;
        if flow.request != Some(op) {
            return;
        }
        flow.request = None;
        let Ok(data) = reply else {
            if matches!(op, Login::Cancel(_)) {
                // The callback can finish first. Re-read the same attempt before reporting an error.
                self.request_signin(Login::Status);
                return;
            }
            flow.failures += 1;
            if op == Login::Status && flow.failures <= 2 {
                flow.next = Some(Instant::now() + CHECK_INTERVAL);
            } else {
                flow.finish(Phase::Failed("未能确认登录状态，请检查本机服务后重试。"));
            }
            return;
        };
        flow.failures = 0;
        let status = &data["signin"];
        let attempt = status["attempt"].as_u64();
        if status["service"] != "chatgpt" || attempt.is_none() || (op != Login::Start && flow.attempt != attempt) {
            flow.finish(Phase::Failed("登录状态已改变，请重新开始。"));
            return;
        }
        match text(&status["phase"]) {
            "pending" | "cancelling" => {
                flow.attempt = attempt;
                flow.next = Some(Instant::now() + CHECK_INTERVAL);
                if status["phase"] == "cancelling" {
                    flow.phase = Phase::Cancelling;
                    flow.link = None;
                    return;
                }
                flow.phase = Phase::Waiting;
                if op == Login::Start
                    && let Some(url) = status["url"].as_str()
                {
                    if !official_link(url) {
                        flow.finish(Phase::Failed(
                            "登录地址不是官方的浏览器授权页。自定义地址请使用终端登录。",
                        ));
                        return;
                    }
                    flow.link = Some(url.into());
                    flow.open_browser(ctx);
                }
            }
            "done" => {
                flow.finish(Phase::Complete);
                self.dispatch(Action::RefreshDefaults);
            }
            "cancelled" => flow.finish(Phase::Cancelled),
            _ => flow.finish(Phase::Failed(match text(&status["error_code"]) {
                "timeout" => "登录已超时，请重新打开浏览器登录。",
                "different_account" => "账号不同，请使用原账号，或在终端运行 noic login --new-account。",
                _ => "未能完成登录，请检查网络或在浏览器中重新授权。",
            })),
        }
    }

    pub(super) fn signin_button(&mut self, ui: &mut Ui) {
        if !matches!(text(&self.home["login_method"]), "" | "chatgpt") {
            if ui.button("连接帮助").clicked() {
                self.error = LOGIN_HINT.into();
            }
            return;
        }
        let active = self.signin.attempt.is_some() || self.signin.request.is_some();
        let title = if active {
            "查看登录进度"
        } else {
            "使用 ChatGPT 登录"
        };
        let button = Button::new(RichText::new(title).size(13.))
            .fill(self.palette.tint)
            .corner_radius(7)
            .min_size(vec2(0., 29.));
        if ui
            .add_enabled(!self.disconnected, button)
            .on_hover_text("在系统浏览器里完成授权")
            .clicked()
        {
            self.begin_signin();
        }
    }

    pub(super) fn signin_panel(&mut self, ctx: &Context) {
        let Some(state) = self.signin.next.filter(|_| self.signin.request.is_none()) else {
            self.signin_sheet(ctx);
            return;
        };
        if state <= Instant::now() {
            self.request_signin(Login::Status);
        } else {
            ctx.request_repaint_after(state.saturating_duration_since(Instant::now()));
        }
        self.signin_sheet(ctx);
    }

    fn signin_sheet(&mut self, ctx: &Context) {
        if !self.signin.open {
            return;
        }
        let mut leave = false;
        let close = ripple::dialog(ctx, "external", "ChatGPT 登录", 429., |ui| match self.signin.phase {
            Phase::Idle => (),
            Phase::Starting | Phase::Cancelling => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if self.signin.phase == Phase::Starting {
                        "正在准备登录…"
                    } else {
                        "正在取消登录…"
                    });
                });
            }
            Phase::Waiting => {
                ui.label("请在浏览器中完成登录");
                ui.weak("登录后会自动刷新。关闭此提示不会中断登录，也不会发送草稿。");
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    if self.signin.link.is_some() {
                        if ripple::primary(ui, "再次打开浏览器", true) {
                            self.signin.open_browser(ctx);
                        }
                    } else if ui.button("获取登录链接").clicked() {
                        self.request_signin(Login::Start);
                    }
                    if ui.button("取消登录").clicked() {
                        self.cancel_signin();
                    }
                });
            }
            Phase::Complete => {
                ui.label("已登录 ChatGPT");
                ui.weak("草稿已保留。登录不会更改现有会话的模型或连接。");
                ui.add_space(12.);
                leave = ripple::primary(ui, "返回对话", true);
            }
            Phase::Cancelled | Phase::Failed(_) => {
                if let Phase::Failed(message) = self.signin.phase {
                    ui.label(message);
                } else {
                    ui.label("已取消登录，草稿仍在。");
                }
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    if ripple::primary(ui, "重新登录", !self.disconnected) {
                        self.begin_signin();
                    }
                    login_command(ui, "chatgpt");
                });
            }
        });
        if close || leave {
            self.signin.open = false;
            self.focus_chat();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_app;
    use super::*;

    const LINK: &str = concat!(
        "https://auth.openai.com/api/accounts/authorize?",
        "redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback"
    );

    #[test]
    fn only_the_official_host_with_the_local_callback_can_launch_a_browser() {
        assert!(official_link(LINK));
        for other in [
            LINK.replace("https:", "http:"),
            LINK.replace("auth.openai.com", "not-the-provider.invalid"),
            LINK.replace("auth.openai.com", "auth.openai.com:9443"),
            LINK.replace("accounts/authorize", "other"),
            LINK.replace("127.0.0.1", "not-loopback.invalid"),
            LINK.replace("1455", "invalid"),
            format!("{LINK}&redirect_uri=other"),
            format!("{LINK}#fragment"),
            "file:///tmp/example".to_owned(),
        ] {
            assert!(!official_link(&other));
        }
    }

    fn receive(ctx: &Context, app: &mut App, tx: &crate::bridge::TestUpdates, op: Login, value: Value) -> usize {
        tx.send((u64::MAX, Update::SignIn(op, Ok(json!({"signin":value})))))
            .unwrap();
        let out = ctx.run(egui::RawInput::default(), |ctx| app.updates(ctx));
        out.platform_output
            .commands
            .iter()
            .filter(|item| matches!(item, egui::OutputCommand::OpenUrl(_)))
            .count()
    }

    fn pending() -> Value {
        json!({"service":"chatgpt","attempt":1,"phase":"pending","url":LINK})
    }

    #[test]
    fn opens_once_only_on_an_explicit_start_and_never_submits_a_draft_after_signin() {
        let ctx = Context::default();
        let (mut app, requests, tx, _dir) = test_app(&ctx);
        app.home = json!({"ready":false});
        app.draft.text = "not sent".into();
        assert_eq!(receive(&ctx, &mut app, &tx, Login::Start, pending()), 0);
        app.begin_signin();
        app.begin_signin();
        assert!(matches!(requests.try_recv(), Ok((_, Action::SignIn(Login::Start)))));
        assert!(requests.try_recv().is_err());
        assert_eq!(receive(&ctx, &mut app, &tx, Login::Start, pending()), 1);
        assert_eq!(receive(&ctx, &mut app, &tx, Login::Start, pending()), 0);
        app.signin.request = Some(Login::Status);
        let done = json!({"service":"chatgpt","attempt":1,"phase":"done"});
        assert_eq!(receive(&ctx, &mut app, &tx, Login::Status, done), 0);
        assert!(matches!(requests.try_recv(), Ok((_, Action::RefreshDefaults))));
        assert!(requests.try_recv().is_err() && app.pending.is_none());
        assert!(app.signin.link.is_none());
        tx.send((0, Update::Overview(json!({"ready":true})))).unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.text, "not sent");
        assert!(app.home["ready"] == true);
    }

    #[test]
    fn dismissed_sheet_and_replaced_attempt_cannot_launch_or_cancel_a_different_login() {
        let ctx = Context::default();
        let (mut app, requests, tx, _dir) = test_app(&ctx);
        app.begin_signin();
        app.signin.open = false;
        assert!(requests.try_recv().is_ok());
        assert_eq!(receive(&ctx, &mut app, &tx, Login::Start, pending()), 0);
        assert!(!app.signin.open);
        app.signin.request = Some(Login::Status);
        let other = json!({"service":"chatgpt","attempt":2,"phase":"pending","url":LINK});
        assert_eq!(receive(&ctx, &mut app, &tx, Login::Status, other), 0);
        assert!(app.signin.attempt.is_none() && app.signin.link.is_none());
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn when_browser_completion_beats_cancel_recheck_before_reporting_failure() {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = test_app(&ctx);
        app.begin_signin();
        assert!(rx.try_recv().is_ok());
        receive(&ctx, &mut app, &tx, Login::Start, pending());
        app.cancel_signin();
        assert!(rx.try_recv().is_ok());
        app.signin_reply(&ctx, Login::Cancel(1), Err("conflict".into()));
        assert!(matches!(rx.try_recv(), Ok((_, Action::SignIn(Login::Status)))));
        let done = json!({"service":"chatgpt","attempt":1,"phase":"done"});
        receive(&ctx, &mut app, &tx, Login::Status, done);
        assert!(matches!(rx.try_recv(), Ok((_, Action::RefreshDefaults))));
        assert!(app.signin.phase == Phase::Complete);
    }

    #[test]
    fn clicking_cancel_waits_for_the_service_before_a_new_attempt_is_allowed() {
        let ctx = Context::default();
        let (mut app, requests, tx, _dir) = test_app(&ctx);
        app.begin_signin();
        assert!(requests.try_recv().is_ok());
        receive(&ctx, &mut app, &tx, Login::Start, pending());
        app.cancel_signin();
        assert!(matches!(requests.try_recv(), Ok((_, Action::SignIn(Login::Cancel(1))))));
        let cancelling = json!({"service":"chatgpt","attempt":1,"phase":"cancelling"});
        receive(&ctx, &mut app, &tx, Login::Cancel(1), cancelling);
        app.begin_signin();
        assert!(requests.try_recv().is_err() && app.signin.link.is_none());
        app.signin.request = Some(Login::Status);
        let closed = json!({"service":"chatgpt","attempt":1,"phase":"cancelled"});
        receive(&ctx, &mut app, &tx, Login::Status, closed);
        app.begin_signin();
        assert!(matches!(requests.try_recv(), Ok((_, Action::SignIn(Login::Start)))));
    }
}
