use super::*;

#[test]
fn a_lost_connection_dismisses_the_archive_spinner_and_exposes_reconnect() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    let first = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, first.get("会话管理").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Archived))));
    assert!(app.archive.open);
    tx.send((0, Update::Offline("服务已停止".into()))).unwrap();
    frame(&ctx, &mut app, vec![]);
    assert!(!app.archive.open);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("重新连接"));
}

#[test]
fn closing_and_reopening_the_archive_while_loading_does_not_queue_another_full_scan() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    let first = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, first.get("会话管理").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Archived))));
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(!app.archive.open);
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("会话管理").center());
    assert!(app.archive.open);
    assert!(rx.try_recv().is_err());
}

#[test]
fn archive_errors_are_local_retryable_and_large_lists_only_draw_visible_rows() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.text = "keep this draft".into();
    let first = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, first.get("会话管理").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Archived))));
    tx.send((0, Update::Archived(Err("请稍后重试".into())))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let error = frame(&ctx, &mut app, vec![]);
    assert!(app.error.is_empty() && error.has("请稍后重试"));
    click(&ctx, &mut app, error.get("重新读取归档").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Archived))));
    let items: Vec<_> = (0..1500)
        .map(|i| json!({"title":format!("Project {i}"),"id":i.to_string()}))
        .collect();
    tx.send((0, Update::Archived(Ok(json!({"hits":items}))))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let archive = frame(&ctx, &mut app, vec![]);
    assert!(archive.has("Project 0") && !archive.has("Project 90"));
    assert!(archive.0.iter().filter(|(s, _)| s.starts_with("Project")).count() < 25);
    let scroll = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0., -720.),
        modifiers: Modifiers::NONE,
    };
    let center = archive.get("Project 4").center();
    frame(&ctx, &mut app, vec![Event::PointerMoved(center), scroll]);
    for _ in 0..28 {
        frame(&ctx, &mut app, vec![]);
    }
    let scrolled = frame(&ctx, &mut app, vec![]);
    assert!(!scrolled.has("Project 0") && scrolled.has("Project 30"));
    click(&ctx, &mut app, scrolled.get("筛选归档标题").center());
    frame(&ctx, &mut app, vec![Event::Text("project 1499".into())]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("Project 1499") && !view.has("Project 0"));
    assert_eq!(app.draft.text, "keep this draft");
    click(&ctx, &mut app, view.get("Project 1499").center());
    assert!(matches!(rx.try_recv(), Ok((1, Action::Open(id))) if id == "1499"));
    assert!(!app.archive.open);
}

#[test]
fn restoring_a_filtered_trash_entry_waits_for_the_matching_receipt_and_a_separate_open() {
    use crate::bridge::Trash;
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.text = "keep this unsent draft".into();
    let first = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, first.get("会话管理").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Archived))));
    tx.send((0, Update::Archived(Ok(json!({"hits":[]}))))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("废纸篓").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Trash(Trash::List)))));
    let items: Vec<_> = (0..1500)
        .map(
            |i| json!({"title":format!("Project {i}"),"cwd":"/work","id":i.to_string(),"revision":format!("v{i}")}),
        )
        .collect();
    tx.send((0, Update::Trash(Trash::List, Ok(json!({"items":items})))))
        .unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("Project 0") && !view.has("Project 90"));
    assert!(view.0.iter().filter(|(s, _)| s.starts_with("Project")).count() < 20);
    click(&ctx, &mut app, view.get("筛选标题或路径").center());
    frame(&ctx, &mut app, vec![Event::Text("project 1499".into())]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("Project 1499") && !view.has("Project 0"));
    click(&ctx, &mut app, view.get("恢复").center());
    let expected = Trash::Restore("1499".into(), "v1499".into());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Trash(op))) if op == expected));
    tx.send((
        0,
        Update::Trash(Trash::Restore("1499".into(), "old".into()), Ok(json!({"id":"1499"}))),
    ))
    .unwrap();
    let waiting = frame(&ctx, &mut app, vec![]);
    assert!(waiting.has("恢复中") && !waiting.has("已恢复"));
    tx.send((0, Update::Trash(expected, Ok(json!({"id":"1499"}))))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let restored = frame(&ctx, &mut app, vec![]);
    assert!(restored.has("已恢复"));
    assert_eq!(app.draft.text, "keep this unsent draft");
    assert!(rx.try_recv().is_err());
    click(&ctx, &mut app, restored.get("打开").center());
    assert!(matches!(rx.try_recv(), Ok((1, Action::Open(id))) if id == "1499"));
    assert!(!app.archive.open);
}

