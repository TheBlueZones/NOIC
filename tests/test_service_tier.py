"""Explicit Responses tiers survive configuration and both transports without changing authentication or effort."""
from __future__ import annotations

import json
from http.server import BaseHTTPRequestHandler

import pytest

from fake_ws import FakeResponsesWS
from fakes import FakeResponses, load_runtime, make_session, meta, say, send_json
from freehand import session
from freehand.runtime import providers
from test_connections import add, post, state
from test_provider_conformance import _dummy_agent
from test_runtime import serve
import test_workbench as wb

client = wb.client


@pytest.mark.parametrize("plan", [False, True])
@pytest.mark.parametrize("tier", [None, "auto", "default", "priority", "flex", "fast", "scale",
                                 "ultrafast", "future-tier"])
def test_responses_tier_is_explicit_and_independent(plan, tier):
    agent = _dummy_agent("custom-model", effort="high")
    agent.cfg.update(stream=False, max_output_tokens=123, request_extra={"service_tier": "ignored"})
    original = providers.Responses().body(agent, plan)
    assert "service_tier" not in original
    agent.cfg["service_tier"] = tier
    body = providers.Responses().body(agent, plan)
    assert body == (original if tier is None else {**original, "service_tier": tier})
    assert body["model"] == "custom-model" and body["reasoning"] == {"effort": "high"}
    assert body["store"] is False and body["stream"] is plan
    assert ("max_output_tokens" in body) is not plan


def test_other_providers_do_not_take_the_responses_tier():
    agent = _dummy_agent("claude-opus-5-5")
    chat, anthropic = providers.Chat().body(agent), providers.Anthropic().params(agent)
    agent.cfg["service_tier"] = "priority"
    assert providers.Chat().body(agent) == chat
    assert providers.Anthropic().params(agent) == anthropic


@pytest.mark.parametrize("auth", ["api_key", "chatgpt"])
@pytest.mark.parametrize("transport", ["http", "websocket", "fallback"])
@pytest.mark.parametrize("tier", [None, "priority"])
def test_tier_reaches_the_wire_with_either_credential(tmp_path, monkeypatch, auth, transport, tier):
    if transport == "http":
        srv = FakeResponses([[say("ok")]])
    else:
        srv = FakeResponsesWS([[say("ok")]], refuse=404 if transport == "fallback" else None)
    try:
        h = make_session(tmp_path, srv.url, auth=auth, service_tier=tier, reasoning_effort="high",
                         stream=False, mid_turn_steering=transport != "http", max_output_tokens=123,
                         api_key_env="OPENAI_API_KEY")
        mod = load_runtime(h)
        monkeypatch.setenv("OPENAI_API_KEY", "fixture-api-key")
        monkeypatch.setattr(mod._auth.Store, "access_token", lambda self, force=False: "fixture-plan-token")
        agent = mod.Agent(h)
        agent.start()
        agent.steerable = transport != "http"
        assert agent.submit("hello") == ("replied", "ok")
    finally:
        srv.close()
    requests = srv.requests if transport == "http" else srv.http if transport == "fallback" else srv.creates
    assert len(requests) == 1
    body = requests[0]
    assert ("service_tier" in body) is (tier is not None)
    if tier is not None:
        assert body["service_tier"] == tier
    assert body["reasoning"] == {"effort": "high"} and body["model"] == "fake"
    assert ("max_output_tokens" in body) is (auth == "api_key")
    assert body["store"] is False and agent.meta["auth"] == auth
    if transport != "websocket":
        assert body["stream"] is (auth == "chatgpt")
    else:
        assert "stream" not in body


