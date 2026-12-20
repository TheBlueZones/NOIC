use super::*;

#[test]
fn branch_uses_the_servers_turn_number_and_a_distinct_session() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.restore(&demo(json!([
        {"type":"user","n":0,"text":"First question"},
        {"type":"assistant","text":"Intermediate reply"},
        {"type":"user","queued":true,"text":"Correction"},
        {"type":"assistant","text":"First reply"},
        {"type":"turn_end","status":"replied"},
        {"type":"user","n":1,"text":"Second question"},
        {"type":"assistant","text":"Last reply"},
        {"type":"turn_end","status":"replied"}
    ])));
    app.draft.text = "Unsent text".into();
    app.projects.rename("", "Alpha").unwrap();
    app.projects.assign("s1", "Alpha").unwrap();
    app.group = "Alpha".into();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    let actions: Vec<_> = view.0.iter().filter(|(s, _)| s == "@git").collect();
    assert_eq!(actions.len(), 2);
    assert!(actions[0].1.top() > view.get("First reply").bottom());
    click(&ctx, &mut app, actions[0].1.center());
    let prompt = frame(&ctx, &mut app, vec![]);
    assert!(prompt.has("共用") && prompt.has("工作目录"));
    assert!(rx.try_recv().is_err());
    click(&ctx, &mut app, prompt.get("取消").center());
    assert!(rx.try_recv().is_err());
    click(&ctx, &mut app, actions[0].1.center());
    let prompt = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, prompt.get("创建分支").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Branch(0)))));
    assert_eq!(app.draft.text, "Unsent text");
    tx.send((0, Update::Branched("copy".into()))).unwrap();
    app.updates(&ctx);
    assert!(matches!(rx.try_recv(),Ok((1,Action::Open(id))) if id=="copy"));
    assert!(app.draft.is_empty());
    assert_eq!(app.drafts["s1"].draft.text, "Unsent text");
    assert_eq!(app.projects.group("s1"), "Alpha");
    assert_eq!(app.projects.group("copy"), "Alpha");
}

#[test]
fn visible_chat_explains_folder_contention_and_actual_context_without_showing_unknown_usage() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.restore(&demo(json!([{"type":"user","n":0,"text":"test"}])));
    app.tasks = json!({"items":[{"id":"s1","active_peers":2},{"id":"s2","active_peers":4}]});
    app.chat.state["model"] = json!("test-model");
    app.chat.state["context_window"] = json!(100_000);
    app.chat.state["context_tokens"] = json!(72_300);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("同一目录还有 2 个会话在运行"));
    assert!(view.has("上下文 72%"));
    app.chat.state["context_tokens"] = json!(200);
    let small = frame(&ctx, &mut app, vec![]);
    assert!(small.has("上下文 <1%") && !small.has("上下文 0%"));
    app.chat.state["context_window"] = json!(0);
    app.tasks["items"][0]["active_peers"] = json!(0);
    let empty = frame(&ctx, &mut app, vec![]);
    assert!(!empty.has("同一目录") && !empty.has("上下文"));
}

#[test]
fn worktree_link_parks_the_current_draft_and_opens_only_a_new_empty_composer() {
    let ctx = Context::default();
    let (mut app, rx, _tx, dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat
        .restore(&demo(json!([{"type":"user","n":0,"text":"keep this conversation"}])));
    app.tasks = json!({"items":[{"id":"s1","active_peers":1}]});
    app.draft.text = "a private draft".into();
    app.group = "NOIC".into();
    let other = dir.path().join("分支 测试");
    std::fs::create_dir_all(other.join(".git")).unwrap();
    let visible = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, visible.get("查看工作树").center());
    use crate::workbench::Page;
    let (0, Action::Inspect(ticket, Page::Git)) = rx.try_recv().unwrap() else {
        panic!()
    };
    app.workbench.receive(
        ticket,
        Ok(json!({"root":dir.path(),"guard":"guard","worktrees":[
            {"worktree":dir.path(),"branch":"refs/heads/main"},
            {"worktree":other,"branch":"refs/heads/isolated"},
            {"worktree":"/gone","prunable":"missing"},
            {"worktree":"/bare","bare":""},
            {"worktree":"relative"}
        ]})),
    );
    frame(&ctx, &mut app, vec![]);
    let git = frame(&ctx, &mut app, vec![]);
    assert_eq!(git.0.iter().filter(|(s, _)| s == "在此新建对话").count(), 1);
    std::fs::remove_dir(other.join(".git")).unwrap();
    click(&ctx, &mut app, git.get("在此新建对话").center());
    let stale = frame(&ctx, &mut app, vec![]);
    assert!(stale.has("工作树已不可用") && rx.try_recv().is_err());
    assert_eq!(app.draft.text, "a private draft");
    std::fs::create_dir(other.join(".git")).unwrap();
    let fresh = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, fresh.get("在此新建对话").center());
    assert!(matches!(rx.try_recv(), Ok((1, Action::Home(Some(path)))) if std::path::Path::new(&path) == other));
    assert!(rx.try_recv().is_err() && !app.workbench.is_open());
    assert_eq!(app.group, "NOIC");
    assert!(app.draft.is_empty() && app.chat.messages.is_empty());
    assert_eq!(app.drafts.get("s1").unwrap().draft.text, "a private draft");
}

