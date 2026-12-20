import importlib.util
import json
from pathlib import Path
import secrets
from types import SimpleNamespace

import pytest


ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("mac_safari", ROOT / "native/macos/safari.py")
safari = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(safari)


def test_only_the_spawned_local_server_is_opened(tmp_path):
    key = secrets.token_urlsafe(24)
    state = {"url": f"http://127.0.0.1:3535/?token={key}", "token": key, "pid": 111}
    child = SimpleNamespace(pid=111, poll=lambda: None)
    assert safari.url(tmp_path, child) is None
    for change in ({"pid": 222}, {"url": "http://example.com/"}, {"url": state["url"] + "&extra=1"},
                   {"token": ""}, {"url": state["url"].replace("3535", "65536")}, {}):
        (tmp_path / "web.json").write_text(json.dumps(state | change))
        if change:
            assert safari.url(tmp_path, child) is None
        else:
            assert safari.url(tmp_path, child) == state["url"]
    child.poll = lambda: 0
    assert safari.url(tmp_path, child) is None


def driver(browser="Safari", version="26.1", problem=None):
    calls = []
    entry = ""
    ready = False

    def request(method, path, data=None):
        nonlocal entry, ready
        calls.append((method, path))
        if path == "/session":
            assert data["capabilities"]["alwaysMatch"]["browserName"] == "safari"
            return {"sessionId": "test", "capabilities": {"browserName": browser, "browserVersion": version}}
        assert path.startswith("/session/test")
        op = path.removeprefix("/session/test")
        if op == "/url":
            assert data == {"url": "local-only"}
        elif op == "/execute/sync":
            if "setup-tile" in data["script"]:
                ready = True
                return True
            return entry
        elif op == "/element":
            assert ready and data == {"using": "css selector", "value": "#input"}
            return {"element-6066-11e4-a52e-4f735466cecf": "field"}
        elif op == "/element/field/click":
            assert data == {}
        elif op == "/element/field/value":
            assert "\n" not in data["text"] and "\r" not in data["text"]
            entry = data["text"] if problem != "typing" else ""
        elif op == "/element/field/clear":
            if problem != "clearing":
                entry = ""
        elif method != "DELETE" or op:
            raise AssertionError("Unexpected browser command")

    return request, calls


def test_launch_checks_the_actual_browser_and_types_without_sending():
    request, calls = driver()
    assert safari.exercise(request, "local-only") == {
        "browser": "Safari", "version": "26.1", "checks": ["landing", "input", "clear"]}
    assert ("POST", "/session/test/element/field/click") in calls
    assert calls[-1] == ("DELETE", "/session/test")


@pytest.mark.parametrize("options", [{"browser": "Other"}, {"version": "details"}, {"problem": "typing"},
                                     {"problem": "clearing"}])
def test_false_positives_close_the_isolated_session(options):
    request, calls = driver(**options)
    with pytest.raises(safari.Failure):
        safari.exercise(request, "local-only")
    assert calls[-1] == ("DELETE", "/session/test")


def test_do_not_print_driver_diagnostics_that_can_contain_credentials(monkeypatch, capsys):
    def broken(_):
        raise RuntimeError("sensitive value from browser")

    monkeypatch.setattr(safari, "check", broken)
    assert safari.main(Path("noic")) == 1
    out, err = capsys.readouterr()
    assert "sensitive" not in out + err and "Safari" in out + err
