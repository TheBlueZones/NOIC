use super::*;

#[test]
fn scaled_narrow_window_uses_a_drawer_without_overwriting_the_wide_sidebar_preference() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    let size = vec2(533., 353.);
    let small = |app: &mut App, events| frame_at(&ctx, app, events, size);
    let view = small(&mut app, vec![]);
    assert!(!view.has("新建对话") && view.has("@side"));
    assert!(view.get("@attach").left() < 80.);
    small(&mut app, vec![key(Key::B, Modifiers::COMMAND)]);
    let drawer = small(&mut app, vec![]);
    assert!(drawer.has("新建对话") && drawer.has("设置"));
    assert!(drawer.get("设置").bottom() < size.y);
    small(&mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    let view = small(&mut app, vec![]);
    assert!(!view.has("新建对话"));
    assert!(frame(&ctx, &mut app, vec![]).has("新建对话"));
    app.sidebar = false;
    small(&mut app, vec![key(Key::B, Modifiers::COMMAND)]);
    assert!(small(&mut app, vec![]).has("新建对话"));
    assert!(!frame(&ctx, &mut app, vec![]).has("新建对话"));
    assert!(!small(&mut app, vec![]).has("新建对话"));
}

#[test]
fn a_narrow_window_session_click_reclaims_the_whole_chat_width_and_keeps_the_draft() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.text = "保留未发出的文字".into();
    let item = json!({"id":"history","title":"取回历史","updated":100});
    tx.send((0, Update::Tasks(Ok(json!({"items":[item]}))))).unwrap();
    let size = vec2(620., 410.);
    let view = frame_at(&ctx, &mut app, vec![], size);
    let _ = click_at(&ctx, &mut app, view.get("@side").center(), size);
    let list = frame_at(&ctx, &mut app, vec![], size);
    let next = click_at(&ctx, &mut app, list.get("取回历史").center(), size);
    assert!(matches!(rx.try_recv(), Ok((_, Action::Open(id))) if id == "history"));
    assert!(!next.has("新建对话"));
    assert!(app.drafts.values().any(|d| d.draft.text == "保留未发出的文字"));
    assert!(rx.try_recv().is_err() && app.pending.is_none());
}

#[test]
fn sidebar_surfaces_all_active_sessions_across_projects_without_a_second_rail() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    for name in ["Alpha", "Beta"] {
        app.projects.rename("", name).unwrap();
    }
    app.projects.assign("a", "Alpha").unwrap();
    app.projects.assign("b", "Beta").unwrap();
    tx.send((
        0,
        Update::Tasks(Ok(json!({"items":[
            {"id":"pin","title":"Bookmarked","pinned":true,"updated":10},
            {"id":"idle","title":"Idle","updated":400},
            {"id":"a","title":"Running","busy":true,"updated":40},
            {"id":"b","title":"Check this","status":"waiting","updated":15},
            {"id":"skip","title":"Archived","archived":true,"busy":true,"updated":700},
            {"id":"f","title":"Broken","status":"error","seen":1,"updated":200},
            {"id":"n","title":"Completed","seen":1,"updated":300},
            {"id":"c","title":"Task 3","busy":true,"updated":19},
            {"id":"d","title":"Task 4","busy":true,"updated":14}
        ]}))),
    ))
    .unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(
        view.get("新建对话").left() < 70.,
        "a project tile rail still occupies the left edge"
    );
    let ordered = [
        "置顶",
        "Bookmarked",
        "最近会话",
        "Check this",
        "Running",
        "Task 3",
        "Task 4",
        "Completed",
        "Broken",
        "项目",
    ];
    for names in ordered.windows(2) {
        assert!(view.get(names[0]).top() < view.get(names[1]).top(), "{names:?}");
    }
    assert!(!view.has("Archived"));
    assert!(view.get("Idle").top() > view.get("项目").top());
    let closed = click(&ctx, &mut app, view.get("最近会话").center());
    assert!(closed.get("项目").top() < view.get("项目").top());
    let header = closed.get("最近会话");
    let counts: Vec<_> = closed
        .0
        .iter()
        .filter(|(s, r)| {
            r.left() > header.right()
                && (r.center().y - header.center().y).abs() < 4.
                && s.chars().all(|c| c.is_ascii_digit())
                && !s.is_empty()
        })
        .map(|(s, _)| s.as_str())
        .collect();
    assert_eq!(counts, ["1", "3", "1", "1"]);
    assert!(closed.has("Alpha") && closed.has("Beta"));
}

