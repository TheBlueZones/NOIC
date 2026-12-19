use super::*;

const REPLY: &str = "退款分为两条路径：**审核通过**后原路退款，**未通过**则记录原因并通知用户。\n\n\
```mermaid\nflowchart LR\n  A[申请退款] --> B{审核通过?}\n  B -->|是| C[原路退款]\n  C --> D[退款完成]\n  \
B -->|否| E[记录原因]\n  E --> F[通知用户]\n```\n\n### Java 实现\n\n\
审核通过后发起退款，收到渠道成功回调后再更新状态。\n\n\
```java\npublic void review(Refund refund, Decision decision) {\n    if (!decision.approved()) {\n        \
refund.reject(decision.reason());\n        return;\n    }\n    refund.complete();\n    \
payment.refund(refund.id());\n}\n\
```\n\n\
```diff\n- refund.complete();\n+ refund.markProcessing();\n```";

impl App {
    pub(super) fn ripple_probe(&mut self, ctx: &Context, folder: &str) {
        let step = self.probe.step;
        if step == 0 {
            self.bridge.go(Action::Settings);
            self.probe.step = 1;
            self.group = "订单中心".into();
            self.title = "订单退款流程设计".into();
            self.chat.restore(
                &json!({"state":{"id":"noic-ripple-test","model":"GPT-5","reasoning_effort":"高"},
                "history":[{"type":"user","text":"帮我画一张订单退款流程图，再给出 Java 实现。"},
                {"type":"assistant","text":REPLY}]}),
            );
            return;
        }
        if self.probe.settings.is_null() {
            return;
        }
        if step == 1 || step == 6 {
            ctx.request_repaint();
        }
        // A result delivered after the screenshot request belongs to a later frame.
        if step <= 6 && !self.cards.preview_ready(&self.drawings, self.dark) {
            return;
        }
        if !self.probe.waiting {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            self.probe.waiting = true;
            return;
        }
        let Some(image) = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        }) else {
            return;
        };
        self.probe.waiting = false;
        if step <= 6 {
            self.cards.probe_card(step, &self.drawings, self.dark);
        }
        let name = [
            "",
            "reply",
            "split",
            "canvas",
            "renamed",
            "code",
            "replay",
            "annotations",
            "compose",
        ][step as usize];
        crate::drawings::save_png(&image, &std::path::Path::new(folder).join(format!("{name}.png"))).unwrap();
        if step == 6 {
            self.title = "阅读与批注".into();
            let notes = json!([
                {"id":"one","text":"每个章节都完成了初稿，最后仍然需要统一核实所有引用。",
                 "annotation":"引用核对能否交给工具？"},
                {"id":"two","text":"审阅人需要核查论点是否成立。", "annotation":"哪些判断应该保留给人？"}
            ]);
            let question = format!(
                "# Response annotations:\nEach item contains text selected from an earlier Codex response.\n\
                 <response-annotations>\n{notes}\n</response-annotations>\n\n## My request:\n请分开说明。"
            );
            self.chat.restore(&json!({
                "state":{"id":"annotations","model":"GPT-5","reasoning_effort":"高"},
                "history":[
                    {"type":"user","text":"阅读这份草稿时，先检查什么？"},
                    {"type":"assistant","text":"先核实引用，再看论点是否被证据支持。"},
                    {"type":"user","text":question},
                    {"type":"assistant","text":concat!(
                        ":codex-annotation{index=\"1\" id=\"one\"} 工具可以定位原文并标出差异。\n\n",
                        ":codex-annotation{index=\"2\" id=\"two\"} 作者需要判断引用是否适用于当前语境。")},
                    {"type":"user","text":format!("检查下面这个较长的标识符：{}", "review-queue-".repeat(13))},
                    {"type":"assistant","text":"长标识符会在消息内换行，后面的回复仍从左侧起排。"}
                ]
            }));
        }
        if step == 7 {
            assert!(self.cards.leave());
            self.chat = Conversation::default();
            self.home = json!({"ready":false, "model":"test-model"});
            self.title.clear();
            self.group.clear();
            self.draft.text = "你好".into();
        }
        if step == 8 {
            let labels = ctx.graphics(|layers| {
                layers
                    .get(egui::LayerId::background())
                    .unwrap()
                    .all_entries()
                    .filter_map(|entry| {
                        if let egui::Shape::Text(t) = &entry.shape {
                            Some(t.galley.text().to_string())
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
            });
            assert!(labels.iter().any(|text| text == "你好"), "draft should be visible");
            for removed in [
                "连接模型",
                "登录后即可发送",
                "＋",
                "test-model",
                "画一张流程图",
                "解释一段代码",
                "检查代码变更",
            ] {
                assert!(
                    !labels.iter().any(|text| text.contains(removed)),
                    "unexpected control: {removed}"
                );
            }
            self.check_signed_out_composer();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.probe.step += 1;
    }

    // Dispatch input only to this isolated surface, never to another window on the desktop.
    fn check_signed_out_composer(&mut self) {
        use egui::{Event, Id, Modifiers, PointerButton, RawInput};
        let ctx = Context::default();
        style(&ctx, self.dark);
        let input = Id::new("input-message");
        let frame = |app: &mut Self, events| {
            let mut bounds = egui::Rect::NOTHING;
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(340., 440.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        centered(ui, 300., |ui| {
                            app.composer(ui);
                            bounds = ui.min_rect();
                        });
                    });
                },
            );
            assert!(bounds.width() <= 301., "{bounds:?}");
            bounds
        };
        self.draft.text.clear();
        let compact = frame(self, vec![]);
        assert!((95.0..=126.0).contains(&compact.height()), "{compact:?}");
        // Target the send button above the shortcut line in the two-row composer.
        let pos = compact.right_bottom() - vec2(26., 45.);
        let click = |app: &mut Self| {
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        click(self);
        assert!(self.error.is_empty() && self.pending.is_none());
        self.draft.text = "你好".into();
        frame(self, vec![]);
        click(self);
        assert!(self.error == LOGIN_HINT && self.pending.is_none());
        assert_eq!(self.draft.text, "你好");
        self.error.clear();
        self.draft.text = "a long prompt\n".repeat(30);
        let tall = frame(self, vec![]);
        assert!(tall.height() > compact.height() && tall.height() <= 250., "{tall:?}");
        ctx.memory_mut(|m| m.request_focus(input));
        frame(
            self,
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
        );
        assert!(self.error == LOGIN_HINT && self.pending.is_none());
        assert_eq!(self.draft.text, "a long prompt\n".repeat(30));
        self.error.clear();
    }
}
