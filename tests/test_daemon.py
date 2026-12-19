"""The desktop app's background server: reused while it runs, replaced when idle and out of date, ended when idle."""
from __future__ import annotations

import http.client
import json
import os
import time
import urllib.error

import pytest

from freehand import daemon


def stop(state):
    try:
        os.kill(state["pid"], 15)
    except (ProcessLookupError, TypeError, KeyError):
        pass


@pytest.mark.parametrize("truncated_shutdown", [False, True])
def test_a_background_server_is_started_reused_and_replaced_by_a_newer_build(
    tmp_path, monkeypatch, truncated_shutdown
):
    original_call = daemon._call

    def call(state, path, *args, **kwargs):
        result = original_call(state, path, *args, **kwargs)
        if path == "/api/shutdown" and truncated_shutdown:
            raise http.client.IncompleteRead(b"", 12)
        return result

    monkeypatch.setattr(daemon, "_call", call)
    monkeypatch.setenv("NOIC_WEB_BUILD", "build-a")
    first = daemon.ensure(tmp_path)
    state = daemon.read_state()
    try:
        assert first["reused"] is False and state["build"] == "build-a"
        assert oct(daemon.state_path().stat().st_mode)[-3:] == "600"           # it holds the token
        assert daemon.ensure(tmp_path) == {**first, "reused": True}             # the app opened again: same server
        assert daemon.ping(state)["busy"] is False
        monkeypatch.setenv("NOIC_WEB_BUILD", "build-b")                     # an update, while it is idle
        second = daemon.ensure(tmp_path)
        assert second["reused"] is False and second["url"] != first["url"]
        assert daemon.ping(state) is None and daemon.read_state()["build"] == "build-b"
    finally:
        stop(daemon.read_state() or {})


def test_an_out_of_date_server_that_is_working_is_kept(monkeypatch):
    state = {"url": "http://127.0.0.1:1/?token=t", "token": "t"}
    monkeypatch.setattr(daemon, "read_state", lambda: state)
    monkeypatch.setattr(daemon, "ping", lambda s: {"build": "old", "busy": True, "version": "0.1"})
    monkeypatch.setattr(daemon, "_call", lambda *a, **k: (_ for _ in ()).throw(AssertionError("asked to stop")))
    assert daemon.ensure(__import__("pathlib").Path(".")) == {"url": state["url"], "version": "0.1", "reused": True,
                                                              "stale": True}


def test_an_idle_background_server_ends_and_says_so(tmp_path, monkeypatch):
    monkeypatch.setenv("NOIC_WEB_IDLE_S", "1")
    daemon.ensure(tmp_path)
    state = daemon.read_state()
    end = time.time() + 10
    while time.time() < end and daemon.read_state() is not None:
        time.sleep(0.2)
    assert daemon.read_state() is None and daemon.ping(state) is None
    assert json.loads(json.dumps(state))["pid"]


def test_ping_treats_an_incomplete_response_as_unavailable(monkeypatch):
    def incomplete(*args, **kwargs):
        raise http.client.IncompleteRead(b"", 12)

    monkeypatch.setattr(daemon, "_call", incomplete)
    assert daemon.ping({}) is None


@pytest.mark.parametrize("status", [409, 403, 500])
def test_a_refused_shutdown_never_starts_a_second_server(tmp_path, monkeypatch, status):
    state = {"url": "http://127.0.0.1:1/?token=t", "token": "t"}
    monkeypatch.setattr(daemon, "read_state", lambda: state)
    monkeypatch.setattr(daemon, "ping", lambda s: {"build": "old", "busy": False, "version": "0.1"})

    def refuse(state, path, body):
        assert path == "/api/shutdown"
        raise urllib.error.HTTPError(state["url"], status, "Refused", {}, None)

    def no_start(*args, **kwargs):
        pytest.fail("must not start a second server when the old one refused to stop")

    monkeypatch.setattr(daemon, "_call", refuse)
    monkeypatch.setattr(daemon.subprocess, "Popen", no_start)
    if status == 409:
        assert daemon.ensure(tmp_path) == {"url": state["url"], "version": "0.1", "reused": True, "stale": True}
    else:
        with pytest.raises(urllib.error.HTTPError) as error:
            daemon.ensure(tmp_path)
        assert error.value.code == status


