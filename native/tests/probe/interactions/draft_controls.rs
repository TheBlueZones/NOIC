use super::*;

fn edit_and_undo(ctx: &Context, app: &mut App, id: egui::Id, edit: &str) {
    frame(ctx, app, vec![]);
    ctx.memory_mut(|m| m.request_focus(id));
    frame(ctx, app, vec![Event::Text(edit.into())]);
    assert!(app.draft.text.contains(edit) || app.draft.replies.iter().any(|(_, r)| r.contains(edit)));
    frame(ctx, app, vec![key(Key::Z, Modifiers::COMMAND)]);
}

#[test]
fn undo_cannot_return_a_message_from_a_different_conversation() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"private"});
    app.restore_draft();
    app.draft.text = "private text".into();
    let id = egui::Id::new("input-message");
    edit_and_undo(&ctx, &mut app, id, " in A");
    assert_eq!(app.draft.text, "private text");
    assert!(app.navigate(Action::Open("work".into())));
    tx.send((1, Update::Snapshot(json!({"state":{"id":"work"}})))).unwrap();
    tx.send((1, Update::Overview(json!({"ready":true})))).unwrap();
    frame(&ctx, &mut app, vec![]);
    assert!(app.draft.text.is_empty());
    edit_and_undo(&ctx, &mut app, id, "in B");
    assert!(app.draft.text.is_empty(), "{:?}", app.draft.text);
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert!(app.draft.text.is_empty());
    }
}

#[test]
fn undo_starts_empty_after_a_successful_send_in_the_same_conversation() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    app.draft.text = "sent text".into();
    let id = egui::Id::new("input-message");
    edit_and_undo(&ctx, &mut app, id, " one");
    app.send(Submit::Steer);
    tx.send((0, Update::Sent)).unwrap();
    frame(&ctx, &mut app, vec![]);
    assert!(app.draft.text.is_empty());
    edit_and_undo(&ctx, &mut app, id, "second");
    assert!(app.draft.text.is_empty(), "{:?}", app.draft.text);
}

#[test]
fn removing_a_quote_never_transfers_its_answer_to_the_next_quote_via_undo() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.replies = vec![("First".into(), "private answer".into())];
    let id = egui::Id::new(("quote-reply", 0usize));
    edit_and_undo(&ctx, &mut app, id, " old");
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("×").center());
    assert!(app.draft.replies.is_empty());
    app.draft.replies.push(("Second".into(), "public".into()));
    edit_and_undo(&ctx, &mut app, id, " new");
    assert_eq!(app.draft.replies[0].1, "public");
}

#[test]
fn undo_tracks_the_same_answer_after_a_row_shift_and_expanded_edit() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.replies = vec![("First".into(), "private".into()), ("Second".into(), "public".into())];
    frame(&ctx, &mut app, vec![]);
    let second = egui::Id::new(("quote-reply", 1usize));
    ctx.memory_mut(|m| m.request_focus(second));
    frame(&ctx, &mut app, vec![Event::Text(" edited".into())]);
    assert_eq!(app.draft.replies[1].1, "public edited");
    app.draft.remove_reply(&ctx, 0);
    let size = vec2(605., 420.);
    frame_at(&ctx, &mut app, vec![], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    click_at(&ctx, &mut app, view.get("1 条引用").center(), size);
    frame_at(&ctx, &mut app, vec![], size);
    assert!(app.editor.is_some());
    frame_at(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)], size);
    assert_eq!(app.draft.replies[0].1, "public");
    frame_at(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)], size);
    assert!(app.editor.is_none());
    frame(&ctx, &mut app, vec![]);
    ctx.memory_mut(|m| m.request_focus(egui::Id::new(("quote-reply", 0usize))));
    frame(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT)]);
    assert_eq!(app.draft.replies[0].1, "public edited");
}

