use super::*;

#[test]
fn browsing_a_filtered_folder_keeps_the_query_when_returning_from_a_preview() {
    use crate::workbench::Page;
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.restore(&demo(json!([{"type":"user","n":0,"text":"local"}])));
    app.workbench.open(&mut app.bridge);
    let (0, Action::Inspect(ticket, Page::Changes)) = rx.try_recv().unwrap() else {
        panic!()
    };
    tx.send((0, Update::Inspection(ticket, Ok(json!({"files":[]})))))
        .unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("项目文件").center());
    let (0, Action::Inspect(ticket, Page::Folder(_))) = rx.try_recv().unwrap() else {
        panic!()
    };
    let rows: Vec<_> = (0..2000)
        .map(|i| {
            json!({"name":format!("记录{i}.rs"),
        "path":format!("/repo/src/记录{i}.rs"),"bytes":1970})
        })
        .collect();
    let listing = json!({"root":"/repo","folder":"/repo/src","items":rows,"total":2000,"limit":2000});
    tx.send((0, Update::Inspection(ticket, Ok(listing.clone())))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("筛选当前文件夹").center());
    let filtered = frame(&ctx, &mut app, vec![Event::Text("1999.RS".into())]);
    assert!(filtered.has("记录1999.rs") && !filtered.has("记录0.rs"));
    click(&ctx, &mut app, filtered.get("记录1999.rs").center());
    let (0, Action::Inspect(ticket, Page::Preview(path))) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(path, "/repo/src/记录1999.rs");
    tx.send((
        0,
        Update::Inspection(
            ticket,
            Ok(json!({"text":"你好","can_open":true,"reveal_label":"Show in folder"})),
        ),
    ))
    .unwrap();
    frame(&ctx, &mut app, vec![]);
    let preview = frame(&ctx, &mut app, vec![]);
    assert!(preview.has("记录1999.rs") && preview.has("你好"));
    assert!(preview.has("文件操作"));
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    let bar = frame(&ctx, &mut app, vec![]);
    assert!(bar.has("查找此页") && !bar.has("查找当前对话"));
    frame(&ctx, &mut app, vec![Event::Text("好".into())]);
    let found = frame(&ctx, &mut app, vec![]);
    assert!(found.has("1 / 1") && found.has("@find-match"));
    click(&ctx, &mut app, found.get("返回所在目录").center());
    let (0, Action::Inspect(ticket, Page::Folder(_))) = rx.try_recv().unwrap() else {
        panic!()
    };
    tx.send((0, Update::Inspection(ticket, Ok(listing)))).unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("1999.RS") && view.has("记录1999.rs") && !view.has("记录0.rs"));
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_small_workbench_has_room_for_visible_rows_below_the_paging_controls() {
    use crate::workbench::Page;
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    let size = vec2(533., 353.);
    app.chat.restore(&demo(json!([{"type":"user","n":0,"text":"browse"}])));
    app.workbench.open(&mut app.bridge);
    let (0, Action::Inspect(ticket, Page::Changes)) = rx.try_recv().unwrap() else {
        panic!()
    };
    tx.send((0, Update::Inspection(ticket, Ok(json!({"files":[]})))))
        .unwrap();
    frame_at(&ctx, &mut app, vec![], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    click_at(&ctx, &mut app, view.get("项目文件").center(), size);
    let (0, Action::Inspect(ticket, Page::Folder(_))) = rx.try_recv().unwrap() else {
        panic!()
    };
    let rows: Vec<_> = (0..2000)
        .map(|i| json!({"name":format!("File {i}"), "path":format!("/repo/File {i}")}))
        .collect();
    let listing = json!({"root":"/repo","folder":"/repo","items":rows,"total":2222,"limit":2000,"cut":true});
    tx.send((0, Update::Inspection(ticket, Ok(listing)))).unwrap();
    frame_at(&ctx, &mut app, vec![], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    let visible: Vec<_> = view
        .0
        .iter()
        .filter(|(s, rect)| s.starts_with("File ") && rect.bottom() < size.y - 12.)
        .collect();
    assert!((3..=8).contains(&visible.len()), "visible rows: {visible:?}");
    click_at(&ctx, &mut app, view.get("下一页").center(), size);
    let (0, Action::Inspect(ticket, Page::Folder(_))) = rx.try_recv().unwrap() else {
        panic!()
    };
    tx.send((
        0,
        Update::Inspection(
            ticket,
            Ok(json!({"root":"/repo","folder":"/repo","total":2222,"limit":2000,
        "page":1,"items":[{"name":"File 2000","path":"/repo/File 2000"}]})),
        ),
    ))
    .unwrap();
    let view = frame_at(&ctx, &mut app, vec![], size);
    assert!(view.has("File 2000") && view.has("2 / 2 页"));
    click_at(&ctx, &mut app, view.get("筛选当前文件夹").center(), size);
    frame_at(&ctx, &mut app, vec![Event::Text("File 1".into())], size);
    frame_at(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)], size);
    assert!(matches!(rx.try_recv(), Ok((0, Action::Inspect(_, Page::Folder(_))))));
}

