"""Attach an interactive terminal to the desktop's local controller. Only that controller runs turns."""
from __future__ import annotations

import http.client
import json
import re
import sys
import threading
from contextlib import contextmanager
from pathlib import Path
from typing import Any, Callable, Iterator

from freehand import daemon, ui


class Screen:
    def __init__(self, write: Callable[[str], Any]):
        self.write = write
        self.streaming = False
        self.tool_output = False

    def show(self, event: dict) -> None:
        kind = event.get('type')
        if kind in ('text', 'tool_output'):
            if kind == 'tool_output':
                self.tool_output = True
            self.write(ui.clean(event.get('delta', '')))
            self.streaming = True
            return
        body = event.get('text', '')
        line = ''
        if kind == 'user':
            line = f'› {body}'
        elif kind in ('assistant', 'shared'):
            line = body
        elif kind == 'model_call':
            line = '· 思考中'
        elif kind in ('tool', 'tool_start'):
            args = event.get('args') or {}
            label = args.get('description') or args.get('command') or ''
            line = f"· {event['name']}  {label}"
            self.tool_output = False
            if kind == 'tool' and event.get('output'):
                line += '\n' + event['output']
        elif kind == 'tool_end':
            if not self.tool_output and event.get('output'):
                line = event['output'] + '\n'
            line += ('✓ ' if event.get('ok') else '✗ ') + event.get('status', '')
        elif kind == 'queue_changed':
            pending = event['state'].get('queued', [])
            if pending:
                line = f'· 已排队：{pending[-1]}'
        elif kind == 'turn_end':
            status = event.get('status')
            line = '✓ 已完成' if status in ('done', 'replied') else f"· {status} {event.get('summary', '')}"
        elif kind in ('interrupt', 'stopping', 'retry', 'compaction_start'):
            line = {'interrupt': '已停止', 'stopping': '停止中', 'retry': '重试中',
                    'compaction_start': '压缩上下文'}[kind]
        elif kind == 'deleted':
            line = '会话已删除，已断开实时连接。'
        elif kind == 'idle' and event.get('problem'):
            line = str(event['problem'])
        if line or (self.streaming and kind in ('block_end', 'idle')):
            self.write(('\n' if self.streaming else '') + (ui.clean(line) + '\n' if line else ''))
            self.streaming = False

    def restore(self, snapshot: dict) -> None:
        state = snapshot['state']
        self.write(f"\nNOIC · 实时会话 {ui.clean(state['id'])} · {ui.clean(state['cwd'])}\n")
        for item in snapshot['history']:
            self.show(item)
        if snapshot['state'].get('busy'):
            self.write('· 进行中\n')


def events(stream: http.client.HTTPResponse) -> Iterator[dict]:
    for line in stream:
        if line.startswith(b'data: '):
            yield json.loads(line[6:])


class RequestRejected(Exception):
    """Definitive 4xx rejection from the local service, carrying its user-facing error message."""

    def __init__(self, status: int, message: str):
        super().__init__(message or f'NOIC HTTP {status}')
        self.status = status


