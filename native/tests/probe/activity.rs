//! Exercise the visible activity log and result panels, including across conversations.
use super::*;

#[test]
fn opening_activity_or_test_details_never_reveals_outputs_in_another_chat() {
    for tool_details in [true, false] {
        let ctx = Context::default();
        let (mut app, _rx, _tx, _dir) = test_app(&ctx);
        app.sidebar = false;
        let load = |app: &mut App, id: &str, log: &str| {
            let mut snapshot = demo(json!([
                {"type":"user","n":0,"text":"Run checks"},
                {"type":"tool","name":"bash","args":{"command":"pytest -q"},"done":true,"ok":true,
                 "output":format!("{log}\n11 passed in 1.0s")},
                {"type":"assistant","text":"Ready"},
                {"type":"turn_end","status":"replied"}
            ]));
            snapshot["state"]["id"] = json!(id);
            app.chat = Conversation::default();
            app.navigation = Default::default();
            app.chat.restore(&snapshot);
        };
        load(&mut app, "one", "public log");
        let view = frame(&ctx, &mut app, vec![]);
        let target = if tool_details { "查看详情" } else { "11 通过" };
        let button = view.0.iter().find(|(s, _)| s.contains(target)).unwrap().1;
        let opened = click(&ctx, &mut app, button.center());
        assert!(opened.has("public log"));
        load(&mut app, "other", "private log");
        let other = frame(&ctx, &mut app, vec![]);
        assert!(
            other.has("查看详情") && !other.has("private log"),
            "shared state for {target}"
        );
    }
}

#[test]
fn reviewing_a_failed_step_keeps_its_log_while_new_steps_arrive_and_can_return_to_live_output() {
    let ctx = Context::default();
    let (mut app, rx, _tx, _dir) = test_app(&ctx);
    app.sidebar = false;
    app.chat.state = json!({"id":"history","busy":true});
    app.chat
        .apply(&json!({"type":"user","n":0,"text":"Check the full project"}));
    for i in 1..=100 {
        app.chat.apply(
            &json!({"type":"tool","name":"bash","args":{"description": format!("检查文件 {i}")},
            "done":i!=38,"ok":i!=17,"status":if i==17 {"exit 1"} else {""},"output":format!("日志 · {i:03}")}),
        );
    }
    let view = frame(&ctx, &mut app, vec![]);
    click(&ctx, &mut app, view.get("查看详情").center());
    let details = frame(&ctx, &mut app, vec![]);
    assert!(details.has("全部 100") && details.has("异常 2"));
    assert!(details.has("日志 · 100") && !details.has("日志 · 001"));
    click(&ctx, &mut app, details.get("异常 2").center());
    let filtered = frame(&ctx, &mut app, vec![]);
    assert!(filtered.has("38 · 无结果") && filtered.has("17 · 失败") && !filtered.has("99 · 已执行"));
    assert!(filtered.has("日志 · 038") && !filtered.has("日志 · 100"));
    let failed = filtered.0.iter().find(|(s, _)| s.contains("17 · 失败")).unwrap().1;
    click(&ctx, &mut app, failed.center());
    app.chat
        .apply(&json!({"type":"tool_start","name":"bash","args":{"description":"重新检查文件"}}));
    app.chat.apply(&json!({"type":"tool_output","delta":"新的输出"}));
    let pinned = frame(&ctx, &mut app, vec![]);
    assert!(pinned.has("日志 · 017") && !pinned.has("新的输出"));
    click(&ctx, &mut app, pinned.get("回到最新").center());
    let live = frame(&ctx, &mut app, vec![]);
    assert!(live.has("全部 101") && live.has("101 · 执行中") && live.has("新的输出"));
    assert!(!live.has("日志 · 017"));
    app.chat
        .apply(&json!({"type":"tool_end","ok":true,"output":"核对完成"}));
    let confirmed = frame(&ctx, &mut app, vec![]);
    assert!(confirmed.has("核对完成") && !confirmed.has("新的输出"));
    assert!(rx.try_recv().is_err());
}
