use super::*;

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
fn expanding_test_output_shows_short_results_in_full_and_keeps_long_logs_scrollable() {
    let short = "test_100 ... ok\ntest_101 ... ok\ntest_99 ... ok\n\n----------\nRan 3 tests in 0.1s\n\nOK";
    let long = format!("{}{short}", "collecting tests\n".repeat(100));
    for log in [short, &long] {
        let ctx = Context::default();
        let (mut app, _rx, _tx, _dir) = test_app(&ctx);
        app.sidebar = false;
        app.chat.restore(&demo(json!([
            {"type":"user","n":0,"text":"Check shipping"},
            {"type":"tool","name":"bash","args":{"command":"python3 -m unittest -v"},
             "done":true,"ok":true,"output":log},
            {"type":"assistant","text":"All done"},
            {"type":"turn_end","status":"replied"}
        ])));
        let view = frame(&ctx, &mut app, vec![]);
        let status = view.0.iter().find(|(s, _)| s.contains("3 通过")).unwrap().1;
        click(&ctx, &mut app, status.center());
        let output = ctx.run(RawInput::default(), |ctx| app.workspace(ctx));
        let (text, clip) = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().contains("test_99") => {
                    Some((t.visual_bounding_rect(), s.clip_rect))
                }
                _ => None,
            })
            .unwrap();
        if log == short {
            assert!(
                clip.bottom() >= text.bottom(),
                "Test summary clipped: {text:?} inside {clip:?}"
            );
        } else {
            assert!((180.0..=230.).contains(&clip.height()) && text.height() > clip.height());
        }
    }
}
