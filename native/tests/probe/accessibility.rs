//! Exercise the same semantic tree and actions as the platform accessibility adapter.
use super::*;
use egui::accesskit::{self, NodeId, Role, TreeUpdate};

fn draw(ctx: &Context, app: &mut App, events: Vec<Event>) -> TreeUpdate {
    render(ctx, app, events, true)
}

fn render(ctx: &Context, app: &mut App, events: Vec<Event>, focused: bool) -> TreeUpdate {
    let input = RawInput {
        focused,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 950.))),
        events,
        ..Default::default()
    };
    let tree = ctx
        .run(input, |ctx| {
            app.updates(ctx);
            app.preference_keys(ctx);
            app.workspace(ctx);
        })
        .platform_output
        .accesskit_update
        .expect("requested platform tree");
    assert!(
        tree.nodes.iter().any(|(id, _)| *id == tree.focus),
        "system focus must name a current node"
    );
    tree
}

fn activate(target: NodeId) -> Event {
    Event::AccessKitActionRequest(accesskit::ActionRequest {
        action: accesskit::Action::Click,
        target,
        data: None,
    })
}

fn button(tree: &TreeUpdate, title: &str) -> NodeId {
    let buttons = || tree.nodes.iter().filter(|(_, n)| n.role() == Role::Button);
    let (id, node) = buttons().find(|(_, n)| n.label() == Some(title)).unwrap_or_else(|| {
        panic!(
            "missing {title} among {:?}",
            buttons().map(|(_, n)| n.label()).collect::<Vec<_>>()
        );
    });
    assert!(!node.is_disabled() && node.supports_action(accesskit::Action::Click));
    *id
}

#[test]
fn icon_controls_have_meaningful_names_and_support_system_actions() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.text = "Do not submit".into();
    app.chat.restore(&demo(json!([
        {"type":"user","text":"Check the dimensions"},
        {"type":"assistant","text":"The illustration is ready."}
    ])));
    draw(&ctx, &mut app, vec![]);
    let tree = draw(&ctx, &mut app, vec![]);
    for name in [
        "发送",
        "添加图片或文件",
        "对话菜单",
        "切换深浅主题",
        "复制回复",
        "引用全文",
    ] {
        button(&tree, name);
    }
    let quote = button(&tree, "引用全文");
    draw(&ctx, &mut app, vec![activate(quote)]);
    assert_eq!(app.draft.replies[0].0, "The illustration is ready.");
    let editing = draw(&ctx, &mut app, vec![Event::Text("Reply".into())]);
    assert!(
        editing
            .nodes
            .iter()
            .any(|(id, n)| *id == editing.focus && n.label() == Some("回复引用 1"))
    );
    assert_eq!(app.draft.replies[0].1, "Reply");
    assert_eq!(app.draft.text, "Do not submit");
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_hidden_control_cannot_leave_a_dangling_system_focus() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, _rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    let main = draw(&ctx, &mut app, vec![]);
    button(&main, "搜索对话");
    // A requested field can disappear on a resize or navigation before the next paint.
    app.restore_focus(egui::Id::new(("quote-reply", 0usize)));
    let tree = draw(&ctx, &mut app, vec![]);
    assert_eq!(tree.focus, tree.tree.unwrap().root);
}

#[test]
fn project_toggles_names_and_busy_sessions_are_exposed_without_expanding_conversations() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    tx.send((
        0,
        Update::Tasks(Ok(json!({"items":[
            {"id":"first","title":"报告","busy":true,"updated":20.},
            {"id":"second","title":"校对","updated":10.}
        ]}))),
    ))
    .unwrap();
    draw(&ctx, &mut app, vec![]);
    let tree = draw(&ctx, &mut app, vec![]);
    button(&tree, "最近会话设置");
    button(&tree, "报告，运行中");
    button(&tree, "报告的更多操作");
    let collapse = button(&tree, "折叠未分类");
    draw(&ctx, &mut app, vec![activate(collapse)]);
    let collapsed = draw(&ctx, &mut app, vec![]);
    button(&collapsed, "展开未分类");
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_stale_action_cannot_submit_the_chat_behind_a_settings_modal() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.restore(&demo(json!([{"type":"assistant","text":"Ready."}])));
    app.draft.text = "Private draft".into();
    draw(&ctx, &mut app, vec![]);
    let tree = draw(&ctx, &mut app, vec![]);
    let send = button(&tree, "发送");
    app.preferences.show(&ctx, false);
    let modal = draw(&ctx, &mut app, vec![]);
    draw(&ctx, &mut app, vec![activate(send)]);
    assert!(app.preferences.open);
    assert!(rx.try_recv().is_err() && app.pending.is_none());
    draw(&ctx, &mut app, vec![activate(button(&tree, "切换深浅主题"))]);
    assert!(rx.try_recv().is_err(), "stale theme toggle behind modal");
    assert!(modal.nodes.iter().all(|(id, _)| *id != send));
    assert!(modal.nodes.iter().any(|(_, node)| {
        node.role() == Role::Dialog
            && node.label() == Some("设置")
            && node.is_modal()
            && !node.children().is_empty()
    }));
    assert_eq!(app.draft.text, "Private draft");
    let modal = draw(&ctx, &mut app, vec![]);
    draw(&ctx, &mut app, vec![activate(button(&modal, "关闭"))]);
    let main = draw(&ctx, &mut app, vec![]);
    button(&main, "发送");
    assert!(!app.preferences.open);
}