#[test]
fn refreshing_the_same_chat_or_rejecting_a_send_keeps_local_undo() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    app.draft.text = "draft".into();
    let id = egui::Id::new("input-message");
    frame(&ctx, &mut app, vec![]);
    ctx.memory_mut(|m| m.request_focus(id));
    frame(&ctx, &mut app, vec![Event::Text(" edit".into())]);
    app.send(Submit::Steer);
    tx.send((0, Update::Snapshot(json!({"state":{"id":"one"}})))).unwrap();
    tx.send((0, Update::Rejected("rejected".into()))).unwrap();
    frame(&ctx, &mut app, vec![]);
    assert_eq!(app.draft.text, "draft edit");
    ctx.memory_mut(|m| m.request_focus(id));
    frame(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(app.draft.text, "draft");
}

#[test]
fn inline_and_expanded_body_editors_share_history_within_one_draft() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.text = "first\nsecond".into();
    let id = egui::Id::new("input-message");
    frame(&ctx, &mut app, vec![]);
    ctx.memory_mut(|m| m.request_focus(id));
    frame(&ctx, &mut app, vec![Event::Text(" line".into())]);
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("@expand").center());
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(app.draft.text, "first\nsecond");
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![]);
    ctx.memory_mut(|m| m.request_focus(id));
    frame(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT)]);
    assert_eq!(app.draft.text, "first\nsecond line");
}

#[test]
fn comparing_draft_versions_is_explicit_and_rechecks_both_sides_before_replacing_text() {
    let ctx = Context::default();
    let (mut app, rx, _tx, dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    app.local.flush("initial");
    let path = std::fs::read_dir(dir.path().join("native-drafts"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|s| s == "txt"))
        .unwrap();
    app.draft.text = "my edit".into();
    app.draft.replies.push(("note".into(), "keep my answer".into()));
    std::fs::write(&path, "from the other window").unwrap();
    app.local.flush(&app.draft.text);
    let act = |a: &mut App, label: &str| {
        frame(&ctx, a, vec![]);
        let view = frame(&ctx, a, vec![]);
        assert!(view.has(label), "missing {label}");
        click(&ctx, a, view.get(label).center());
        frame(&ctx, a, vec![])
    };
    let view = act(&mut app, "查看两个版本");
    assert!(view.has("草稿冲突") && view.has("my edit"));
    let view = act(&mut app, "本机已存");
    assert!(view.has("from the other window"));
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "from the other window");
    assert_eq!(app.draft.text, "my edit");
    act(&mut app, "查看两个版本");
    act(&mut app, "本机已存");
    std::fs::write(&path, "newer text").unwrap();
    let view = act(&mut app, "载入已存正文");
    assert!(view.has("内容又有变化") && view.has("newer text"));
    assert_eq!(app.draft.text, "my edit");
    let view = act(&mut app, "合并预览");
    assert!(view.has("my edit") && view.has("newer text"));
    act(&mut app, "合并并保存");
    assert_eq!(app.draft.text, "newer text\n\nmy edit");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), app.draft.text);
    assert_eq!(app.draft.replies[0].1, "keep my answer");
    assert_eq!(app.local.hint(&app.draft.text), Some("正文已暂存"));
    assert!(!rx.try_iter().any(|(_, m)| matches!(m, Action::Send(..))));
}

