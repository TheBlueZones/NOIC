//! Exercise rendered controls and the messages the client sends to the local service.
use super::{tests::test_app, *};
use egui::{Event, Modifiers, Pos2, RawInput, Rect};

struct View(Vec<(String, Rect)>);

impl View {
    fn get(&self, label: &str) -> Rect {
        self.0
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("missing {label}: {:?}", self.0))
            .1
    }

    fn has(&self, label: &str) -> bool {
        self.0.iter().any(|(s, _)| s.contains(label))
    }
}

fn frame(ctx: &Context, app: &mut App, events: Vec<Event>) -> View {
    frame_at(ctx, app, events, vec2(1180., 1040.))
}

fn frame_at(ctx: &Context, app: &mut App, events: Vec<Event>, size: egui::Vec2) -> View {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        app.updates(ctx);
        app.preference_keys(ctx);
        app.workspace(ctx);
    });
    let textures = ctx.tex_manager();
    let textures = textures.read();
    View(
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
                egui::Shape::Rect(ref r)
                    if r.fill == app.palette.accent.gamma_multiply(0.25) && s.clip_rect.intersects(r.rect) =>
                {
                    Some(("@find-match".into(), r.rect.intersect(s.clip_rect)))
                }
                egui::Shape::Rect(ref r) if r.fill == app.palette.tint && (r.rect.height() - 32.).abs() < 1. => {
                    Some(("@selected-session".into(), r.rect))
                }
                egui::Shape::Rect(ref r) if r.rect.size() == vec2(8., 8.) && r.fill == app.palette.base => {
                    Some(("@stop".into(), r.rect))
                }
                egui::Shape::Mesh(_) | egui::Shape::Rect(_)
                    if s.shape.texture_id() != egui::TextureId::default() =>
                {
                    let tex = textures.meta(s.shape.texture_id())?;
                    Some((format!("@{}", tex.name), s.shape.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect(),
    )
}

fn click(ctx: &Context, app: &mut App, pos: Pos2) -> View {
    click_at(ctx, app, pos, vec2(1180., 1040.))
}

fn click_at(ctx: &Context, app: &mut App, pos: Pos2, size: egui::Vec2) -> View {
    let button = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame_at(ctx, app, vec![Event::PointerMoved(pos), button(true)], size);
    frame_at(ctx, app, vec![button(false)], size);
    frame_at(ctx, app, vec![], size)
}

#[test]
fn expanded_editor_treats_enter_as_a_newline_and_returns_to_the_unchanged_conversation() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat
        .restore(&demo(json!([{"type":"assistant","text":"Already here"}])));
    app.draft.text = "多行\n草稿".into();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("@expand").center());
    let body = frame(&ctx, &mut app, vec![]);
    assert!(body.has("编辑草稿"));
    frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![Event::Text("还有一行".into())]);
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("完成编辑").center());
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("编辑草稿") && view.has("Already here"));
    assert_eq!(app.draft.text, "多行\n草稿\n还有一行");
    assert!(rx.try_recv().is_err() && app.pending.is_none());
}

#[test]
fn compact_draft_details_keep_quotes_and_unusable_attachments_inspectable_before_sending() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat
        .restore(&demo(json!([{"type":"assistant","text":"Last message"}])));
    app.draft.text = "正文".into();
    app.draft.replies.push(("引用原文".into(), "建议".into()));
    app.attach(vec![Input::Error("文档读取出错")]);
    let size = vec2(540., 360.);
    let draw = |app: &mut App| frame_at(&ctx, app, vec![], size);
    draw(&mut app);
    let view = draw(&mut app);
    assert!(view.has("1 条引用") && view.has("1 个附件"));
    click_at(&ctx, &mut app, view.get("1 个附件").center(), size);
    let files = draw(&mut app);
    assert!(files.has("文档读取出错"));
    click_at(&ctx, &mut app, files.get("移除").center(), size);
    assert!(app.draft.attachments.is_empty());
    let detail = draw(&mut app);
    click_at(&ctx, &mut app, detail.get("引用 (1)").center(), size);
    assert!(draw(&mut app).has("引用原文"));
    frame_at(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)], size);
    assert!(!draw(&mut app).has("编辑草稿"));
    assert_eq!(app.draft.text, "正文");
    assert_eq!(app.draft.replies[0].1, "建议");
    assert!(rx.try_recv().is_err() && app.pending.is_none());
}