#[test]
fn a_stale_restore_can_be_refreshed_at_maximum_zoom_without_leaving_the_open_draft() {
    use crate::bridge::Trash;
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.text = "unsent".into();
    app.archive.open = true;
    let size = vec2(534., 354.);
    let render = |app: &mut App| frame_at(&ctx, app, vec![], size);
    render(&mut app);
    let first = render(&mut app);
    click_at(&ctx, &mut app, first.get("废纸篓").center(), size);
    assert!(matches!(rx.try_recv(), Ok((0, Action::Trash(Trash::List)))));
    let items: Vec<_> = (0..80)
        .map(|i| {
            let title = if i == 1 {
                "very long ".repeat(60)
            } else {
                format!("记录{i}")
            };
            json!({"title":title,"cwd":"/work","id":i.to_string(),"revision":"original"})
        })
        .collect();
    tx.send((0, Update::Trash(Trash::List, Ok(json!({"items":items})))))
        .unwrap();
    render(&mut app);
    let view = render(&mut app);
    let first = view.get("恢复").center();
    let buttons: Vec<_> = view.0.iter().filter(|(s, _)| s == "恢复").collect();
    assert!(buttons.len() >= 2);
    assert!(buttons.iter().all(|(_, rect)| (rect.center().x - first.x).abs() < 1.));
    assert!(first.x > size.x * 0.7);
    let end = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0., -8000.),
        modifiers: Modifiers::NONE,
    };
    frame_at(&ctx, &mut app, vec![Event::PointerMoved(first), end], size);
    for _ in 0..28 {
        render(&mut app);
    }
    let scrolled = render(&mut app);
    assert!(scrolled.has("记录79") && !scrolled.has("记录0"));
    let last = scrolled.0.iter().rev().find(|(s, _)| s == "恢复").unwrap().1;
    assert!(last.bottom() < size.y && (last.center().x - first.x).abs() < 1.);
    click_at(&ctx, &mut app, last.center(), size);
    let Ok((0, Action::Trash(op @ Trash::Restore(..)))) = rx.try_recv() else {
        panic!("no restore");
    };
    assert!(op == Trash::Restore("79".into(), "original".into()));
    tx.send((0, Update::Trash(op, Err("废纸篓已变化".into())))).unwrap();
    render(&mut app);
    let failed = render(&mut app);
    for label in ["刷新列表", "废纸篓已变化", "筛选标题或路径", "恢复"] {
        let rect = failed.get(label);
        assert!(rect.top() >= 0. && rect.bottom() <= size.y, "{label} {rect:?}");
    }
    assert_eq!(app.draft.text, "unsent");
    click_at(&ctx, &mut app, failed.get("刷新列表").center(), size);
    assert!(matches!(rx.try_recv(), Ok((0, Action::Trash(Trash::List)))));
    tx.send((0, Update::Trash(Trash::List, Ok(json!({"items":[]})))))
        .unwrap();
    render(&mut app);
    let view = render(&mut app);
    assert!(view.has("废纸篓是空的") && !view.has("废纸篓已变化"));
}

fn session_context(ctx: &Context, app: &mut App, title: &str) -> View {
    let pos = frame(ctx, app, vec![]).get(title).center();
    for pressed in [true, false] {
        let button = Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(ctx, app, vec![Event::PointerMoved(pos), button]);
    }
    frame(ctx, app, vec![])
}

#[test]
fn sidebar_trash_requires_an_explicit_review_and_cancel_keeps_the_current_draft() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.text = "保留未发出的文字".into();
    let item = json!({"id":"history","title":"会话历史","updated":100});
    tx.send((0, Update::Tasks(Ok(json!({"items":[item]}))))).unwrap();
    let menu = session_context(&ctx, &mut app, "会话历史");
    let preview = click(&ctx, &mut app, menu.get("移到废纸篓…").center());
    assert!(preview.has("正在核对会话") && !preview.has("确认移入"));
    assert!(matches!(rx.try_recv(), Ok((0, Action::Trash(_)))));
    click(&ctx, &mut app, preview.get("取消").center());
    assert!(!app.archive.open && rx.try_recv().is_err());
    assert_eq!(app.draft.text, "保留未发出的文字");
}

