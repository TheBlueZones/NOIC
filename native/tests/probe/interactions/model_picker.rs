use super::*;

#[test]
fn the_model_menu_distinguishes_empty_failed_and_available_choices_before_selection() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.restore(&demo(json!([{"type":"user","text":"test","n":0}])));
    app.chat.state["model"] = json!("offline-A");
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("offline-A").center());
    let menu = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, menu.get("获取模型列表").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Models))));
    assert!(matches!(app.models.list, List::Loading));
    assert!(frame(&ctx, &mut app, vec![]).has("正在获取模型列表"));
    tx.send((0, Update::Models(Err("没有连接".into())))).unwrap();
    let menu = frame(&ctx, &mut app, vec![]);
    assert!(menu.has("没有连接") && app.error.is_empty());
    click(&ctx, &mut app, menu.get("重新获取模型").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Models))));
    tx.send((0, Update::Models(Ok(json!({"models":[]}))))).unwrap();
    let menu = frame(&ctx, &mut app, vec![]);
    assert!(menu.has("当前服务没有返回可选模型"));
    click(&ctx, &mut app, menu.get("刷新模型列表").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Models))));
    tx.send((0, Update::Models(Ok(json!({"models":["offline-A","offline-B"]})))))
        .unwrap();
    let menu = frame(&ctx, &mut app, vec![]);
    assert!(menu.has("offline-B") && rx.try_recv().is_err());
    assert_eq!(app.chat.state["model"], "offline-A");
    let settled = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, settled.get("offline-B").center());
    assert!(matches!(
        rx.try_recv(),
        Ok((0, Action::Session("config", data))) if data == json!({"key":"model","value":"offline-B"})
    ));
    assert!(rx.try_recv().is_err());
}

#[test]
fn choosing_a_model_for_a_new_draft_neither_starts_a_session_nor_sends_the_message() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true, "model":"offline-A", "models_scope":"test-connection",
                      "efforts":["low","high"], "reasoning_effort":"high"});
    app.draft.text = "用户还在起草这条消息".into();
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("offline-A · high").center());
    let menu = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, menu.get("获取模型列表").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Models))));
    let mut models: Vec<_> = (0..1500).map(|i| format!("offline-{i}")).collect();
    models.push("offline-Blue".into());
    tx.send((
        0,
        Update::Models(Ok(json!({
            "models":models, "models_scope":"test-connection", "efforts":{"offline-Blue":["low","medium"]}
        }))),
    ))
    .unwrap();
    let menu = frame(&ctx, &mut app, vec![]);
    assert!(menu.0.len() < 150 && menu.has("筛选模型") && !menu.has("offline-Blue"));
    let menu = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, menu.get("筛选模型").center());
    frame(&ctx, &mut app, vec![Event::Text("BLUE".into())]);
    let menu = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, menu.get("offline-Blue").center());
    let chip = frame(&ctx, &mut app, vec![]);
    assert!(chip.has("offline-Blue"));
    assert!(rx.try_recv().is_err() && app.chat.state.is_null());
    assert_eq!(app.draft.text, "用户还在起草这条消息");
    assert_eq!(app.home["model"], "offline-A");
    click(&ctx, &mut app, chip.get("offline-Blue · 默认").center());
    let menu = frame(&ctx, &mut app, vec![]);
    assert!(menu.has("low") && menu.has("medium") && !menu.has("high"));
    click(&ctx, &mut app, menu.get("low").center());
    let chip = frame(&ctx, &mut app, vec![]);
    assert!(chip.has("offline-Blue · low"));
    assert!(rx.try_recv().is_err() && app.chat.state.is_null());
    assert_eq!(app.home["reasoning_effort"], "high");
    assert_eq!(ctx.memory(|m| m.focused()), Some(egui::Id::new("input-message")));
    app.send(Submit::Steer);
    let Ok((0, Action::Send(body, crate::bridge::Recipient::New(target)))) = rx.try_recv() else {
        panic!("missing choice");
    };
    assert_eq!(clean_prompt(text(&body["text"])), "用户还在起草这条消息");
    let first = target.picked.unwrap();
    assert_eq!(first.scope, "test-connection");
    assert_eq!(first.model, "offline-Blue");
    assert_eq!(first.effort.as_deref(), Some("low"));
}

