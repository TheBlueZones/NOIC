use super::*;

#[test]
fn find_jumps_inside_this_conversation_and_live_output_does_not_steal_the_scroll() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let mut history = vec![];
    for n in 0..30 {
        history.push(json!({"type":"user","text":format!("Question {n}"),"n":n}));
        history.push(
            json!({"type":"assistant","text":format!("Chapter {n} {}",if n==3 || n==22 {"Needle"} else {"---"})}),
        );
    }
    app.chat.restore(&demo(json!(history)));
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("30 轮"));
    let search = frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    assert!(search.has("查找当前对话"));
    frame(&ctx, &mut app, vec![Event::Text("needle".into())]);
    let first = frame(&ctx, &mut app, vec![]);
    assert!(first.has("1 / 2"));
    let y = first.get("Chapter 3 Needle").top();
    assert!(y > 40. && y < 450., "first match outside visible area at {y}");
    assert!(first.get("回到最新 ↓").bottom() < first.get("继续提问，或描述下一个任务…").top());
    app.chat
        .apply(&json!({"type":"text","delta":"Streaming new response ".repeat(100)}));
    let stable = frame(&ctx, &mut app, vec![]);
    assert!((stable.get("Chapter 3 Needle").top() - y).abs() < 2.);
    frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    let second = frame(&ctx, &mut app, vec![]);
    assert!(second.has("2 / 2"));
    assert!(second.get("Chapter 22 Needle").top() < 400.);
    let bottom = click(&ctx, &mut app, second.get("回到最新 ↓").center());
    assert!(!bottom.has("回到最新 ↓"));
    assert!(bottom.has("Streaming new response"));
    assert!(app.draft.is_empty());
}

#[test]
fn clicking_find_focuses_the_field_immediately() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.restore(&demo(json!([
        {"type":"user","n":0,"text":"A question"},
        {"type":"assistant","text":"The answer"}
    ])));
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    let view = click(&ctx, &mut app, view.get("@search").center());
    assert!(view.has("查找当前对话"));
    assert!(ctx.memory(|m| m.has_focus(egui::Id::new("find-message"))));
    frame(&ctx, &mut app, vec![Event::Text("answer".into())]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("1 / 1"));
}

#[test]
fn find_steps_through_repeated_literal_matches_inside_a_single_long_reply() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let section = "Many lines in this paragraph with **formatting**.\n\n".repeat(64);
    let body = format!("Early 中[A].\n\n{section}Middle 中[a].\n\n{section}Late 中[A].\n\n{section}");
    app.chat.restore(&demo(json!([
        {"type":"user","text":"Review","n":1},
        {"type":"assistant","text":body}
    ])));
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("中[a].".into())]);
    for (i, expected) in ["Early 中[A].", "Middle 中[a].", "Late 中[A].", "Early 中[A]."]
        .into_iter()
        .enumerate()
    {
        let view = frame(&ctx, &mut app, vec![]);
        assert!(view.has(&format!("{} / 3", 1 + i % 3)));
        let y = view.get(expected).center().y;
        assert!((104.0..590.0).contains(&y), "the current occurrence was at {y}");
        frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    }
    assert!(rx.try_recv().is_err(), "local search must not submit anything");
}

#[test]
fn find_resolves_live_text_retries_without_jumping_to_a_discarded_reply() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"local","busy":true});
    app.chat.apply(&json!({"type":"user","n":1,"text":"First"}));
    app.chat.apply(&json!({"type":"text","delta":"Blåbär"}));
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("blåbär".into())]);
    assert!(frame(&ctx, &mut app, vec![]).has("1 / 1"));
    app.chat.apply(&json!({"type":"block_end"}));
    app.chat.apply(&json!({"type":"text","delta":" BLÅBÄR"}));
    app.chat.apply(&json!({"type":"block_end"}));
    assert!(frame(&ctx, &mut app, vec![]).has("1 / 2"));
    app.chat.apply(&json!({"type":"retry"}));
    app.chat.apply(&json!({"type":"text","delta":"12345678 12345678"}));
    assert!(frame(&ctx, &mut app, vec![]).has("0 / 0"));
    app.chat.apply(&json!({"type":"text","delta":" blÅBär"}));
    app.chat.apply(&json!({"type":"block_end"}));
    assert!(frame(&ctx, &mut app, vec![]).has("1 / 1"));
}

