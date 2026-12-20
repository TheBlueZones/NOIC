use super::*;

#[test]
fn long_transcript_only_lays_out_nearby_text_and_jumps_to_exact_turns() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"reading"});
    for n in 0..400 {
        app.chat
            .apply(&json!({"type":"user","text":format!("Question {n:04}"),"n":n}));
        let description = "A much longer reply with **markup** and `values`. ".repeat(n % 19);
        let text = format!("Answer {n:04}\n\n{description}");
        app.chat.apply(&json!({"type":"assistant","text":text}));
    }
    for _ in 0..4 {
        frame(&ctx, &mut app, vec![]);
        // Count actual text layouts instead of depending on the speed of the CI machine.
        let cached = ctx.fonts(|f| f.num_galleys_in_cache());
        assert!(cached < 240, "laid out {cached} strings for one screen");
    }
    let last = frame(&ctx, &mut app, vec![]);
    assert!(last.has("Answer 0399") && !last.has("回到最新 ↓"));
    for target in [73, 300, 1, 184, 0, 396] {
        app.navigation.jump = Some(target * 2);
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let label = format!("Question {target:04}");
        let location = frame(&ctx, &mut app, vec![]).get(&label);
        assert!((60.0..180.0).contains(&location.top()), "{target} at {location:?}");
        assert_eq!(app.navigation.current, target);
        app.chat
            .apply(&json!({"type":"text","delta":"Another update ".repeat(100)}));
        let later = frame(&ctx, &mut app, vec![]).get(&label);
        assert!((location.top() - later.top()).abs() < 1., "scrolled away from {target}");
    }
    app.navigation.latest = true;
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("回到最新 ↓") && view.has("Another update"));
}

#[test]
fn old_code_stays_accessible_in_the_sidebar_after_releasing_the_editor_and_refreshing() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    let source = "fn initial() { }";
    let make_history = |text: &str| {
        let mut history = vec![
            json!({"type":"user","n":0,"text":"Old question"}),
            json!({"type":"assistant","text":format!("```rust\n{text}\n```")}),
        ];
        for n in 1..80 {
            history.push(json!({"type":"user","n":n,"text":format!("Question {n}")}));
            history.push(json!({"type":"assistant","text":format!("Line {n}")}));
        }
        demo(json!(history))
    };
    tx.send((0, Update::Snapshot(make_history(source)))).unwrap();
    for _ in 0..4 {
        frame(&ctx, &mut app, vec![]);
    }
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has(source));
    let link = view.get("01   rust");
    let opened = click(&ctx, &mut app, link.center());
    assert!(opened.has(source));
    // Releasing the editor's working copies doesn't release the underlying transcript.
    assert!(app.cards.leave());
    app.navigation.jump = Some(0);
    let earlier = frame(&ctx, &mut app, vec![]);
    assert!(earlier.has(source));
    let updated = "fn replacement() { }";
    tx.send((0, Update::Snapshot(make_history(updated)))).unwrap();
    app.navigation.jump = Some(0);
    let reloaded = frame(&ctx, &mut app, vec![]);
    assert!(reloaded.has(updated) && !reloaded.has(source));
    let latest = frame(&ctx, &mut app, vec![]);
    assert!(latest.has("01   rust") && !latest.has("02   rust"));
}

#[test]
fn reading_in_both_directions_reaches_every_turn_in_order_despite_variable_heights() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"reading"});
    for n in 0..28 {
        app.chat.apply(&json!({"type":"user","text":format!("Q{n:02}"),"n":n}));
        let paragraph = "A line on its own.\n\n";
        let count = if n == 7 || n == 22 { 42 } else { n % 4 + 1 };
        app.chat
            .apply(&json!({"type":"assistant","text":paragraph.repeat(count)}));
    }
    for _ in 0..4 {
        frame(&ctx, &mut app, vec![]);
    }
    let center = Pos2::new(550., 485.);
    for sign in [1., -1.] {
        let mut visited = std::collections::BTreeSet::new();
        for _ in 0..185 {
            let scroll = Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., sign * 125.),
                modifiers: Modifiers::NONE,
            };
            let view = frame(&ctx, &mut app, vec![Event::PointerMoved(center), scroll]);
            for (s, pos) in view.0 {
                if let Some(q) = s.strip_prefix('Q').and_then(|s| s.parse::<usize>().ok())
                    && (80.0..810.0).contains(&pos.center().y)
                {
                    visited.insert(q);
                }
            }
            if visited.len() == 28 {
                break;
            }
        }
        assert_eq!(visited, (0..28).collect(), "lost questions scrolling with sign {sign}");
    }
}

