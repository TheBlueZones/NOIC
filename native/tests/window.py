"""Run the real native window, Python service, scripted local model and both offline renderers."""
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
from fakes import FakeResponses, say  # noqa: E402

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


def main():
    build = ROOT / "build"
    target = build / "native-target"
    subprocess.run(["cargo", "build", "--locked", "--manifest-path", "native/Cargo.toml", "--target-dir", target,
                    "--features", "window-test"], cwd=ROOT, check=True)
    server = FakeResponses([[say(REPLY)]])
    try:
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for profile in ("dark", "light"):
                if profile == "light":
                    server.script.append([say(REPLY)])
                home = root / profile
                home.mkdir()
                config = {"api_base": server.url, "web_theme": profile, "session_titles": "off", "next_question": False}
                (home / "config.json").write_text(json.dumps(config))
                keep = {"PATH", "LANG", "TMPDIR", "DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "HOME"}
                env = {k: v for k, v in os.environ.items() if k in keep}
                env.update(NOIC_HOME=str(home), NOIC_WEB_IDLE_S="25", NOIC_WINDOW_FAKE=server.url,
                           NOIC_WINDOW_TEST=str(home), NO_PROXY="*")
                subprocess.run([target / "debug/noic-desktop"], env=env, cwd=root, check=True, timeout=60)
                for name in ("home", "chat", "studio", "editor", "git", "confirm"):
                    file = home / f"{name}.png"
                    assert file.stat().st_size > 12000
                    (build / f"native-{profile}-{name}.png").write_bytes(file.read_bytes())
                print(f"{profile}: chat, diagrams, archive/restore, editor, staging and commit dialog OK", flush=True)
            assert len(server.requests) == 2
            for request in server.requests:
                message = request["input"][0]["content"][0]["text"]
                assert "> 应用\n\nNOIC\n\n> 服务\n\n本地绘图" in message and "复述" in message
                assert "plantuml" in message and "d2" in message and "时序图" in message
    finally:
        server.close()


if __name__ == "__main__":
    main()