#[test]
fn find_in_a_project_file_reveals_the_exact_unicode_match_without_searching_the_chat() {
    use crate::workbench::Page;
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat
        .restore(&demo(json!([{"type":"user","n":0,"text":"look for a file"}])));
    app.workbench.open(&mut app.bridge);
    let (0, Action::Inspect(ticket, Page::Changes)) = rx.try_recv().unwrap() else {
        panic!()
    };
    tx.send((0, Update::Inspection(ticket, Ok(json!({"files":[]})))))
        .unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("项目文件").center());
    let (0, Action::Inspect(ticket, Page::Folder(_))) = rx.try_recv().unwrap() else {
        panic!()
    };
    let listing = json!({"root":"/repo","folder":"/repo","items":[
        {"name":"main.py","path":"/repo/main.py","bytes":2700}]});
    tx.send((0, Update::Inspection(ticket, Ok(listing)))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("编辑").center());
    let (0, Action::Inspect(ticket, Page::Document(_))) = rx.try_recv().unwrap() else {
        panic!()
    };
    let source = format!("# 😀 潮汐 A.1\n{}# 😀 潮汐 a.1 完成\n", "# 潮汐 A_1\n".repeat(180));
    let data = json!({"path":"/repo/main.py","revision":"1","text":source});
    tx.send((0, Update::Inspection(ticket, Ok(data)))).unwrap();
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    let find = frame(&ctx, &mut app, vec![]);
    assert!(find.has("查找当前文件") && !find.has("查找当前对话"));
    frame(&ctx, &mut app, vec![Event::Ime(egui::ImeEvent::Enabled)]);
    frame(&ctx, &mut app, vec![Event::Ime(egui::ImeEvent::Preedit("chao".into()))]);
    frame(
        &ctx,
        &mut app,
        vec![
            Event::Ime(egui::ImeEvent::Commit("潮汐 A.1".into())),
            key(Key::Enter, Modifiers::NONE),
        ],
    );
    let first = frame(&ctx, &mut app, vec![]);
    assert!(first.has("1 / 2") && first.has("@find-match"));
    frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    for _ in 0..10 {
        frame(&ctx, &mut app, vec![]);
    }
    let last = frame(&ctx, &mut app, vec![]);
    assert!(last.has("2 / 2") && last.has("@find-match") && !last.has("未保存"));
    let back = frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::SHIFT)]);
    assert!(back.has("1 / 2"));
    let again = frame(&ctx, &mut app, vec![key(Key::G, Modifiers::COMMAND)]);
    assert!(again.has("2 / 2"));
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![Event::Text("已更新".into())]);
    let changed = frame(&ctx, &mut app, vec![]);
    assert!(changed.has("未保存") && changed.has("😀 已更新 完成") && changed.has("😀 潮汐 A.1"));
    assert!(!changed.has("查找当前文件") && app.draft.text.is_empty());
    assert!(rx.try_recv().is_err());

    assert!(changed.has("查看修改"));
    click(&ctx, &mut app, changed.get("查看修改").center());
    let (0, Action::Inspect(ticket, _)) = rx.try_recv().unwrap() else {
        panic!()
    };
    let newer = source.replace("潮汐 a.1", "磁盘更新");
    let remote = json!({"path":"/repo/main.py","revision":"2","text":newer});
    tx.send((0, Update::Inspection(ticket, Ok(remote)))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![key(Key::S, Modifiers::COMMAND)]);
    assert!(view.has("保留草稿") && view.has("采用磁盘") && view.has("磁盘更新") && !view.has("应用到草稿"));
    assert!(rx.try_recv().is_err());
    click(&ctx, &mut app, view.get("保留草稿").center());
    let checked = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, checked.get("合并预览").center());
    let merged = frame(&ctx, &mut app, vec![]);
    assert!(merged.has("磁盘更新") && merged.has("已更新"));
    click(&ctx, &mut app, merged.get("合并全文").center());
    let full = frame(&ctx, &mut app, vec![]);
    assert!(full.has("已更新") && !full.has("磁盘更新") && full.has("main.py"));
    click(&ctx, &mut app, full.get("应用到草稿").center());
    let edit = frame(&ctx, &mut app, vec![]);
    assert!(edit.has("未保存") && edit.has("已更新") && !edit.has("磁盘更新"));
    assert!(rx.try_recv().is_err());
    frame(&ctx, &mut app, vec![key(Key::S, Modifiers::COMMAND)]);
    assert!(matches!(rx.try_recv(), Ok((0, Action::Write(..)))));
}