#[test]
fn a_short_window_can_review_and_withdraw_a_queue_item_without_sacrificing_the_composer() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.chat
        .restore(&demo(json!([{"type":"assistant","text":"Last answer"}])));
    app.chat.state["queued_messages"] = json!([
        {"id":"one", "mode":"queue","text":"Follow up first"},
        {"id":"two", "mode":"queue","text":"Then this"},
    ]);
    app.draft.text = "Keep going\n".repeat(28);
    let size = vec2(533., 353.);
    let draw = |app: &mut App| frame_at(&ctx, app, vec![], size);
    draw(&mut app);
    let view = draw(&mut app);
    click_at(&ctx, &mut app, view.get("2 条排队").center(), size);
    let queue = draw(&mut app);
    assert!(queue.has("待发送消息") && queue.has("Then this"));
    assert!(queue.get("撤回编辑").bottom() < size.y);
    click_at(&ctx, &mut app, queue.get("撤回编辑").center(), size);
    assert!(matches!(rx.try_recv(), Ok((_, Action::Unqueue(item))) if item["id"] == "one"));
    assert_eq!(app.draft.text.lines().count(), 28);
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_short_window_keeps_text_visible_above_a_stacked_composer_and_send_in_reach() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true, "model":"Configured locally"});
    app.chat.restore(&demo(json!([
        {"type":"user", "text":"check the numbers", "n":1},
        {"type":"assistant", "text":"Latest answer for comparison"}
    ])));
    app.draft.text = "Keep every line\n".repeat(40);
    app.draft.replies = vec![("Check this".into(), "Please review".into()); 3];
    app.attach(vec![Input::Text("included document".into())]);
    let size = vec2(533., 353.);
    for _ in 0..4 {
        frame_at(&ctx, &mut app, vec![], size);
    }
    let view = frame_at(&ctx, &mut app, vec![], size);
    let send = view.get("@send");
    assert!(send.bottom() < size.y && send.right() < size.x, "{send:?}");
    let latest = view.get("Latest answer for comparison");
    assert!(latest.top() >= 45. && latest.bottom() < send.top() - 30., "{latest:?}");
    assert!(rx.try_recv().is_err());
    assert_eq!(app.draft.replies.len(), 3);
    assert_eq!(app.draft.attachments.len(), 1);
    assert_eq!(app.draft.text.lines().count(), 40);
    frame_at(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)], size);
    for _ in 0..3 {
        frame_at(&ctx, &mut app, vec![], size);
    }
    let view = frame_at(&ctx, &mut app, vec![], size);
    assert!(view.get("Latest answer for comparison").top() > view.get("查找当前对话").bottom());
    assert!(view.get("@send").bottom() < size.y);
}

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

fn demo(history: Value) -> Value {
    json!({"state":{"id":"s1","busy":false},"history":history})
}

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
fn command_preview_is_opt_in_and_yields_to_the_final_result() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs_f64();
    app.chat.state = json!({"id":"s1","busy":true,"since":now-129.});
    for e in [
        json!({"type":"user","n":1,"text":"Check the files"}),
        json!({"type":"tool_start","name":"bash","args":{"command":"pytest -q"}}),
        json!({"type":"tool_output","delta":"第 3 "}),
        json!({"type":"tool_output","delta":"项进行中"}),
    ] {
        app.chat.apply(&e);
    }
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("第 3 项进行中"));
    let details = click(&ctx, &mut app, view.get("查看详情").center());
    assert!(details.has("第 3 项进行中"));
    assert!(details.has("2m"));
    app.chat
        .apply(&json!({"type":"tool_end","name":"bash","ok":false,"output":"test_large failed"}));
    app.chat.apply(&json!({"type":"tool_output","delta":"late chunk"}));
    let done = frame(&ctx, &mut app, vec![]);
    assert!(done.has("test_large failed") && !done.has("第 3 项进行中") && !done.has("late chunk"));
}

