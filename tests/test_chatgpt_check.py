"""The connection check is an explicit, local-only test here. No test contacts a provider."""
import io
import json
from types import SimpleNamespace
import threading
import urllib.error

import pytest

from freehand import chatgpt_check, session
from freehand.runtime import auth, providers
import test_workbench as wb

client = wb.client
ROUTE = "/api/login/check"
QUESTION = "请只回复 OK。"


def answered(text="OK", *, status="completed", role="assistant"):
    message = {"type": "message", "role": role, "content": [{"type": "output_text", "text": text}]}
    response = {"type": "response.completed", "response": {"status": status, "output": [message]}}
    return io.BytesIO(("event: response.completed\ndata: " + json.dumps(response) + "\n\n").encode())


@pytest.fixture
def account(monkeypatch):
    state = SimpleNamespace(active="local-user", calls=[], refreshes=0, response=answered)
    monkeypatch.setattr(auth.Store, "has_login", lambda self: bool(state.active))
    monkeypatch.setattr(auth.Store, "load", lambda self: {"active": state.active, "accounts": {}})

    def authorize(self):
        state.refreshes += 1
        return str(id(state))

    def handle(req, *, timeout):
        state.calls.append((req, timeout))
        return state.response()

    monkeypatch.setattr(auth.Store, "access_token", authorize)
    monkeypatch.setattr(chatgpt_check, "open_response", handle)
    session.save_setting("auth", "chatgpt")
    session.save_setting("model", "gpt-sample")
    return state


def offer(client):
    return client.request("/api/state?no_project=1")[1]["chatgpt_check"]


def test_only_an_explicit_confirmed_post_can_send_the_short_check(client, account):
    session.save_setting("request_extra", {"metadata": {"private": True}})
    (client.hub.cwd / "AGENTS.md").write_text("private workspace instructions")
    initial = client.request("/api/state")[1]
    proposal = offer(client)
    assert proposal == initial["chatgpt_check"]
    assert proposal["question"] == QUESTION and proposal["model"] == "gpt-sample"
    assert "local-user" not in str(proposal)
    assert client.request(ROUTE)[0] == 404
    assert client.request(ROUTE, proposal, token=False)[0] == 403
    assert client.request(ROUTE, {**proposal, "question": "Anything else"})[1]["status"] == "changed"
    assert client.request(ROUTE, {**proposal, "input": "Anything else"})[1]["status"] == "changed"
    assert not account.calls and not account.refreshes

    http_status, result = client.request(ROUTE, proposal)
    assert http_status == 200 and result["status"] == "ok" and result["elapsed_ms"] >= 0
    assert set(result) == {"status", "elapsed_ms"}
    assert len(account.calls) == account.refreshes == 1
    req, timeout = account.calls[0]
    assert req.full_url == "https://api.openai.com/v1/responses" and req.get_method() == "POST"
    assert 0 < timeout <= 30
    assert json.loads(req.data) == {"model": "gpt-sample", "stream": True, "input": QUESTION, "store": False}
    assert client.request("/api/state")[1]["sessions"] == initial["sessions"]
    assert client.request(ROUTE, proposal)[1]["status"] == "cooldown"
    assert len(account.calls) == 1


@pytest.mark.parametrize("change", ["gateway", "api_key", "none", "custom_base", "log_out", "auth_origin", "custom"])
def test_unavailable_signin_is_local_and_never_falls_back_to_an_api_key(client, account, monkeypatch, change):
    proposal = offer(client)
    if change == "auth_origin":
        monkeypatch.setenv("NOIC_AUTH_BASE", "https://other.example")
    elif change == "log_out":
        account.active = ""
    elif change == "custom_base":
        session.save_setting("api_base", "https://api.openai.com.example/v1")
    elif change == "custom":
        session.save_setting("api_key_env", "PRIVATE_SERVICE")
    elif change == "gateway":
        session.save_setting("gateway", {"api_base": "https://other.example/v1"})
    else:
        session.save_setting("auth", change)
    assert offer(client) is None
    assert client.request(ROUTE, proposal)[1]["status"] == "unavailable"
    assert not account.calls and not account.refreshes


def test_service_or_account_change_invalidates_a_pending_check(client, account):
    proposal = offer(client)
    account.active = "another"
    assert client.request(ROUTE, proposal)[1]["status"] == "changed"
    current = offer(client)
    assert current != proposal
    session.save_setting("model", "gpt-different")
    assert client.request(ROUTE, current)[1]["status"] == "changed"
    assert not account.calls and not account.refreshes


