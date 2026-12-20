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


@pytest.mark.parametrize("failure", ["timeout", "partial", "no-busy", "wrong-pid"])
@pytest.mark.parametrize("recovers", [True, False])
def test_a_failed_probe_is_not_evidence_that_a_busy_service_exited(tmp_path, monkeypatch, failure, recovers):
    state = {"url": "http://127.0.0.1:1/?token=t", "token": "t", "pid": 4100}
    good = {"pid": 4100, "build": "old", "version": "0.1", "busy": True}
    calls = []

    def probe(state, path, *args):
        calls.append(path)
        assert path == "/api/ping"
        if recovers and len(calls) > 1:
            return good
        if failure == "timeout":
            raise TimeoutError("local service was slow")
        if failure == "partial":
            raise http.client.IncompleteRead(b"", 12)
        if failure == "wrong-pid":
            return {**good, "pid": 5100, "busy": False}
        return {k: v for k, v in good.items() if k != "busy"}

    def no_start(*args, **kwargs):
        pytest.fail("the first service may still have a task")

    monkeypatch.setattr(daemon, "read_state", lambda: state)
    monkeypatch.setattr(daemon, "_call", probe)
    monkeypatch.setattr(daemon.subprocess, "Popen", no_start)
    if recovers:
        assert daemon.ensure(tmp_path)["stale"]
    else:
        with pytest.raises(RuntimeError, match="confirm") as error:
            daemon.ensure(tmp_path)
        assert state["url"] not in str(error.value)
    assert calls == ["/api/ping", "/api/ping"]


def test_a_dead_background_service_can_be_replaced(tmp_path, monkeypatch):
    state = {"url": "http://127.0.0.1:1/?token=t", "token": "t", "pid": 5000}
    healthy = {"pid": 5100, "build": "latest", "busy": False}
    monkeypatch.setenv("NOIC_WEB_BUILD", "latest")

    def probe(state, path):
        if state["pid"] == 5000:
            raise ConnectionRefusedError()
        return healthy

    monkeypatch.setattr(daemon, "read_state", lambda: state.copy())
    monkeypatch.setattr(daemon, "_call", probe)
    monkeypatch.setattr(daemon.subprocess, "Popen", lambda *a, **k: state.update(healthy))
    assert not daemon.ensure(tmp_path)["reused"]


def test_an_unresponsive_launcher_cannot_block_a_second_window_forever(tmp_path, isolated_home, monkeypatch):
    """Hold the real lock past a short deadline. Neither attempt may disturb an existing server."""
    from concurrent.futures import ThreadPoolExecutor
    fcntl = pytest.importorskip("fcntl")
    isolated_home.mkdir(exist_ok=True)
    lock = isolated_home / "web-start.lock"
    marker = isolated_home / "web.json"
    marker.write_bytes(b"existing")
    started = []
    monkeypatch.setattr(daemon, "START_TIMEOUT_S", 0.08)
    monkeypatch.setattr(daemon, "_ensure", lambda path: started.append(path) or {"ok": True})
    with ThreadPoolExecutor(max_workers=1) as pool:
        with lock.open("a+b") as held:
            fcntl.flock(held, fcntl.LOCK_EX)
            launch = pool.submit(daemon.ensure, tmp_path)
            with pytest.raises(RuntimeError, match="another launcher"):
                launch.result(timeout=2)
        assert not started and marker.read_bytes() == b"existing"
        assert daemon.ensure(tmp_path) == {"ok": True}
        assert started == [tmp_path]


def test_startup_does_not_follow_a_substituted_lock(tmp_path, isolated_home, monkeypatch):
    isolated_home.mkdir(exist_ok=True)
    other = tmp_path / "not-created"
    (isolated_home / "web-start.lock").symlink_to(other)
    started = []
    monkeypatch.setattr(daemon, "_ensure", lambda path: started.append(path))
    with pytest.raises(RuntimeError, match="local service lock"):
        daemon.ensure(tmp_path)
    assert not other.exists() and not started


def test_launcher_rechecks_the_lock_after_contention(tmp_path, isolated_home, monkeypatch):
    fcntl = pytest.importorskip("fcntl")
    isolated_home.mkdir(exist_ok=True)
    lock = isolated_home / "web-start.lock"
    started = []
    monkeypatch.setattr(daemon, "_ensure", lambda path: started.append(path))
    flock = fcntl.flock

    def switch(fd, flags):
        flock(fd, flags)
        lock.rename(isolated_home / "retired.lock")
        lock.touch()

    monkeypatch.setattr(fcntl, "flock", switch)
    with pytest.raises(RuntimeError, match="lock changed"):
        daemon.ensure(tmp_path)
    assert not started
