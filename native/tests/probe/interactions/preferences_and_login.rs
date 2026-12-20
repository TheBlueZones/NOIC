use super::*;

#[test]
fn a_signed_out_user_can_copy_the_bundled_login_command_without_losing_a_draft() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.home = json!({"ready":false});
    app.draft.text = "unfinished".into();
    app.error = LOGIN_HINT.into();
    let prompt = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, prompt.get("复制登录命令").center());
    assert!(rx.try_recv().is_err() && app.pending.is_none());
    assert_eq!(app.draft.text, "unfinished");
    let copied = frame(&ctx, &mut app, vec![]);
    assert!(copied.has("已复制"));
    click(&ctx, &mut app, copied.get("刷新").center());
    assert!(matches!(rx.try_recv(), Ok((0, Action::Refresh))));
}

#[test]
fn preferences_shortcuts_and_zoom_do_not_send_or_change_the_draft() {
    let ctx = Context::default();
    let (mut app, rx, _tx, dir) = test_app(&ctx);
    app.sidebar = false;
    app.draft.text = "未完成的想法".into();
    frame(&ctx, &mut app, vec![key(Key::Comma, Modifiers::COMMAND)]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("界面缩放") && view.has("100%"));
    frame(&ctx, &mut app, vec![key(Key::Equals, Modifiers::COMMAND)]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("110%") && (ctx.zoom_factor() - 1.1).abs() < 0.001);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("native-zoom")).unwrap().trim(),
        "110"
    );
    frame(&ctx, &mut app, vec![key(Key::Num0, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![key(Key::Slash, Modifiers::COMMAND)]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("切换侧栏") && (ctx.zoom_factor() - 1.).abs() < 0.001);
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("快捷键"));
    assert!(rx.try_recv().is_err());
    assert_eq!(app.draft.text, "未完成的想法");
}

#[test]
fn system_theme_changes_are_observed_while_running_and_manual_override_stays_pinned() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    let mut refresh = |theme: Option<&str>, system: egui::Theme| {
        if let Some(value) = theme {
            tx.send((0, Update::Overview(json!({"theme":value,"ready":true}))))
                .unwrap();
        }
        let input = RawInput {
            system_theme: Some(system),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.updates(ctx));
        assert_eq!(app.dark, ctx.style().visuals.dark_mode);
        assert_eq!(app.palette.base, ctx.style().visuals.panel_fill);
        app.dark
    };
    assert!(refresh(Some("system"), egui::Theme::Dark));
    assert!(!refresh(None, egui::Theme::Light));
    assert!(refresh(None, egui::Theme::Dark));
    assert!(!refresh(Some("light"), egui::Theme::Dark));
    assert!(!refresh(None, egui::Theme::Light));
    assert!(!refresh(None, egui::Theme::Dark));
}

#[test]
fn settings_live_in_the_footer_and_only_apply_explicit_changes() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"theme":"dark","ready":false,"login_method":"chatgpt","model":"Offline model"});
    app.draft.text = "本地输入不发送".into();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.get("设置").top() > 940.);
    click(&ctx, &mut app, view.get("设置").center());
    let prefs = frame(&ctx, &mut app, vec![]);
    assert!(prefs.has("本机保存文字草稿") && prefs.has("跟随系统"));
    assert!(rx.try_recv().is_err());
    let prefs = click(&ctx, &mut app, prefs.get("跟随系统").center());
    let Ok((_, Action::Global("settings", body))) = rx.try_recv() else {
        panic!("missing explicit theme change")
    };
    assert_eq!(body, json!({"key":"web_theme","value":"system"}));
    let prefs = click(&ctx, &mut app, prefs.get("快捷键").center());
    assert!(prefs.has("在当前对话中查找") && prefs.has("切换侧栏"));
    let prefs = click(&ctx, &mut app, prefs.get("连接").center());
    assert!(prefs.has("Offline model") && prefs.has("刷新连接状态"));
    assert!(rx.try_recv().is_err() && app.pending.is_none());
    click(&ctx, &mut app, prefs.get("刷新连接状态").center());
    assert!(matches!(rx.try_recv(), Ok((_, Action::RefreshDefaults))));
    assert!(rx.try_recv().is_err() && app.pending.is_none());
    assert_eq!(app.draft.text, "本地输入不发送");
}