#[test]
fn results_belong_to_the_right_turn_and_show_skips_even_if_the_command_succeeded() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.restore(&demo(json!([
        {"type":"user","n":0,"text":"Run checks"},
        {"type":"tool","name":"bash","args":{"command":"uv run pytest -q -rs"},"done":true,"ok":true,
          "output":"SKIPPED [2] no service\n11 passed, 2 skipped in 1.0s"},
        {"type":"user","text":"Also check the editor","queued":true},
        {"type":"assistant","text":"First response"},
        {"type":"turn_end","status":"replied"},
        {"type":"changes","files":[{"path":"hello.txt","added":5,"deleted":2}],"commit":"0123456","to":"fedcba9"},
        {"type":"user","text":"Now another thing","n":1},
        {"type":"tool","name":"bash","args":{"command":"echo 999 passed"},"done":true,"ok":true,"output":"999 passed"},
        {"type":"changes","files":[{"path":"next.txt"}],"commit":"3456789"},
        {"type":"assistant","text":"Second response"},
        {"type":"turn_end","status":"replied"}
    ])));
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("11 通过") && view.has("2 跳过"));
    assert!(view.has("未检测到测试") && !view.has("999 通过"));
    let status = view.0.iter().find(|(s, _)| s.contains("11 通过")).unwrap().1;
    assert!(
        status.top() > view.get("First response").bottom() && status.bottom() < view.get("Now another thing").top()
    );
    let details = click(&ctx, &mut app, status.center());
    assert!(details.has("no service"));
    assert!(details.has("快照不完整"));
}

#[test]
fn live_results_reveal_failure_and_request_only_the_two_captured_checkpoints() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"s1","busy":true});
    for e in [
        json!({"type":"user","n":3,"text":"Run checks"}),
        json!({"type":"tool_start","name":"bash","args":{"command":"cargo test --locked"}}),
        json!({"type":"tool_end","name":"bash","ok":false,
            "output":"test result: FAILED. 3 passed; 1 failed; 2 ignored; 0 measured; 0 filtered out"}),
        json!({"type":"text","delta":"Needs attention"}),
        json!({"type":"block_end"}),
        json!({"type":"changes","files":[{"path":"src/a.rs","added":4,"deleted":1}],"commit":"a000001","to":"b000002"}),
        json!({"type":"turn_end","status":"replied"}),
        json!({"type":"idle","state":{"id":"s1","busy":false}}),
    ] {
        app.chat.apply(&e);
    }
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("1 失败") && view.has("2 跳过") && view.has("+4"));
    let files = view.0.iter().find(|(s, _)| s.contains("1 个文件")).unwrap().1;
    click(&ctx, &mut app, files.center());
    assert!(
        matches!(rx.try_recv(),Ok((0,Action::Inspect(_,crate::workbench::Page::Turn(1,a,b))))
        if a=="a000001" && b=="b000002")
    );
    assert!(app.workbench.is_open());
}

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[test]
fn find_jumps_inside_this_conversation_and_live_output_does_not_steal_the_scroll() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let mut history = vec![];
    for n in 0..30 {
        history.push(json!({"type":"user","text":format!("Question {n}"),"n":n}));
        history.push(
            json!({"type":"assistant","text":format!("Chapter {n} {}",if n==3 || n==22 {"Needle"} else {"---"})}),
        );
    }
    app.chat.restore(&demo(json!(history)));
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("30 轮"));
    let search = frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    assert!(search.has("查找当前对话"));
    frame(&ctx, &mut app, vec![Event::Text("needle".into())]);
    let first = frame(&ctx, &mut app, vec![]);
    assert!(first.has("1 / 2"));
    let y = first.get("Chapter 3 Needle").top();
    assert!(y > 40. && y < 450., "first match outside visible area at {y}");
    assert!(first.get("回到最新 ↓").bottom() < first.get("继续提问，或描述下一个任务…").top());
    app.chat
        .apply(&json!({"type":"text","delta":"Streaming new response ".repeat(100)}));
    let stable = frame(&ctx, &mut app, vec![]);
    assert!((stable.get("Chapter 3 Needle").top() - y).abs() < 2.);
    frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    let second = frame(&ctx, &mut app, vec![]);
    assert!(second.has("2 / 2"));
    assert!(second.get("Chapter 22 Needle").top() < 400.);
    let bottom = click(&ctx, &mut app, second.get("回到最新 ↓").center());
    assert!(!bottom.has("回到最新 ↓"));
    assert!(bottom.has("Streaming new response"));
    assert!(app.draft.is_empty());
}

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
fn clicking_find_focuses_the_field_immediately() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.restore(&demo(json!([
        {"type":"user","n":0,"text":"A question"},
        {"type":"assistant","text":"The answer"}
    ])));
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    let view = click(&ctx, &mut app, view.get("@search").center());
    assert!(view.has("查找当前对话"));
    assert!(ctx.memory(|m| m.has_focus(egui::Id::new("find-message"))));
    frame(&ctx, &mut app, vec![Event::Text("answer".into())]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("1 / 1"));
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
fn test_snapshot_links_are_per_call_and_open_the_comparison_without_running_anything() {
    use sha2::{Digest, Sha256};
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let cmd = "pytest -q";
    let digest = format!("{:x}", Sha256::digest(cmd));
    let key = "0123456789abcdef0123456789abcdef";
    app.chat.restore(&demo(json!([
        {"type":"user","n":0,"text":"check and revise"},
        {"type":"tool","name":"bash","args":{"command":"ls"},"done":true,"ok":true},
        {"type":"tool","name":"bash","args":{"command":cmd},"done":true,"ok":true,"output":"2 passed in 0.2s"},
        {"type":"user","queued":true,"text":"Also test again"},
        {"type":"tool","name":"bash","args":{"command":cmd},"done":true,"ok":true,"output":"3 passed in 0.2s"},
        {"type":"assistant","text":"Updated one file"},
        {"type":"turn_end","status":"replied"},
        {"type":"checks","items":[
            {"id":key,"call":2,"state":"later","digest":digest},
            {"id":key,"call":3,"state":"during","digest":"mismatched"}
        ]}
    ])));
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("测试后又有修改") && !view.has("测试前后文件不同"));
    assert_eq!(view.0.iter().filter(|(s, _)| s.contains("核对当前文件")).count(), 1);
    let button = view.get("核对当前文件");
    let second = view.0.iter().find(|(s, _)| s.contains("3 通过")).unwrap().1;
    assert!(button.center().y < second.center().y);
    click(&ctx, &mut app, button.center());
    let (0, Action::Inspect(ticket, crate::workbench::Page::Check(1, _))) = rx.try_recv().unwrap() else {
        panic!("expected only an inspection")
    };
    assert!(rx.try_recv().is_err());
    app.workbench.receive(
        ticket,
        Ok(json!({"status":"different","checked_at":1.,
        "files":[{"path":"amount","status":"M","added":1,"deleted":1}],"patch":"-8\n+6"})),
    );
    frame(&ctx, &mut app, vec![]);
    let diff = frame(&ctx, &mut app, vec![]);
    assert!(diff.has("1 个文件不同") && diff.has("建议复测") && diff.has("amount"));
    assert!(!diff.has("返回 Git") && !diff.has("撤销"));
}