#[test]
fn latest_shows_the_last_screen_of_a_long_replacement_without_an_empty_frame() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"latest"});
    for n in 0..60 {
        app.chat
            .apply(&json!({"type":"user","text":format!("Question {n}"),"n":n}));
        app.chat
            .apply(&json!({"type":"assistant","text":format!("Answer {n}")}));
    }
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    app.navigation.jump = Some(4);
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    let answer = format!("{}End of report", "One more paragraph.\n\n".repeat(230));
    app.chat.apply(&json!({"type":"assistant","text":answer}));
    app.navigation.latest = true;
    let view = frame(&ctx, &mut app, vec![]);
    let y = view.get("End of report").bottom();
    assert!((555.0..915.0).contains(&y), "end of report at {y}");
    assert!(!app.navigation.away);
}

#[test]
fn resuming_an_older_reading_position_survives_session_switch_and_external_reload() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let mut history = vec![];
    for n in 0..100 {
        history.push(json!({"type":"user","text":format!("Question {n}"),"n":n}));
        let report = format!("Report {n}\n\n{}", "Another paragraph.\n\n".repeat(14));
        history.push(json!({"type":"assistant","text":report}));
    }
    let data = demo(json!(history));
    tx.send((0, Update::Snapshot(data.clone()))).unwrap();
    for _ in 0..4 {
        frame(&ctx, &mut app, vec![]);
    }
    // Reading several different tall reports changes the estimates for earlier rows.
    for n in [4, 15, 27, 39, 41, 65] {
        app.navigation.jump = Some(2 * n + 1);
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
    }
    let at = frame(&ctx, &mut app, vec![]).get("Report 65").top();
    assert!(app.navigate(Action::Open("other".into())));
    tx.send((
        1,
        Update::Snapshot(json!({"state":{"id":"other"}, "history":[{"type":"user","text":"Next"}]})),
    ))
    .unwrap();
    let other = frame(&ctx, &mut app, vec![]);
    assert!(other.has("Next") && !other.has("Report 65"));
    assert!(app.navigate(Action::Open("s1".into())));
    tx.send((2, Update::Snapshot(data.clone()))).unwrap();
    for state in ["reopen", "external"] {
        if state == "external" {
            let mut event = data.clone();
            event["type"] = json!("external");
            event["history"]
                .as_array_mut()
                .unwrap()
                .push(json!({"type":"user","text":"New question","n":100}));
            tx.send((2, Update::Event(event))).unwrap();
        }
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let returned = frame(&ctx, &mut app, vec![]);
        let y = returned.get("Report 65").top();
        assert!((y - at).abs() < 2., "lost position after {state}: {at} -> {y}");
    }
}

#[test]
fn code_and_drawings_are_readable_between_stream_items_but_only_final_cards_are_editable() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"streamed","busy":true});
    app.chat.apply(&json!({"type":"user","n":0,"text":"Show both"}));
    for (language, source) in [("rust", "let partial = 1;"), ("d2", "left -> right")] {
        app.chat
            .apply(&json!({"type":"text","delta":format!("```{language}\n{source}\n```")}));
        app.chat.apply(&json!({"type":"block_end"}));
        for _ in 0..2 {
            let view = frame(&ctx, &mut app, vec![]);
            assert!(view.has(source));
            assert!(!view.has("编辑"));
        }
        app.chat.apply(&json!({"type":"retry"}));
        let retry = frame(&ctx, &mut app, vec![]);
        assert!(!retry.has(source) && !retry.has("编辑"));
    }
    app.chat
        .apply(&json!({"type":"text","delta":"```rust\nlet partial = "}));
    app.chat.apply(&json!({"type":"block_end"}));
    frame(&ctx, &mut app, vec![]);
    app.chat.apply(&json!({"type":"text","delta":"42;\n```"}));
    app.chat.apply(&json!({"type":"block_end"}));
    let before = frame(&ctx, &mut app, vec![]);
    assert!(before.has("let partial = 42;") && !before.has("编辑"));
    app.chat.apply(&json!({"type":"turn_end","status":"replied"}));
    let after = frame(&ctx, &mut app, vec![]);
    assert!(after.has("let partial = 42;") && after.has("编辑"));
    assert!(!after.has("let partial = 1;") && !after.has("left -> right"));
}

