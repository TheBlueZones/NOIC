"""Run the real native window, Python service, scripted local model and offline renderers."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
from fakes import FakeResponses, say  # noqa: E402
from pty_driver import Pty  # noqa: E402

REPLY = """**绘图请求在本机完成。** 客户端把图表源码交给 Kroki，再将结果显示在对话中。

```plantuml
@startuml
hide footbox
用户 -> NOIC : 描述需求
NOIC -> Kroki : 图表源码
Kroki --> NOIC : 返回图片
NOIC --> 用户 : 展示图表
@enduml
```
"""


def exercise_peer(exe, root, home, env):
    process = subprocess.Popen([exe], cwd=root, env={**env, "NOIC_WINDOW_PEER": "1"})
    try:
        signal = home / "peer-session"
        deadline = time.monotonic() + 40
        while not signal.is_file() or not signal.read_text():
            assert process.poll() is None and time.monotonic() < deadline, "desktop never became ready"
            time.sleep(0.1)
        # The handoff should fail if the shipped CLI or any of its terminal-only dependencies is missing.
        cli = (ROOT / "build/native-resources/core/noic").resolve(strict=True)
        env = {**env, "HOME": str(root), "TERM": "xterm-256color"}
        terminal = Pty(["--resume", signal.read_text()], root, env, executable=cli)
        try:
            terminal.wait_for("共享模式")
            terminal.send("from terminal\r")
            terminal.wait_for("terminal result")
            terminal.wait_for("from desktop")
            terminal.wait_for("desktop result")
            terminal.send("/exit\r")
            assert terminal.wait_exit() == 0
        finally:
            terminal.close()
        assert process.wait(timeout=60) == 0
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()


def probe_binary(folder):
    # High-DPI window captures on software GPUs should use the optimizations the published binary gets.
    target = ROOT / "build/native-target"
    release = os.environ.get("NOIC_WINDOW_RELEASE") == "1"
    subprocess.run(["cargo", "build", "--locked", "--manifest-path", "native/Cargo.toml", "--target-dir", target,
                    "--features", "window-test", *(["--release"] if release else [])], cwd=ROOT, check=True)
    if not release:
        return target / "debug/noic-desktop"
    # Keep the instrumented executable separate from both NOIC.app and any user's previous release build.
    binary = folder / "noic-desktop"
    shutil.copy2(target / "release/noic-desktop", binary)
    (folder / "Resources").symlink_to((ROOT / "build/native-resources").resolve(strict=True), target_is_directory=True)
    return binary


def main():
    build = ROOT / "build"
    server = FakeResponses([[say(REPLY)], [say("terminal result")], [say("desktop result")]])
    try:
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            exe = probe_binary(root)
            for profile in ("dark", "light"):
                if profile == "light":
                    server.script.append([say(REPLY)])
                home = root / profile
                home.mkdir()
                config = {"api_base": server.url, "web_theme": profile, "session_titles": "off", "next_question": False}
                (home / "config.json").write_text(json.dumps(config))
                keep = {"PATH", "LANG", "TMPDIR", "DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "HOME"}
                env = {k: v for k, v in os.environ.items() if k in keep}
                env.update(NOIC_HOME=str(home), NOIC_WEB_IDLE_S="25", NOIC_WINDOW_FAKE=server.url,
                           NOIC_WINDOW_TEST=str(home), NO_PROXY="*")
                if profile == "dark":
                    if os.environ.get("NOIC_WINDOW_COMPACT"):
                        env["NOIC_WINDOW_COMPACT"] = "1"
                    exercise_peer(exe, root, home, env)
                    print("bundled terminal → native → terminal: same session, both directions OK", flush=True)
                else:
                    if sys.platform == "darwin":
                        env["NOIC_APPKIT_CONTROLS"] = "1"
                    subprocess.run([exe], env=env, cwd=root, check=True, timeout=60)
                    if sys.platform == "darwin":
                        assert (home / "appkit-controls").read_bytes() == b"ok"
                        print("AppKit accessibility: composer, open search, search field, close search, return OK",
                              flush=True)
                        assert (home / "appkit-text").read_bytes() == b"ok"
                        print("AppKit text input: preedit, Chinese commit, no send OK", flush=True)
                        assert (home / "appkit-status").read_bytes() == b"ok"
                        print("AppKit accessibility: reply status and value OK", flush=True)
                        assert (home / "appkit-quote").read_bytes() == b"ok"
                        print("AppKit accessibility: quote, focused reply, remove OK", flush=True)
                for name in ("home", "chat", "studio", "editor", "git", "confirm"):
                    file = home / f"{name}.png"
                    assert file.stat().st_size > 12000
                    (build / f"native-{profile}-{name}.png").write_bytes(file.read_bytes())
                subprocess.run([exe], env={**env, "NOIC_CARD_TEST": "1"}, cwd=root, check=True, timeout=40)
                for name in ("reply", "split", "canvas", "renamed", "code", "replay",
                             "annotations", "compose"):
                    file = home / f"{name}.png"
                    assert file.stat().st_size > 12000
                    (build / f"native-{profile}-{name}.png").write_bytes(file.read_bytes())
                print(f"{profile}: working copies, split, canvas, code, composer and replay OK", flush=True)
                print(f"{profile}: chat, diagrams, archive/restore, editor, staging and commit dialog OK", flush=True)
            assert len(server.requests) == 4
            for request in (server.requests[0], server.requests[-1]):
                message = request["input"][0]["content"][0]["text"]
                assert "> 应用\n\nNOIC\n\n> 服务\n\n本地绘图" in message and "复述" in message
                assert "plantuml" in message and "d2" in message and "时序图" in message
    finally:
        server.close()


if __name__ == "__main__":
    main()
