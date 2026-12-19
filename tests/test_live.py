"""The terminal and the desktop share a real local controller, never two agent loops."""
import io
import threading

import pytest

from fakes import FakeResponses, call, say
from freehand import live, session
from repl_driver import wait_until
from test_server import Client


def test_shared_terminal_sees_both_senders_tools_and_completion(tmp_path):
    native = Client(tmp_path)
    model = FakeResponses([[call('bash', 1, command='echo one >> tally')], [say('terminal reply')],
                           [say('desktop reply')]])
    stop = threading.Event()
    try:
        session.save_setting('api_base', model.url)
        session.set_trust(tmp_path, True)
        sid = native.request('/api/sessions', {})[1]['id']
        terminal = live.Connection({'url': native.base, 'token': native.hub.token}, sid)
        out = io.StringIO()
        screen = live.Screen(out.write)
        events = []
        native.events(sid, events)
        ready = threading.Event()
        thread = threading.Thread(target=terminal.follow, args=(screen, ready, stop), daemon=True)
        thread.start()
        assert ready.wait(5)
        terminal.send('terminal message')
        wait_until(lambda: 'terminal reply' in out.getvalue() and '已完成' in out.getvalue())
        assert native.request(f'/api/sessions/{sid}/message', {'text': 'desktop message'})[0] == 200
        wait_until(lambda: out.getvalue().count('已完成') == 2)
        wait_until(lambda: sum(e['type'] == 'idle' for e in events) == 2)
        assert [e['text'] for e in events if e['type'] == 'user'] == ['terminal message', 'desktop message']
        assert [e['delta'] for e in events if e['type'] == 'text'] == ['terminal reply', 'desktop reply']
        assert (tmp_path / 'tally').read_text().splitlines() == ['one']
        assert len(model.requests) == 3
        # A reconnect outside the replay buffer returns a complete journal, including the finished tool.
        before = out.getvalue()
        screen.restore(native.request(f'/api/sessions/{sid}')[1])
        assert out.getvalue() == before
        for piece in ('terminal message', 'desktop message', 'terminal reply', 'desktop reply', 'bash'):
            assert out.getvalue().count(piece) == 1
    finally:
        stop.set()
        native.close()
        model.close()


def test_sse_reconnect_replays_missed_events_without_duplicate_or_reexecution(tmp_path):
    c = Client(tmp_path)
    try:
        sid = session.create(tmp_path, interactive=True).name
        controller = c.hub.controller(sid)
        endpoint = live.Connection({'url': c.base, 'token': c.hub.token}, sid)
        controller.emit({'type': 'text', 'delta': 'before'})
        controller.emit({'type': 'text', 'delta': 'missed'})
        with endpoint.subscribe(1) as stream:
            events = live.events(stream)
            assert next(events)['resumed']
            assert next(events)['delta'] == 'missed'
        assert controller.seq == 2 and not controller.busy
    finally:
        c.close()


def test_shared_mode_does_not_follow_remote_urls_or_render_terminal_escapes():
    with pytest.raises(ValueError):
        live.Connection({'url': 'https://example.org:1234/', 'token': ''}, 'id')
    out = io.StringIO()
    screen = live.Screen(out.write)
    screen.show({'type': 'text', 'delta': '\x1b]52;fake\x07hello'})
    assert 'hello' in out.getvalue() and '\x1b' not in out.getvalue() and '\x07' not in out.getvalue()


def test_local_cli_actions_are_not_forwarded_to_the_model():
    assert live.local_only('/login')
    assert live.local_only('/model')
    assert live.local_only('!ls -a')
    assert not live.local_only('/stop')
    assert not live.local_only('explain /model')