@pytest.mark.parametrize("error, expected", [
    (urllib.error.HTTPError("https://fixture.invalid", 401, "private", {}, None), "unauthorized"),
    (urllib.error.HTTPError("https://fixture.invalid", 403, "private", {}, None), "forbidden"),
    (urllib.error.HTTPError("https://fixture.invalid", 404, "private", {}, None), "model"),
    (urllib.error.HTTPError("https://fixture.invalid", 429, "private", {}, None), "limit"),
    (urllib.error.HTTPError("https://fixture.invalid", 503, "private", {}, None), "service"),
    (urllib.error.URLError(TimeoutError("private")), "timeout"),
    (ConnectionError("private"), "network"),
    (auth.NeedLogin("private"), "unauthorized"),
    (auth.AuthError("private"), "refresh"),
    (providers.StreamFailure("rate_limit_exceeded", "private"), "limit"),
    (RuntimeError("private"), "unknown"),
])
def test_check_errors_are_categorized_without_echoing_response_data(client, account, error, expected):
    def fail():
        raise error

    account.response = fail
    result = client.request(ROUTE, offer(client))[1]
    assert result == {"status": expected}
    assert len(account.calls) == 1


@pytest.mark.parametrize("reply", [
    lambda: answered(""),
    lambda: answered("private"),
    lambda: answered(role="user"),
    lambda: answered(status="incomplete"),
    lambda: io.BytesIO(b"data: [DONE]\n\n"),
])
def test_a_successful_http_status_is_not_a_verified_reply(client, account, reply):
    account.response = reply
    assert client.request(ROUTE, offer(client))[1] == {"status": "unexpected"}


def test_a_second_window_cannot_send_the_same_question_concurrently(client, account):
    start, finish = threading.Event(), threading.Event()
    result = []

    def pause():
        start.set()
        assert finish.wait(8)
        return answered()

    account.response = pause
    proposal = offer(client)
    thread = threading.Thread(target=lambda: result.append(client.request(ROUTE, proposal)))
    thread.start()
    try:
        assert start.wait(5)
        assert client.hub.busy()
        assert client.request(ROUTE, proposal)[1] == {"status": "busy"}
        assert offer(client) == proposal and len(account.calls) == 1
        account.active = "different"
    finally:
        finish.set()
        thread.join(8)
    assert result == [(200, {"status": "changed"})]


def test_refresh_must_still_belong_to_the_confirmed_account(client, account, monkeypatch):
    proposal = offer(client)

    def switch(self):
        account.active = "different"
        return str(id(account))

    monkeypatch.setattr(auth.Store, "access_token", switch)
    assert client.request(ROUTE, proposal)[1] == {"status": "changed"}
    assert not account.calls


def test_redirects_are_never_followed_or_kept_open(client, account):
    body = io.BytesIO()
    redirect = chatgpt_check._NoRedirect()
    assert redirect.redirect_request(None, None, 302, "", {}, "https://elsewhere.invalid") is None

    def redirected():
        raise urllib.error.HTTPError("https://fixture.invalid", 302, "private", {}, body)

    account.response = redirected
    assert client.request(ROUTE, offer(client))[1] == {"status": "service"}
    assert body.closed and len(account.calls) == 1


def test_limit_and_end_of_response_are_enforced_without_retry(client, account):
    account.response = lambda: io.BytesIO(b":" + b"a" * (1024 * 1024) + b"\n\n" + answered().read())
    assert client.request(ROUTE, offer(client))[1] == {"status": "unexpected"}
    assert len(account.calls) == 1


def test_expired_check_will_not_accept_a_late_reply(client, account, monkeypatch):
    monkeypatch.setattr(chatgpt_check, "TIMEOUT", -1)
    assert client.request(ROUTE, offer(client))[1] == {"status": "timeout"}
    assert len(account.calls) == 1


def test_model_check_does_not_read_a_login_for_an_unconfigured_account(client, account, monkeypatch):
    account.active = ""

    def never(*args):
        raise AssertionError("Unavailable on this connection")

    monkeypatch.setattr(client.hub.chatgpt_check, "offer", never)
    assert offer(client) is None


def test_a_slow_unterminated_event_obeys_the_deadline_between_socket_reads(monkeypatch):
    class Drip(io.RawIOBase):
        reads = 0

        def readable(self):
            return True

        def readinto(self, b):
            self.reads += 1
            if self.reads > 20:
                return 0
            b[0] = 32
            return 1

    raw = Drip()
    monkeypatch.setattr(chatgpt_check, "time", SimpleNamespace(monotonic=lambda: raw.reads))
    with io.BufferedReader(raw) as stream, pytest.raises(TimeoutError):
        list(chatgpt_check._lines(stream, 3.5))
    assert raw.reads == 4


@pytest.mark.parametrize("size", [1, 2, 3, 7, 43, 1024])
def test_read_events_across_utf8_line_and_record_boundaries(size):
    class Fragments(io.BytesIO):
        def read1(self, limit):
            return super().read1(min(limit, size))

    content = ": 检查\r\nevent: test\ndata: 第一行\ndata: 第二行\n\ndata: 尾行".encode()
    with Fragments(content) as stream:
        assert list(chatgpt_check._lines(stream, float("inf"))) == content.splitlines(keepends=True)


def test_do_not_parse_a_line_truncated_at_the_response_size_limit(client, account):
    answer = answered().read().rstrip(b"\n")
    padding = b":" + b"x" * (1024 * 1024 - len(answer) - 2) + b"\n"
    account.response = lambda: io.BytesIO(padding + answer + b" invalid\n\n")
    assert client.request(ROUTE, offer(client))[1] == {"status": "unexpected"}
    assert len(account.calls) == 1
