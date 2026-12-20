use super::*;

fn ask_to_close(ctx: &Context, app: &mut App) -> bool {
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 1040.))),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    let output = ctx.run(input, |ctx| {
        app.updates(ctx);
        app.workspace(ctx);
    });
    output.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&egui::ViewportCommand::CancelClose)
}

#[test]
fn closing_flushes_recent_text_without_a_prompt_but_checks_again_before_losing_files_or_quotes() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    app.draft.text = "very recent".into();
    app.local.edited();
    assert!(!ask_to_close(&ctx, &mut app));
    assert_eq!(app.local.hint(&app.draft.text), Some("正文已暂存"));
    app.attach(vec![Input::Text("only in memory".into())]);
    app.draft.replies.push(("quote".into(), "answer".into()));
    assert!(ask_to_close(&ctx, &mut app));
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("关闭前检查") && view.has("1 个附件") && view.has("1 条引用"));
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("关闭前检查"));
    assert_eq!(app.draft.attachments.len(), 1);
    assert_eq!(app.draft.replies[0].1, "answer");
    assert!(ask_to_close(&ctx, &mut app));
    assert!(rx.try_recv().is_err());
}

#[test]
fn the_close_review_can_reopen_an_inactive_workspace_draft_without_sending_its_attachments() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.group = "Reports".into();
    app.cwd = Some("/team/reports".into());
    app.restore_draft();
    app.draft.text = "draft".into();
    app.attach(vec![Input::Text("kept".into())]);
    assert!(app.navigate(Action::Open("next".into())));
    tx.send((1, Update::Snapshot(json!({"state":{"id":"next"}})))).unwrap();
    tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
    frame(&ctx, &mut app, vec![]);
    rx.try_iter().for_each(drop);
    assert!(ask_to_close(&ctx, &mut app));
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("Reports"));
    click(&ctx, &mut app, view.get("回到草稿").center());
    assert!(matches!(rx.try_recv(),Ok((2,Action::Home(Some(path)))) if path=="/team/reports"));
    tx.send((2, Update::Overview(json!({"ready":true})))).unwrap();
    app.updates(&ctx);
    assert_eq!(app.group, "Reports");
    assert_eq!(app.draft.text, "draft");
    assert_eq!(app.draft.attachments.len(), 1);
    assert!(rx.try_recv().is_err());
}

#[test]
fn close_review_catches_disabled_storage_and_a_late_conflict_even_without_pending_keystrokes() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, dir) = test_app(&ctx);
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    app.draft.text = "very recent".into();
    assert!(!ask_to_close(&ctx, &mut app));
    let folder = dir.path().join("native-drafts");
    let path = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|s| s == "txt"))
        .unwrap();
    std::fs::write(&path, "other window").unwrap();
    assert!(ask_to_close(&ctx, &mut app));
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("未暂存的正文"));
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    assert_eq!(app.draft.text, "very recent");
    std::fs::write(folder.join("off"), "").unwrap();
    app.refresh_draft();
    assert!(ask_to_close(&ctx, &mut app));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "other window");
}

#[test]
fn a_pending_post_prompts_before_close_even_if_the_text_was_saved() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    app.draft.text = "waiting for a receipt".into();
    app.send(Submit::Steer);
    assert!(matches!(rx.try_recv(), Ok((_, Action::Send(..)))));
    assert!(ask_to_close(&ctx, &mut app));
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("操作尚未确认"));
    tx.send((0, Update::Sent)).unwrap();
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(app.draft.is_empty());
    assert!(!ask_to_close(&ctx, &mut app));
    assert!(rx.try_recv().is_err());
}

#[test]
fn new_chat_and_acknowledgement_keep_the_composer_ready_without_another_click() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"old"});
    frame(&ctx, &mut app, vec![key(Key::N, Modifiers::COMMAND)]);
    assert!(matches!(rx.try_recv(), Ok((1, Action::Home(None)))));
    tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![Event::Text("hello".into())]);
    assert_eq!(app.draft.text, "hello");
    frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    assert!(matches!(rx.try_recv(), Ok((1, Action::Send(..)))));
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    tx.send((1, Update::Snapshot(json!({"state":{"id":"new","busy":true}}))))
        .unwrap();
    tx.send((1, Update::Sent)).unwrap();
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![Event::Text("and another".into())]);
    assert_eq!(app.draft.text, "and another");
    assert!(rx.try_recv().is_err());
}

