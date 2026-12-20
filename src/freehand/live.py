"""Attach an interactive terminal to the desktop's local controller. Only that controller runs turns."""
from __future__ import annotations

import http.client
import json
import re
import sys
import threading
from contextlib import contextmanager
from pathlib import Path
from typing import Iterator

from freehand import daemon
from freehand.live_screen import Screen
from freehand.terminal_commands import ALIASES, COMMANDS
from freehand.terminal_text import clean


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
    return message.startswith('!') or (command != '/stop' and (command in COMMANDS or command in ALIASES))


def run(directory: Path, first: str | None, state: dict | None) -> int:
    from prompt_toolkit import PromptSession
    from prompt_toolkit.patch_stdout import patch_stdout
    from prompt_toolkit.utils import is_dumb_terminal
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
            draft = ''
            while not stop.is_set():
                try:
                    # A dumb terminal cannot erase the prompt between two pieces of a continuing line.
                    label = '' if screen.streaming and is_dumb_terminal() else '› '
                    message, first = (first or prompt.prompt(label, default=draft)).strip(), None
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
                    print(clean(str(exc)))
                    draft = message
                except (OSError, http.client.HTTPException):
                    print('未确认发送结果，请先核对会话。不会自动重发。')
                    draft = message
        finally:
            stop.set()
