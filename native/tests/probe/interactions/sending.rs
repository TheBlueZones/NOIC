use super::*;

#[test]
fn queue_exposes_both_delivery_modes_and_never_restores_a_consumed_message() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.apply(&json!({"type":"user","text":"First","n":0}));
    let payload = format!("Check again\n\n{RESTATE}");
    app.draft.text = "Draft in progress".into();
    app.chat.state = json!({"id":"run","busy":true,"queued_messages":[
        {"id":"earlier","mode":"steer","text":payload},
        {"id":"later","mode":"queue","text":payload}
    ]});
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("1 条排队"));
    let view = click(&ctx, &mut app, view.get("1 条排队").center());
    assert!(view.has("补充本轮") && view.has("下一轮") && view.has("Check again"));
    assert!(!view.has(RESTATE));
    let actions: Vec<_> = view.0.iter().filter(|(s, _)| s == "撤回编辑").collect();
    assert_eq!(actions.len(), 2);
    click(&ctx, &mut app, actions[1].1.center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Unqueue(e))) if e["id"]=="later"));
    assert!(rx.try_recv().is_err());
    assert_eq!(app.draft.text, "Draft in progress");
    tx.send((0, Update::Rejected("The model has read it already.".into())))
        .unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("已读取"));
    assert_eq!(app.draft.text, "Draft in progress");
    assert!(app.pending.is_none());
}

#[test]
fn withdrawing_restores_files_once_and_keeps_the_new_draft_and_quotes() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    let mut prompt = String::from("Check this");
    attachments::append_text(&mut prompt, "report.txt", "5 changes");
    let entry = json!({"id":"q1","text":format!("{prompt}\n\n{RESTATE}"),"mode":"queue"});
    app.chat.state = json!({"id":"s1","busy":true,"queued_messages":[entry]});
    app.draft.text = "Second draft".into();
    app.draft.replies.push(("Quote".into(), "Keep this".into()));
    app.pending = Some(Pending::Withdraw);
    tx.send((
        0,
        Update::Event(json!({"type":"unqueued","text":prompt,"queue_id":"q1",
        "state":{"id":"s1","busy":true,"queued_messages":[]}})),
    ))
    .unwrap();
    app.updates(&ctx);
    assert_eq!(app.draft.text, "Second draft");
    assert!(app.pending.is_some());
    tx.send((0, Update::Withdrawn(entry, vec![]))).unwrap();
    app.updates(&ctx);
    assert!(app.pending.is_none());
    assert_eq!(app.draft.text, "Check this\n\nSecond draft");
    assert_eq!(app.draft.replies.len(), 1);
    assert_eq!(app.draft.attachments.len(), 1);
    assert_eq!(app.draft.attachments[0].name, "report.txt");
    let body = app.draft.payload(false, true).unwrap();
    assert_eq!(text(&body["text"]).matches("5 changes").count(), 1);
    assert_eq!(text(&body["text"]).matches(RESTATE).count(), 1);
}

#[test]
fn stop_remains_clickable_while_composing_a_followup() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"run","busy":true});
    app.draft.text = "Keep this".into();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("@send"));
    click(&ctx, &mut app, view.get("@stop").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Session("interrupt", _)))));
    assert_eq!(app.draft.text, "Keep this");
}

#[test]
fn a_replaced_queue_row_does_not_steal_a_click_in_progress() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.queue_open = true;
    let pending = |id: &str| json!({"id":id,"text":"Identical requests","mode":"queue"});
    app.chat.state = json!({"id":"run","busy":true,"queued_messages":[pending("one"),pending("two")]});
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    let pos = view.get("撤回编辑").center();
    let button = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(&ctx, &mut app, vec![Event::PointerMoved(pos), button(true)]);
    app.chat.state["queued_messages"] = json!([pending("two"), pending("three")]);
    frame(&ctx, &mut app, vec![button(false)]);
    assert!(app.pending.is_none());
    assert!(rx.try_recv().is_err());
}

#[test]
fn unrelated_failures_cannot_unlock_a_send_or_turn_a_loading_view_into_a_new_chat() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    app.draft.text = "submit only once".into();
    app.send(Submit::Steer);
    assert!(matches!(rx.try_recv(), Ok((_, Action::Send(..)))));
    tx.send((0, Update::Error("could not change the title".into())))
        .unwrap();
    frame(&ctx, &mut app, vec![]);
    assert!(app.pending.is_some());
    assert!(!app.navigate(Action::Open("two".into())));
    ctx.memory_mut(|m| m.request_focus(egui::Id::new("input-message")));
    frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    assert!(rx.try_recv().is_err());
    tx.send((0, Update::Sent)).unwrap();
    app.updates(&ctx);
    assert!(app.draft.is_empty());
    assert!(app.navigate(Action::Open("two".into())));
    tx.send((1, Update::Error("models unavailable".into()))).unwrap();
    app.updates(&ctx);
    assert!(app.loading);
    tx.send((1, Update::Snapshot(json!({"state":{"id":"two"}})))).unwrap();
    tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
    app.updates(&ctx);
    assert!(!app.loading);
}