fn draft_control(ctx: &Context, app: &mut App, label: &str) -> Rect {
    // The directory scan runs on a worker. A headless test can render dozens of frames before it gets a timeslice.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let view = frame(ctx, app, vec![]);
        if let Some((_, rect)) = view.0.iter().find(|(s, _)| s == label) {
            return *rect;
        }
        assert!(std::time::Instant::now() < deadline, "missing {label}: {:?}", view.0);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn saved_drafts_are_previewed_only_on_selection_and_removed_only_after_confirmation() {
    let ctx = Context::default();
    let (mut app, rx, _tx, dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.tasks = json!({"items":[{"id":"one","title":"Dashboard design"},{"id":"two","title":"Other notes"}]});
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    app.draft.text = "saved copy of other conversation".into();
    app.leave_draft();
    app.chat.state = json!({"id":"two"});
    app.restore_draft();
    app.draft.text = "keep typing".into();
    app.draft.replies.push(("Quote".into(), "Answer".into()));
    app.local.flush(&app.draft.text);
    let folder = dir.path().join("native-drafts");
    let unknown = folder.join("manual.txt");
    std::fs::write(&unknown, "unrelated").unwrap();
    let count = || {
        std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|s| s == "txt"))
            .count()
    };
    assert_eq!(count(), 3);
    app.sidebar = false;
    frame(&ctx, &mut app, vec![key(Key::Comma, Modifiers::COMMAND)]);
    let act = |a: &mut App, label: &str| {
        let rect = draft_control(&ctx, a, label);
        click(&ctx, a, rect.center());
        frame(&ctx, a, vec![])
    };
    let view = act(&mut app, "草稿");
    assert!(!view.has("unrelated") && !view.has("saved copy of other conversation"));
    let view = act(&mut app, "Dashboard design");
    assert!(view.has("saved copy of other conversation"));
    act(&mut app, "删除…");
    act(&mut app, "取消");
    assert_eq!(count(), 3);
    act(&mut app, "删除…");
    act(&mut app, "确认删除");
    assert_eq!(count(), 2);
    assert_eq!(app.draft.text, "keep typing");
    act(&mut app, "Other notes");
    act(&mut app, "删除…");
    act(&mut app, "确认删除");
    assert!(app.draft.text.is_empty());
    assert_eq!(app.draft.replies[0].1, "Answer");
    eframe::App::on_exit(&mut app, None);
    assert_eq!(count(), 1);
    assert_eq!(std::fs::read_to_string(unknown).unwrap(), "unrelated");
    assert!(rx.try_recv().is_err());
}

#[test]
fn saved_draft_list_uses_the_full_settings_height_after_loading() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.sidebar = false;
    let mut rows = vec![];
    for n in 0..18 {
        let id = format!("chat{n}");
        app.chat.state = json!({"id":id});
        app.restore_draft();
        app.draft.text = "pending".into();
        app.leave_draft();
        rows.push(json!({"id":id,"title":format!("Saved conversation {n}")}));
    }
    app.tasks = json!({"items":rows});
    frame(&ctx, &mut app, vec![key(Key::Comma, Modifiers::COMMAND)]);
    let settings = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, settings.get("草稿").center());
    draft_control(&ctx, &mut app, "已保存 18 份 · 选择后查看正文");
    let view = frame(&ctx, &mut app, vec![]);
    let shown = view
        .0
        .iter()
        .filter(|(name, _)| name.starts_with("Saved conversation "))
        .count();
    assert!(shown > 5, "only {shown} draft rows at desktop size");
    assert!(shown < 18, "only visible rows should be laid out");
}

fn draft_action(ctx: &Context, app: &mut App, label: &str) -> View {
    let rect = draft_control(ctx, app, label);
    click(ctx, app, rect.center());
    frame(ctx, app, vec![])
}

