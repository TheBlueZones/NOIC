//! A test-only handshake. The normal window and app bundle never read stdin or emit markers.
use super::*;
use std::io::{self, Write};

impl App {
    pub(super) fn baseline(&mut self, ctx: &egui::Context) {
        assert!(self.error.is_empty() && !self.disconnected, "benchmark client failed");
        let send = egui::Id::new("noic-test-send");
        match self.probe.step {
            0 if !self.loading && self.home["ready"] == true => {
                self.probe.step = 1;
                self.bridge.go(Action::Settings);
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let mut command = String::new();
                    if io::stdin().read_line(&mut command).is_ok() && command.trim() == "send" {
                        ctx.data_mut(|d| d.insert_temp(send, true));
                        ctx.request_repaint();
                    }
                });
                println!("NOIC_READY");
                io::stdout().flush().unwrap();
            }
            1 if !self.probe.settings.is_null() && ctx.data(|d| d.get_temp::<bool>(send)) == Some(true) => {
                let fake = std::env::var("NOIC_WINDOW_FAKE").expect("missing offline provider");
                assert!(
                    fake.strip_prefix("http://127.0.0.1:")
                        .and_then(|p| p.parse::<u16>().ok())
                        .is_some()
                );
                assert!(self.probe.settings["api_base"] == fake && self.chat.state.is_null());
                self.home["native_diagram_guide"] = false.into();
                self.draft.text = "NOIC check".into();
                self.probe.step = 2;
                self.send(Submit::Steer);
            }
            2 if self
                .chat
                .messages
                .iter()
                .any(|m| matches!(m, Message::Assistant(s, _) if s == "NOICBENCHOK")) =>
            {
                self.probe.step = 3;
                println!("NOICBENCHOK");
                io::stdout().flush().unwrap();
            }
            _ => {}
        }
        // SSE can beat the POST response. Measure the first reply immediately, but let the send
        // settle before closing so that the real unsaved-draft guard never intercepts the probe.
        if self.probe.step == 3 && self.pending.is_none() {
            self.probe.step = 4;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[test]
fn measured_reply_and_permission_to_close_are_separate() {
    fn step(ctx: &egui::Context, app: &mut App) -> bool {
        let out = ctx.run(Default::default(), |ctx| app.baseline(ctx));
        out.viewport_output
            .values()
            .any(|v| v.commands.iter().any(|cmd| matches!(cmd, egui::ViewportCommand::Close)))
    }

    for late_ack in [true, false] {
        let ctx = egui::Context::default();
        let (mut app, _requests, _updates, _dir) = crate::app::tests::test_app(&ctx);
        app.probe.step = 2;
        app.pending = late_ack.then(|| Pending::Message(Vec::new()));
        assert!(!step(&ctx, &mut app));
        app.chat.messages.push(Message::Assistant("NOICBENCHOK".into(), vec![]));
        assert_eq!(step(&ctx, &mut app), !late_ack);
        if late_ack {
            assert_eq!(app.probe.step, 3);
            assert!(!step(&ctx, &mut app));
            app.pending = None;
            assert!(step(&ctx, &mut app));
        }
    }
}
