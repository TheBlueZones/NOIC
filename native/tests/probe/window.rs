//! Opt-in visual regression probe. Not part of the normal or packaged binary.
#[path = "baseline.rs"]
mod baseline;
#[cfg(target_os = "macos")]
#[path = "mac_accessibility.rs"]
mod mac_accessibility;
#[cfg(target_os = "macos")]
#[path = "mac_input.rs"]
mod mac_input;
#[path = "ripple.rs"]
mod ripple;
mod tour;
use super::*;
use std::time::Duration;

#[derive(Default)]
pub struct Probe {
    pub(super) tour: tour::Tour,
    pub(super) settings: Value,
    step: u8,
    #[cfg(target_os = "macos")]
    accessibility: mac_accessibility::Stage,
    waiting: bool,
    answered_peer: bool,
    checkpoint: Option<(u8, bool, bool, bool, bool)>,
}

impl App {
    pub(super) fn probe(&mut self, ctx: &egui::Context) {
        if std::env::var_os("NOIC_CLIENT_BASELINE").is_some() {
            return self.baseline(ctx);
        }
        let Ok(dir) = std::env::var("NOIC_WINDOW_TEST") else {
            return;
        };
        #[cfg(target_os = "macos")]
        self.probe.accessibility.check_status(&dir);
        ctx.request_repaint_after(Duration::from_millis(100));
        let checkpoint = (
            self.probe.step,
            self.probe.waiting,
            self.loading,
            self.pending.is_some(),
            self.chat.busy(),
        );
        if self.probe.checkpoint != Some(checkpoint) {
            self.probe.checkpoint = Some(checkpoint);
            let (step, capture, loading, posting, busy) = checkpoint;
            let panel = if std::env::var_os("NOIC_CARD_TEST").is_some() {
                "card"
            } else {
                "window"
            };
            eprintln!("NOIC {panel} step {step} capture={capture} loading={loading} posting={posting} busy={busy}");
        }
        assert!(self.error.is_empty(), "unexpected UI error: {}", self.error);
        if self.loading || self.pending.is_some() || (self.chat.busy() && !self.probe.tour.preview_busy) {
            return;
        }
        if std::env::var_os("NOIC_CARD_TEST").is_some() {
            return self.ripple_probe(ctx, &dir);
        }
        #[cfg(target_os = "macos")]
        if self.probe.step == 0
            && std::env::var_os("NOIC_APPKIT_CONTROLS").is_some()
            && !self.probe.accessibility.complete(&dir)
        {
            return;
        }
        if self.probe.step == 0 {
            if std::env::var_os("NOIC_UI_TOUR").is_none() {
                self.projects.rename("", "绘图项目").unwrap();
                self.new_chat("绘图项目".into());
            }
            self.bridge.go(Action::Settings);
            self.probe.step = 1;
            return;
        }
        if self.probe.settings.is_null() {
            return;
        }
        // Fail before any model request unless the fresh profile points at the scripted loopback service.
        let fake = std::env::var("NOIC_WINDOW_FAKE").expect("run tests/window.py");
        assert!(
            fake.strip_prefix("http://127.0.0.1:")
                .and_then(|p| p.parse::<u16>().ok())
                .is_some()
        );
        assert_eq!(self.probe.settings["api_base"], fake);
        if std::env::var_os("NOIC_UI_TOUR").is_some() {
            return self.tour(ctx, &dir);
        }
        #[cfg(target_os = "macos")]
        if self.probe.step == 1
            && std::env::var_os("NOIC_APPKIT_CONTROLS").is_some()
            && !self.probe.tour.text_input.done()
        {
            assert!(self.chat.state.is_null() && self.chat.messages.is_empty());
            if !ctx.memory(|m| m.has_focus(egui::Id::new("input-message"))) {
                self.focus_chat();
                return;
            }
            if self.probe.tour.text_input.advance(&self.draft.text) {
                self.draft.text.clear();
                self.reset_draft_history();
                self.local.flush(&self.draft.text);
                std::fs::write(std::path::Path::new(&dir).join("appkit-text"), b"ok").unwrap();
            }
            return;
        }
        let drawing = self.chat.messages.iter().find_map(|m| match m {
            Message::Assistant(_, parts) => parts.iter().find_map(|p| match p {
                Part::Drawing(d) => Some(d),
                _ => None,
            }),
            _ => None,
        });
        if self.probe.step == 2 && !drawing.is_some_and(|d| self.drawings.ready(d)) {
            return;
        }
        #[cfg(target_os = "macos")]
        if self.probe.step == 2 && std::env::var_os("NOIC_APPKIT_CONTROLS").is_some() {
            if !self.probe.accessibility.check_quote(&dir) {
                return;
            }
            assert!(self.draft.replies.is_empty() && self.draft.text.is_empty());
        }
        if self.probe.step == 2 && std::env::var_os("NOIC_WINDOW_PEER").is_some() {
            let signal = std::path::Path::new(&dir).join("peer-session");
            if !signal.exists() {
                std::fs::write(signal, text(&self.chat.state["id"])).unwrap();
            }
            let received = self
                .chat
                .messages
                .iter()
                .any(|m| matches!(m, Message::User(s) if s.text == "from terminal"));
            let replies = self
                .chat
                .messages
                .iter()
                .filter(|m| matches!(m, Message::Assistant(s, _) if s == "terminal result"))
                .count();
            if !received || replies == 0 {
                return;
            }
            assert_eq!(replies, 1);
            if !self.probe.answered_peer {
                self.probe.answered_peer = true;
                self.draft.text = "from desktop".into();
                self.send(Submit::Steer);
                return;
            }
            if !self
                .chat
                .messages
                .iter()
                .any(|m| matches!(m, Message::Assistant(s, _) if s == "desktop result"))
            {
                return;
            }
        }
        if self.probe.step == 3 && !self.cards.preview_ready(&self.drawings, self.dark) {
            return;
        }
        if matches!(self.probe.step, 4 | 5) {
            if matches!(self.archive.list, List::Loading | List::Idle) {
                return;
            }
            let id = text(&self.chat.state["id"]).to_owned();
            let archived = self.probe.step == 4;
            assert_eq!(self.chat.state["archived"], archived);
            assert_eq!(self.archive.items().iter().any(|row| row["id"] == id), archived);
            if archived {
                self.archive.list = List::Loading;
                self.bridge
                    .go(Action::Session("flag", json!({"name":"archived","on":false})));
                self.bridge.go(Action::Archived);
            } else {
                self.navigate(Action::Open(id));
            }
            self.probe.step += 1;
            return;
        }
        if self.probe.step == 6 {
            if drawing.is_some_and(|d| self.drawings.ready(d)) {
                assert_eq!(
                    self.chat
                        .messages
                        .iter()
                        .filter(|m| matches!(m, Message::User(_)))
                        .count(),
                    if self.probe.answered_peer { 3 } else { 1 }
                );
                assert_eq!(self.group, "绘图项目");
                assert_eq!(self.chat.state["project"], Value::Null);
                self.workbench.open(&mut self.bridge);
                self.probe.step = 7;
            }
            return;
        }
        if matches!(self.probe.step, 7 | 9 | 10 | 11) {
            if self
                .workbench
                .probe_panel(self.probe.step, std::path::Path::new(&dir), &mut self.bridge)
            {
                self.probe.step += 1;
            }
            return;
        }
        if !self.probe.waiting {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            self.probe.waiting = true;
            return;
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let Some(image) = image else { return };
        let file = match self.probe.step {
            1 => "home.png",
            2 => "chat.png",
            3 => "studio.png",
            8 => "editor.png",
            12 => "git.png",
            13 => "confirm.png",
            _ => unreachable!(),
        };
        crate::drawings::save_png(&image, &std::path::Path::new(&dir).join(file)).unwrap();
        match self.probe.step {
            1 => {
                self.draft.replies.push(("应用".into(), "NOIC".into()));
                self.draft.replies.push(("服务".into(), "本地绘图".into()));
                self.draft.text = "画一张 NOIC 调用本地绘图服务的时序图。".into();
                self.send(Submit::Steer);
            }
            2 => {
                self.cards.open_studio(2);
            }
            8 | 12 => {
                assert!(
                    self.workbench
                        .probe_panel(self.probe.step, std::path::Path::new(&dir), &mut self.bridge)
                );
            }
            13 => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            _ => {
                assert!(self.cards.leave());
                self.bridge
                    .go(Action::Session("flag", json!({"name":"archived","on":true})));
                self.bridge.go(Action::Archived);
            }
        }
        self.probe.step += 1;
        self.probe.waiting = false;
    }
}
