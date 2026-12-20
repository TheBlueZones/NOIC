use super::*;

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
fn attachment_list_keeps_named_removal_reachable_when_the_inline_strip_cannot_fit() {
    for size in [vec2(800., 530.), vec2(1144., 780.)] {
        remove_last_named_attachment(size);
    }
}

fn remove_last_named_attachment(size: egui::Vec2) {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.home = json!({"ready":true});
    app.chat.restore(&demo(json!([{"type":"assistant","text":"收到图片"}])));
    app.attach((1..=4).map(|i| Input::Text(format!("attached {i}"))).collect());
    for (i, file) in app.draft.attachments.iter_mut().enumerate() {
        file.name = format!("文件{}详细记录.txt", i + 1);
    }
    frame_at(&ctx, &mut app, vec![], size);
    let view = frame_at(&ctx, &mut app, vec![], size);
    let open = view.get("4 个附件");
    assert!(open.right() < view.get("@send").left());
    click_at(&ctx, &mut app, open.center(), size);
    let files = frame_at(&ctx, &mut app, vec![], size);
    let row = |view: &View| view.0.iter().rfind(|(s, _)| s == "文件4详细记录.txt").unwrap().1;
    let last = row(&files);
    for _ in 0..4 {
        let next = frame_at(&ctx, &mut app, vec![], size);
        assert_eq!(row(&next), last);
    }
    let remove = files
        .0
        .iter()
        .find(|(s, rect)| s == "移除" && (rect.center().y - last.center().y).abs() < 8.)
        .unwrap();
    click_at(&ctx, &mut app, remove.1.center(), size);
    assert_eq!(app.draft.attachments.len(), 3);
    assert!(app.draft.attachments[2].name.contains("文件3"));
    assert!(rx.try_recv().is_err());
}

#[test]
fn picture_loading_and_zoom_leave_the_preview_controls_stationary() {
    for size in [vec2(800., 530.), vec2(1144., 780.)] {
        let ctx = Context::default();
        let (mut app, rx, _tx, _dir) = test_app(&ctx);
        app.home = json!({"ready":true});
        app.draft.text = "Keep this text".into();
        let draw = |app: &mut App| frame_at(&ctx, app, vec![], size);
        let (send, recv) = std::sync::mpsc::channel();
        app.preview = Some(attachment_ui::Preview::Loading(recv));
        for _ in 0..4 {
            draw(&mut app);
        }
        let before = draw(&mut app).get("附件预览");
        let texture = ctx.load_texture(
            "test-preview",
            egui::ColorImage::filled([320, 180], egui::Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
        send.send(Ok(texture)).unwrap();
        let plus = |view: &View| view.0.iter().rfind(|(s, _)| s == "@plus").unwrap().1;
        let ready = draw(&mut app);
        let pos = plus(&ready);
        for _ in 0..4 {
            let next = draw(&mut app);
            assert_eq!(next.get("附件预览"), before);
            assert_eq!(plus(&next), pos);
        }
        click_at(&ctx, &mut app, pos.center(), size);
        for _ in 0..4 {
            let zoomed = draw(&mut app);
            assert!(zoomed.has("130%"));
            assert_eq!(plus(&zoomed), pos);
        }
        let reset_button = draw(&mut app).get("130%").center();
        click_at(&ctx, &mut app, reset_button, size);
        let reset = draw(&mut app);
        assert!(reset.has("100%"));
        assert_eq!(plus(&reset), pos);
        assert_eq!(app.draft.text, "Keep this text");
        assert!(rx.try_recv().is_err());
    }
}