def test_cli_resumes_live_but_honors_explicit_local_mode(tmp_path, monkeypatch):
    from freehand import cli, daemon
    d = session.create(tmp_path, interactive=True)
    monkeypatch.setattr(cli.sys.stdin, 'isatty', lambda: True)
    monkeypatch.setattr(daemon, 'read_state', lambda: {'url': 'http://127.0.0.1:1234', 'token': ''})
    monkeypatch.setattr(daemon, 'ping', lambda _: {'busy': False})
    monkeypatch.setattr(live, 'run', lambda directory, first, state: 23 if directory == d else 42)
    monkeypatch.setattr(live.ui.Interactive, 'run', lambda self: 25)
    assert cli.main(['--resume', d.name]) == 23
    assert cli.main(['--local', '--resume', d.name]) == 25
    assert cli.main(['--live', '--resume', 'missing-session']) == 2
    with pytest.raises(SystemExit):
        cli.main(['--live', '-p', 'no'])


def test_live_deduplicates_events_journaled_between_hello_and_snapshot(tmp_path):
    c = Client(tmp_path)
    stop = threading.Event()
    try:
        sid = session.create(tmp_path, interactive=True).name
        controller = c.hub.controller(sid)
        out = io.StringIO()
        screen = live.Screen(out.write)
        orig_request = live.Connection.request
        injected = [False]

        class RacingConnection(live.Connection):
            def request(self, suffix, body=None):
                if suffix == '' and not injected[0]:
                    injected[0] = True
                    controller.agent.journal('user', text='RACE_MSG_ONCE')
                    controller.emit({'type': 'user', 'text': 'RACE_MSG_ONCE'})
                return orig_request(self, suffix, body)

        conn = RacingConnection({'url': c.base, 'token': c.hub.token}, sid)
        ready = threading.Event()
        thread = threading.Thread(target=conn.follow, args=(screen, ready, stop), daemon=True)
        thread.start()
        assert ready.wait(5)
        controller.emit({'type': 'text', 'delta': 'AFTER_SNAP'})
        wait_until(lambda: 'AFTER_SNAP' in out.getvalue())
        assert out.getvalue().count('RACE_MSG_ONCE') == 1
    finally:
        stop.set()
        c.close()


def test_live_exits_cleanly_on_deleted_session_and_reports_4xx_rejections(tmp_path):
    c = Client(tmp_path)
    stop = threading.Event()
    try:
        sid = session.create(tmp_path, interactive=True).name
        conn = live.Connection({'url': c.base, 'token': c.hub.token}, sid)
        out = io.StringIO()
        screen = live.Screen(out.write)
        ready = threading.Event()
        thread = threading.Thread(target=conn.follow, args=(screen, ready, stop), daemon=True)
        thread.start()
        assert ready.wait(5)
        with pytest.raises(live.RequestRejected) as rejected:
            conn.send('hello without credentials')
        assert rejected.value.status == 409
        assert 'Not signed in' in str(rejected.value)
        assert c.request(f'/api/sessions/{sid}/delete', {})[0] == 200
        thread.join(5)
        assert not thread.is_alive() and stop.is_set() and not ready.is_set()
        assert '会话已删除' in out.getvalue()
    finally:
        stop.set()
        c.close()


@pytest.mark.parametrize('options', [[], ['--local'], ['--live'], ['--fork']])
@pytest.mark.parametrize('wanted', ['missing-session', 'ambiguous'])
def test_explicit_resume_never_sends_a_first_message_to_a_new_session(tmp_path, monkeypatch, capsys, options, wanted):
    from freehand import cli
    monkeypatch.chdir(tmp_path)
    monkeypatch.setattr(cli.sys.stdin, 'isatty', lambda: True)
    session.set_trust(tmp_path, True)
    root = session.sessions_dir()
    for name in ('ambiguous-first', 'ambiguous-second'):
        (root / name).mkdir(parents=True)
    monkeypatch.setattr(live.ui.Interactive, 'run', lambda self: pytest.fail('started a different local session'))
    monkeypatch.setattr(live, 'run', lambda *args: pytest.fail('started a different shared session'))
    assert cli.main([*options, '--resume', wanted, 'continue here']) == 2
    error = capsys.readouterr().err
    assert wanted in error and 'noic sessions --all' in error
    assert sorted(path.name for path in root.iterdir()) == ['ambiguous-first', 'ambiguous-second']


