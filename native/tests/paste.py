"""Exercise Cmd+V against an isolated AppKit pasteboard. The real clipboard and model are not fixtures."""
import base64
import json
import os
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

from window import ROOT, FakeResponses, probe_binary, say


def png(colors):
    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))

    header = struct.pack('>IIBBBBB', 320, 180, 8, 2, 0, 0, 0)
    rows = b''.join(b'\0' + bytes(rgb) * 320 for rgb in colors for _ in range(60))
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', header) + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b'')


def exercise(exe, theme):
    first = png([(39, 89, 121), (76, 165, 173), (171, 231, 211)])
    second = png([(195, 130, 94), (240, 175, 104), (255, 220, 161)])
    server = FakeResponses([[say('收到图片')], [say('收到混合消息')]])
    try:
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / theme
            home.mkdir()
            (home / 'screenshot.png').write_bytes(first)
            (home / 'other.png').write_bytes(second)
            (home / '项目 说明.txt').write_text('文档内容')
            config = {'api_base': server.url, 'web_theme': theme, 'session_titles': 'off', 'next_question': False}
            (home / 'config.json').write_text(json.dumps(config))
            keep = ('HOME', 'PATH', 'TMPDIR', 'LANG', 'DISPLAY', 'XAUTHORITY', 'WAYLAND_DISPLAY', 'XDG_RUNTIME_DIR')
            env = {key: os.environ[key] for key in keep if key in os.environ}
            if theme == "dark" and os.environ.get("NOIC_WINDOW_COMPACT"):
                env["NOIC_WINDOW_COMPACT"] = "1"
            env.update(NOIC_HOME=str(home), NOIC_UI_TOUR='attachments', NOIC_WEB_IDLE_S='25', NO_PROXY='*',
                       NOIC_WINDOW_TEST=str(home), NOIC_WINDOW_FAKE=server.url)
            try:
                subprocess.run([exe], cwd=tmp, env=env, check=True, timeout=60)
                assert (home / 'tour.ok').exists()
                assert len(server.requests) == 2
                for number, body in enumerate(server.requests, 1):
                    messages = [item['content'] for item in body['input'] if item.get('role') == 'user']
                    assert len(messages) == number
                    parts = messages[-1]
                    pictures = [base64.b64decode(part['image_url'].split(',', 1)[1], validate=True)
                                for part in parts if part['type'] == 'input_image']
                    assert pictures == ([first] if number == 1 else [first, second])
                    text = parts[0]['text'].rsplit('</context>\n\n', 1)[-1]
                    if number == 1:
                        assert text == '(see the image)'
                    else:
                        assert '名称\t数量\n纸张\t2' in text and text.count('文档内容') == 1
                        assert not any(value in text for value in (tmp, 'Finder fallback', 'SELECT 1;'))
                stored = sorted((home / 'sessions').glob('*/images/*.png'))
                assert [path.read_bytes() for path in stored] == [first, first, second]
                print(f'{theme}: 2 sends, 3 exact image parts, file, table, remove, preview and reopen OK')
            finally:
                for name in ('paste', 'paste-zoom', 'photo', 'paste-mixed', 'paste-first', 'paste-reopen'):
                    file = home / f'{name}.png'
                    if file.exists():
                        (ROOT / f'build/native-{theme}-{name}.png').write_bytes(file.read_bytes())
    finally:
        server.close()


if __name__ == '__main__':
    print("Private AppKit pasteboard" if sys.platform == "darwin" else "File drop and table paste")
    with tempfile.TemporaryDirectory() as tools:
        binary = probe_binary(Path(tools))
        for profile in sys.argv[1:] or ['dark', 'light']:
            if profile not in ('dark', 'light'):
                raise SystemExit('Choose dark or light')
            exercise(binary, profile)
