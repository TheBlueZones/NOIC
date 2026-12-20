"""Deterministic checks for the opt-in client benchmark. Never launch clients in normal CI."""
import importlib.util
import json
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / 'scripts/client_baseline.py'
spec = importlib.util.spec_from_file_location('client_baseline', SCRIPT)
baseline = importlib.util.module_from_spec(spec)
spec.loader.exec_module(baseline)


def test_process_sample_includes_detached_daemon_and_only_our_descendants():
    rows = '''42 1 2048 0:00.40
              46 43 1024 00:00:01
              43 42 1024 0:00.20
              99 1 8192 0:01.00
              100 99 2048 0:00.50
              101 1 3145728 1-02:03:04'''
    sample = baseline.process_sample(rows, 42, 99)
    assert sample['rss_mib'] == 14 and sample['ui_mib'] == 4
    assert sample['cpu_s'] == pytest.approx(3.1)
    assert baseline.process_sample(rows, 42, 43)['rss_mib'] == 4
    assert baseline.process_sample(rows, 42, None)['rss_mib'] == 4
    with pytest.raises(RuntimeError):
        baseline.process_sample(rows, 42, 105)


def test_linux_cpu_samples_include_fractional_seconds_and_exclude_waited_children(tmp_path, monkeypatch):
    monkeypatch.setattr(baseline.sys, 'platform', 'linux')
    monkeypatch.setattr(baseline.os, 'sysconf', lambda name: 100)
    monkeypatch.setattr(baseline.subprocess, 'check_output',
                        lambda *a, **kw: '42 1 2048 00:00:00\n46 42 1024 00:00:00\n99 1 8192 00:00:00')
    for pid, ticks in [(42, '13 6'), (46, '2 3')]:
        folder = tmp_path / str(pid)
        folder.mkdir()
        # A name can include parentheses, spaces and non-UTF-8 bytes. Child ticks must not be counted again.
        (folder / 'stat').write_bytes(f'{pid} (Long ) '.encode() + b'\xff) S ' + b'0 ' * 10 +
                                      f'{ticks} 400 800 5 7 9\n'.encode())
    sample, _ = baseline.sample(42, None, proc=tmp_path)
    assert sample['cpu_s'] == pytest.approx(.24)
    assert sample['pids'] == {42, 46}
    (tmp_path / '46/stat').unlink()
    with pytest.raises(RuntimeError, match='CPU'):
        baseline.sample(42, None, proc=tmp_path)


def test_idle_cpu_uses_elapsed_time_not_lifetime_cpu():
    sample = {'rss_mib': 12, 'ui_mib': 8, 'cpu_s': 4.0}
    values = baseline.idle(sample, dict(sample, cpu_s=4.2), 2)
    assert values['idle_cpu_pct'] == pytest.approx(10)
    assert 'cpu_s' not in values
    with pytest.raises(RuntimeError):
        baseline.idle(dict(sample, pids={1}), dict(sample, pids={1, 2}), 2)


def test_no_inheritance_or_dependency_on_installed_cli(tmp_path, monkeypatch):
    monkeypatch.setenv('FREEHAND_HOME', str(tmp_path / 'other-project'))
    monkeypatch.setenv('FREEHAND_BIN', 'not-noic')
    monkeypatch.setenv('OPENAI_BASE_URL', 'https://example.invalid')
    env = baseline.environment(tmp_path, 'http://127.0.0.1:34937', tmp_path / 'core')
    assert env['NOIC_BIN'] == str(tmp_path / 'core')
    assert env['HOME'] == str(tmp_path)
    assert Path(env['NOIC_HOME']).parent == tmp_path
    assert 'OPENAI_BASE_URL' not in env
    assert not (tmp_path / 'other-project').exists()
    with pytest.raises(ValueError):
        baseline.environment(tmp_path, 'https://example.invalid', tmp_path / 'core')