def live_snapshot(history, **fields):
    return {"state": {"cwd": "/sample", "id": "demo-123"}, "history": history, **fields}


def test_a_long_attachment_replays_a_bounded_tail_and_external_appends_show_only_new_text():
    writes = []
    screen = live.Screen(writes.append)
    history = []
    for i in range(120):
        history.extend([
            {"type": "user", "text": f"需求 {i}"},
            {"type": "tool", "name": "bash", "args": {"command": "check"}, "output": "large output\n" * 1000,
             "done": True, "ok": True},
            {"type": "assistant", "text": f"result {i}"},
            {"type": "turn_end", "status": "done"},
        ])
    screen.restore(live_snapshot(history))
    first = "".join(writes)
    assert len(first) < 25_000 and len(first.splitlines()) < 190 and len(writes) < 10
    assert "result 119" in first and "需求 119" in first and "noic sessions export demo-123" in first
    assert "result 0\n" not in first
    writes.clear()
    history.extend([{"type": "user", "text": "追问 🐋"}, {"type": "assistant", "text": "新回复"}])
    screen.restore(live_snapshot(history))
    screen.restore(live_snapshot(history))
    assert "".join(writes) == "› 追问 🐋\n新回复\n"


def test_attach_mid_reply_then_reconnect_preserves_the_prefix_exactly_once():
    out = io.StringIO()
    screen = live.Screen(out.write)
    user = {"type": "user", "text": "哪座城市？"}
    current = live_snapshot([user], streamed_text="我在\x1b[2J")
    current["state"]["busy"] = True
    screen.restore(current)
    screen.show({"type": "text", "delta": "崇"})
    current["streamed_text"] += "崇明"
    screen.restore(current)
    screen.show({"type": "text", "delta": "岛。"})
    screen.show({"type": "block_end"})
    screen.show({"type": "turn_end", "status": "done"})
    screen.restore(live_snapshot([user, {"type": "assistant", "text": "我在\x1b[2J崇明岛。"},
                                  {"type": "turn_end", "status": "done"}]))
    final = out.getvalue()
    assert "\x1b" not in final and final.count("我在崇明岛。") == 1 and final.count("哪座城市") == 1
    assert final.count("已完成") == 1 and final.count("实时会话") == 1
    assert final.count("共享模式") == 1 and final.index("共享模式") < final.index("我在崇明岛。")


def test_a_completed_snapshot_gets_only_the_missing_suffix_when_streaming_broke():
    out = io.StringIO()
    screen = live.Screen(out.write)
    screen.restore(live_snapshot([]))
    screen.show({"type": "user", "text": "hello"})
    screen.show({"type": "text", "delta": "the answer "})
    screen.restore(live_snapshot([{"type": "user", "text": "hello"},
                                  {"type": "assistant", "text": "the answer is 42"}]))
    assert out.getvalue().endswith("› hello\nthe answer is 42\n") and out.getvalue().count("hello") == 1


def test_equal_length_replacement_rewind_and_tool_completion_are_visible_without_old_turns():
    writes = []
    screen = live.Screen(writes.append)
    previous = {"type": "user", "text": "earlier"}
    history = [previous, {"type": "assistant", "text": "old"}]
    screen.restore(live_snapshot(history))
    writes.clear()
    screen.restore(live_snapshot([previous, {"type": "assistant", "text": "new"}]))
    assert "new" in "".join(writes) and "earlier" not in "".join(writes)
    writes.clear()
    screen.restore(live_snapshot([previous]))
    assert "更新" in "".join(writes) and "new" not in "".join(writes)
    tool = {"type": "tool", "name": "bash", "args": {"command": "test"}, "done": False}
    screen.restore(live_snapshot([previous, tool]))
    writes.clear()
    screen.restore(live_snapshot([previous, {**tool, "done": True, "output": "failed\n", "ok": False,
                                             "status": "exit 1"}]))
    result = "".join(writes)
    assert "failed" in result and "exit 1" in result and "earlier" not in result


