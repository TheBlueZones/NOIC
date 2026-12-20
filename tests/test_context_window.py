"""Context window: from the model list (cached) or the built-in table, in the status line and bar; overflow."""
from __future__ import annotations

import json
from http.server import BaseHTTPRequestHandler

import pytest

from fakes import FakeAuth, FakeResponses, call, developer_texts, say, load_runtime, make_session, send_json, transcript
from freehand import session, terminal_render
from freehand.runtime import providers
from test_runtime import serve


@pytest.mark.parametrize("window, enabled, expected", [
    (4000, True, ["[harness] context: 25% used, 3,000 tokens remaining"]),
    (500000, True, ["[harness] context: 0.2% used, 499,000 tokens remaining"]),
    (900, True, ["[harness] context: 100% used, 0 tokens remaining"]),
    (None, True, []), (0, True, []), (4000, False, []),
])
def test_only_capacity_reaches_the_next_model_request(tmp_path, window, enabled, expected):
    srv = FakeResponses([[call("bash", 1, command="true")], [say("ok")]])
    try:
        h = make_session(tmp_path, srv.url, context_window=window, status_line=enabled)
        assert load_runtime(h).Agent(h).run() == 0
    finally:
        srv.close()
    assert developer_texts(srv.requests[1]["input"]) == expected
    assert all("$" not in note and "elapsed" not in note for note in developer_texts(transcript(h)))
    assert "total in 1,000 (cached 900)" in (h / "log/harness.log").read_text()


def test_resume_drops_old_meter_from_request_without_editing_old_entries(tmp_path):
    old_note = ("[harness] turn 2 | context 8,000 / 16,000 tokens | total in 12,345 "
                "(cached 6,789) out 120 | $32.12 | 6.7 min elapsed")
    old_rule = ("After each turn the framework appends one line with the turn number, the current context size, "
                "tokens and cost so far, and elapsed time.")
    srv = FakeResponses([[say("done")]])
    try:
        h = make_session(tmp_path, srv.url, context_window=16000)
        (h / "prompt.md").write_text(old_rule + " Keep my custom rule.")
        mod = load_runtime(h)
        a = mod.Agent(h)
        a.start()
        a.items = [a.provider.user([{"type": "input_text", "text": "original question"}]), a.provider.note(old_note)]
        a.save_transcript()
        a.save_meta()
        resumed = mod.Agent(h)
        resumed.start()
        assert resumed.submit("continue")[0] == "replied"
    finally:
        srv.close()
    sent = srv.requests[0]
    assert old_note not in json.dumps(sent) and "cost so far" not in sent["instructions"]
    assert "Keep my custom rule." in sent["instructions"]
    assert (h / "prompt.md").read_text().startswith(old_rule)
    assert transcript(h)[:2] == a.items


@pytest.mark.parametrize("target", [providers.RESPONSES, providers.CHAT, providers.ANTHROPIC, providers.COPILOT])
def test_provider_switch_preserves_neighboring_notes_and_quoted_cost_examples(target):
    meter = ("[harness] turn 8 | context 18,000 / 30,000 tokens | total in 24,000 "
             "(cached 13,000) out 3,210 | $5.40 | 4.5 min elapsed")
    note = "[harness] the user interrupted your previous turn."
    original = [{"role": "system", "content": note + "\n" + meter}]
    converted = providers.convert(original, providers.ANTHROPIC, target)
    expected = providers.convert([{"role": "system", "content": note}], providers.ANTHROPIC, target)
    assert providers.model_items(converted) == expected
    assert meter in json.dumps(converted)
    examples = [{"role": "user", "content": "Please explain:\n" + meter},
                {"role": "assistant", "content": meter}, {"role": "tool", "content": meter},
                {"role": "developer", "content": [{"type": "input_text", "text": "The order costs $5.40."}]}]
    assert providers.model_items(examples) == examples


