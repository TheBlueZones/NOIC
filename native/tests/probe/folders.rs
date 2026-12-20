//! Changing the destination is separate from creating a session, trusting a project or submitting a draft.
use super::*;

fn recent() -> Value {
    json!({"ready":true,"projects":[
        {"path":"/work/海棠","name":"海棠","count":3},
        {"path":"/work/旧目录","name":"旧目录","missing":true}
    ]})
}

fn choose(ctx: &Context, app: &mut App, label: &str) {
    let view = frame(ctx, app, vec![]);
    click(ctx, app, view.get(label).center());
}

#[test]
fn changing_folders_can_copy_an_unsent_draft_and_all_attachments_but_never_sends_or_trusts() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = recent();
    app.restore_draft();
    app.draft.text = "这是草稿".into();
    app.draft.replies.push(("选中的文本".into(), "核对".into()));
    app.attach(vec![Input::Text("相关记录".into())]);
    for _ in 0..100 {
        frame(&ctx, &mut app, vec![]);
        if app.draft.attachments[0].result.is_some() {
            break;
        }
    }
    choose(&ctx, &mut app, "独立工作区");
    let picker = frame(&ctx, &mut app, vec![]);
    assert!(picker.has("选择文件夹") && picker.has("最近目录") && picker.has("旧目录"));
    choose(&ctx, &mut app, "旧目录");
    assert!(rx.try_recv().is_err());
    choose(&ctx, &mut app, "复制当前草稿");
    choose(&ctx, &mut app, "海棠");
    assert!(matches!(rx.try_recv(), Ok((1,Action::Home(Some(path)))) if path == "/work/海棠"));
    assert!(app.loading && app.draft.is_empty());
    tx.send((1, Update::Overview(recent()))).unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("信任并加载") && view.has("用户权限") && view.has("海棠"));
    assert_eq!(app.draft.text, "这是草稿");
    assert_eq!(app.draft.replies.len(), 1);
    assert_eq!(app.draft.attachments.len(), 1);
    app.draft.text.push_str("，已切换");
    assert!(rx.try_recv().is_err() && app.chat.state.is_null());
    assert!(app.navigate(Action::Home(None)));
    tx.send((2, Update::Overview(recent()))).unwrap();
    app.updates(&ctx);
    assert_eq!(app.draft.text, "这是草稿");
    assert_eq!(app.draft.replies[0].0, "选中的文本");
    assert_eq!(app.draft.attachments.len(), 1);
}

#[test]
fn chooser_opens_by_shortcut_and_never_overwrites_an_existing_destination_draft() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = recent();
    app.cwd = Some("/work/海棠".into());
    app.restore_draft();
    app.draft.text = "目标中已有的内容".into();
    assert!(app.navigate(Action::Home(None)));
    tx.send((1, Update::Overview(recent()))).unwrap();
    app.updates(&ctx);
    assert!(matches!(rx.try_recv(), Ok((1, Action::Home(None)))));
    app.draft.text = "待带过去的内容".into();
    frame(&ctx, &mut app, vec![key(Key::O, Modifiers::COMMAND)]);
    choose(&ctx, &mut app, "复制当前草稿");
    choose(&ctx, &mut app, "海棠");
    tx.send((2, Update::Overview(recent()))).unwrap();
    app.updates(&ctx);
    assert_eq!(app.draft.text, "目标中已有的内容");
    assert!(app.error.contains("已有草稿"));
    assert!(matches!(rx.try_recv(), Ok((2, Action::Home(Some(_))))));
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_new_conversation_in_the_same_folder_leaves_the_open_session_and_its_draft_in_place() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = recent();
    app.chat.restore(&demo(json!([{"type":"user","text":"test","n":0}])));
    let id = text(&app.chat.state["id"]).to_owned();
    app.cwd = Some("/work/海棠".into());
    app.group = "项目记录".into();
    app.restore_draft();
    app.draft.text = "等我回来".into();
    choose(&ctx, &mut app, "海棠");
    choose(&ctx, &mut app, "在此目录新建对话");
    assert!(matches!(rx.try_recv(), Ok((1,Action::Home(Some(path)))) if path == "/work/海棠"));
    tx.send((1, Update::Overview(recent()))).unwrap();
    app.updates(&ctx);
    assert!(app.draft.is_empty() && app.chat.state.is_null());
    assert_eq!(app.group, "项目记录");
    assert!(app.navigate(Action::Open(id.clone())));
    tx.send((2, Update::Snapshot(json!({"state":{"id":id,"project":"/work/海棠"}}))))
        .unwrap();
    tx.send((2, Update::Overview(recent()))).unwrap();
    app.updates(&ctx);
    assert_eq!(app.draft.text, "等我回来");
}

#[test]
fn compact_trust_and_the_entire_composer_fit_together_and_use_disambiguated_names() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true,"model":"offline","projects":[
        {"path":"/work/海棠","name":"work/海棠"},{"path":"/else/海棠","name":"else/海棠"}
    ]});
    app.cwd = Some("/work/海棠".into());
    let size = vec2(533., 353.);
    frame_at(&ctx, &mut app, vec![], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    assert!(!view.has("Enter 发送"));
    let hint = view.get("请先选择是否加载项目指令");
    assert!(hint.bottom() < size.y, "{hint:?}");
    assert!(view.get("信任并加载").top() > 0.);
    assert!(view.has("work/海棠"));
    let name = view.get("work/海棠");
    let attach = view.get("@attach");
    assert!(name.left() - attach.right() < 53., "{attach:?} {name:?}");
}

#[test]
fn explicitly_copying_a_new_draft_keeps_its_model_only_on_the_same_connection() {
    for scope in ["local", "other"] {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = test_app(&ctx);
        app.home = recent();
        app.home["models_scope"] = json!("local");
        app.home["model"] = json!("offline-A");
        app.restore_draft();
        app.updates(&ctx);
        app.draft.text = "需要检查型号".into();
        app.models.first = Some(crate::bridge::FirstModel {
            scope: "local".into(),
            model: "offline-B".into(),
            effort: Some("low".into()),
        });
        choose(&ctx, &mut app, "独立工作区");
        choose(&ctx, &mut app, "复制当前草稿");
        choose(&ctx, &mut app, "海棠");
        assert!(matches!(rx.try_recv(), Ok((1, Action::Home(Some(_))))));
        let mut loaded = app.home.clone();
        loaded["models_scope"] = json!(scope);
        tx.send((1, Update::Overview(loaded))).unwrap();
        let view = frame(&ctx, &mut app, vec![]);
        assert_eq!(view.has("offline-B · low"), scope == "local");
        assert_eq!(app.error.contains("连接已更改"), scope != "local");
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn a_return_batched_with_a_dialog_shortcut_never_submits_the_draft_behind_it() {
    for shortcut in [Key::O, Key::K, Key::Comma] {
        let ctx = Context::default();
        let (mut app, rx, _tx, _dir) = test_app(&ctx);
        app.home = recent();
        app.draft.text = "不应提交".into();
        frame(&ctx, &mut app, vec![]);
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("input-message")));
        frame(
            &ctx,
            &mut app,
            vec![key(shortcut, Modifiers::COMMAND), key(Key::Enter, Modifiers::NONE)],
        );
        assert!(
            !rx.try_iter().any(|(_, action)| matches!(action, Action::Send(..))),
            "{shortcut:?}"
        );
        assert!(app.pending.is_none());
        assert_eq!(app.draft.text, "不应提交");
    }
}
