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