#[test]
fn assistive_attachment_and_quote_controls_identify_the_item_they_will_change() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.replies = vec![("Question".into(), "Answer".into())];
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(12, 9)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    app.attach(vec![
        Input::Text("unopened file body".into()),
        Input::Bytes("海岸.png".into(), png.into_inner()),
    ]);
    for _ in 0..100 {
        draw(&ctx, &mut app, vec![]);
        if app.draft.attachments.iter().all(crate::attachments::Attachment::ready) {
            break;
        }
    }
    let tree = draw(&ctx, &mut app, vec![]);
    button(&tree, "放大预览海岸.png，12 × 9");
    button(&tree, "移除附件 1，粘贴的文本");
    let remove = button(&tree, "移除附件 2，海岸.png");
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, node)| node.value() == Some("unopened file body"))
    );
    draw(&ctx, &mut app, vec![activate(remove)]);
    assert_eq!(app.draft.attachments.len(), 1);
    assert_eq!(app.draft.attachments[0].name, "粘贴的文本");
    let tree = draw(&ctx, &mut app, vec![]);
    draw(&ctx, &mut app, vec![activate(button(&tree, "移除引用 1"))]);
    assert!(app.draft.replies.is_empty());
    assert!(rx.try_recv().is_err());
}

#[test]
fn modal_search_exposes_its_own_input_and_returns_to_the_labeled_composer() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.draft.text = "Keep me".into();
    let tree = draw(&ctx, &mut app, vec![]);
    let first = draw(&ctx, &mut app, vec![activate(button(&tree, "搜索对话"))]);
    // The search area first sizes itself without accepting input. A queued click from
    // that frame should not dismiss the dialog once it becomes interactive.
    let (id, close) = first
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|label| label.starts_with("关闭搜索")))
        .unwrap();
    assert!(close.is_disabled() && !close.supports_action(accesskit::Action::Click));
    let dialog = draw(&ctx, &mut app, vec![activate(*id)]);
    let field = |tree: &TreeUpdate, label: &str| {
        tree.nodes.iter().any(|(_, node)| {
            matches!(node.role(), Role::TextInput | Role::MultilineTextInput) && node.label() == Some(label)
        })
    };
    assert!(field(&dialog, "搜索标题、项目或对话内容"));
    assert!(dialog.nodes.iter().all(|(_, n)| n.value() != Some("Keep me")));
    draw(&ctx, &mut app, vec![activate(button(&dialog, "关闭搜索"))]);
    let tree = draw(&ctx, &mut app, vec![]);
    assert!(field(&tree, "输入消息"));
    assert_eq!(app.draft.text, "Keep me");
    assert!(rx.try_recv().is_err());
}

#[test]
fn the_offline_example_can_be_explored_with_system_actions_without_signing_in() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":false,"login_method":"chatgpt"});
    draw(&ctx, &mut app, vec![]);
    let main = draw(&ctx, &mut app, vec![]);
    let login = button(&main, "使用 ChatGPT 登录");
    draw(&ctx, &mut app, vec![activate(button(&main, "免登录体验"))]);
    draw(&ctx, &mut app, vec![activate(login)]);
    for name in ["修正条件", "模拟后续改价", "核对当前文件", "重新计算", "完成"] {
        let sheet = draw(&ctx, &mut app, vec![]);
        assert!(sheet.nodes.iter().all(|(id, _)| *id != login));
        assert!(
            sheet
                .nodes
                .iter()
                .any(|(_, node)| node.is_modal() && node.label() == Some("测试核对 · 离线示例"))
        );
        draw(&ctx, &mut app, vec![activate(button(&sheet, name))]);
    }
    let main = draw(&ctx, &mut app, vec![]);
    button(&main, "使用 ChatGPT 登录");
    assert!(rx.try_recv().is_err() && app.example.is_none());
}