#[test]
fn can_start_cancel_and_retry_browser_login_without_submitting_typed_text() {
    use crate::bridge::Login;
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.home = json!({"ready":false,"login_method":"chatgpt"});
    app.draft.text = "先留在本地".into();
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("使用 ChatGPT 登录").center());
    assert!(matches!(rx.try_recv(), Ok((_, Action::SignIn(Login::Start)))));
    let feed = |op, phase: &str| {
        let status = json!({"service":"chatgpt","attempt":45,"phase":phase});
        tx.send((u64::MAX, Update::SignIn(op, Ok(json!({"signin":status})))))
            .unwrap();
    };
    feed(Login::Start, "pending");
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("获取登录链接"));
    click(&ctx, &mut app, view.get("取消登录").center());
    assert!(matches!(rx.try_recv(), Ok((_, Action::SignIn(Login::Cancel(45))))));
    feed(Login::Cancel(45), "cancelled");
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("已取消登录"));
    click(&ctx, &mut app, view.get("重新登录").center());
    assert!(matches!(rx.try_recv(), Ok((_, Action::SignIn(Login::Start)))));
    feed(Login::Start, "done");
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("已登录 ChatGPT"));
    assert!(matches!(rx.try_recv(), Ok((_, Action::RefreshDefaults))));
    assert!(rx.try_recv().is_err() && app.pending.is_none());
    assert_eq!(app.draft.text, "先留在本地");
}

#[test]
fn signed_out_connections_suggest_their_own_login_instead_of_launching_chatgpt() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.home = json!({"ready":false,"login_method":"copilot"});
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("使用 ChatGPT 登录"));
    let hint = click(&ctx, &mut app, view.get("连接帮助").center());
    assert!(hint.has("GitHub Copilot") && hint.has("复制登录命令"));
    assert!(rx.try_recv().is_err());
    app.home = json!({"ready":false,"login_method":"connection"});
    let hint = frame(&ctx, &mut app, vec![]);
    assert!(!hint.has("复制登录命令"));
}

#[test]
fn offline_walkthrough_runs_local_examples_without_opening_a_session_or_touching_the_draft() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":false, "login_method":"chatgpt"});
    app.draft.text = "稍后发送的真实草稿".into();
    let see = |app: &mut App| frame(&ctx, app, vec![]);
    let tap = |app: &mut App, label: &str| {
        see(app);
        let view = see(app);
        click(&ctx, app, view.get(label).center());
        see(app);
        see(app)
    };
    let opening = tap(&mut app, "免登录体验");
    assert!(opening.has("2 通过") && opening.has("1 失败"));
    assert!(!app.accepts_composer_input(&ctx));
    let fixed = tap(&mut app, "修正条件");
    assert!(fixed.has("3 通过") && fixed.has("subtotal >= 100"));
    let edited = tap(&mut app, "模拟后续改价");
    assert!(edited.has("3 通过") && edited.has("核对当前文件"));
    let comparison = tap(&mut app, "核对当前文件");
    assert!(comparison.has("-     return 8") && comparison.has("+     return 6"));
    let failed = tap(&mut app, "重新计算");
    assert!(failed.has("99 元") && failed.has("少收了 2 元"));
    tap(&mut app, "换个价格");
    tap(&mut app, "10 元");
    tap(&mut app, "核对当前文件");
    assert!(tap(&mut app, "重新计算").has("多收了 2 元"));
    tap(&mut app, "换个价格");
    tap(&mut app, "8 元");
    assert!(tap(&mut app, "核对当前文件").has("未发现文件差异"));
    assert!(tap(&mut app, "重新计算").has("3 通过"));
    tap(&mut app, "完成");
    assert!(app.accepts_composer_input(&ctx));
    assert_eq!(app.draft.text, "稍后发送的真实草稿");
    assert!(app.chat.state.is_null() && app.chat.messages.is_empty());
    assert!(rx.try_recv().is_err());
}

#[test]
fn offline_walkthrough_stays_optional_and_works_in_a_compact_window() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    let size = vec2(514., 355.);
    let see = |app: &mut App| frame_at(&ctx, app, vec![], size);
    app.home = json!({"ready":true});
    see(&mut app);
    assert!(!see(&mut app).has("免登录体验"));
    app.home = json!({"ready":false, "login_method":"chatgpt"});
    see(&mut app);
    let pos = see(&mut app).get("免登录体验").center();
    click_at(&ctx, &mut app, pos, size);
    see(&mut app);
    for label in ["修正条件", "模拟后续改价", "核对当前文件", "重新计算"] {
        let view = see(&mut app);
        let rect = view.get(label);
        assert!(rect.right() < size.x && rect.bottom() < size.y);
        click_at(&ctx, &mut app, rect.center(), size);
        see(&mut app);
    }
    frame_at(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)], size);
    see(&mut app);
    assert!(!see(&mut app).has("换个价格"));
    assert!(app.accepts_composer_input(&ctx));
    assert!(rx.try_recv().is_err());
}