#[test]
fn failed_navigation_cannot_submit_in_the_old_directory_and_can_return_to_the_same_draft() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"real","project":"/previous"});
    app.cwd = Some("/previous".into());
    app.restore_draft();
    app.draft.text = "old draft".into();
    app.draft.replies.push(("quote".into(), "answer".into()));
    assert!(app.navigate(Action::Open("missing".into())));
    let _ = rx.try_recv().unwrap();
    tx.send((1, Update::LoadFailed("session missing".into()))).unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("无法打开会话") && view.has("重试打开"));
    assert!(!view.has("@send") && !view.has("/previous"));
    assert!(!app.accepts_composer_input(&ctx));
    app.send(Submit::Steer);
    assert!(rx.try_recv().is_err());
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("返回上一页").center());
    assert!(matches!(rx.try_recv(),Ok((2,Action::Open(id))) if id=="real"));
    tx.send((
        2,
        Update::Snapshot(json!({"state":{"id":"real","project":"/previous"}})),
    ))
    .unwrap();
    tx.send((2, Update::Overview(json!({"ready":true})))).unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("无法打开会话"));
    assert_eq!(app.draft.text, "old draft");
    assert_eq!(app.draft.replies[0].1, "answer");
    assert_eq!(app.cwd.as_deref(), Some("/previous"));
}

#[test]
fn a_retry_opens_the_failed_target_and_never_uses_a_late_snapshot_or_a_blank_chat() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.tasks = json!({"items":[{"id":"target","title":"Last meeting"}]});
    assert!(app.navigate(Action::Open("older".into())));
    assert!(app.navigate(Action::Open("target".into())));
    rx.try_iter().for_each(drop);
    tx.send((2, Update::LoadFailed("Unavailable".into()))).unwrap();
    tx.send((1, Update::Snapshot(json!({"state":{"id":"older"}})))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("无法打开会话"));
    click(&ctx, &mut app, view.get("重试打开").center());
    assert!(matches!(rx.try_recv(),Ok((3,Action::Open(id))) if id=="target"));
    tx.send((
        3,
        Update::Snapshot(json!({"state":{"id":"target","title":"Last meeting"}})),
    ))
    .unwrap();
    tx.send((3, Update::Overview(json!({"ready":true})))).unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("无法打开会话"));
    assert_eq!(app.chat.state["id"], "target");
    assert!(view.has("@send"));
}

#[test]
fn failed_directory_selection_can_return_to_a_new_chat_with_its_project_and_idea_link() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.group = "Group".into();
    app.linked = Some("Task".into());
    app.cwd = Some("/workspace/one".into());
    app.restore_draft();
    app.draft.text = "not sent".into();
    assert!(app.navigate(Action::Home(Some("/missing".into()))));
    rx.try_iter().for_each(drop);
    tx.send((1, Update::LoadFailed("/missing does not exist.".into())))
        .unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("原工作目录已不存在") && !view.has("/missing"));
    click(&ctx, &mut app, view.get("返回上一页").center());
    assert!(matches!(rx.try_recv(),Ok((2,Action::Home(Some(path)))) if path=="/workspace/one"));
    tx.send((2, Update::Overview(json!({"ready":true})))).unwrap();
    app.updates(&ctx);
    assert_eq!(app.draft.text, "not sent");
    assert_eq!(app.linked.as_deref(), Some("Task"));
    assert_eq!(app.group, "Group");
}

#[test]
fn a_missing_overview_after_snapshot_keeps_the_open_chat_but_failed_reconnect_blocks_submission() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"real"});
    app.restore_draft();
    app.draft.text = "still here".into();
    assert!(app.navigate(Action::Open("real".into())));
    assert!(rx.try_recv().is_ok());
    tx.send((1, Update::Snapshot(json!({"state":{"id":"real"}})))).unwrap();
    tx.send((1, Update::LoadFailed("defaults unavailable".into()))).unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("会话已打开") && view.has("@send"));
    assert!(!app.loading && !app.disconnected);
    assert_eq!(app.draft.text, "still here");
    app.loading = true;
    tx.send((1, Update::LoadFailed("offline".into()))).unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("重新连接") && app.disconnected);
    app.send(Submit::Steer);
    assert_eq!(app.draft.text, "still here");
    assert!(rx.try_recv().is_err());
}
