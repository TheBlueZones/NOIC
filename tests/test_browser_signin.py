"""An explicit ChatGPT sign-in can outlive its window, never exposing account details while polling."""
from __future__ import annotations

import json
import threading
import time
import urllib.parse
import urllib.request

import pytest

from fakes import FakeAuth
from freehand import session
from freehand.runtime import auth, providers
from repl_driver import wait_until
from test_auth import browser
from test_server import Client


@pytest.fixture()
def local(tmp_path, monkeypatch):
    provider = FakeAuth()
    monkeypatch.setenv("NOIC_AUTH_BASE", provider.url)
    client = Client(tmp_path)
    original = auth.login
    monkeypatch.setattr(auth, "login", lambda store, **kw: original(store, port=0, timeout=5, **kw))
    try:
        yield client, provider
    finally:
        client.close()
        provider.close()


def poll(client):
    code, result = client.request("/api/login")
    assert code == 200
    assert set(result) == {"signin"}
    status = result["signin"]
    assert set(status) <= {"attempt", "phase", "error_code", "service"}
    return status


def begin(client):
    code, result = client.request("/api/login", {"service": "chatgpt"})
    assert code == 200
    assert result["signin"].get("attempt", 0) > 0
    return result["signin"]


@pytest.mark.parametrize(("options", "method"), [
    ({}, "chatgpt"),
    ({"auth": "chatgpt"}, "chatgpt"),
    ({"auth": "api_key"}, "openai"),
    ({"api_base": "http://127.0.0.1:12345/v1"}, "connection"),
    ({"api_base": "http://127.0.0.1:12345/v1", "auth": "chatgpt"}, "connection"),
    ({"api_key_env": "LOCAL_TEST_VARIABLE", "auth": "api_key"}, "connection"),
    ({"provider": providers.ANTHROPIC}, "anthropic"),
    ({"provider": providers.COPILOT}, "copilot"),
    ({"auth": "google"}, "google"),
    ({"auth": "none"}, "connection"),
])
def test_new_chat_login_hint_only_suggests_a_method_usable_by_the_current_connection(
        local, monkeypatch, options, method):
    client, _ = local
    monkeypatch.setattr(auth, "google_problem", lambda: "offline test")
    session.write_settings(options)
    status, view = client.request("/api/state?no_project=1")
    assert status == 200
    assert view["login_method"] == method
    assert not client.hub.signin


def test_start_is_explicit_duplicates_share_one_attempt_and_status_has_no_link(local):
    client, provider = local
    assert client.request("/api/login", token=False)[0] in (401, 403)
    assert poll(client)["phase"] == "idle" and not client.hub.signin
    first = begin(client)
    second = begin(client)
    assert first["attempt"] == second["attempt"]
    assert bool(first["url"]) and bool(second["url"])
    assert poll(client)["phase"] == "pending"
    client.hub.active = time.time() - 90
    assert client.hub.idle_for() == 0
    browser(provider)(first["url"])
    wait_until(lambda: poll(client)["phase"] == "done", what="the browser reply")
    assert auth.Store().has_login()
    assert not client.hub.signin.get("url")
    assert not client.request("/api/settings")[1]["signin"].get("url")
    assert client.request("/api/state?no_project=1")[1]["ready"]


def test_cancel_only_stops_the_requested_pending_browser_and_can_retry(local):
    client, provider = local
    first = begin(client)
    attempt = first["attempt"]
    assert client.request("/api/login/cancel", {"attempt": attempt}, token=False)[0] in (401, 403)
    for stale in (None, True, str(attempt), attempt + 1):
        assert client.request("/api/login/cancel", {"attempt": stale})[0] in (400, 409)
        assert poll(client)["phase"] == "pending"
    assert client.request("/api/login/cancel", {"attempt": attempt})[0] == 200
    wait_until(lambda: poll(client)["phase"] == "cancelled", what="listener shutdown")
    assert not client.hub.signin.get("url")
    assert not auth.Store().has_login()
    second = begin(client)
    assert second["attempt"] != attempt
    assert client.request("/api/login/cancel", {"attempt": attempt})[0] == 409
    assert poll(client)["phase"] == "pending"
    browser(provider)(second["url"])
    wait_until(lambda: poll(client)["phase"] == "done", what="second login")
    assert auth.Store().has_login()