#[test]
fn test_snapshot_invalid_or_interrupted_records_never_offer_a_comparison() {
    use sha2::{Digest, Sha256};
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let cmd = "pytest";
    let digest = format!("{:x}", Sha256::digest(cmd));
    for (done, id) in [(true, "../oops"), (false, "0123456789abcdef0123456789abcdef")] {
        app.chat.restore(&demo(json!([
            {"type":"user","n":0,"text":"check"},
            {"type":"tool","name":"bash","args":{"command":cmd},"done":done,"output":"1 passed in 1s"},
            {"type":"checks","items":[{"id":id,"call":1,"state":"same","digest":digest}]},
            {"type":"turn_end","status":"replied"}
        ])));
        let view = frame(&ctx, &mut app, vec![]);
        assert!(!view.has("核对当前文件"));
    }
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
fn long_transcript_only_lays_out_nearby_text_and_jumps_to_exact_turns() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"reading"});
    for n in 0..400 {
        app.chat
            .apply(&json!({"type":"user","text":format!("Question {n:04}"),"n":n}));
        let description = "A much longer reply with **markup** and `values`. ".repeat(n % 19);
        let text = format!("Answer {n:04}\n\n{description}");
        app.chat.apply(&json!({"type":"assistant","text":text}));
    }
    for _ in 0..4 {
        frame(&ctx, &mut app, vec![]);
        // Count actual text layouts instead of depending on the speed of the CI machine.
        let cached = ctx.fonts(|f| f.num_galleys_in_cache());
        assert!(cached < 240, "laid out {cached} strings for one screen");
    }
    let last = frame(&ctx, &mut app, vec![]);
    assert!(last.has("Answer 0399") && !last.has("回到最新 ↓"));
    for target in [73, 300, 1, 184, 0, 396] {
        app.navigation.jump = Some(target * 2);
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let label = format!("Question {target:04}");
        let location = frame(&ctx, &mut app, vec![]).get(&label);
        assert!((60.0..180.0).contains(&location.top()), "{target} at {location:?}");
        assert_eq!(app.navigation.current, target);
        app.chat
            .apply(&json!({"type":"text","delta":"Another update ".repeat(100)}));
        let later = frame(&ctx, &mut app, vec![]).get(&label);
        assert!((location.top() - later.top()).abs() < 1., "scrolled away from {target}");
    }
    app.navigation.latest = true;
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has("回到最新 ↓") && view.has("Another update"));
}