#[test]
fn a_complete_copy_survives_restart_but_never_replaces_work_or_sends_itself() {
    let ctx = Context::default();
    let (mut app, rx, _tx, dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"one"});
    app.title = "草稿演练".into();
    app.restore_draft();
    app.draft.text = "下个问题".into();
    app.attach(vec![Input::Text("file data".into())]);
    app.draft.replies.push(("原文".into(), "答复".into()));
    app.local.flush(&app.draft.text);
    let count = || {
        std::fs::read_dir(dir.path().join("native-drafts"))
            .unwrap()
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|s| s == "copy"))
            .count()
    };
    app.preferences.show(&ctx, false);
    draft_action(&ctx, &mut app, "草稿");
    draft_action(&ctx, &mut app, "完整副本");
    let confirm = draft_action(&ctx, &mut app, "保存当前草稿…");
    assert!(confirm.has("明文") && confirm.has("1 个附件") && confirm.has("1 条引用"));
    assert!(confirm.has("核对内容") && !confirm.has("file data"));
    assert!(confirm.has("正文 4 个字符"));
    let preview = draft_action(&ctx, &mut app, "核对内容");
    assert!(preview.has("file data") && preview.has("原文") && preview.has("答复"));
    assert!(!preview.has("确认保存") && count() == 0);
    let confirm = draft_action(&ctx, &mut app, "返回保存确认");
    assert!(confirm.has("确认保存") && !confirm.has("file data"));
    draft_action(&ctx, &mut app, "取消");
    assert_eq!(count(), 0);
    draft_action(&ctx, &mut app, "保存当前草稿…");
    draft_action(&ctx, &mut app, "确认保存");
    draft_control(&ctx, &mut app, "对话 · 草稿演练");
    assert_eq!(count(), 1);
    assert!(rx.try_recv().is_err());
    drop(app);

    let ctx = Context::default();
    let (mut app, rx, _tx, _other) = test_app(&ctx);
    app.local = drafts::Drafts::new(dir.path());
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"one"});
    app.restore_draft();
    assert_eq!(app.draft.text, "下个问题");
    assert!(app.draft.attachments.is_empty() && app.draft.replies.is_empty());
    app.preferences.show(&ctx, false);
    draft_action(&ctx, &mut app, "草稿");
    draft_action(&ctx, &mut app, "完整副本");
    draft_action(&ctx, &mut app, "对话 · 草稿演练");
    draft_control(&ctx, &mut app, "填入输入框");
    app.draft.text = "另外的正文".into();
    let blocked = frame(&ctx, &mut app, vec![]);
    assert!(blocked.has("输入框已有其他内容") && blocked.has("复制正文"));
    assert!(!blocked.has("填入输入框后可继续编辑"));
    draft_action(&ctx, &mut app, "填入输入框");
    assert_eq!(app.draft.text, "另外的正文");
    assert!(app.draft.attachments.is_empty());
    app.draft.text = "下个问题".into();
    let ready = frame(&ctx, &mut app, vec![]);
    assert!(!ready.has("输入框已有其他内容"));
    assert!(ready.has("填入输入框后可继续编辑"));
    draft_action(&ctx, &mut app, "填入输入框");
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while app.preferences.open {
        frame(&ctx, &mut app, vec![]);
        assert!(Instant::now() < deadline);
    }
    assert_eq!(app.draft.text, "下个问题");
    assert_eq!(app.draft.replies, [("原文".into(), "答复".into())]);
    assert_eq!(app.draft.attachments.len(), 1);
    assert!(rx.try_recv().is_err());
    app.preferences.show(&ctx, false);
    draft_action(&ctx, &mut app, "草稿");
    draft_action(&ctx, &mut app, "完整副本");
    draft_action(&ctx, &mut app, "对话 · 草稿演练");
    draft_action(&ctx, &mut app, "删除副本…");
    draft_action(&ctx, &mut app, "取消");
    assert_eq!(count(), 1);
    draft_action(&ctx, &mut app, "删除副本…");
    draft_action(&ctx, &mut app, "确认删除");
    draft_control(&ctx, &mut app, "还没有手动保存的副本。");
    assert_eq!(count(), 0);
    assert_eq!(app.draft.attachments.len(), 1);
    assert_eq!(app.draft.text, "下个问题");
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_file_copy_only_returns_to_the_matching_editor_and_requires_an_explicit_disk_save() {
    use crate::workbench::Page;
    let ctx = Context::default();
    let (mut app, rx, tx, dir) = test_app(&ctx);
    let file = dir.path().join("notes.md");
    std::fs::write(&file, "start").unwrap();
    app.sidebar = false;
    app.chat.restore(&demo(json!([])));
    let open = |app: &mut App, original: &str| {
        app.workbench = Default::default();
        app.workbench.open(&mut app.bridge);
        let (0, Action::Inspect(ticket, Page::Changes)) = rx.try_recv().unwrap() else {
            panic!()
        };
        tx.send((0, Update::Inspection(ticket, Ok(json!({"files":[]})))))
            .unwrap();
        frame(&ctx, app, vec![]);
        draft_action(&ctx, app, "项目文件");
        let (0, Action::Inspect(ticket, Page::Folder(_))) = rx.try_recv().unwrap() else {
            panic!()
        };
        let listing =
            json!({"root":dir.path(),"folder":dir.path(),"items":[{"name":"notes.md","path":file,"bytes":5}]});
        tx.send((0, Update::Inspection(ticket, Ok(listing)))).unwrap();
        draft_action(&ctx, app, "编辑");
        let (0, Action::Inspect(ticket, Page::Document(_))) = rx.try_recv().unwrap() else {
            panic!()
        };
        let data = json!({"path":file,"revision":"1","text":original});
        tx.send((0, Update::Inspection(ticket, Ok(data)))).unwrap();
        frame(&ctx, app, vec![]);
        frame(&ctx, app, vec![]);
    };
    open(&mut app, "start");
    ctx.memory_mut(|m| m.request_focus(egui::Id::new("project-file")));
    frame(
        &ctx,
        &mut app,
        vec![key(Key::A, Modifiers::COMMAND), Event::Text("edit".into())],
    );
    assert_eq!(app.workbench.local_copy().unwrap().1, "edit");
    draft_action(&ctx, &mut app, "保存到草稿…");
    let preview = draft_action(&ctx, &mut app, "核对内容");
    assert!(preview.has("notes.md") && preview.has("edit") && !preview.has("确认保存"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "start");
    draft_action(&ctx, &mut app, "返回保存确认");
    draft_action(&ctx, &mut app, "确认保存");
    draft_action(&ctx, &mut app, "文件 · notes.md");
    draft_control(&ctx, &mut app, "恢复到编辑器");
    assert!(frame(&ctx, &mut app, vec![]).has("编辑器里有未保存的修改"));
    draft_action(&ctx, &mut app, "恢复到编辑器");
    assert_eq!(app.workbench.local_copy().unwrap().1, "edit");
    assert!(app.preferences.open);
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    for source in ["other revision", "start"] {
        open(&mut app, source);
        app.preferences.show(&ctx, false);
        draft_action(&ctx, &mut app, "草稿");
        draft_action(&ctx, &mut app, "完整副本");
        draft_action(&ctx, &mut app, "文件 · notes.md");
        draft_control(&ctx, &mut app, "恢复到编辑器");
        let preview = frame(&ctx, &mut app, vec![]);
        assert!(preview.has("复制正文"));
        assert_eq!(preview.has("原文件内容已变化"), source != "start");
        assert_eq!(preview.has("恢复到工作台"), source == "start");
        draft_action(&ctx, &mut app, "恢复到编辑器");
        if source == "start" {
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            while app.preferences.open {
                frame(&ctx, &mut app, vec![]);
                assert!(Instant::now() < deadline);
            }
            assert_eq!(app.workbench.local_copy().unwrap().1, "edit");
            assert_eq!(app.workbench.local_copy().unwrap().2, "start");
        } else {
            assert_eq!(app.workbench.local_copy().unwrap().1, source);
            assert!(app.preferences.open);
            frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
        }
    }
    assert!(app.draft.is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "start");
    assert!(rx.try_recv().is_err());
}

#[test]
fn cancel_from_close_review_lists_existing_copies_without_writing_another() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"saved"});
    app.title = "已有副本".into();
    app.restore_draft();
    app.draft.replies.push(("一".into(), "答复".into()));
    app.review_window_copies(&ctx);
    draft_action(&ctx, &mut app, "确认保存");
    draft_control(&ctx, &mut app, "对话 · 已有副本");
    app.draft.replies.push(("二".into(), "答复".into()));
    app.review_window_copies(&ctx);
    draft_action(&ctx, &mut app, "取消");
    draft_control(&ctx, &mut app, "对话 · 已有副本");
    draft_action(&ctx, &mut app, "对话 · 已有副本");
    draft_control(&ctx, &mut app, "一");
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.0.iter().any(|(s, _)| s == "二"));
    assert_eq!(app.draft.replies.len(), 2);
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_copy_checked_in_the_background_cannot_follow_a_change_of_destination() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"saved"});
    app.title = "旧问题".into();
    app.restore_draft();
    app.draft.replies.push(("旧引用".into(), "答复".into()));
    app.review_window_copies(&ctx);
    draft_action(&ctx, &mut app, "确认保存");
    draft_action(&ctx, &mut app, "对话 · 旧问题");
    app.draft = Draft::default();
    let pos = draft_control(&ctx, &mut app, "填入输入框").center();
    let pointer = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(&ctx, &mut app, vec![Event::PointerMoved(pos), pointer(true)]);
    frame(&ctx, &mut app, vec![pointer(false)]);
    // A navigation reply can arrive after the click but before the next disk result is processed.
    app.chat.state = json!({"id":"new"});
    app.title = "另一个项目".into();
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let view = frame(&ctx, &mut app, vec![]);
        assert!(app.draft.is_empty() && app.preferences.open);
        if view.has("当前会话已经切换") {
            assert!(view.has("另一个项目"));
            break;
        }
        assert!(Instant::now() < deadline);
    }
    assert!(rx.try_recv().is_err());
}