#[test]
fn sidebar_trash_waits_for_the_matching_receipt_before_offering_undo_in_both_event_orders() {
    use crate::bridge::Trash;
    for event_first in [true, false] {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = test_app(&ctx);
        app.home = json!({"ready":true});
        app.chat.state = json!({"id":"a","title":"original"});
        app.draft.text = "my unsent question".into();
        app.review_removal("a".into());
        let Ok((0, Action::Trash(preview))) = rx.try_recv() else {
            panic!()
        };
        let entry = json!({"id":"a", "title":"核对新版标题", "revision":"first", "project":"/path"});
        tx.send((0, Update::Trash(preview, Ok(entry)))).unwrap();
        frame(&ctx, &mut app, vec![]);
        let review = frame(&ctx, &mut app, vec![]);
        assert!(review.has("核对新版标题") && review.has("/path") && rx.try_recv().is_err());
        click(&ctx, &mut app, review.get("确认移入").center());
        let op = Trash::Move("a".into(), "first".into());
        assert!(matches!(rx.try_recv(), Ok((0, Action::Trash(sent))) if sent == op));
        let event = || tx.send((0, Update::Event(json!({"type":"deleted"})))).unwrap();
        if event_first {
            event();
            let waiting = frame(&ctx, &mut app, vec![]);
            assert!(waiting.has("正在移到废纸篓") && !waiting.has("已移到废纸篓"));
            assert!(rx.try_recv().is_err());
        }
        let moved = json!({"ok":true,"trash":{"id":"a","revision":"receipt"}});
        tx.send((0, Update::Trash(op, Ok(moved)))).unwrap();
        if !event_first {
            event();
        }
        let notice = frame(&ctx, &mut app, vec![]);
        assert!(matches!(rx.try_recv(), Ok((1, Action::Home(None)))));
        assert!(app.chat.state.is_null() && app.error.is_empty());
        assert!(app.drafts.values().any(|d| d.draft.text == "my unsent question"));
        assert!(notice.has("已移到废纸篓"));
        tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
        let notice = frame(&ctx, &mut app, vec![]);
        click(&ctx, &mut app, notice.get("撤销").center());
        let op = Trash::Undo("a".into(), "receipt".into());
        assert!(matches!(rx.try_recv(), Ok((1, Action::Trash(sent))) if sent == op));
        app.draft.text = "另一段草稿".into();
        tx.send((1, Update::Trash(op, Ok(json!({"id":"a"}))))).unwrap();
        let restored = frame(&ctx, &mut app, vec![]);
        assert!(restored.has("已恢复会话") && restored.has("打开会话"));
        assert_eq!(app.draft.text, "另一段草稿");
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn stale_trash_reviews_cannot_reenable_confirmation_or_apply_a_failed_request_twice() {
    use crate::bridge::Trash;
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"active"});
    app.draft.text = "another message".into();
    app.review_removal("b".into());
    let Ok((0, Action::Trash(first))) = rx.try_recv() else {
        panic!()
    };
    frame(&ctx, &mut app, vec![]);
    let checking = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, checking.get("取消").center());
    app.review_removal("b".into());
    let Ok((0, Action::Trash(second))) = rx.try_recv() else {
        panic!()
    };
    let preview = json!({"id":"b","title":"other","revision":"r"});
    tx.send((0, Update::Trash(first, Ok(preview.clone())))).unwrap();
    let still_checking = frame(&ctx, &mut app, vec![]);
    assert!(still_checking.has("正在核对会话") && !still_checking.has("确认移入"));
    tx.send((0, Update::Trash(second, Ok(preview)))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let reviewed = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, reviewed.get("确认移入").center());
    let op = Trash::Move("b".into(), "r".into());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Trash(sent))) if sent == op));
    tx.send((0, Update::Trash(op, Err("会话有更新".into())))).unwrap();
    let failed = frame(&ctx, &mut app, vec![]);
    assert!(failed.has("会话有更新") && !failed.has("确认移入") && !failed.has("撤销"));
    assert_eq!(app.chat.state["id"], "active");
    assert_eq!(app.draft.text, "another message");
    assert!(rx.try_recv().is_err());
}

#[test]
fn sidebar_trash_does_not_offer_to_remove_a_busy_or_waiting_conversation() {
    for state in [json!({"busy":true}), json!({"pendingInteraction":true})] {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = test_app(&ctx);
        app.home = json!({"ready":true});
        let mut item = json!({"id":"active","title":"当前工作","updated":100});
        item.as_object_mut().unwrap().extend(state.as_object().unwrap().clone());
        tx.send((0, Update::Tasks(Ok(json!({"items":[item]}))))).unwrap();
        let menu = session_context(&ctx, &mut app, "当前工作");
        click(&ctx, &mut app, menu.get("移到废纸篓…").center());
        assert!(!app.archive.open && rx.try_recv().is_err());
    }
}