#[test]
fn returned_followups_survive_either_order_between_stream_events_and_http_acknowledgement() {
    for early in [false, true] {
        let ctx = Context::default();
        let (mut app, _rx, tx, _dir) = test_app(&ctx);
        app.home = json!({"ready":true});
        app.chat.state = json!({"id":"one","busy":true});
        app.restore_draft();
        app.draft.text = "new request".into();
        app.send(Submit::Queue);
        if !early {
            tx.send((0, Update::Sent)).unwrap();
        }
        tx.send((0, Update::Event(json!({"type":"returned","texts":["still waiting"]}))))
            .unwrap();
        tx.send((
            0,
            Update::Event(json!({
               "type":"turn_end","status":"interrupted","give_back":["new request"]
            })),
        ))
        .unwrap();
        app.updates(&ctx);
        if early {
            tx.send((0, Update::Sent)).unwrap();
            app.updates(&ctx);
        }
        assert_eq!(app.draft.text, "new request\n\nstill waiting", "early={early}");
        assert!(app.pending.is_none());
        app.leave_draft();
        app.restore_draft();
        assert_eq!(app.draft.text, "new request\n\nstill waiting");
    }
}

#[test]
fn reconnecting_keeps_the_draft_editable_and_waits_for_an_explicit_send_after_replay() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    app.draft.text = "还没发送".into();
    tx.send((0, Update::Recovering(true))).unwrap();
    app.updates(&ctx);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("正在恢复连接") && !app.disconnected);
    app.send(Submit::Steer);
    assert!(app.pending.is_none());
    app.draft.text.push_str("，再补一句");
    tx.send((0, Update::Recovering(false))).unwrap();
    app.updates(&ctx);
    assert!(!frame(&ctx, &mut app, vec![]).has("正在恢复连接"));
    assert!(rx.try_iter().all(|(_, action)| !matches!(action, Action::Send(..))));
    app.send(Submit::Steer);
    assert!(matches!(rx.try_recv(), Ok((0, Action::Send(body, _)))
        if text(&body["text"]).contains("还没发送，再补一句")));
}

#[test]
fn a_late_send_receipt_after_disconnect_does_not_erase_new_typing() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    app.draft.text = "original".into();
    app.send(Submit::Steer);
    tx.send((0, Update::Offline("lost connection".into()))).unwrap();
    app.updates(&ctx);
    assert!(app.disconnected && app.pending.is_none());
    app.draft.text.push_str(" plus new text");
    tx.send((0, Update::Sent)).unwrap();
    app.updates(&ctx);
    assert_eq!(app.draft.text, "original plus new text");
}

#[test]
fn shortcuts_follow_whether_the_composer_can_send_during_startup_and_reconnection() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.loading = true;
    app.home = Value::Null;
    let starting = frame(&ctx, &mut app, vec![]);
    assert!(starting.has("正在连接本地服务") && !starting.has("Enter 发送"));
    tx.send((0, Update::Overview(json!({"ready":true})))).unwrap();
    let ready = frame(&ctx, &mut app, vec![]);
    assert!(!app.loading && ready.has("Enter 发送"));
    app.draft.text = "还没收到回执".into();
    app.send(Submit::Steer);
    let pending = frame(&ctx, &mut app, vec![]);
    assert!(pending.has("正在等待发送确认") && !pending.has("Enter 发送"));
    tx.send((0, Update::Offline("连接中断".into()))).unwrap();
    let offline = frame(&ctx, &mut app, vec![]);
    assert!(offline.has("重新连接后可发送") && !offline.has("Enter 发送"));
    assert_eq!(app.draft.text, "还没收到回执");
    assert_eq!(rx.try_iter().filter(|(_, a)| matches!(a, Action::Send(..))).count(), 1);
}

#[test]
fn a_first_draft_explains_what_blocks_sending_until_the_connection_is_ready() {
    for (method, hint) in [("chatgpt", "登录后可发送"), ("openai", "连接模型后可发送")] {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = test_app(&ctx);
        app.home = json!({"ready":false, "login_method":method});
        app.draft.text = "still private".into();
        frame(&ctx, &mut app, vec![]);
        let view = frame(&ctx, &mut app, vec![]);
        assert!(view.has(hint) && view.has("Shift+Enter 换行") && !view.has("Enter 发送"));
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("input-message")));
        frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(app.error, LOGIN_HINT);
        tx.send((0, Update::Overview(json!({"ready":true})))).unwrap();
        let ready = frame(&ctx, &mut app, vec![]);
        assert!(ready.has("Enter 发送") && !ready.has(hint));
        assert_eq!(app.draft.text, "still private");
        assert!(!rx.try_iter().any(|(_, action)| matches!(action, Action::Send(..))));
    }
}