#[test]
fn old_code_stays_accessible_in_the_sidebar_after_releasing_the_editor_and_refreshing() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    let source = "fn initial() { }";
    let make_history = |text: &str| {
        let mut history = vec![
            json!({"type":"user","n":0,"text":"Old question"}),
            json!({"type":"assistant","text":format!("```rust\n{text}\n```")}),
        ];
        for n in 1..80 {
            history.push(json!({"type":"user","n":n,"text":format!("Question {n}")}));
            history.push(json!({"type":"assistant","text":format!("Line {n}")}));
        }
        demo(json!(history))
    };
    tx.send((0, Update::Snapshot(make_history(source)))).unwrap();
    for _ in 0..4 {
        frame(&ctx, &mut app, vec![]);
    }
    let view = frame(&ctx, &mut app, vec![]);
    assert!(!view.has(source));
    let link = view.get("01   rust");
    let opened = click(&ctx, &mut app, link.center());
    assert!(opened.has(source));
    // Releasing the editor's working copies doesn't release the underlying transcript.
    assert!(app.cards.leave());
    app.navigation.jump = Some(0);
    let earlier = frame(&ctx, &mut app, vec![]);
    assert!(earlier.has(source));
    let updated = "fn replacement() { }";
    tx.send((0, Update::Snapshot(make_history(updated)))).unwrap();
    app.navigation.jump = Some(0);
    let reloaded = frame(&ctx, &mut app, vec![]);
    assert!(reloaded.has(updated) && !reloaded.has(source));
    let latest = frame(&ctx, &mut app, vec![]);
    assert!(latest.has("01   rust") && !latest.has("02   rust"));
}

#[test]
fn reading_in_both_directions_reaches_every_turn_in_order_despite_variable_heights() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"reading"});
    for n in 0..28 {
        app.chat.apply(&json!({"type":"user","text":format!("Q{n:02}"),"n":n}));
        let paragraph = "A line on its own.\n\n";
        let count = if n == 7 || n == 22 { 42 } else { n % 4 + 1 };
        app.chat
            .apply(&json!({"type":"assistant","text":paragraph.repeat(count)}));
    }
    for _ in 0..4 {
        frame(&ctx, &mut app, vec![]);
    }
    let center = Pos2::new(550., 485.);
    for sign in [1., -1.] {
        let mut visited = std::collections::BTreeSet::new();
        for _ in 0..185 {
            let scroll = Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., sign * 125.),
                modifiers: Modifiers::NONE,
            };
            let view = frame(&ctx, &mut app, vec![Event::PointerMoved(center), scroll]);
            for (s, pos) in view.0 {
                if let Some(q) = s.strip_prefix('Q').and_then(|s| s.parse::<usize>().ok())
                    && (80.0..810.0).contains(&pos.center().y)
                {
                    visited.insert(q);
                }
            }
            if visited.len() == 28 {
                break;
            }
        }
        assert_eq!(visited, (0..28).collect(), "lost questions scrolling with sign {sign}");
    }
}

#[test]
fn latest_shows_the_last_screen_of_a_long_replacement_without_an_empty_frame() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"latest"});
    for n in 0..60 {
        app.chat
            .apply(&json!({"type":"user","text":format!("Question {n}"),"n":n}));
        app.chat
            .apply(&json!({"type":"assistant","text":format!("Answer {n}")}));
    }
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    app.navigation.jump = Some(4);
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    let answer = format!("{}End of report", "One more paragraph.\n\n".repeat(230));
    app.chat.apply(&json!({"type":"assistant","text":answer}));
    app.navigation.latest = true;
    let view = frame(&ctx, &mut app, vec![]);
    let y = view.get("End of report").bottom();
    assert!((555.0..915.0).contains(&y), "end of report at {y}");
    assert!(!app.navigation.away);
}