@pytest.mark.parametrize('explicit', [True, False])
def test_isolated_desktop_profile_keeps_its_x11_display_authority(tmp_path, monkeypatch, explicit):
    source = tmp_path / 'original home'
    source.mkdir()
    monkeypatch.chdir(source)
    monkeypatch.setenv('HOME', str(source))
    monkeypatch.setenv('DISPLAY', ':43')
    if explicit:
        monkeypatch.setenv('XAUTHORITY', 'remote display')
    else:
        monkeypatch.delenv('XAUTHORITY', raising=False)
    authority = source / ('remote display' if explicit else '.Xauthority')
    authority.touch()
    target = tmp_path / 'temporary'
    target.mkdir()
    desktop = baseline.environment(target, 'http://127.0.0.1:34937', tmp_path / 'core', desktop=True)
    assert desktop['DISPLAY'] == ':43' and desktop['XAUTHORITY'] == str(authority)
    assert desktop['HOME'] == str(target)
    assert not (target / authority.name).exists()
    assert str(authority) not in (target / 'profile/config.json').read_text()
    cli = baseline.environment(tmp_path, 'http://127.0.0.1:34937', tmp_path / 'core')
    assert 'XAUTHORITY' not in cli and 'DISPLAY' not in cli


def test_pure_wayland_session_does_not_inherit_an_unrelated_x11_path(tmp_path, monkeypatch):
    monkeypatch.delenv('DISPLAY', raising=False)
    monkeypatch.setenv('XAUTHORITY', str(tmp_path / 'old-display'))
    monkeypatch.setenv('WAYLAND_DISPLAY', 'wayland-1')
    monkeypatch.setenv('XDG_RUNTIME_DIR', str(tmp_path))
    desktop = baseline.environment(tmp_path, 'http://127.0.0.1:34937', tmp_path / 'core', desktop=True)
    assert desktop['WAYLAND_DISPLAY'] == 'wayland-1' and desktop['XDG_RUNTIME_DIR'] == str(tmp_path)
    assert 'XAUTHORITY' not in desktop


def test_rotate_order_and_report_actual_repeats():
    clients = ['cli', 'electron', 'rust']
    rounds = list(baseline.schedule(clients, 3))
    assert rounds == [clients, ['electron', 'rust', 'cli'], ['rust', 'cli', 'electron']]
    result = baseline.summary([{'ready_ms': t} for t in [105, 108, 2000, 95, 90]])
    assert result['ready_ms'] == {'p50': 105, 'p95': 2000}


def test_offline_request_ignores_only_the_first_environment_block():
    def request(text):
        return {'input': [{'role': 'user', 'content': [{'text': text}]}]}

    message = request('<context>synthetic</context>\n\nNOIC check\n')
    baseline.validate_request([message])
    rust_message = request('<context>synthetic</context>\n\nNOIC check\n\n' + baseline.NATIVE_RESTATE + '\n')
    baseline.validate_request([rust_message], 'rust')
    with pytest.raises(RuntimeError):
        baseline.validate_request([rust_message], 'cli')
    for bad in ([], [message, message], [request('other text NOIC check')], [request('NOIC check extra')],
                [request('NOIC check extra\n\n' + baseline.NATIVE_RESTATE)]):
        with pytest.raises(RuntimeError):
            baseline.validate_request(bad, 'rust')


def test_profile_shutdown_retries_only_a_finishing_turn(tmp_path, monkeypatch):
    state = tmp_path / 'web.json'
    state.write_text(json.dumps({'url': 'http://127.0.0.1:9981/', 'token': ''}))
    replies = [409, 200]

    class Server:
        def request(self, method, path, *args):
            assert (method, path) == ('POST', '/api/shutdown')

        def getresponse(self):
            self.status = replies.pop(0)
            if self.status == 200:
                state.unlink()
            return self

        def read(self):
            return b''

        def close(self):
            pass

    monkeypatch.setattr(baseline.http.client, 'HTTPConnection', lambda *a, **kw: Server())
    monkeypatch.setattr(baseline.time, 'sleep', lambda _: None)
    baseline.stop_service(tmp_path)
    assert not replies