#[test]
fn find_highlights_the_selected_cell_and_the_line_inside_a_scrolled_code_block() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let code = "const price = 4;\n".repeat(200);
    let big = "Wide field value ".repeat(16);
    let wide = format!("| A | B | C |\n|---|---|---|\n|{big}|{big}|Needle|");
    let output = format!("Start\n\n```js\n{code}const needle = 8;\n{code}```\n\n{wide}\n\n{code}");
    app.chat.restore(&demo(json!([
        {"type":"user","text":"Show values"},
        {"type":"assistant","text":output}
    ])));
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("needle".into())]);
    for index in [1, 2, 1] {
        frame(&ctx, &mut app, vec![]);
        let view = frame(&ctx, &mut app, vec![]);
        assert!(view.has(&format!("{index} / 2")));
        let hit = view.get("@find-match");
        assert!(hit.width() > 12. && hit.height() > 8.);
        assert!(
            hit.left() > 100. && hit.right() < 1070.,
            "incorrect x for {index}: {hit:?}"
        );
        assert!(
            hit.top() > 95. && hit.bottom() < 830.,
            "incorrect y for {index}: {hit:?}"
        );
        frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    }
}

#[test]
fn opening_find_again_selects_the_current_query_and_escape_returns_to_the_draft() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.draft.text = "Do not submit me".into();
    app.chat.restore(&demo(json!([
        {"type":"user","text":"One 一"},
        {"type":"assistant","text":"Two 二"}
    ])));
    frame(&ctx, &mut app, vec![]);
    let input = egui::Id::new("input-message");
    ctx.memory_mut(|m| m.request_focus(input));
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("One 一".into())]);
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("Two 二".into())]);
    let second = frame(&ctx, &mut app, vec![]);
    assert!(second.has("1 / 1") && !second.has("One 一Two 二"));
    let focus = second.get("@find-match");
    assert!(
        second
            .0
            .iter()
            .any(|(text, rect)| text == "Two 二" && focus.contains(rect.center()))
    );
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![Event::Text("!".into())]);
    assert_eq!(app.draft.text, "Do not submit me!");
}

#[test]
fn find_targets_a_quoted_item_inside_a_long_markdown_list() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let list = (1..=220)
        .map(|i| format!("- inspect **component_{i:04}**\n"))
        .collect::<String>();
    app.chat
        .restore(&demo(json!([{"type":"assistant","text":format!("{list}\n\nAfter")} ])));
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("component_0161".into())]);
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("1 / 1"));
    let mark = view.get("@find-match");
    assert!(
        view.0
            .iter()
            .any(|(text, rect)| text.contains("component_0161") && mark.intersects(*rect))
    );
}

#[test]
fn opening_an_old_search_hit_does_not_expand_thousands_of_unrelated_sidebar_rows() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.chat.state = json!({"id":"s1199"});
    let items: Vec<_> = (0..1200)
        .map(|n| json!({"id":format!("s{n}"), "title":format!("Thread {n}"), "updated":2000-n}))
        .collect();
    tx.send((0, Update::Tasks(Ok(json!({"items":items}))))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("Thread 1199") && view.has("加载更多"));
    assert!(view.get("@selected-session").contains(view.get("Thread 1199").center()));
    assert!(!view.has("Thread 125"));
    let page = click(&ctx, &mut app, view.get("加载更多").center());
    assert!(page.has("Thread 9") && !page.has("Thread 10"));
    assert_eq!(page.0.iter().filter(|(label, _)| label == "Thread 1199").count(), 1);
}