#[test]
fn copy_names_and_filters_are_local_and_do_not_change_the_destination_or_draft() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"saved"});
    app.title = "周报".into();
    app.restore_draft();
    app.draft.text = "内部资料".into();
    app.draft.replies.push(("第一轮".into(), "思路".into()));
    app.review_window_copies(&ctx);
    draft_control(&ctx, &mut app, "副本名称");
    let view = frame(&ctx, &mut app, vec![]);
    let (_, name) = view.0.iter().rev().find(|(text, _)| text == "周报").unwrap();
    click(&ctx, &mut app, name.center());
    frame(
        &ctx,
        &mut app,
        vec![key(Key::A, Modifiers::COMMAND), Event::Text("  Release 分支  ".into())],
    );
    draft_action(&ctx, &mut app, "确认保存");
    draft_control(&ctx, &mut app, "对话 · Release 分支");
    assert_eq!(app.title, "周报");
    // An identical save is idempotent. Different snapshots of the same conversation get distinct rows.
    for reply in ["初稿", "初稿", "二稿"] {
        app.draft.replies[0].1 = reply.into();
        app.review_window_copies(&ctx);
        draft_action(&ctx, &mut app, "确认保存");
        draft_control(&ctx, &mut app, "对话 · 周报");
    }
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("第 2 份") && view.has("第 1 份") && !view.has("第 3 份"));
    draft_action(&ctx, &mut app, "按副本名称筛选");
    frame(&ctx, &mut app, vec![Event::Text("内部资料".into())]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("对话 · ") && view.has("没有匹配的副本"));
    frame(
        &ctx,
        &mut app,
        vec![key(Key::A, Modifiers::COMMAND), Event::Text("release ".into())],
    );
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("对话 · 周报") && view.has("对话 · Release 分支"));
    draft_action(&ctx, &mut app, "对话 · Release 分支");
    draft_control(&ctx, &mut app, "第一轮");
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("来自其他对话"));
    draft_action(&ctx, &mut app, "返回列表");
    draft_action(&ctx, &mut app, "清空筛选");
    draft_control(&ctx, &mut app, "对话 · 周报");
    assert_eq!(app.draft.text, "内部资料");
    assert_eq!(app.draft.replies[0].0, "第一轮");
    assert!(rx.try_recv().is_err());
}