fn announcements(tree: &TreeUpdate) -> Vec<&str> {
    tree.nodes
        .iter()
        .filter(|(_, n)| n.live().is_some_and(|live| live != accesskit::Live::Off))
        .map(|(_, n)| {
            assert_eq!(n.role(), Role::Status);
            assert_eq!(n.live(), Some(accesskit::Live::Polite));
            assert_eq!(n.value(), n.label());
            n.value().unwrap()
        })
        .collect()
}

#[test]
fn live_results_announce_once_without_the_transcript_or_report_details() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    let end = |status| json!({"type":"turn_end", "status":status, "summary":"private report"});
    app.chat.restore(&demo(json!([end("error")])));
    assert!(announcements(&draw(&ctx, &mut app, vec![])).is_empty());
    for (status, result) in [
        ("replied", "回复已完成"),
        ("done", "回复已完成"),
        ("interrupted", "已停止"),
        ("error", "回复失败"),
        ("context_full", "上下文已满"),
        ("stopped_usage_limit", "达到上限"),
    ] {
        for event in [
            json!({"type":"model_call"}),
            json!({"type":"text","delta":"private answer"}),
        ] {
            tx.send((0, Update::Event(event))).unwrap();
            assert!(announcements(&draw(&ctx, &mut app, vec![])).is_empty());
        }
        tx.send((0, Update::Event(end(status)))).unwrap();
        tx.send((
            0,
            Update::Event(json!({"type":"idle","state":{"id":"s1","busy":false}})),
        ))
        .unwrap();
        let tree = draw(&ctx, &mut app, vec![]);
        assert_eq!(announcements(&tree), [result]);
        assert!(announcements(&draw(&ctx, &mut app, vec![])).is_empty());
    }
}

#[test]
fn live_results_cannot_cross_a_dialog_or_a_change_of_conversation() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.restore(&demo(json!([{"type":"assistant","text":"Ready."}])));
    let end = || {
        tx.send((0, Update::Event(json!({"type":"turn_end", "status":"done"}))))
            .unwrap()
    };
    app.preferences.show(&ctx, false);
    draw(&ctx, &mut app, vec![]);
    end();
    let tree = draw(&ctx, &mut app, vec![]);
    assert!(announcements(&tree).is_empty());
    draw(&ctx, &mut app, vec![activate(button(&tree, "关闭"))]);
    assert!(announcements(&draw(&ctx, &mut app, vec![])).is_empty());
    end();
    assert!(announcements(&render(&ctx, &mut app, vec![], false)).is_empty());
    assert!(announcements(&draw(&ctx, &mut app, vec![])).is_empty());
    end();
    let next = json!({"state":{"id":"s2","busy":false}, "history":[{"type":"turn_end","status":"done"}]});
    tx.send((0, Update::Snapshot(next))).unwrap();
    assert!(announcements(&draw(&ctx, &mut app, vec![])).is_empty());
    assert_eq!(app.chat.state["id"], "s2");
}

#[test]
fn a_result_can_arrive_before_the_send_receipt_or_from_a_shared_terminal() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, _rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.restore(&demo(json!([{"type":"user", "text":"Hello."}])));
    app.pending = Some(Pending::Message(Vec::new()));
    tx.send((0, Update::Event(json!({"type":"turn_end","status":"replied"}))))
        .unwrap();
    assert_eq!(announcements(&draw(&ctx, &mut app, vec![])), ["回复已完成"]);
    assert!(app.pending.is_some() && !app.accepts_composer_input(&ctx));
    app.pending = None;
    let shared = |done| json!({"type":"external","history":[],"state":{"id":"s1"},"done":done});
    tx.send((0, Update::Event(shared(false)))).unwrap();
    assert!(announcements(&draw(&ctx, &mut app, vec![])).is_empty());
    tx.send((0, Update::Event(shared(true)))).unwrap();
    assert_eq!(announcements(&draw(&ctx, &mut app, vec![])), ["其他窗口的任务已结束"]);
}

