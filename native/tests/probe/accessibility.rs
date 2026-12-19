//! Exercise the same semantic tree and actions as the platform accessibility adapter.
use super::*;
use egui::accesskit::{self, NodeId, Role, TreeUpdate};

fn draw(ctx: &Context, app: &mut App, events: Vec<Event>) -> TreeUpdate {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180., 950.))),
        events,
        ..Default::default()
    };
    ctx.run(input, |ctx| {
        app.updates(ctx);
        app.preference_keys(ctx);
        app.workspace(ctx);
    })
    .platform_output
    .accesskit_update
    .expect("requested platform tree")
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
    assert_eq!(app.draft.text, "Do not submit");
    assert!(rx.try_recv().is_err());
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
    draw(&ctx, &mut app, vec![activate(button(&tree, "搜索对话"))]);
    let dialog = draw(&ctx, &mut app, vec![]);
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
