"""Measure NOIC's interactive CLI, one-shot CLI, Rust and Electron clients, never an installed client."""
from __future__ import annotations

import argparse
import contextlib
import datetime as dt
import http.client
import json
import math
import os
from pathlib import Path
import platform
import re
import select
import shutil
import signal
import statistics
import struct
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / 'build'
RESOURCES = BUILD / 'native-resources'
CORE = RESOURCES / 'core' / 'noic'
ELECTRON = ROOT / 'desktop/node_modules/electron/dist'
CLIENTS = ['cli', 'electron', 'rust', 'print']
PROMPT, REPLY = 'NOIC check', 'NOICBENCHOK'
NATIVE_RESTATE = '请先用一两句话简要复述我的需求，再开始执行，包括调用工具。'
SETTLE = 2.0
TIMEOUT = 35


def environment(root, url, core, *, desktop=False):
    if not re.fullmatch(r'http://127\.0\.0\.1:[0-9]+', url) or not 0 < urlsplit(url).port < 65536:
        raise ValueError('Only the loopback test provider is allowed')
    home = root / 'profile'
    home.mkdir(mode=0o700)
    (home / 'electron').mkdir()
    (root / 'tmp').mkdir()
    config = {'api_base': url, 'auth': 'none', 'theme': 'dark', 'web_theme': 'dark', 'notify': 'off',
              'next_question': False, 'session_titles': 'off', 'projects': {str(root.resolve()): 'trusted'}}
    (home / 'config.json').write_text(json.dumps(config), encoding='utf-8')
    keep = ('PATH', 'DISPLAY', 'XDG_RUNTIME_DIR', 'WAYLAND_DISPLAY') if desktop else ('PATH',)
    env = {key: os.environ[key] for key in keep if key in os.environ}
    if env.get('DISPLAY'):
        # Both HOME and cwd change for each sample. Point Xlib at the existing display without copying its cookie.
        location = os.environ.get('XAUTHORITY')
        authority = Path(location).absolute() if location else Path.home() / '.Xauthority'
        if location or authority.is_file():
            env['XAUTHORITY'] = str(authority)
    env.update(HOME=str(root), NOIC_HOME=str(home), NOIC_BIN=str(core), NOIC_WEB_IDLE_S='20',
               NOIC_WINDOW_FAKE=url, NOIC_CLIENT_BASELINE='1', NO_PROXY='*', TMPDIR=str(root / 'tmp'),
               LANG='en_US.UTF-8', TERM='xterm-256color')
    return env


def process_sample(rows, main, daemon):
    # web --background deliberately detaches. Include that tree too, but never a previous user's service.
    table = {}
    for line in rows.splitlines():
        pid, parent, rss, elapsed = line.split()
        days, _, hms = elapsed.rpartition('-')
        seconds = sum(float(t) * 60 ** i for i, t in enumerate(reversed(hms.split(':'))))
        table[int(pid)] = (int(parent), int(rss), seconds + 86400 * int(days or 0))

    def family(pid):
        if pid not in table:
            raise RuntimeError('Sampled client or service exited')
        found = {pid}
        while more := {p for p, (parent, _, _) in table.items() if parent in found} - found:
            found.update(more)
        return found

    service = family(daemon) if daemon else set()
    clients = family(main) - service
    all_pids = clients | service
    return {'rss_mib': sum(table[p][1] for p in all_pids) / 1024,
            'ui_mib': sum(table[p][1] for p in clients) / 1024,
            'cpu_s': sum(table[p][2] for p in all_pids), 'pids': all_pids}


def idle(first, last, elapsed):
    if first.get('pids') != last.get('pids'):
        raise RuntimeError('Process tree changed during idle sample; rerun with a quiet desktop')
    return {'idle_cpu_pct': (last['cpu_s'] - first['cpu_s']) / elapsed * 100,
            'idle_rss_mib': last['rss_mib'], 'client_rss_mib': last['ui_mib']}


def sample(pid, daemon, *, proc=Path('/proc')):
    rows = subprocess.check_output(['ps', '-axo', 'pid=,ppid=,rss=,time='], text=True, env={'LC_ALL': 'C'})
    result = process_sample(rows, pid, daemon)
    if sys.platform == 'linux':
        # Linux ps rounds down to seconds. Our short sample windows need user + kernel ticks for just this tree.
        ticks = 0
        try:
            for member in result['pids']:
                # Field 2 is an arbitrary process name, which may itself contain a closing parenthesis.
                fields = (proc / str(member) / 'stat').read_bytes().rpartition(b') ')[2].split()
                ticks += int(fields[11]) + int(fields[12])
        except (OSError, IndexError, ValueError) as exc:
            raise RuntimeError('Could not sample CPU time for a client or service process') from exc
        result['cpu_s'] = ticks / os.sysconf('SC_CLK_TCK')
    return result, time.perf_counter()