#[test]
fn active_turn_model_changes_are_labeled_as_queued_and_use_pending_capabilities() {
    let ctx = Context::default();
    let (mut app, rx, _, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.restore(&demo(json!([{"type":"user","text":"test","n":0}])));
    app.chat.state["busy"] = json!(true);
    app.chat.state["model"] = json!("offline-A");
    app.chat.state["reasoning_effort"] = json!("high");
    app.chat.state["efforts"] = json!(["low", "medium"]);
    app.chat.state["pending"] = json!({"model":"offline-B","reasoning_effort":"low"});
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("下一轮 · offline-B · low"));
    click(&ctx, &mut app, view.get("下一轮 · offline-B · low").center());
    let menu = frame(&ctx, &mut app, vec![]);
    assert!(menu.has("offline-A") && menu.has("medium"));
    click(&ctx, &mut app, menu.get("medium").center());
    assert!(matches!(
        rx.try_recv(),
        Ok((0, Action::Session("config", data))) if data == json!({"key":"reasoning_effort","value":"medium"})
    ));
    assert!(app.chat.state["model"] == "offline-A" && app.chat.state["reasoning_effort"] == "high");
}

#[test]
fn unsent_choices_follow_only_their_draft_and_connection() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    let home = json!({"ready":true,"model":"offline-A","reasoning_effort":"high",
                      "models_scope":"local","efforts":["low", "high"]});
    app.new_chat("甲".into());
    tx.send((1, Update::Overview(home.clone()))).unwrap();
    app.updates(&ctx);
    app.draft.text = "甲项目".into();
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("offline-A · high").center());
    let menu = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, menu.get("low").center());
    assert!(frame(&ctx, &mut app, vec![]).has("offline-A · low"));
    app.new_chat("乙".into());
    tx.send((2, Update::Overview(home.clone()))).unwrap();
    assert!(frame(&ctx, &mut app, vec![]).has("offline-A · high"));
    assert!(app.draft.text.is_empty());
    app.new_chat("甲".into());
    tx.send((3, Update::Overview(home.clone()))).unwrap();
    assert!(frame(&ctx, &mut app, vec![]).has("offline-A · low"));
    assert_eq!(app.draft.text, "甲项目");
    let mut changed = home;
    changed["models_scope"] = json!("new-connection");
    tx.send((3, Update::Overview(changed))).unwrap();
    assert!(frame(&ctx, &mut app, vec![]).has("offline-A · high"));
    assert!(app.error.contains("连接已更改"));
    assert_eq!(app.draft.text, "甲项目");
    assert!(app.models.first.is_none());
}

#[test]
fn a_local_catalog_must_not_leak_across_model_connections_or_disappear_on_same_session_refresh() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    let state = json!({"state":{"id":"1","model":"offline-A","models_scope":"here"}});
    tx.send((0, Update::Snapshot(state.clone()))).unwrap();
    app.updates(&ctx);
    app.models.list = List::Loading;
    tx.send((
        0,
        Update::Models(Ok(json!({"models_scope":"earlier","models":["other"]}))),
    ))
    .unwrap();
    app.updates(&ctx);
    assert!(matches!(app.models.list, List::Failed(_)));
    app.models.list = List::Loading;
    tx.send((0, Update::Models(Ok(json!({"models_scope":"here","models":["a","b"]})))))
        .unwrap();
    tx.send((0, Update::Snapshot(state))).unwrap();
    app.updates(&ctx);
    assert!(matches!(&app.models.list, List::Ready(items) if items.len() == 2));
}

fn saved_connections() -> Value {
    json!({"ready":true, "model":"offline-main", "connection":"a", "models_scope":"a-scope",
        "native_diagram_guide":false,
    "connection_names":{"a":"个人空间","b":"编辑组","other":"尚未配置"},
    "connection_choices":[
        {"id":"a","name":"个人空间","model":"offline-main","scope":"a-scope"},
        {"id":"b","name":"编辑组","model":"offline-review","scope":"b-scope"},
        {"id":"other","name":"尚未配置","model":null,"scope":"other-scope"}
    ]})
}

fn saved_connections_picker(ctx: &Context, app: &mut App) -> View {
    app.home = saved_connections();
    app.draft.text = "编辑中的草稿".into();
    app.preferences.show(ctx, false);
    frame(ctx, app, vec![]);
    let view = frame(ctx, app, vec![]);
    let prefs = click(ctx, app, view.get("连接").center());
    assert!(prefs.has("个人空间"));
    click(ctx, app, prefs.get("切换连接…").center())
}