#[test]
fn resuming_an_older_reading_position_survives_session_switch_and_external_reload() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let mut history = vec![];
    for n in 0..100 {
        history.push(json!({"type":"user","text":format!("Question {n}"),"n":n}));
        let report = format!("Report {n}\n\n{}", "Another paragraph.\n\n".repeat(14));
        history.push(json!({"type":"assistant","text":report}));
    }
    let data = demo(json!(history));
    tx.send((0, Update::Snapshot(data.clone()))).unwrap();
    for _ in 0..4 {
        frame(&ctx, &mut app, vec![]);
    }
    // Reading several different tall reports changes the estimates for earlier rows.
    for n in [4, 15, 27, 39, 41, 65] {
        app.navigation.jump = Some(2 * n + 1);
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
    }
    let at = frame(&ctx, &mut app, vec![]).get("Report 65").top();
    assert!(app.navigate(Action::Open("other".into())));
    tx.send((
        1,
        Update::Snapshot(json!({"state":{"id":"other"}, "history":[{"type":"user","text":"Next"}]})),
    ))
    .unwrap();
    let other = frame(&ctx, &mut app, vec![]);
    assert!(other.has("Next") && !other.has("Report 65"));
    assert!(app.navigate(Action::Open("s1".into())));
    tx.send((2, Update::Snapshot(data.clone()))).unwrap();
    for state in ["reopen", "external"] {
        if state == "external" {
            let mut event = data.clone();
            event["type"] = json!("external");
            event["history"]
                .as_array_mut()
                .unwrap()
                .push(json!({"type":"user","text":"New question","n":100}));
            tx.send((2, Update::Event(event))).unwrap();
        }
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let returned = frame(&ctx, &mut app, vec![]);
        let y = returned.get("Report 65").top();
        assert!((y - at).abs() < 2., "lost position after {state}: {at} -> {y}");
    }
}

#[test]
fn find_steps_through_repeated_literal_matches_inside_a_single_long_reply() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let section = "Many lines in this paragraph with **formatting**.\n\n".repeat(64);
    let body = format!("Early 中[A].\n\n{section}Middle 中[a].\n\n{section}Late 中[A].\n\n{section}");
    app.chat.restore(&demo(json!([
        {"type":"user","text":"Review","n":1},
        {"type":"assistant","text":body}
    ])));
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("中[a].".into())]);
    for (i, expected) in ["Early 中[A].", "Middle 中[a].", "Late 中[A].", "Early 中[A]."]
        .into_iter()
        .enumerate()
    {
        let view = frame(&ctx, &mut app, vec![]);
        assert!(view.has(&format!("{} / 3", 1 + i % 3)));
        let y = view.get(expected).center().y;
        assert!((104.0..590.0).contains(&y), "the current occurrence was at {y}");
        frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    }
    assert!(rx.try_recv().is_err(), "local search must not submit anything");
}

#[test]
fn find_resolves_live_text_retries_without_jumping_to_a_discarded_reply() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"local","busy":true});
    app.chat.apply(&json!({"type":"user","n":1,"text":"First"}));
    app.chat.apply(&json!({"type":"text","delta":"Blåbär"}));
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("blåbär".into())]);
    assert!(frame(&ctx, &mut app, vec![]).has("1 / 1"));
    app.chat.apply(&json!({"type":"block_end"}));
    app.chat.apply(&json!({"type":"text","delta":" BLÅBÄR"}));
    app.chat.apply(&json!({"type":"block_end"}));
    assert!(frame(&ctx, &mut app, vec![]).has("1 / 2"));
    app.chat.apply(&json!({"type":"retry"}));
    app.chat.apply(&json!({"type":"text","delta":"12345678 12345678"}));
    assert!(frame(&ctx, &mut app, vec![]).has("0 / 0"));
    app.chat.apply(&json!({"type":"text","delta":" blÅBär"}));
    app.chat.apply(&json!({"type":"block_end"}));
    assert!(frame(&ctx, &mut app, vec![]).has("1 / 1"));
}