def summary(runs):
    out = {}
    for key in runs[0]:
        values = sorted(row[key] for row in runs)
        out[key] = {'p50': round(statistics.median(values), 2), 'p95': values[math.ceil(len(values) * .95) - 1]}
    return out


def schedule(clients, count):
    for i in range(count):
        start = i % len(clients)
        yield clients[start:] + clients[:start]


def wait_for(fd, marker, label):
    end = time.perf_counter() + TIMEOUT
    buf = b''
    while marker not in buf:
        delay = end - time.perf_counter()
        if delay <= 0 or not select.select([fd], [], [], delay)[0]:
            raise RuntimeError(f'Timed out waiting for {label}')
        chunk = os.read(fd, 65536)
        if not chunk:
            raise RuntimeError(f'Client exited before {label}')
        if b'\x1b[6n' in chunk:
            os.write(fd, b'\x1b[1;1R')
        buf = buf[-2048:] + chunk


def stop_service(home):
    state = home / 'web.json'
    if not state.exists():
        return
    data = json.loads(state.read_text())
    url = urlsplit(data['url'])
    if url.hostname != '127.0.0.1' or not url.port:
        raise RuntimeError('Unexpected local service address')
    headers = {'Authorization': 'Bearer ' + data['token'], 'Content-Type': 'application/json'}
    accepted = False
    for _ in range(100):
        if not state.exists():
            return
        if not accepted:
            conn = http.client.HTTPConnection('127.0.0.1', url.port, timeout=2)
            try:
                conn.request('POST', '/api/shutdown', b'{}', headers)
                response = conn.getresponse()
                response.read()
                # Seeing the answer can precede the service's final idle event by one frame.
                if response.status not in (200, 409):
                    raise RuntimeError(f'Unexpected shutdown response: {response.status}')
                accepted = response.status == 200
            except (OSError, http.client.HTTPException):
                accepted = True  # Shutdown may close the connection before its acknowledgement.
            finally:
                conn.close()
        time.sleep(.05)
    raise RuntimeError('Isolated service did not shut down cleanly')


@contextlib.contextmanager
def client(command, cwd, env, terminal):
    with contextlib.ExitStack() as cleanup:
        master = slave = subprocess.PIPE
        if terminal:
            import fcntl
            import termios
            master, slave = os.openpty()
            cleanup.callback(os.close, master)
            cleanup.callback(os.close, slave)
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 30, 100, 0, 0))
        start = time.perf_counter()
        proc = subprocess.Popen(command, cwd=cwd, env=env, stdin=slave, stdout=slave, stderr=subprocess.DEVNULL,
                                start_new_session=True)
        try:
            read, write = (master, master) if terminal else (proc.stdout.fileno(), proc.stdin.fileno())
            yield proc, read, write, start
        finally:
            if proc.poll() is None:
                try:
                    os.killpg(proc.pid, signal.SIGTERM)
                except (AttributeError, ProcessLookupError, PermissionError):
                    proc.terminate()
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    try:
                        os.killpg(proc.pid, signal.SIGKILL)
                    except (AttributeError, ProcessLookupError, PermissionError):
                        proc.kill()
                    proc.wait()
            if not terminal:
                proc.stdout.close()
                proc.stdin.close()


def run_client(name, command, env, root, seconds):
    terminal = name == 'cli'
    if name == 'print':
        start = time.perf_counter()
        done = subprocess.run(command, cwd=root, env=env, capture_output=True, timeout=TIMEOUT)
        elapsed = time.perf_counter() - start
        if done.returncode or done.stdout.strip() != REPLY.encode():
            raise RuntimeError('One-shot CLI did not return the scripted reply')
        return {'total_ms': elapsed * 1000}
    with client(command, root, env, terminal) as (proc, read, write, start):
        wait_for(read, b'Ask anything' if terminal else b'NOIC_READY', 'input readiness')
        ready = time.perf_counter()
        time.sleep(SETTLE)
        daemon = None if terminal else json.loads((root / 'profile/web.json').read_text())['pid']
        first, t1 = sample(proc.pid, daemon)
        time.sleep(seconds)
        last, t2 = sample(proc.pid, daemon)
        metrics = idle(first, last, t2 - t1)
        sent = time.perf_counter()
        os.write(write, (PROMPT + '\r').encode() if terminal else b'send\n')
        wait_for(read, REPLY.encode(), 'offline response')
        response = time.perf_counter()
        if not terminal and proc.wait(timeout=10) != 0:
            raise RuntimeError('Desktop client did not exit cleanly')
        return dict(metrics, ready_ms=(ready - start) * 1000, reply_ms=(response - sent) * 1000)


