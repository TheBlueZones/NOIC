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
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
    }
}