#[test]
fn searching_a_large_diff_never_draws_every_row_and_navigation_returns_to_the_patch() {
    use crate::workbench::Page;
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.restore(&demo(json!([{"type":"user","n":0,"text":"潮位 A1"}])));
    app.workbench.open(&mut app.bridge);
    let (0, Action::Inspect(ticket, Page::Changes)) = rx.try_recv().unwrap() else {
        panic!()
    };
    let body = format!(
        "diff --git a/a b/a\n@@ -1 +1 @@\n-潮位 A1\n+潮位 A2\n{}@@ -9100 +9100 @@\n+潮位 a1 末尾\n",
        " abcdefghijklmnopqrstuvwxyz\n".repeat(9000)
    );
    tx.send((0, Update::Inspection(ticket, Ok(json!({"patch":body,"files":[]})))))
        .unwrap();
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    let find = frame(&ctx, &mut app, vec![]);
    assert!(find.has("查找此页") && !find.has("查找当前对话"));
    frame(&ctx, &mut app, vec![Event::Text("潮位 A1".into())]);
    let top = frame(&ctx, &mut app, vec![]);
    assert!(top.has("1 / 2") && top.has("@find-match") && !top.has("末尾"));
    frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    for _ in 0..6 {
        frame(&ctx, &mut app, vec![]);
    }
    let last = frame(&ctx, &mut app, vec![]);
    assert!(last.has("2 / 2") && last.has("@find-match") && last.has("末尾") && !last.has("潮位 A2"));
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    let closed = frame(&ctx, &mut app, vec![]);
    assert!(!closed.has("@find-match") && closed.has("末尾"));
    click(&ctx, &mut app, closed.get("上一处").center());
    for _ in 0..6 {
        frame(&ctx, &mut app, vec![]);
    }
    let back = frame(&ctx, &mut app, vec![]);
    assert!(back.has("潮位 A2") && !back.has("末尾") && app.draft.text.is_empty());
    assert!(rx.try_recv().is_err());
}

#[test]
fn opening_a_file_link_in_a_reply_resolves_an_exact_line_without_touching_the_chat_draft() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.draft.text = "未发送的记录".into();
    app.chat.restore(&demo(json!([
        {"type":"user","text":"检查仓库"},
        {"type":"assistant","text":"详见 [换算函数](src/tides.py#L4203-L4204)。"}
    ])));
    frame(&ctx, &mut app, vec![]);
    let first = frame(&ctx, &mut app, vec![]);
    assert!(rx.try_recv().is_err() && !app.workbench.is_open());
    let line = first.get("详见 换算函数。");
    click(&ctx, &mut app, line.left_center() + vec2(3., 0.));
    assert!(rx.try_recv().is_err() && !app.workbench.is_open());
    click(&ctx, &mut app, line.center());
    assert!(app.workbench.is_open());
    let (0, Action::Inspect(ticket, _)) = rx.try_recv().unwrap() else {
        panic!()
    };
    let source = format!("# start\n{}# selected\n# last\n", "# line\n".repeat(4201));
    let data = json!({"text":source,"path":"/repo/src/tides.py","kind":"text"});
    tx.send((0, Update::Inspection(ticket, Ok(data)))).unwrap();
    for _ in 0..5 {
        frame(&ctx, &mut app, vec![]);
    }
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("# selected") && view.has("# last") && !view.has("# start"));
    assert!(view.has("第 4203–4204 行") && view.has("tides.py") && view.has("编辑文本"));
    click(&ctx, &mut app, view.get("编辑文本").center());
    let (0, Action::Inspect(ticket, crate::workbench::Page::Document(path))) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(path, "/repo/src/tides.py");
    let doc = json!({"text":source,"path":path,"revision":"first"});
    tx.send((0, Update::Inspection(ticket, Ok(doc)))).unwrap();
    for _ in 0..4 {
        frame(&ctx, &mut app, vec![]);
    }
    frame(&ctx, &mut app, vec![Event::Text("pin".into())]);
    let changed = frame(&ctx, &mut app, vec![]);
    let field = changed
        .0
        .iter()
        .find(|(s, _)| s.contains("pin# selected"))
        .expect("linked cursor")
        .1;
    assert!(changed.has("未保存") && field.top() < -40_000.);
    assert_eq!(app.draft.text, "未发送的记录");
}