def validate_request(requests, client_name=None):
    if len(requests) == 1:
        messages = requests[0]['input']
        if len(messages) == 1 and messages[0]['role'] == 'user':
            text = messages[0]['content'][0]['text'].rstrip()
            if text.startswith('<context>'):
                text = text.partition('</context>\n\n')[2]
            if client_name == 'rust' and text.endswith('\n\n' + NATIVE_RESTATE):
                text = text[:-len('\n\n' + NATIVE_RESTATE)]
            if text == PROMPT:
                return
    raise RuntimeError('Expected one matching offline request')


def run(name, command, seconds):
    # The exact same synthetic SSE provider used by the repository's offline tests.
    from fakes import FakeResponses, say
    with tempfile.TemporaryDirectory(prefix='noic-baseline-') as tmp:
        root = Path(tmp).resolve()
        server = FakeResponses([[say(REPLY)]])
        try:
            env = environment(root, server.url, CORE, desktop=name in ('rust', 'electron'))
            values = run_client(name, command, env, root, seconds)
            validate_request(server.requests, name)
            return {k: round(v, 2) for k, v in values.items()}
        finally:
            server.close()
            stop_service(root / 'profile')


def commands(names, stage):
    if not CORE.is_file():
        raise RuntimeError('Run native/bundle.py --resources-only first')
    result = {'cli': [CORE], 'print': [CORE, '-p', PROMPT]}
    if 'electron' in names:
        exe = ELECTRON / ('Electron.app/Contents/MacOS/Electron' if sys.platform == 'darwin' else 'electron')
        if not exe.is_file():
            raise RuntimeError('Install the pinned desktop Electron runtime first')
        result['electron'] = [exe, ROOT / 'tests/client_baseline.cjs']
    if 'rust' in names:
        target = BUILD / 'native-target'
        subprocess.run(['cargo', 'build', '--release', '--locked', '--manifest-path', 'native/Cargo.toml',
                        '--features', 'window-test', '--target-dir', target], cwd=ROOT, check=True)
        binary = stage / 'noic-desktop'
        shutil.copy2(target / 'release/noic-desktop', binary)
        (stage / 'Resources').symlink_to(RESOURCES, target_is_directory=True)
        result['rust'] = [binary]
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--clients', choices=CLIENTS, nargs='+', default=CLIENTS)
    parser.add_argument('--runs', type=int, default=8)
    parser.add_argument('--idle', type=float, default=2, help='idle CPU measurement window in seconds')
    args = parser.parse_args()
    if args.runs < 1 or not math.isfinite(args.idle) or args.idle < 1 or len(set(args.clients)) != len(args.clients):
        parser.error('need at least one run, one idle second and no duplicate clients')
    sys.path.insert(0, str(ROOT / 'tests'))
    path = BUILD / 'noic-perf'
    path.mkdir(parents=True, exist_ok=True)
    results = {name: [] for name in args.clients}
    with tempfile.TemporaryDirectory(dir=path) as tmp:
        cmd = commands(args.clients, Path(tmp))
        for i, names in enumerate(schedule(args.clients, args.runs), 1):
            for name in names:
                print(f'{i}/{args.runs} {name}', end=' ', flush=True)
                values = run(name, cmd[name], args.idle)
                results[name].append(values)
                print(values, flush=True)
    stamp = dt.datetime.now(dt.timezone.utc)
    report = {'schema': 1, 'project': 'NOIC', 'utc': stamp.isoformat(), 'platform': platform.system(),
              'machine': platform.machine(), 'os_version': platform.release(), 'runs': args.runs,
              'commit': subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip(),
              'idle_s': args.idle, 'settle_s': SETTLE, 'samples': results,
              'summary': {name: summary(runs) for name, runs in results.items()}}
    if 'electron' in results:
        report['electron'] = (ELECTRON / 'version').read_text().strip()
    output = path / stamp.strftime('%Y%m%dT%H%M%S%fZ.json')
    output.write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps(report['summary'], indent=2), output.relative_to(ROOT), sep='\n')


if __name__ == '__main__':
    main()