#[test]
fn startup_allows_a_local_draft_but_never_sends_on_the_connection_frame() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.loading = true;
    app.prepare_first_draft(&ctx);
    frame(&ctx, &mut app, vec![]);
    let enter = || key(Key::Enter, Modifiers::NONE);
    let release = |modifiers| Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers,
    };
    let view = frame(
        &ctx,
        &mut app,
        vec![Event::Text("先写".into()), enter(), release(Modifiers::NONE)],
    );
    assert_eq!(app.draft.text, "先写");
    assert!(view.has("可先写草稿") && !view.has("Enter 发送"));
    assert!(!app.can_attach() && app.pending.is_none());
    frame(
        &ctx,
        &mut app,
        vec![
            key(Key::Enter, Modifiers::SHIFT),
            release(Modifiers::SHIFT),
            Event::Text("再写".into()),
        ],
    );
    tx.send((0, Update::Overview(json!({"ready":true})))).unwrap();
    let ready = frame(&ctx, &mut app, vec![enter()]);
    assert!(ready.has("Enter 发送") && app.pending.is_none());
    // Key repeat while the user is still holding Return must not send either.
    frame(&ctx, &mut app, vec![enter(), release(Modifiers::NONE)]);
    assert_eq!(app.draft.text, "先写\n再写");
    assert!(!rx.try_iter().any(|(_, action)| matches!(action, Action::Send(..))));
    frame(&ctx, &mut app, vec![enter()]);
    assert!(matches!(rx.try_recv(), Ok((0, Action::Send(body, _))) if text(&body["text"]).contains("先写\n再写")));
    assert!(rx.try_recv().is_err());
}

#[test]
fn startup_never_sends_a_restored_draft_with_a_key_from_before_connection() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.restore_draft();
    app.draft.text = "尚未确认".into();
    app.leave_draft();
    app.loading = true;
    app.prepare_first_draft(&ctx);
    frame(&ctx, &mut app, vec![]);
    assert_eq!(app.draft.text, "尚未确认");
    tx.send((0, Update::Overview(json!({"ready":true})))).unwrap();
    frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::COMMAND)]);
    assert!(!rx.try_iter().any(|(_, action)| matches!(action, Action::Send(..))));
    assert_eq!(app.draft.text, "尚未确认");
    assert!(app.pending.is_none());
}

#[test]
fn startup_cannot_type_into_a_pending_session_switch() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.loading = true;
    app.prepare_first_draft(&ctx);
    frame(&ctx, &mut app, vec![]);
    assert!(app.navigate(Action::Open("other".into())));
    frame(&ctx, &mut app, vec![Event::Text("wrong conversation".into())]);
    assert!(app.draft.is_empty());
    assert!(!rx.try_iter().any(|(_, action)| matches!(action, Action::Send(..))));
}

#[test]
fn startup_keeps_long_pastes_as_local_attachments_across_a_failed_connection() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.loading = true;
    app.prepare_first_draft(&ctx);
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![Event::Paste("草稿\n".repeat(31))]);
    assert!(app.draft.text.is_empty());
    assert_eq!(app.draft.attachments.len(), 1);
    tx.send((0, Update::Offline("未连接".into()))).unwrap();
    frame(
        &ctx,
        &mut app,
        vec![Event::Text("附件说明".into()), key(Key::Enter, Modifiers::NONE)],
    );
    assert_eq!(app.draft.attachments.len(), 1);
    assert_eq!(app.draft.text, "附件说明");
    assert!(!rx.try_iter().any(|(_, action)| matches!(action, Action::Send(..))));
}

#[test]
fn a_return_intended_for_connection_help_cannot_send_on_login() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":false});
    app.draft.text = "登录后再决定".into();
    app.focus_chat();
    frame(&ctx, &mut app, vec![]);
    tx.send((0, Update::Overview(json!({"ready":true})))).unwrap();
    frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    assert!(app.pending.is_none());
    assert_eq!(app.draft.text, "登录后再决定");
    assert!(!rx.try_iter().any(|(_, action)| matches!(action, Action::Send(..))));
}

#[test]
fn appkit_preedit_replacement_and_commit_preserve_chinese_text_without_early_submission() {
    use egui::ImeEvent::{Commit, Disabled, Enabled, Preedit};
    for split in [false, true] {
        let ctx = Context::default();
        let (mut app, rx, _tx, _dir) = test_app(&ctx);
        app.home = json!({"ready":true});
        app.focus_chat();
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![Event::Text("答复 ".into())]);
        frame(
            &ctx,
            &mut app,
            vec![Event::Ime(Enabled), Event::Ime(Preedit("ni".into()))],
        );
        assert_eq!(app.draft.text, "答复 ni");
        frame(&ctx, &mut app, vec![Event::Ime(Preedit("nihao".into()))]);
        assert_eq!(app.draft.text, "答复 nihao");
        // Winit on macOS clears the marked range just before committing the candidate.
        let mut changes = vec![Event::Ime(Disabled)];
        if split {
            frame(&ctx, &mut app, std::mem::take(&mut changes));
        }
        changes.push(Event::Ime(Commit("你好，世界".into())));
        changes.push(key(Key::Enter, Modifiers::NONE));
        frame(&ctx, &mut app, changes);
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.draft.text, "答复 你好，世界");
        assert!(app.pending.is_none());
        assert!(!rx.try_iter().any(|(_, action)| matches!(action, Action::Send(..))));
    }
}