#[test]
fn acknowledging_a_post_does_not_steal_keyboard_input_from_find() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat
        .restore(&demo(json!([{"type":"assistant","text":"Find the word"}])));
    app.draft.text = "ask".into();
    app.send(Submit::Steer);
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![]);
    assert!(ctx.memory(|m| m.has_focus(egui::Id::new("find-message"))));
    tx.send((0, Update::Sent)).unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![Event::Text("word".into())]);
    assert!(view.has("1 / 1"));
    assert!(app.draft.text.is_empty());
    assert!(ctx.memory(|m| m.has_focus(egui::Id::new("find-message"))));
}

#[test]
fn leaving_preferences_returns_to_the_text_cursor_instead_of_losing_the_next_key() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    frame(&ctx, &mut app, vec![]);
    ctx.memory_mut(|m| m.request_focus(egui::Id::new("input-message")));
    frame(&ctx, &mut app, vec![Event::Text("abc".into())]);
    frame(&ctx, &mut app, vec![key(Key::ArrowLeft, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![key(Key::Comma, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![Event::Text("d".into())]);
    assert_eq!(app.draft.text, "abdc");
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_second_modal_cancels_the_composers_focus_request_instead_of_forcing_a_repaint_loop() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.preferences.show(&ctx, false);
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![]);
    app.focus_chat();
    frame(&ctx, &mut app, vec![]);
    assert!(matches!(app.next_focus, focus::Next::AfterModal(_)));
    frame(&ctx, &mut app, vec![]);
    assert!(matches!(app.next_focus, focus::Next::None));
    assert!(app.preferences.open);
    assert!(!ctx.memory(|m| m.has_focus(egui::Id::new("input-message"))));
}

#[test]
fn a_sidebar_switch_accepts_typing_on_the_first_frame_after_the_session_opens() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"old"});
    app.draft.text = "保留原草稿".into();
    let item = json!({"id":"next","title":"继续旧对话","updated":100});
    tx.send((0, Update::Tasks(Ok(json!({"items":[item]}))))).unwrap();
    let old = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, old.get("继续旧对话").center());
    assert!(matches!(rx.try_recv(), Ok((1, Action::Open(id))) if id == "next"));
    tx.send((1, Update::Snapshot(json!({"state":{"id":"next","title":"继续旧对话"}}))))
        .unwrap();
    tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![Event::Text("接着说".into())]);
    assert_eq!(app.draft.text, "接着说");
    assert!(app.drafts.values().any(|d| d.draft.text == "保留原草稿"));
    assert!(rx.try_recv().is_err());
}

#[test]
fn an_existing_search_keeps_keyboard_input_when_the_overview_arrives_late() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    assert!(app.navigate(Action::Open("next".into())));
    assert!(matches!(rx.try_recv(), Ok((1, Action::Open(_)))));
    app.navigation.find("需要".into());
    let mut data = demo(json!([{"type":"assistant","text":"需要确认"}]));
    data["state"]["id"] = json!("next");
    tx.send((1, Update::Snapshot(data))).unwrap();
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![]);
    tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![Event::Text("确认".into())]);
    assert!(ctx.memory(|m| m.has_focus(egui::Id::new("find-message"))));
    assert!(app.draft.text.is_empty());
}

#[test]
fn close_review_can_prepare_copies_for_multiple_chats_and_cancel_without_persisting_them() {
    let ctx = Context::default();
    let (mut app, rx, _tx, dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"past"});
    app.title = "周一".into();
    app.restore_draft();
    app.attach(vec![Input::Text("only in memory".into())]);
    app.leave_draft();
    app.chat.state = json!({"id":"now"});
    app.title = "周二".into();
    app.restore_draft();
    app.draft.replies.push(("Quote".into(), "Answer".into()));
    assert!(ask_to_close(&ctx, &mut app));
    let press = |app: &mut App, label| {
        let mut view = frame(&ctx, app, vec![]);
        for _ in 0..3 {
            view = frame(&ctx, app, vec![]);
            if view.has(label) {
                break;
            }
        }
        click(&ctx, app, view.get(label).center());
        frame(&ctx, app, vec![])
    };
    let view = press(&mut app, "保存副本…");
    assert!(view.has("周一") && view.has("周二") && view.has("明文"));
    assert!(view.has("1 个附件") && view.has("1 条引用"));
    press(&mut app, "取消");
    let files = || {
        std::fs::read_dir(dir.path().join("native-drafts"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|s| s == "copy"))
            .count()
    };
    assert_eq!(files(), 0);
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(ask_to_close(&ctx, &mut app));
    press(&mut app, "保存副本…");
    press(&mut app, "确认保存");
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while app.saving_copy() {
        frame(&ctx, &mut app, vec![]);
        assert!(Instant::now() < deadline);
    }
    assert_eq!(files(), 2);
    assert_eq!(app.draft.replies.len(), 1);
    assert_eq!(app.drafts["past"].draft.attachments.len(), 1);
    assert!(rx.try_recv().is_err());
}