#[test]
fn inspecting_saved_connections_does_not_change_the_default_or_read_credentials() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    let list = saved_connections_picker(&ctx, &mut app);
    assert!(list.has("编辑组") && list.has("offline-review") && list.has("缺少默认模型"));
    assert!(!list.has("b-scope"));
    let picked = click(&ctx, &mut app, list.get("编辑组").center());
    assert!(picked.has("设为默认"));
    click(&ctx, &mut app, picked.get("返回").center());
    assert!(rx.try_recv().is_err());
    assert_eq!(app.draft.text, "编辑中的草稿");
    assert_eq!(app.home["connection"], "a");
}

#[test]
fn only_the_matching_acknowledgement_releases_the_first_send_after_switching() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    let list = saved_connections_picker(&ctx, &mut app);
    let expected = app.draft.payload(false, false).unwrap();
    let shown = click(&ctx, &mut app, list.get("编辑组").center());
    click(&ctx, &mut app, shown.get("设为默认").center());
    let Ok((_, Action::Activate(choice))) = rx.try_recv() else {
        panic!("missing explicit activation");
    };
    assert_eq!(choice.id, "b");
    assert_eq!(choice.model.as_deref(), Some("offline-review"));
    app.preferences.open = false;
    tx.send((u64::MAX, Update::Activated("a".into(), Ok(())))).unwrap();
    frame(&ctx, &mut app, vec![]);
    app.send(Submit::Steer);
    assert!(rx.try_recv().is_err() && app.pending.is_none());
    assert_eq!(app.draft.text, "编辑中的草稿");

    let mut latest = saved_connections();
    latest["connection"] = json!("b");
    latest["models_scope"] = json!("b-scope");
    latest["model"] = json!("offline-review");
    tx.send((0, Update::Overview(latest))).unwrap();
    tx.send((u64::MAX, Update::Activated("b".into(), Ok(())))).unwrap();
    frame(&ctx, &mut app, vec![]);
    assert!(rx.try_recv().is_err());
    app.send(Submit::Steer);
    let Ok((_, Action::Send(body, crate::bridge::Recipient::New(new)))) = rx.try_recv() else {
        panic!("missing new session");
    };
    assert_eq!(new.scope, "b-scope");
    assert_eq!(body, expected);
}

#[test]
fn switching_the_default_preserves_the_active_session_and_explains_failures_in_place() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.chat.state = json!({"id":"running","connection":"a","model":"offline-main","models_scope":"a-scope"});
    let list = saved_connections_picker(&ctx, &mut app);
    let picked = click(&ctx, &mut app, list.get("编辑组").center());
    click(&ctx, &mut app, picked.get("设为默认").center());
    assert!(matches!(rx.try_recv(), Ok((_, Action::Activate(_)))));
    tx.send((u64::MAX, Update::Activated("b".into(), Err("连接已更改，请重新选择。"))))
        .unwrap();
    let failed = frame(&ctx, &mut app, vec![]);
    assert!(failed.has("连接已更改") && failed.has("个人空间"));
    assert_eq!(app.home["connection"], "a");
    let again = click(&ctx, &mut app, failed.get("切换连接…").center());
    let picked = click(&ctx, &mut app, again.get("编辑组").center());
    click(&ctx, &mut app, picked.get("设为默认").center());
    assert!(matches!(rx.try_recv(), Ok((_, Action::Activate(_)))));
    let mut latest = saved_connections();
    latest["connection"] = json!("b");
    latest["models_scope"] = json!("b-scope");
    latest["model"] = json!("offline-review");
    tx.send((0, Update::Overview(latest))).unwrap();
    tx.send((u64::MAX, Update::Activated("b".into(), Ok(())))).unwrap();
    let applied = frame(&ctx, &mut app, vec![]);
    assert!(applied.has("当前对话") && applied.has("新对话默认连接已更新"));
    assert_eq!(app.chat.state["connection"], "a");
    assert_eq!(app.draft.text, "编辑中的草稿");
    assert!(rx.try_recv().is_err());
    app.send(Submit::Steer);
    assert!(
        matches!(rx.try_recv(), Ok((_, Action::Send(_, crate::bridge::Recipient::Session(id)))) if id == "running")
    );
}

#[test]
fn the_new_conversation_model_menu_can_open_saved_connections_without_starting_a_session() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = saved_connections();
    app.draft.text = "先看可用连接".into();
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("offline-main · 个人空间").center());
    let menu = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, menu.get("切换默认连接…").center());
    let choices = frame(&ctx, &mut app, vec![]);
    assert!(choices.has("编辑组") && choices.has("设为默认"));
    assert!(app.preferences.open && !egui::Popup::is_any_open(&ctx));
    assert_eq!(app.draft.text, "先看可用连接");
    assert!(rx.try_recv().is_err() && app.pending.is_none());
}