#[test]
fn switching_from_connection_help_to_send_invalidates_an_old_assistive_click() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":false,"login_method":"chatgpt"});
    app.draft.text = "still editing".into();
    draw(&ctx, &mut app, vec![]);
    let tree = draw(&ctx, &mut app, vec![]);
    let hint = button(&tree, "查看连接提示");
    app.home = json!({"ready":true});
    let connected = draw(&ctx, &mut app, vec![activate(hint)]);
    assert_ne!(button(&connected, "发送"), hint);
    assert!(app.pending.is_none() && rx.try_recv().is_err());
    assert_eq!(app.draft.text, "still editing");
}

#[test]
fn queued_actions_name_the_slot_and_delivery_mode_but_stay_bound_to_the_message() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.chat.apply(&json!({"type":"user","text":"Question","n":0}));
    app.chat.state = json!({"id":"run","busy":true,"queued_messages":[
        {"id":"one","mode":"steer","text":"Duplicate"},
        {"id":"two","mode":"queue","text":"Duplicate"}
    ]});
    draw(&ctx, &mut app, vec![]);
    let main = draw(&ctx, &mut app, vec![]);
    let open = button(&main, "1 条排队");
    assert_eq!(
        main.nodes.iter().find(|(id, _)| *id == open).unwrap().1.is_expanded(),
        Some(false)
    );
    draw(&ctx, &mut app, vec![activate(open)]);
    let list = draw(&ctx, &mut app, vec![]);
    button(&list, "撤回编辑，第 1 条，补充本轮");
    let old = button(&list, "撤回编辑，第 2 条，下一轮");
    app.chat.state["queued_messages"][1]["id"] = json!("three");
    let current = draw(&ctx, &mut app, vec![activate(old)]);
    assert!(app.pending.is_none() && rx.try_recv().is_err());
    let next = button(&current, "撤回编辑，第 2 条，下一轮");
    assert_ne!(next, old);
    draw(&ctx, &mut app, vec![activate(next)]);
    assert!(matches!(rx.try_recv(), Ok((0, Action::Unqueue(e))) if e["id"] == "three"));
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_workbench_painted_after_settings_is_still_behind_the_modal() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut app, rx, tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.restore(&demo(json!([{"type":"assistant","text":"Ready."}])));
    app.workbench.open(&mut app.bridge);
    let (_, Action::Inspect(ticket, _)) = rx.try_recv().unwrap() else {
        panic!()
    };
    tx.send((0, Update::Inspection(ticket, Ok(json!({"files":[]})))))
        .unwrap();
    draw(&ctx, &mut app, vec![]);
    let work = draw(&ctx, &mut app, vec![]);
    let files = button(&work, "项目文件");
    app.preferences.show(&ctx, false);
    let displayed = draw(&ctx, &mut app, vec![]);
    assert!(
        displayed
            .nodes
            .iter()
            .any(|(_, n)| n.is_modal() && n.label() == Some("设置"))
    );
    assert!(
        !displayed
            .nodes
            .iter()
            .any(|(id, n)| *id == files || n.label() == Some("项目工作台"))
    );
    let modal = draw(&ctx, &mut app, vec![activate(files)]);
    assert!(rx.try_recv().is_err());
    draw(&ctx, &mut app, vec![activate(button(&modal, "关闭"))]);
    let restored = draw(&ctx, &mut app, vec![]);
    button(&restored, "项目文件");
    assert!(app.workbench.is_open());
}

#[test]
fn disabled_buttons_never_offer_a_click_or_act_on_a_stale_request() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    ripple::style(&ctx, true);
    let draw = |enabled: bool, events| {
        let mut clicked = false;
        let input = RawInput {
            events,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                clicked |= ripple::primary(ui, "恢复到编辑器", enabled);
            });
        });
        (output.platform_output.accesskit_update.unwrap(), clicked)
    };
    let (blocked, _) = draw(false, vec![]);
    let (id, node) = blocked.nodes.iter().find(|(_, n)| n.role() == Role::Button).unwrap();
    assert!(node.is_disabled());
    assert!(!node.supports_action(accesskit::Action::Click));
    assert!(!node.supports_action(accesskit::Action::Focus));
    let (ready, clicked) = draw(true, vec![activate(*id)]);
    assert!(!clicked);
    let id = button(&ready, "恢复到编辑器");
    assert!(draw(true, vec![activate(id)]).1);
}