fn check_offer(id: &str) -> Value {
    json!({"id":id, "model":"gpt-sample", "question":"请只回复 OK。"})
}

fn check_home(id: &str) -> Value {
    json!({"ready":true, "model":"gpt-sample", "login_method":"chatgpt", "chatgpt_check":check_offer(id)})
}

fn connection_tab(ctx: &Context, app: &mut App) -> View {
    app.preferences.show(ctx, false);
    frame(ctx, app, vec![]);
    let first = frame(ctx, app, vec![]);
    click(ctx, app, first.get("连接").center())
}

#[test]
fn chatgpt_check_requires_two_clicks_and_never_sends_a_draft() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.home = check_home("initial");
    app.draft.text = "未保存的内容".into();
    let view = connection_tab(&ctx, &mut app);
    assert!(view.has("本机已配置") && !view.has("已收到 OK"));
    let confirm = click(&ctx, &mut app, view.get("验证 ChatGPT 回复…").center());
    assert!(confirm.has("请只回复 OK。") && confirm.has("额度"));
    assert!(rx.try_recv().is_err());
    let cancelled = click(&ctx, &mut app, confirm.get("取消").center());
    assert!(!cancelled.has("发送一次"));
    let confirm = click(&ctx, &mut app, cancelled.get("验证 ChatGPT 回复…").center());
    assert!(rx.try_recv().is_err());
    let waiting = click(&ctx, &mut app, confirm.get("发送一次").center());
    assert!(matches!(rx.try_recv(), Ok((_, Action::VerifyChatGPT(v))) if v == check_offer("initial")));
    assert!(waiting.has("等待 ChatGPT 回复") && !waiting.has("发送一次"));
    let result = json!({"status":"ok","elapsed_ms":1250});
    tx.send((u64::MAX, Update::ChatGPTCheck(check_offer("initial"), Ok(result))))
        .unwrap();
    let finished = frame(&ctx, &mut app, vec![]);
    assert!(finished.has("已收到 OK") && finished.has("1.25 秒"));
    assert!(rx.try_recv().is_err() && app.pending.is_none());
    assert_eq!(app.draft.text, "未保存的内容");
    tx.send((0, Update::Overview(check_home("different")))).unwrap();
    assert!(!frame(&ctx, &mut app, vec![]).has("已收到 OK"));
}

#[test]
fn chatgpt_check_discards_stale_confirmations_and_late_replies() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = check_home("one");
    let view = connection_tab(&ctx, &mut app);
    click(&ctx, &mut app, view.get("验证 ChatGPT 回复…").center());
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    let view = connection_tab(&ctx, &mut app);
    assert!(!view.has("发送一次") && rx.try_recv().is_err());
    click(&ctx, &mut app, view.get("验证 ChatGPT 回复…").center());
    tx.send((0, Update::Overview(check_home("two")))).unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("发送一次") && rx.try_recv().is_err());
    let confirm = click(&ctx, &mut app, view.get("验证 ChatGPT 回复…").center());
    click(&ctx, &mut app, confirm.get("发送一次").center());
    assert!(matches!(rx.try_recv(), Ok((_, Action::VerifyChatGPT(_)))));
    tx.send((0, Update::Overview(check_home("three")))).unwrap();
    let result = json!({"status":"ok","elapsed_ms":400});
    tx.send((u64::MAX, Update::ChatGPTCheck(check_offer("two"), Ok(result))))
        .unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("已收到 OK") && view.has("验证 ChatGPT 回复…"));
    let mut other = check_home("three");
    other["login_method"] = json!("openai");
    tx.send((0, Update::Overview(other))).unwrap();
    assert!(!frame(&ctx, &mut app, vec![]).has("验证 ChatGPT 回复…"));
}

#[test]
fn chatgpt_check_keeps_the_question_and_quota_notice_above_send_in_a_short_window() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = check_home("short");
    app.preferences.show(&ctx, false);
    let size = vec2(800., 530.);
    frame_at(&ctx, &mut app, vec![], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    let tab = click_at(&ctx, &mut app, view.get("连接").center(), size);
    let prompt = click_at(&ctx, &mut app, tab.get("验证 ChatGPT 回复…").center(), size);
    let send = prompt.get("发送一次");
    for label in ["额度", "请只回复 OK。"] {
        let rect = prompt.0.iter().find(|(s, _)| s.contains(label)).unwrap().1;
        assert!(rect.bottom() < send.top() && rect.top() > 0.);
    }
    assert!(send.bottom() < size.y && rx.try_recv().is_err());
}