#[test]
fn only_one_visible_copy_is_highlighted_across_pinned_recent_and_project_rows() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.chat.state = json!({"id":"first"});
    tx.send((
        0,
        Update::Tasks(Ok(json!({"items":[
            {"id":"first","title":"Chosen","pinned":true,"updated":400.},
            {"id":"second","title":"Other","updated":20.}
        ]}))),
    ))
    .unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    let check = |view: &View, copies| {
        let visible: Vec<_> = view.0.iter().filter(|(s, _)| s == "Chosen").collect();
        assert_eq!(visible.len(), copies);
        assert_eq!(view.0.iter().filter(|(s, _)| s == "@selected-session").count(), 1);
        assert!(view.get("@selected-session").contains(visible[0].1.center()));
    };
    check(&view, 3);
    let recent = click(&ctx, &mut app, view.get("置顶").center());
    check(&recent, 2);
    let project = click(&ctx, &mut app, recent.get("最近会话").center());
    check(&project, 1);
    assert!(project.get("Chosen").left() - project.get("未分类").left() > 10.);
}

#[test]
fn recent_filters_leave_the_project_tree_intact_and_cleared_failures_are_still_identifiable() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs_f64();
    let mut tasks = json!({"items":[
        {"id":"run","title":"Project A","busy":true,"updated":100,"since":now-129.,
            "doing":{"kind":"command","text":"not for display","label":"检查运费"}},
        {"id":"todo","title":"Check this","status":"waiting","updated":101},
        {"id":"fail","title":"Test failure","status":"error","seen":1,"updated":180},
        {"id":"done","title":"Test done","seen":1,"updated":160},
        {"id":"old","title":"Previous","updated":8}
    ]});
    tx.send((0, Update::Tasks(Ok(tasks.clone())))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let all = frame(&ctx, &mut app, vec![]);
    assert!(all.has("执行 2m") && all.has("需处理 2") && all.has("未读 1"));
    assert!(!all.has("not for display"));
    let filtered = click(&ctx, &mut app, all.get("运行中 1").center());
    assert!(filtered.get("Project A").top() < filtered.get("项目").top());
    assert!(filtered.get("Test failure").top() > filtered.get("项目").top());
    let attention = click(&ctx, &mut app, filtered.get("需处理 2").center());
    assert!(attention.get("Test failure").top() < attention.get("项目").top());
    assert!(attention.get("Project A").top() > attention.get("项目").top());
    tasks["items"][1]["status"] = json!("replied");
    tasks["items"][2]["seen"] = json!(180);
    tx.send((0, Update::Tasks(Ok(tasks)))).unwrap();
    let cleared = frame(&ctx, &mut app, vec![]);
    assert!(cleared.has("失败"));
    assert!(cleared.get("Project A").top() < cleared.get("项目").top());
}

#[test]
fn number_shortcuts_follow_the_visible_order_once_per_session_and_park_the_draft() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.chat.state = json!({"id":"old"});
    app.tasks = json!({"items":[
        {"id":"running","title":"Active","updated":999.,"busy":true},
        {"id":"old","title":"Old","updated":11.},
        {"id":"ignored","title":"Archived","archived":true,"pinned":true},
        {"id":"pinned","title":"Starred","pinned":true,"updated":10.}
    ]});
    app.draft.text = "not sent".into();
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![key(Key::Num2, Modifiers::NONE)]);
    assert!(rx.try_recv().is_err());
    let mut release = key(Key::Num2, Modifiers::NONE);
    if let Event::Key { pressed, .. } = &mut release {
        *pressed = false;
    }
    frame(&ctx, &mut app, vec![release]);
    frame(&ctx, &mut app, vec![key(Key::Num2, Modifiers::COMMAND)]);
    assert!(matches!(rx.try_recv(), Ok((1, Action::Open(id))) if id == "running"));
    assert!(app.draft.is_empty());
    assert_eq!(app.drafts.get("old").unwrap().draft.text, "not sent");
    assert!(rx.try_recv().is_err());
}

#[test]
fn project_rows_follow_renames_moves_and_equal_size_task_refreshes() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.projects.rename("", "A folder").unwrap();
    app.projects.rename("", "B folder").unwrap();
    app.projects.assign("id", "A folder").unwrap();
    let send = |name: &str, pin: bool| {
        let item = json!({"id":"id", "title":name, "updated":1, "pinned":pin});
        tx.send((0, Update::Tasks(Ok(json!({"items":[item]}))))).unwrap();
    };
    send("First title", false);
    let view = frame(&ctx, &mut app, vec![]);
    let view = click(&ctx, &mut app, view.get("最近会话").center());
    assert!(view.get("First title").bottom() < view.get("B folder").top());
    app.projects.assign("id", "B folder").unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.get("First title").top() > view.get("B folder").bottom());
    app.projects.rename("B folder", "C renamed").unwrap();
    send("Second title", true);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("First title") && !view.has("B folder"));
    assert!(view.has("置顶") && view.has("C renamed"));
    assert_eq!(view.0.iter().filter(|(name, _)| name == "Second title").count(), 2);
    app.projects.delete("C renamed").unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("C renamed") && view.has("未分类"));
}