def test_signin_error_never_echoes_exception_details_to_the_ui(local, monkeypatch):
    client, _ = local

    def unavailable(store, **kwargs):
        raise RuntimeError("fixture-private-details")

    monkeypatch.setattr(auth, "login", unavailable)
    response = begin(client)
    assert response["error"] and response["phase"] == "failed"
    assert "fixture-private-details" not in json.dumps(response)
    assert poll(client)["error_code"] == "sign_in_failed"
    assert "fixture-private-details" not in json.dumps(client.request("/api/settings")[1]["signin"])


def test_cancel_during_a_slow_exchange_does_not_write_the_account(local, monkeypatch):
    client, provider = local
    original = auth.post_form
    started, resume = threading.Event(), threading.Event()

    def delayed(*args, **kw):
        started.set()
        assert resume.wait(6)
        return original(*args, **kw)

    monkeypatch.setattr(auth, "post_form", delayed)
    pending = begin(client)
    browser(provider)(pending["url"])
    assert started.wait(3)
    try:
        code, result = client.request("/api/login/cancel", {"attempt": pending["attempt"]})
        assert code == 200 and result["signin"]["phase"] == "cancelling"
    finally:
        resume.set()
    wait_until(lambda: poll(client)["phase"] == "cancelled", what="cancel after token exchange")
    assert not auth.Store().has_login()


def test_callback_page_does_not_claim_completion_before_the_local_exchange(local):
    client, _ = local
    pending = begin(client)
    q = urllib.parse.parse_qs(urllib.parse.urlsplit(pending["url"]).query)
    data = urllib.parse.urlencode({"state": q["state"][0], "code": "example"})
    with urllib.request.urlopen(q["redirect_uri"][0] + "?" + data, timeout=3) as response:
        page = response.read()
        assert "no-store" in response.headers.get("Cache-Control", "")
        assert response.headers.get("Referrer-Policy") == "no-referrer"
        assert b"NOIC" in page and b"Signed in." not in page and b"Authorization received" in page
    wait_until(lambda: poll(client)["phase"] == "failed", what="incomplete registration")
    assert not auth.Store().has_login()


def test_a_pending_copilot_login_cannot_be_replaced_by_a_chatgpt_window(local):
    client, _ = local
    client.hub.signin = {"service": "copilot", "done": False}
    assert client.request("/api/login", {"service": "chatgpt"})[0] == 409
    assert poll(client)["service"] == "copilot"
    assert client.hub.signin["service"] == "copilot"


@pytest.mark.parametrize(("message", "code"), [
    ("timed out waiting for the browser sign-in", "timeout"),
    ("signed in as a different account", "different_account"),
    ("unrecognized result", "sign_in_failed"),
])
def test_familiar_failures_have_safe_codes_for_localized_clients(local, monkeypatch, message, code):
    client, _ = local

    def failed(*args, **kwargs):
        raise auth.AuthError(message + " fixture-private-details")

    monkeypatch.setattr(auth, "login", failed)
    response = begin(client)
    assert response["phase"] == "failed" and response["error_code"] == code
    assert "fixture-private-details" not in response["error"]
    assert poll(client)["error_code"] == code


def test_parallel_starts_do_not_create_additional_callbacks_or_trigger_device_login(local, monkeypatch):
    from concurrent.futures import ThreadPoolExecutor

    from freehand.runtime import copilot

    client, _ = local
    calls = []

    def wait_for_cancel(store, *, open_browser, cancel, **kwargs):
        calls.append(1)
        open_browser("https://auth.openai.com/api/accounts/authorize")
        if cancel.wait(5):
            raise auth.AuthError("cancelled")
        raise auth.AuthError("timed out")

    monkeypatch.setattr(auth, "login", wait_for_cancel)
    monkeypatch.setattr(copilot, "available", lambda: True)
    with ThreadPoolExecutor(max_workers=4) as pool:
        ids = {result["attempt"] for result in pool.map(begin, [client] * 4)}
    assert len(ids) == 1 and calls == [1]
    try:
        body = {"service": "copilot", "allow_plaintext": True}
        assert client.request("/api/login", body)[0] == 409
        assert poll(client)["service"] == "chatgpt"
    finally:
        client.request("/api/login/cancel", {"attempt": ids.pop()})
    wait_until(lambda: poll(client)["phase"] == "cancelled", what="shared attempt cancellation")