#[test]
fn opening_the_storage_tab_is_quiet_and_shows_the_manual_draft_path_in_compact_windows() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = check_home("storage");
    app.preferences.show(&ctx, false);
    app.draft.text = "未发送的内容".into();
    let size = vec2(800., 530.);
    frame_at(&ctx, &mut app, vec![], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    assert!(view.has("草稿 → 完整副本"));
    let tab = click_at(&ctx, &mut app, view.get("存储").center(), size);
    assert!(tab.get("检查本机存储").bottom() < size.y && tab.has("不会删除"));
    assert!(rx.try_recv().is_err());
    click_at(&ctx, &mut app, tab.get("管理草稿").center(), size);
    let deadline = Instant::now() + std::time::Duration::from_secs(3);
    while !frame_at(&ctx, &mut app, vec![], size).has("完整副本") {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(app.draft.text, "未发送的内容");
    assert!(rx.try_recv().is_err());
}

fn storage_report() -> Value {
    json!({
        "sizes":{"native-drafts":1024,"snapshots":2048,"workspaces":1024,"web.log":0},
        "history":{"stores":5,"nested":2,"found":1,"busy":1,"unknown":1},
        "drafts":{"text":1,"complete":3},"partial":true,
        "path":"private-details"
    })
}

#[test]
fn a_manual_storage_check_can_report_incomplete_results_but_never_send_or_disclose_paths() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = check_home("storage");
    app.preferences.show(&ctx, false);
    app.draft.text = "未发送的内容".into();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    let tab = click(&ctx, &mut app, view.get("存储").center());
    let waiting = click(&ctx, &mut app, tab.get("检查本机存储").center());
    let (_, Action::Storage(id)) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert!(waiting.has("正在检查") && !waiting.has("重新检查"));
    tx.send((u64::MAX, Update::Storage(id, Ok(storage_report())))).unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    for text in [
        "4.0 KiB",
        "部分",
        "1 个快照库",
        "正在使用",
        "未能核对",
        "3 份完整副本",
        "重新检查",
    ] {
        assert!(view.has(text), "missing {text}: {:?}", view.0);
    }
    assert!(!view.has("private-details"));
    assert_eq!(app.draft.text, "未发送的内容");
    assert!(app.pending.is_none() && rx.try_recv().is_err());
}

#[test]
fn a_failed_storage_check_is_local_and_retry_rejects_stale_results() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = check_home("storage");
    app.preferences.show(&ctx, false);
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    let tab = click(&ctx, &mut app, view.get("存储").center());
    click(&ctx, &mut app, tab.get("检查本机存储").center());
    let (_, Action::Storage(first)) = rx.try_recv().unwrap() else {
        panic!()
    };
    tx.send((u64::MAX, Update::Storage(first, Err("private-error".into()))))
        .unwrap();
    let failed = frame(&ctx, &mut app, vec![]);
    assert!(failed.has("暂时无法检查") && !failed.has("private-error"));
    click(&ctx, &mut app, failed.get("重试").center());
    let (_, Action::Storage(next)) = rx.try_recv().unwrap() else {
        panic!()
    };
    tx.send((u64::MAX, Update::Storage(first, Ok(storage_report()))))
        .unwrap();
    assert!(frame(&ctx, &mut app, vec![]).has("正在检查"));
    tx.send((u64::MAX, Update::Storage(next, Ok(json!({"partial":false})))))
        .unwrap();
    let invalid = frame(&ctx, &mut app, vec![]);
    assert!(invalid.has("暂时无法检查") && !invalid.has("4.0 KiB"));
    assert!(!app.disconnected && rx.try_recv().is_err());
}

#[test]
fn a_disconnected_storage_check_cannot_reopen_a_tab_or_fill_a_new_connection() {
    let ctx = Context::default();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = check_home("first");
    app.preferences.show(&ctx, false);
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    let tab = click(&ctx, &mut app, view.get("存储").center());
    let waiting = click(&ctx, &mut app, tab.get("检查本机存储").center());
    let (_, Action::Storage(ticket)) = rx.try_recv().unwrap() else {
        panic!()
    };
    let away = click(&ctx, &mut app, waiting.get("通用").center());
    let back = click(&ctx, &mut app, away.get("存储").center());
    assert!(back.has("正在检查") && rx.try_recv().is_err());
    tx.send((u64::MAX, Update::Offline("连接中断".into()))).unwrap();
    let disconnected = frame(&ctx, &mut app, vec![]);
    assert!(!disconnected.has("正在检查") && disconnected.has("重新连接"));
    app.disconnected = false;
    app.home = check_home("second");
    tx.send((u64::MAX, Update::Storage(ticket, Ok(storage_report()))))
        .unwrap();
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("检查本机存储") && !view.has("4.0 KiB"));
    assert!(rx.try_recv().is_err());
}