#[test]
fn find_highlights_the_selected_cell_and_the_line_inside_a_scrolled_code_block() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let code = "const price = 4;\n".repeat(200);
    let big = "Wide field value ".repeat(16);
    let wide = format!("| A | B | C |\n|---|---|---|\n|{big}|{big}|Needle|");
    let output = format!("Start\n\n```js\n{code}const needle = 8;\n{code}```\n\n{wide}\n\n{code}");
    app.chat.restore(&demo(json!([
        {"type":"user","text":"Show values"},
        {"type":"assistant","text":output}
    ])));
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("needle".into())]);
    for index in [1, 2, 1] {
        frame(&ctx, &mut app, vec![]);
        let view = frame(&ctx, &mut app, vec![]);
        assert!(view.has(&format!("{index} / 2")));
        let hit = view.get("@find-match");
        assert!(hit.width() > 12. && hit.height() > 8.);
        assert!(
            hit.left() > 100. && hit.right() < 1070.,
            "incorrect x for {index}: {hit:?}"
        );
        assert!(
            hit.top() > 95. && hit.bottom() < 830.,
            "incorrect y for {index}: {hit:?}"
        );
        frame(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
    }
}

#[test]
fn opening_find_again_selects_the_current_query_and_escape_returns_to_the_draft() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.draft.text = "Do not submit me".into();
    app.chat.restore(&demo(json!([
        {"type":"user","text":"One 一"},
        {"type":"assistant","text":"Two 二"}
    ])));
    frame(&ctx, &mut app, vec![]);
    let input = egui::Id::new("input-message");
    ctx.memory_mut(|m| m.request_focus(input));
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("One 一".into())]);
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("Two 二".into())]);
    let second = frame(&ctx, &mut app, vec![]);
    assert!(second.has("1 / 1") && !second.has("One 一Two 二"));
    let focus = second.get("@find-match");
    assert!(
        second
            .0
            .iter()
            .any(|(text, rect)| text == "Two 二" && focus.contains(rect.center()))
    );
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut app, vec![Event::Text("!".into())]);
    assert_eq!(app.draft.text, "Do not submit me!");
}

#[test]
fn find_targets_a_quoted_item_inside_a_long_markdown_list() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    let list = (1..=220)
        .map(|i| format!("- inspect **component_{i:04}**\n"))
        .collect::<String>();
    app.chat
        .restore(&demo(json!([{"type":"assistant","text":format!("{list}\n\nAfter")} ])));
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    frame(&ctx, &mut app, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut app, vec![Event::Text("component_0161".into())]);
    for _ in 0..3 {
        frame(&ctx, &mut app, vec![]);
    }
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("1 / 1"));
    let mark = view.get("@find-match");
    assert!(
        view.0
            .iter()
            .any(|(text, rect)| text.contains("component_0161") && mark.intersects(*rect))
    );
}