#[test]
fn many_copies_draw_only_visible_rows_and_filter_an_old_copy_even_in_a_small_window() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.state = json!({"id":"saved"});
    app.restore_draft();
    app.draft.replies.push(("摘要".into(), "内容".into()));
    for n in 0..20 {
        app.title = format!("文档 {n:02}");
        app.review_window_copies(&ctx);
        draft_action(&ctx, &mut app, "确认保存");
        draft_control(&ctx, &mut app, &format!("筛选 · {} 份", n + 1));
    }
    let rows = |view: &View| view.0.iter().filter(|(s, _)| s.starts_with("对话 · ")).count();
    let view = frame(&ctx, &mut app, vec![]);
    assert!((5..20).contains(&rows(&view)));
    let size = egui::vec2(800., 530.);
    let compact = |app: &mut App, events| frame_at(&ctx, app, events, size);
    for _ in 0..3 {
        compact(&mut app, vec![]);
    }
    let view = compact(&mut app, vec![]);
    assert!((1..20).contains(&rows(&view)));
    let pos = view.get("按副本名称筛选").center();
    for pressed in [true, false] {
        compact(
            &mut app,
            vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    compact(&mut app, vec![Event::Text("文档 00".into())]);
    let view = compact(&mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    assert_eq!(rows(&view), 1);
    assert!(view.has("对话 · 文档 00"));
    assert_eq!(app.draft.replies.len(), 1);
    assert!(rx.try_recv().is_err());
}