@pytest.mark.parametrize("auth", ["api_key", "chatgpt"])
def test_rejected_tier_does_not_retry_downgrade_or_switch_credentials(tmp_path, monkeypatch, auth):
    requests, headers = [], []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            requests.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            headers.append(self.headers["Authorization"])
            send_json(self, 400, {"error": {"type": "invalid_request_error", "param": "service_tier",
                                           "message": "service_tier priority is not supported"}})

    srv, url = serve(Handler)
    try:
        h = make_session(tmp_path, url, auth=auth, service_tier="priority", api_key_env="OPENAI_API_KEY")
        mod = load_runtime(h)
        monkeypatch.setenv("OPENAI_API_KEY", "fixture-api-key")
        monkeypatch.setattr(mod._auth.Store, "access_token", lambda self, force=False: "fixture-plan-token")
        assert mod.Agent(h).run() != 0
    finally:
        srv.shutdown()
        srv.server_close()
    assert len(requests) == 1 and requests[0]["service_tier"] == "priority"
    assert headers == ["Bearer " + ("fixture-plan-token" if auth == "chatgpt" else "fixture-api-key")]
    assert json.loads((h / "config.json").read_text())["service_tier"] == "priority"
    assert "service_tier priority is not supported" in meta(h)["finish_summary"]


@pytest.mark.parametrize("default", [None, "priority"])
def test_tier_model_overrides_restore_connection_default(client, default):
    cfg = {"provider": "openai-responses", "model": "custom-a", "service_tier": default,
           "model_options": {"custom-a": {"service_tier": "default"}, "custom-b": {"service_tier": "flex"},
                             "custom-c": {"service_tier": None}}}
    add(client, config=cfg, default=True)
    c = client.hub.controller(wb.create(client))
    assert c.agent.cfg["service_tier"] == "default"
    for model, tier in [("custom-b", "flex"), ("other", default), ("custom-c", default), ("custom-a", "default")]:
        c.configure("model", model)
        assert c.agent.cfg["service_tier"] == tier
    assert c.agent.cfg["model_defaults"]["service_tier"] == default


def test_tier_profiles_and_advanced_clear_do_not_change_existing_session(client):
    cfg = {"provider": "openai-responses", "model": "custom", "service_tier": "priority"}
    a = add(client, "A", cfg, default=True)
    c = client.hub.controller(wb.create(client))
    before = dict(c.agent.cfg)
    b = add(client, "B", {"provider": "openai-responses", "model": "custom"})
    for cid, tier in [(b, None), (a, "priority"), (b, None), (a, "priority")]:
        assert post(client, operation="activate", id=cid)[0] == 200
        assert session.new_config(client.hub.cwd, interactive=True).get("service_tier") == tier
    assert wb.get(client, "advanced")[1]["values"]["service_tier"] == "priority"
    assert wb.post(client, "advanced", values={"service_tier": None})[0] == 200
    assert "service_tier" not in session.read_settings()
    assert "service_tier" not in next(p for p in state(client)["items"] if p["id"] == a)["config"]
    assert c.agent.cfg == before
    for provider in ("anthropic", "openai-chat"):
        session.save_setting("service_tier", "priority")
        assert "service_tier" not in session.new_config(client.hub.cwd, interactive=True,
                                                       overrides={"provider": provider})


@pytest.mark.parametrize("tier", [True, 123, [], {}, "", " priority", "priority\n", "a" * 101])
@pytest.mark.parametrize("override", [False, True])
def test_invalid_tiers_fail_before_saving(client, tier, override):
    setting = {"service_tier": tier}
    values = {"model_options": {"custom": setting}} if override else setting
    before = session.read_settings()
    assert wb.post(client, "advanced", values={"model": "not-saved", **values})[0] == 400
    assert post(client, name="Not saved", config={"provider": "openai-responses", **values})[0] == 400
    assert session.read_settings() == before


def test_future_tier_name_is_not_rewritten(client):
    assert wb.post(client, "advanced", values={"service_tier": "future-tier"})[0] == 200
    assert session.new_config(client.hub.cwd, interactive=False)["service_tier"] == "future-tier"


@pytest.mark.parametrize("plan", [True, False])
@pytest.mark.parametrize("tier,expected", [(None, "priority"), ("auto", "priority"), ("default", "priority"),
                                            ("flex", "flex"), ("priority", "priority")])
def test_responses_fast_is_a_local_alias_not_an_openai_model(plan, tier, expected):
    agent = _dummy_agent("gpt-6.3-astra-fast", effort="max")
    agent.cfg["service_tier"] = tier
    before = dict(agent.cfg)
    body = providers.Responses().body(agent, plan)
    assert body["model"] == "gpt-6.3-astra"
    assert body["service_tier"] == expected
    assert body["reasoning"]["effort"] == "max"
    assert agent.cfg == before