#[test]
fn opening_an_old_search_hit_does_not_expand_thousands_of_unrelated_sidebar_rows() {
    let ctx = Context::default();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.chat.state = json!({"id":"s1199"});
    let items: Vec<_> = (0..1200)
        .map(|n| json!({"id":format!("s{n}"), "title":format!("Thread {n}"), "updated":2000-n}))
        .collect();
    tx.send((0, Update::Tasks(Ok(json!({"items":items}))))).unwrap();
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    assert!(view.has("Thread 1199") && view.has("加载更多"));
    assert!(view.get("@selected-session").contains(view.get("Thread 1199").center()));
    assert!(!view.has("Thread 125"));
    let page = click(&ctx, &mut app, view.get("加载更多").center());
    assert!(page.has("Thread 9") && !page.has("Thread 10"));
    assert_eq!(page.0.iter().filter(|(label, _)| label == "Thread 1199").count(), 1);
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

#[path = "accessibility.rs"]
mod accessibility;

#[path = "activity.rs"]
mod activity_log;

#[path = "folders.rs"]
mod folders;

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

#[test]
fn code_and_drawings_are_readable_between_stream_items_but_only_final_cards_are_editable() {
    let ctx = Context::default();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"streamed","busy":true});
    app.chat.apply(&json!({"type":"user","n":0,"text":"Show both"}));
    for (language, source) in [("rust", "let partial = 1;"), ("d2", "left -> right")] {
        app.chat
            .apply(&json!({"type":"text","delta":format!("```{language}\n{source}\n```")}));
        app.chat.apply(&json!({"type":"block_end"}));
        for _ in 0..2 {
            let view = frame(&ctx, &mut app, vec![]);
            assert!(view.has(source));
            assert!(!view.has("编辑"));
        }
        app.chat.apply(&json!({"type":"retry"}));
        let retry = frame(&ctx, &mut app, vec![]);
        assert!(!retry.has(source) && !retry.has("编辑"));
    }
    app.chat
        .apply(&json!({"type":"text","delta":"```rust\nlet partial = "}));
    app.chat.apply(&json!({"type":"block_end"}));
    frame(&ctx, &mut app, vec![]);
    app.chat.apply(&json!({"type":"text","delta":"42;\n```"}));
    app.chat.apply(&json!({"type":"block_end"}));
    let before = frame(&ctx, &mut app, vec![]);
    assert!(before.has("let partial = 42;") && !before.has("编辑"));
    app.chat.apply(&json!({"type":"turn_end","status":"replied"}));
    let after = frame(&ctx, &mut app, vec![]);
    assert!(after.has("let partial = 42;") && after.has("编辑"));
    assert!(!after.has("let partial = 1;") && !after.has("left -> right"));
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

#[test]
fn heading_and_bold_use_an_emphasis_face_while_inline_code_keeps_its_monospace_face() {
    let ctx = Context::default();
    install_fonts(&ctx);
    for dark in [true, false] {
        style(&ctx, dark);
        let output = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                crate::cards::markdown(
                    ui,
                    &mut CommonMarkCache::default(),
                    "## 核对结果\n\n当前 **状态** 是 `queued`。",
                    None,
                );
            });
        });
        let section = |word: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| {
                    let egui::Shape::Text(line) = &shape.shape else {
                        return None;
                    };
                    let job = &line.galley.job;
                    job.sections
                        .iter()
                        .find(|part| &job.text[part.byte_range.clone()] == word)
                        .map(|part| part.format.font_id.clone())
                })
                .unwrap_or_else(|| panic!("missing run: {word}"))
        };
        assert_ne!(section("状态").family, section("当前 ").family);
        assert_eq!(section("核对结果").family, section("状态").family);
        assert_eq!(section("queued").family, egui::FontFamily::Monospace);
    }
}

#[test]
fn a_full_size_composer_can_review_all_quotes_and_opens_at_the_first_unanswered_one() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.text = "Keep this draft".into();
    app.draft.replies = vec![
        ("First".into(), "".into()),
        ("Second".into(), "Long note\n".repeat(12)),
        ("Third".into(), "Done".into()),
    ];
    frame(&ctx, &mut app, vec![]);
    let view = frame(&ctx, &mut app, vec![]);
    let review = view.get("3 条引用");
    assert!(review.right() < view.get("@send").left());
    click(&ctx, &mut app, review.center());
    let panel = frame(&ctx, &mut app, vec![]);
    assert!(panel.has("引用 (3)") && panel.has("First"));
    frame(&ctx, &mut app, vec![Event::Text("Answer".into())]);
    assert_eq!(app.draft.replies[0].1, "Answer");
    assert_eq!(app.draft.replies[1].1, "Long note\n".repeat(12));
    assert_eq!(app.draft.replies[2].1, "Done");
    frame(&ctx, &mut app, vec![key(Key::Escape, Modifiers::NONE)]);
    assert_eq!(app.draft.text, "Keep this draft");
    assert!(rx.try_recv().is_err() && app.editor.is_none());
}

#[test]
fn a_new_quote_in_a_short_window_focuses_its_own_reply_even_with_an_older_blank() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.replies.push(("Earlier".into(), String::new()));
    let size = vec2(625., 405.);
    frame_at(&ctx, &mut app, vec![], size);
    app.add_quote(&ctx, "Just selected".into());
    frame_at(&ctx, &mut app, vec![], size);
    frame_at(&ctx, &mut app, vec![Event::Text("Here".into())], size);
    assert!(app.draft.replies[0].1.is_empty());
    assert_eq!(app.draft.replies[1].1, "Here");
    assert!(rx.try_recv().is_err());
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