def test_simultaneous_launches_share_the_first_service(tmp_path, monkeypatch):
    import threading
    from concurrent.futures import ThreadPoolExecutor

    state = {}
    launched = []
    duplicate = threading.Event()
    ready = threading.Barrier(5)
    monkeypatch.setenv("NOIC_WEB_BUILD", "same-build")
    monkeypatch.setattr(daemon, "read_state", lambda: state.copy() or None)
    monkeypatch.setattr(daemon, "ping", lambda _: {"build": "same-build", "busy": False})

    def delayed_launch(*args, **kwargs):
        launched.append(True)
        if len(launched) > 1:
            duplicate.set()
        duplicate.wait(0.25)
        state.update(build="same-build", url="local")

    def launch(_):
        ready.wait(5)
        return daemon.ensure(tmp_path)["reused"]

    monkeypatch.setattr(daemon.subprocess, "Popen", delayed_launch)
    with ThreadPoolExecutor(max_workers=5) as pool:
        results = list(pool.map(launch, range(5)))
    assert len(launched) == 1
    assert results.count(False) == 1


def test_stop_timeout_does_not_leave_two_live_servers(tmp_path, monkeypatch):
    from types import SimpleNamespace

    def no_start(*args, **kwargs):
        pytest.fail("started a second service while the first was still responding")

    clock = iter(range(100))
    monkeypatch.setattr(daemon, "time", SimpleNamespace(time=clock.__next__, monotonic=clock.__next__,
                                                        sleep=lambda _: None))
    monkeypatch.setattr(daemon, "read_state", lambda: {"url": "local"})
    monkeypatch.setattr(daemon, "ping", lambda _: {"build": "old", "busy": False})
    monkeypatch.setattr(daemon, "_call", lambda *_: {"ok": True})
    monkeypatch.setattr(daemon.subprocess, "Popen", no_start)
    with pytest.raises(RuntimeError, match="still running"):
        daemon.ensure(tmp_path)


def test_background_control_uses_only_the_original_loopback_service(tmp_path, monkeypatch):
    import urllib.request

    from freehand import server
    from test_server import Client

    paths = []

    def redirect(handler):
        paths.append(handler.path)
        if handler.path == "/api/ping":
            handler.send_response(302)
            handler.send_header("Location", "/another-route")
            handler.send_header("Content-Length", "0")
            handler.end_headers()
        else:
            handler.json({"unexpected": True})

    client = Client(tmp_path)
    try:
        state = {"url": server.address(client.httpd, client.hub), "token": client.hub.token}
        monkeypatch.setattr(server.Handler, "do_GET", redirect)
        result = daemon.ping(state)
        assert result is None
        assert paths == ["/api/ping"]
        paths.clear()
        result = daemon.ping({**state, "url": state["url"].replace("127.0.0.1", "localhost")})
        assert result is None
        assert not paths
        monkeypatch.setattr(urllib.request, "getproxies", lambda: {"http": client.base})
        monkeypatch.setattr(urllib.request, "proxy_bypass", lambda _: False)
        monkeypatch.setattr(urllib.request, "_opener", None)
        result = daemon.ping(state)
        assert result is None
        assert paths == ["/api/ping"]
    finally:
        client.close()


def test_launcher_exit_is_reported_without_copying_the_daemon_log(tmp_path, monkeypatch):
    from types import SimpleNamespace

    def failed(*args, **kwargs):
        kwargs["stdout"].write(b"private workspace information\n")
        return SimpleNamespace(poll=lambda: 7)

    monkeypatch.setattr(daemon, "START_TIMEOUT_S", 0.5)
    monkeypatch.setattr(daemon.subprocess, "Popen", failed)
    with pytest.raises(RuntimeError) as info:
        daemon.ensure(tmp_path)
    assert "private workspace information" not in str(info.value)
    assert "exited" in str(info.value) and "7" in str(info.value)
