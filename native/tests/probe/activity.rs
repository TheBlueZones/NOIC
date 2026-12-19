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