def test_tool_completion_shows_output_after_the_last_poll_and_never_reprints_the_command():
    out = io.StringIO()
    screen = live.Screen(out.write)
    start = {"type": "tool_start", "name": "bash", "args": {"command": "run-check"}}
    finish = {"type": "tool_end", "name": "bash", "output": "进度第一步\n失败在第 99 行", "ok": False, "status": "exit 1"}
    screen.restore(live_snapshot([]))
    screen.show(start)
    screen.show({"type": "tool_output", "delta": "进度第一"})
    screen.show(finish)
    complete = {**start, **finish, "type": "tool", "done": True}
    screen.restore(live_snapshot([complete]))
    text = out.getvalue()
    assert text.count("run-check") == 1 and text.count("进度第一步\n失败在第 99 行") == 1
    assert text.count("✗ exit 1") == 1


def test_joining_an_active_command_can_recover_more_output_and_a_missed_completion():
    out = io.StringIO()
    screen = live.Screen(out.write)
    pending = {"type": "tool", "name": "bash", "args": {"command": "test-join"},
               "running": True, "done": False, "status": "", "output": "assem"}
    screen.restore(live_snapshot([pending]))
    screen.show({"type": "tool_output", "delta": "bl"})
    pending["output"] += "ble"
    screen.restore(live_snapshot([pending]))
    done = {**pending, "running": False, "done": True, "ok": True, "status": "2.1s", "output": "assembled!"}
    screen.restore(live_snapshot([done, {"type": "assistant", "text": "finished."}]))
    text = out.getvalue()
    assert text.count("test-join") == 1 and text.count("assembled!") == 1
    assert text.endswith("assembled!\n✓ 2.1s\nfinished.\n")
    assert text.index("共享模式") < text.index("test-join")


def test_a_mid_reply_retry_keeps_the_new_generation_distinct():
    out = io.StringIO()
    screen = live.Screen(out.write)
    screen.restore(live_snapshot([]))
    screen.show({"type": "text", "delta": "abandoned"})
    screen.show({"type": "retry"})
    screen.show({"type": "model_call"})
    screen.show({"type": "text", "delta": "done"})
    screen.show({"type": "block_end"})
    screen.restore(live_snapshot([{"type": "assistant", "text": "done"}]))
    assert out.getvalue().splitlines().count("done") == 1


@pytest.mark.parametrize("term,label", [("dumb", ""), ("xterm-256color", "› ")])
def test_prompt_respects_a_terminal_that_cannot_redraw_it_mid_stream(tmp_path, monkeypatch, term, label):
    import prompt_toolkit
    import prompt_toolkit.patch_stdout
    from contextlib import nullcontext

    def subscribe(self, screen, ready, stop):
        screen.restore(live_snapshot([], streamed_text="ongoing"))
        ready.set()

    questions = []

    class Input:
        def __init__(self, erase_when_done):
            pass

        def prompt(self, message, default):
            questions.append(message)
            return "/exit"

    monkeypatch.setenv("TERM", term)
    monkeypatch.setattr(live.Connection, "follow", subscribe)
    monkeypatch.setattr(prompt_toolkit, "PromptSession", Input)
    monkeypatch.setattr(prompt_toolkit.patch_stdout, "patch_stdout", nullcontext)
    assert live.run(tmp_path / "demo", None, {"url": "http://127.0.0.1:1234", "token": ""}) == 0
    assert questions == [label]


def test_the_saved_folder_stays_on_the_heading_line_and_cannot_obscure_the_session_id():
    out = io.StringIO()
    screen = live.Screen(out.write)
    snap = live_snapshot([])
    snap["state"]["cwd"] = "/notes\n› not a message\x1b[2J"
    screen.restore(snap)
    assert "demo-123 · /notes › not a message\n" in out.getvalue()
    assert "\x1b" not in out.getvalue()