#[test]
fn a_reply_image_is_opened_on_demand_and_custom_schemes_never_start_a_file_inspection() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.restore(&demo(json!([
        {"type":"user","text":"查看图表"},
        {"type":"assistant","text":"[其他程序](test-app://demo/open)\n\n![变化趋势](chart.png)"}
    ])));
    frame(&ctx, &mut app, vec![]);
    let first = frame(&ctx, &mut app, vec![]);
    assert!(rx.try_recv().is_err());
    click(&ctx, &mut app, first.get("其他程序").center());
    assert!(rx.try_recv().is_err() && !app.workbench.is_open());
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("无法打开此类链接"));
    click(&ctx, &mut app, view.get("变化趋势").center());
    assert!(app.workbench.is_open() && matches!(rx.try_recv(), Ok((0, Action::Inspect(..)))));
}

#[test]
fn git_filters_large_lists_keeps_actions_in_view_and_opens_the_selected_version() {
    use crate::workbench::Page;
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    let size = vec2(533., 353.);
    app.chat.restore(&demo(json!([{"type":"user","n":0,"text":"git"}])));
    app.workbench.show_worktrees(&mut app.bridge);
    let (0, Action::Inspect(ticket, Page::Git)) = rx.try_recv().unwrap() else {
        panic!()
    };
    let mut files: Vec<_> = (0..3000)
        .map(|i| json!({"path":format!("docs/File {i:04}.md"),"index":"?","worktree":"?"}))
        .collect();
    files.push(json!({"path":"FINAL.md","from":"旧稿.md","index":"R","worktree":" "}));
    let branches: Vec<_> = (0..850).map(|i| format!("Release-{i:03}")).collect();
    let branch = "team/topic/".repeat(14) + "改动";
    let git = json!({"root":"/repo","guard":"latest","branch":branch,"upstream":format!("origin/{branch}"),
        "ahead":123,"behind":7,"remotes":["origin"],"files":files,"branches":branches});
    tx.send((0, Update::Inspection(ticket, Ok(git)))).unwrap();
    frame_at(&ctx, &mut app, vec![], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    let view = click_at(&ctx, &mut app, view.get("改动").center(), size);
    assert!(view.get("写提交…").bottom() < size.y - 10.);
    assert!(view.get("docs/File 0001.md").bottom() < size.y - 8.);
    let shortcut = || vec![key(Key::F, Modifiers::COMMAND)];
    frame_at(&ctx, &mut app, shortcut(), size);
    frame_at(&ctx, &mut app, vec![Event::Text("FILE 299".into())], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    assert!(view.has("File 2990") && !view.has("File 0000"));
    let view = click_at(&ctx, &mut app, view.get("全选").center(), size);
    assert!(view.has("暂存 (10)"));
    let view = click_at(&ctx, &mut app, view.get("清除筛选").center(), size);
    assert!(view.has("暂存 (10)"), "the same ten files are still visible");
    click_at(&ctx, &mut app, view.get("筛选文件路径").center(), size);
    frame_at(&ctx, &mut app, vec![Event::Text("旧稿".into())], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    assert!(!view.has("暂存 (10)"), "do not operate on hidden rows");
    let view = click_at(&ctx, &mut app, view.get("写提交…").center(), size);
    click_at(&ctx, &mut app, view.get("提交说明").center(), size);
    frame_at(&ctx, &mut app, vec![Event::Text("保留文件\n".repeat(20))], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    assert!(view.get("提交暂存区 (1)…").bottom() < size.y - 10.);
    let view = click_at(&ctx, &mut app, view.get("全部改动").center(), size);
    click_at(&ctx, &mut app, view.get("提交全部…").center(), size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    assert!(view.get("取消").bottom() < size.y - 5.);
    click_at(&ctx, &mut app, view.get("取消").center(), size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    let view = click_at(&ctx, &mut app, view.get("返回改动").center(), size);
    let view = click_at(&ctx, &mut app, view.get("分支").center(), size);
    assert!(view.has("Release-000"));
    frame_at(&ctx, &mut app, shortcut(), size);
    frame_at(&ctx, &mut app, vec![Event::Text("release-849".into())], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    assert!(view.has("Release-849") && !view.has("Release-000"));
    click_at(&ctx, &mut app, view.get("改动").center(), size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    click_at(&ctx, &mut app, view.get("旧稿.md → FINAL.md").center(), size);
    let (
        0,
        Action::Inspect(
            _,
            Page::Diff {
                path,
                staged,
                untracked,
            },
        ),
    ) = rx.try_recv().unwrap()
    else {
        panic!()
    };
    assert_eq!(path, "FINAL.md");
    assert!(staged && !untracked);
}
