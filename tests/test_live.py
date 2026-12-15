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