@pytest.mark.parametrize("base,model", [
    ("https://gateway.example/v1", "gpt-6.3-astra-fast"),
    ("https://api.openai.com.example/v1", "gpt-6.3-astra-fast"),
    ("https://api.openai.com/v1", "custom-fast"),
    ("https://api.openai.com/v1", "other/gpt-6.3-astra-fast"),
    ("https://api.openai.com/v1", "gpt-6.3-astra"),
])
def test_fast_does_not_rewrite_other_routes(base, model):
    body = providers.Responses().body(_dummy_agent(model, api_base=base), True)
    assert body["model"] == model and "service_tier" not in body


def test_switching_fast_alias_uses_base_metadata_without_sticky_tier(client):
    from freehand.runtime import auth

    base = "gpt-6.3-astra"
    alias = base + "-fast"
    (auth.home() / "models.json").write_text(json.dumps({
        "models": {base: {"context_window": 272000}, alias: {"context_window": 1050000}},
        "efforts": {"openai": {base: "low high max"}},
    }))
    session.save_setting("model", alias)
    session.save_setting("reasoning_effort", "max")
    controller = client.hub.controller(wb.create(client))
    for selected in [alias, base, alias]:
        if controller.agent.cfg["model"] != selected:
            controller.configure("model", selected)
        cfg = controller.agent.cfg
        assert cfg["model"] == selected and cfg["context_window"] == 272000
        assert session.model_efforts(cfg) == ["low", "high", "max"]
        request = providers.Responses().body(controller.agent, True)
        assert request["model"] == base
        assert request.get("service_tier") == ("priority" if selected == alias else None)


def test_explicit_fast_check_uses_the_same_target(monkeypatch):
    import io
    import urllib.request
    from freehand import cli

    bodies = []

    def reply(request, timeout):
        bodies.append(json.loads(request.data))
        return io.BytesIO()

    monkeypatch.setattr(urllib.request, "urlopen", reply)
    monkeypatch.setattr(cli.runtime, "read_stream", lambda _: {"output": []})
    cli.reasoning_round_trip("", "gpt-6.3-astra-fast", "https://api.openai.com/v1")
    assert bodies[0]["model"] == "gpt-6.3-astra"
    assert bodies[0]["service_tier"] == "priority"


def test_fast_alias_accounting_uses_base_openai_pricing_and_enforces_budget(tmp_path):
    from freehand.runtime import agent as runtime_agent

    direct = session.create(tmp_path, interactive=True, overrides={"model": "gpt-6-astra-fast", "max_cost_usd": 1.0})
    a = runtime_agent.Agent(direct)
    a.start()
    a.account({"usage": {"input_tokens": 100_000, "output_tokens": 10_000}})
    assert a.meta["cost_known"] is True and a.meta["cost_usd"] == pytest.approx(1.5)
    status, _ = a.run_turn(interactive=True)
    assert status == "stopped_max_cost"

    gateway = session.create(tmp_path, interactive=True,
                             overrides={"model": "gpt-6-astra-fast", "api_base": "https://gateway.example/v1"})
    g = runtime_agent.Agent(gateway)
    g.start()
    g.account({"usage": {"input_tokens": 100_000, "output_tokens": 10_000}})
    assert g.meta["cost_known"] is False and g.meta["cost_usd"] == 0.0


def test_gateway_override_keeps_own_fast_metadata_and_default_openai_efforts_resolve(tmp_path):
    from freehand.runtime import auth

    (auth.home() / "models.json").write_text(json.dumps({
        "models": {"gpt-6.3-astra": {"context_window": 272000}, "gpt-6.3-astra-fast": {"context_window": 1050000}},
        "efforts": {"openai": {"gpt-6.3-astra": "low high"}},
    }))
    gw_cfg = session.new_config(tmp_path, interactive=True,
                                overrides={"model": "gpt-6.3-astra-fast", "api_base": "https://gateway.example/v1"})
    assert gw_cfg["context_window"] == 1050000
    assert session.model_efforts({"provider": "openai-responses"}, "gpt-6.3-astra-fast") == ["low", "high"]