def test_new_sessions_take_the_window_from_the_cache_then_the_table(tmp_path, monkeypatch):
    d = session.create(tmp_path, interactive=True, overrides={"model": "gpt-6-astra"})
    assert json.loads((d / "config.json").read_text())["context_window"] == 272000
    fake = FakeAuth()
    try:
        session.refresh_models("t", fake.url + "/v1")           # the fake lists gpt-6.1-sol without a window
    finally:
        fake.close()
    cache = json.loads((session.auth.home() / "models.json").read_text())
    assert "gpt-6.1-sol" in cache["models"] and cache["fetched"] > 0
    cache["models"]["gpt-6.1-sol"]["context_window"] = 123456
    (session.auth.home() / "models.json").write_text(json.dumps(cache))
    d2 = session.create(tmp_path, interactive=True, overrides={"model": "gpt-6.1-sol"})
    assert json.loads((d2 / "config.json").read_text())["context_window"] == 123456
    assert session.context_window("unknown-model") is None


def test_an_overflow_ends_the_turn_as_context_full(tmp_path):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_POST(self):
            self.rfile.read(int(self.headers["Content-Length"]))
            send_json(self, 400, {"error": {"code": "context_length_exceeded", "type": "invalid_request_error",
                                            "message": "Your input exceeds the context window of this model."}})

    server, url = serve(Handler)
    try:
        h = make_session(tmp_path, url, context_window=272000)
        agent = load_runtime(h).Agent(h)
        agent.start()
        status, summary = agent.submit("hello")
    finally:
        server.shutdown()
        server.server_close()
    assert status == "context_full" and "272,000" in summary


FM_OVERFLOW = {"error": {"message": "The session's transcript exceeded the model's context size.",
                         "type": "server_error", "code": "500"}}


@pytest.mark.parametrize("stream", [True, False])
def test_apple_fm_overflow_is_context_full_and_not_retried(tmp_path, stream):
    # `fm serve` reports overflow as a server error: in-stream after HTTP 200, or HTTP 500 without streaming.
    # Each retry would resend the whole conversation against Apple's daily PCC quota.
    posts = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_POST(self):
            posts.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            if not stream:
                return send_json(self, 500, FM_OVERFLOW)
            data = (b'data: {"choices":[{"index":0,"delta":{"role":"assistant"}}]}\n\n'
                    b"event: error\ndata: " + json.dumps(FM_OVERFLOW).encode() + b"\n\n")
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    server, url = serve(Handler)
    try:
        h = make_session(tmp_path, url, provider="openai-chat", model="pcc", auth="none", stream=stream,
                         context_window=32768)
        agent = load_runtime(h).Agent(h)
        agent.start()
        status, summary = agent.submit("hello")
    finally:
        server.shutdown()
        server.server_close()
    assert status == "context_full" and "32,768" in summary
    assert len(posts) == 1


def test_status_bar_shows_used_over_window(tmp_path):
    h = make_session(tmp_path, "http://127.0.0.1:1", context_window=500000, model="gpt-6.1-sol")
    agent = load_runtime(h).Agent(h)
    agent.start()
    agent.meta["last_context_tokens"] = 450000
    assert "context 450.0K/500.0K (90%)" in terminal_render.status_text(agent)


def test_every_current_claude_model_through_a_gateway_has_its_window():
    # a model without a window has no context meter, and the model is never told how full its context is
    for name in ("claude-sonnet-4-6", "claude-opus-4-7", "claude-opus-4-6", "claude-opus-4-8", "claude-haiku-5-5"):
        assert session.context_window(f"gw-anthropic-{name}") == 1000000, name
    assert session.context_window("gw-anthropic-claude-haiku-4-5") == 200000


def test_every_claude_or_gpt_model_with_a_window_has_a_price():
    # The two tables are kept by hand; a model in one and not the other showed no cost (sonnet-4-6 did)
    from freehand.runtime import agent
    missing = [m for m in session.CONTEXT_WINDOWS if m.startswith(("claude-", "gpt-")) and m not in agent.PRICING]
    assert not missing, missing