#[test]
fn first_turn_titles_follow_the_visible_question_without_overwriting_names_or_exposing_attachments() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    let mut body = "下午的潮位是多少？\n请说明时间范围".to_string();
    attachments::append_text(&mut body, "readings.csv", "private data");
    body.push_str("\n\n");
    body.push_str(RESTATE);
    app.chat.state = json!({"id":"one"});
    tx.send((0, Update::Event(json!({"type":"user","text":body,"n":0}))))
        .unwrap();
    app.updates(&ctx);
    assert_eq!(app.title, "下午的潮位是多少？");
    assert_eq!(app.draft_title(), "下午的潮位是多少？");
    tx.send((0, Update::Event(json!({"type":"title","title":"潮位日报"}))))
        .unwrap();
    tx.send((0, Update::Event(json!({"type":"user","text":"补充","queued":true}))))
        .unwrap();
    app.updates(&ctx);
    assert_eq!(app.title, "潮位日报");
    tx.send((
        0,
        Update::Snapshot(json!({"state":{"id":"two","title":""},
        "history":[{"type":"user","text":"海".repeat(200)}]})),
    ))
    .unwrap();
    app.updates(&ctx);
    assert_eq!(app.title, format!("{}…", "海".repeat(79)));
}

#[test]
fn renaming_does_not_change_the_header_until_saved_or_lose_its_draft_to_a_refresh() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.home = json!({"ready":true});
    let session = |title: &str| {
        Update::Snapshot(json!({
            "state":{"id":"one","title":title}, "history":[{"type":"user","text":"预报"}]
        }))
    };
    tx.send((0, session("潮位"))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let menu = frame(&ctx, &mut app, vec![]).get("•••");
    click(&ctx, &mut app, menu.center());
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("保存名称"));
    let name = view
        .0
        .iter()
        .find(|(s, r)| s == "潮位" && r.center().y > 68.)
        .unwrap()
        .1;
    click(&ctx, &mut app, name.right_center() + vec2(2., 0.));
    frame(&ctx, &mut app, vec![key(Key::A, Modifiers::COMMAND)]);
    let edit = frame(&ctx, &mut app, vec![Event::Text("潮位监测".into())]);
    assert!(edit.has("潮位监测"));
    assert_eq!(app.title, "潮位");
    tx.send((0, session("自动命名"))).unwrap();
    let updated = frame(&ctx, &mut app, vec![]);
    assert!(updated.has("潮位监测") && updated.has("自动命名"));
    frame(&ctx, &mut app, vec![Event::Ime(egui::ImeEvent::Enabled)]);
    frame(&ctx, &mut app, vec![Event::Ime(egui::ImeEvent::Preedit("ri".into()))]);
    let commit = vec![
        Event::Ime(egui::ImeEvent::Commit("日".into())),
        key(Key::Enter, Modifiers::NONE),
    ];
    frame(&ctx, &mut app, commit);
    let mut up = key(Key::Enter, Modifiers::NONE);
    if let Event::Key { pressed, .. } = &mut up {
        *pressed = false;
    }
    let view = frame(&ctx, &mut app, vec![up, Event::Ime(egui::ImeEvent::Disabled)]);
    assert!(view.has("潮位监测日") && view.has("保存名称"));
    assert!(
        rx.try_iter()
            .all(|(_, action)| !matches!(action, Action::Session("title", _) | Action::Send(..)))
    );
    frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    assert!(matches!(rx.try_recv(), Ok((0, Action::Session("title", data))) if data["title"] == "潮位监测日"));
    assert_eq!(app.title, "自动命名");
    tx.send((0, Update::Event(json!({"type":"title","title":"潮位监测日"}))))
        .unwrap();
    let next = frame(&ctx, &mut app, vec![]);
    assert_eq!(app.title, "潮位监测日");
    assert!(!next.has("保存名称"));
}

#[test]
fn a_short_window_keeps_export_and_archive_inside_the_menu_at_maximum_zoom() {
    for size in [vec2(533., 353.), vec2(650., 470.), vec2(900., 620.)] {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = test_app(&ctx);
        app.sidebar = false;
        app.home = json!({"ready":false});
        tx.send((
            0,
            Update::Snapshot(json!({
                "state":{"id":"one","title":"潮位日报交接"}, "history":[{"type":"user","text":"预报"}]
            })),
        ))
        .unwrap();
        frame_at(&ctx, &mut app, vec![], size);
        let dots = frame_at(&ctx, &mut app, vec![], size).get("•••");
        click_at(&ctx, &mut app, dots.center(), size);
        let view = frame_at(&ctx, &mut app, vec![], size);
        let window = Rect::from_min_size(Pos2::ZERO, size);
        for label in ["导出会话", "模型与思考", "置顶", "归档"] {
            assert!(window.contains_rect(view.get(label)), "{label} outside {size:?}");
        }
        click_at(&ctx, &mut app, view.get("归档").center(), size);
        assert!(
            rx.try_iter()
                .any(|(_, action)| matches!(action, Action::Session("flag", body)
            if body["name"] == "archived" && body["on"] == true))
        );
    }
}