class Connection:
    def __init__(self, state: dict, sid: str):
        if not re.fullmatch(r'[a-zA-Z0-9_-]+', sid):
            raise ValueError('Invalid session id')
        self.path = '/api/sessions/' + sid
        self.connect(state)

    def connect(self, state: dict) -> None:
        base = state['url'].split('/?', 1)[0]
        match = re.fullmatch(r'http://127\.0\.0\.1:(\d{1,5})', base)
        if not match or not 0 < int(match[1]) < 65536:
            raise ValueError('Only the local NOIC service is supported')
        self.server = (int(match[1]), {'Authorization': 'Bearer ' + state['token'], 'Origin': base,
                                      'Content-Type': 'application/json'})

    @contextmanager
    def request(self, suffix: str, body: dict | None = None) -> Iterator[http.client.HTTPResponse]:
        port, headers = self.server
        client = http.client.HTTPConnection('127.0.0.1', port, timeout=40)
        try:
            payload = json.dumps(body).encode() if body is not None else None
            client.request('POST' if body is not None else 'GET', self.path + suffix, payload, headers)
            with client.getresponse() as response:
                if response.status != 200:
                    raw = response.read(8192)
                    if 400 <= response.status < 500:
                        detail = ''
                        try:
                            payload = json.loads(raw.decode('utf-8', 'replace'))
                            if isinstance(payload, dict) and payload.get('error'):
                                detail = str(payload['error'])
                        except ValueError:
                            detail = raw.decode('utf-8', 'replace').strip()
                        raise RequestRejected(response.status, detail or f'NOIC HTTP {response.status}')
                    raise OSError(f'NOIC HTTP {response.status}')
                yield response
        finally:
            client.close()

    def subscribe(self, after: int | None):
        return self.request('/events' if after is None else f'/events?after={after}')

    def send(self, text: str) -> None:
        # Never retry a write: the service may have accepted it before the connection went away.
        with self.request('/interrupt' if text == '/stop' else '/message',
                          {} if text == '/stop' else {'text': text}) as response:
            response.read()

    def follow(self, screen: Screen, ready: threading.Event, stop: threading.Event) -> None:
        cursor = None
        while not stop.is_set():
            try:
                with self.subscribe(cursor) as stream:
                    feed = events(stream)
                    hello = next(feed)
                    if hello.get('type') != 'hello':
                        raise ValueError('Invalid event handshake')
                    if not hello.get('resumed'):
                        with self.request('') as response:
                            snapshot = json.load(response)
                        screen.restore(snapshot)
                        cursor = max(hello['seq'], snapshot.get('seq', hello['seq']))
                    ready.set()
                    for event in feed:
                        if stop.is_set():
                            return
                        if event['seq'] <= cursor:
                            continue
                        cursor = event['seq']
                        if event['type'] == 'deleted':
                            screen.show(event)
                            ready.clear()
                            stop.set()
                            return
                        if event['type'] == 'external':
                            screen.restore(event)
                        else:
                            screen.show(event)
            except (http.client.HTTPException, OSError, ValueError, StopIteration, RequestRejected):
                pass
            if ready.is_set() and not stop.is_set():
                screen.write('\n连接中断，正在恢复事件流…\n')
            ready.clear()
            if stop.wait(0.6):
                return
            try:
                state = daemon.read_state()
                if state and self.server[1]['Authorization'] != 'Bearer ' + state['token']:
                    self.connect(state)
                    cursor = None
            except (ValueError, KeyError, OSError):
                continue


def local_only(message: str) -> bool:
    command = message.split(maxsplit=1)[0]
    return message.startswith('!') or (command != '/stop' and (command in ui.COMMANDS or command in ui.ALIASES))


def run(directory: Path, first: str | None, state: dict | None) -> int:
    from prompt_toolkit import PromptSession
    from prompt_toolkit.patch_stdout import patch_stdout
    try:
        if state is None:
            daemon.ensure(Path.cwd())
            state = daemon.read_state()
        if not state:
            raise ValueError('Missing service')
        connection = Connection(state, directory.name)
    except (KeyError, OSError, ValueError, RuntimeError, http.client.HTTPException):
        print('无法连接本地 NOIC 服务。', file=sys.stderr)
        return 1
    ready, stop = threading.Event(), threading.Event()
    screen = Screen(lambda s: print(s, end='', flush=True))
    prompt: PromptSession[str] = PromptSession(erase_when_done=True)
    with patch_stdout():
        try:
            threading.Thread(target=connection.follow, args=(screen, ready, stop), daemon=True).start()
            if not ready.wait(8):
                print('无法订阅该会话，请检查本地服务。', file=sys.stderr)
                return 1
            print('共享模式 · /stop 停止任务 · /exit 仅断开终端 · 独立模式使用 --local')
            draft = ''
            while not stop.is_set():
                try:
                    message, first = (first or prompt.prompt('› ', default=draft)).strip(), None
                except KeyboardInterrupt:
                    draft = ''
                    continue
                except EOFError:
                    return 0
                if stop.is_set():
                    return 0
                draft = ''
                if message in ('/exit', '/quit'):
                    return 0
                if not message:
                    continue
                if local_only(message):
                    print('此指令需要独立终端（--local），未发送。')
                    continue
                if not ready.is_set():
                    print('正在重连，未发送。')
                    draft = message
                    continue
                try:
                    connection.send(message)
                except RequestRejected as exc:
                    print(ui.clean(str(exc)))
                    draft = message
                except (OSError, http.client.HTTPException):
                    print('未确认发送结果，请先核对会话。不会自动重发。')
                    draft = message
        finally:
            stop.set()