#[test]
fn heading_and_bold_use_an_emphasis_face_while_inline_code_keeps_its_monospace_face() {
    let ctx = Context::default();
    install_fonts(&ctx);
    for dark in [true, false] {
        style(&ctx, dark);
        let output = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                crate::cards::markdown(
                    ui,
                    &mut CommonMarkCache::default(),
                    "## 核对结果\n\n当前 **状态** 是 `queued`。",
                    None,
                    |_, _, _| {},
                );
            });
        });
        let section = |word: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| {
                    let egui::Shape::Text(line) = &shape.shape else {
                        return None;
                    };
                    let job = &line.galley.job;
                    job.sections
                        .iter()
                        .find(|part| &job.text[part.byte_range.clone()] == word)
                        .map(|part| part.format.font_id.clone())
                })
                .unwrap_or_else(|| panic!("missing run: {word}"))
        };
        assert_ne!(section("状态").family, section("当前 ").family);
        assert_eq!(section("核对结果").family, section("状态").family);
        assert_eq!(section("queued").family, egui::FontFamily::Monospace);
    }
}

#[test]
fn changing_the_window_width_keeps_the_paragraph_being_read_in_a_long_answer() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let answer = (0..60)
        .map(|i| {
            format!(
                "Section {i:02}\n\n{}\n\n",
                "A delivery may arrive at a different time. ".repeat(6)
            )
        })
        .collect::<String>();
    let report = demo(json!([
        {"type":"user","n":0,"text":"Follow the deliveries"},
        {"type":"assistant","text":answer},
        {"type":"user","n":1,"text":"The next question"},
        {"type":"assistant","text":"Latest reply."}
    ]));
    tx.send((0, Update::Snapshot(report.clone()))).unwrap();
    let narrow = vec2(540., 810.);
    let wide = vec2(1340., 810.);
    for _ in 0..3 {
        frame_at(&ctx, &mut app, vec![], narrow);
    }
    frame_at(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)], narrow);
    frame_at(&ctx, &mut app, vec![Event::Text("Section 39".into())], narrow);
    frame_at(&ctx, &mut app, vec![], narrow);
    frame_at(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)], narrow);
    let initial = frame_at(&ctx, &mut app, vec![], narrow).get("Section 39").top();
    assert!((48.0..300.0).contains(&initial));
    let still_reading = |app: &mut App, size| {
        let view = frame_at(&ctx, app, vec![], size);
        let y = view.get("Section 39").top();
        assert!((y - initial).abs() < 3., "shifted from {initial} to {y}");
        assert!(app.navigation.away);
    };
    for width in [1340., 820., 711., 650., 565., 540.] {
        still_reading(&mut app, vec2(width, 810.));
    }
    assert!(app.navigate(Action::Open("other".into())));
    let other = json!({"state":{"id":"other"}, "history":[{"type":"user","text":"Another session"}]});
    tx.send((1, Update::Snapshot(other))).unwrap();
    let switched = frame_at(&ctx, &mut app, vec![], wide);
    assert!(switched.has("Another session") && !switched.has("Section 39"));
    assert!(app.navigate(Action::Open("s1".into())));
    tx.send((2, Update::Snapshot(report))).unwrap();
    for _ in 0..3 {
        frame_at(&ctx, &mut app, vec![], wide);
    }
    still_reading(&mut app, wide);
    app.navigation.latest = true;
    let latest = frame_at(&ctx, &mut app, vec![], narrow);
    assert!(!app.navigation.away && latest.has("Latest reply."));
    assert!(!latest.has("Section 39"));
}

#[test]
fn rewrapping_a_single_long_paragraph_keeps_the_visible_line_in_view() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let text = "复核可用时段。Check the **current** delivery window. ".repeat(140);
    let answer = format!("{text}Arrival marker {text}");
    app.chat.restore(&demo(json!([
        {"type":"user", "text":"Read this", "n":0},
        {"type":"assistant", "text":answer}
    ])));
    let size = vec2(1060., 810.);
    for _ in 0..3 {
        frame_at(&ctx, &mut app, vec![], size);
    }
    frame_at(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)], size);
    frame_at(&ctx, &mut app, vec![Event::Text("Arrival".into())], size);
    let top = frame_at(&ctx, &mut app, vec![], size).get("@find-match").top();
    assert!((72.0..330.0).contains(&top));
    for width in [558., 705., 1160., 496., 1060.] {
        let view = frame_at(&ctx, &mut app, vec![], vec2(width, 810.));
        let y = view.get("@find-match").top();
        assert!((top - y).abs() <= 26., "match shifted from {top} to {y}");
    }
}
