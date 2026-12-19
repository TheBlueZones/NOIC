"""Exercise the native UI through egui input events, without taking over the system pointer."""
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from window import ROOT, FakeResponses, say
from fakes import call
from paste import png
from repl_driver import wait_until


def checks(home, _request):
    # Keep the first turn open until the client has recovered both attachments and its unsent text.
    wait_until((home / "withdrawn").is_file, timeout=40, what="withdrawal")
    command = ("printf '%s\\n' 'import unittest' 'class Check(unittest.TestCase):' "
               "'    def test_one(self): pass' '    @unittest.skip(\"offline\")' '    def test_two(self): pass' "
               "> test_check.py")
    check = "PYTHONDONTWRITEBYTECODE=1 python3 -m unittest test_check"
    later = command.replace("test_one(self): pass", "test_one(self): self.fail()")
    return [call("bash", 1, command=command, description="写入测试"),
            call("bash", 2, command=check, description="运行两项单元测试"),
            call("bash", 3, command=later, description="模拟测试后继续修改文件")]


def tour(theme, exe, build, evidence=False):
    questions = ["测试对话", "> 离线测试\n\n只核对这一段"] + [f"第 {i} 轮问题" for i in range(3, 16)]
    answers = ["这是一条离线测试回复。\n\n```java\nint count = 6;\n```"] + [f"第 {i} 轮回复" for i in range(2, 16)]
    server = FakeResponses([[say(text)] for text in answers])
    try:
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / theme
            home.mkdir()
            if evidence:
                (home / "screenshot.png").write_bytes(png([(39, 89, 121), (76, 165, 173), (171, 231, 211)]))
                (home / "说明.txt").write_text("文档内容")
                server.script = [lambda request: checks(home, request), [say("一项通过，一项跳过。文件随后有修改。")]]
            config = {"api_base": server.url, "web_theme": theme, "session_titles": "off", "next_question": False,
                      "native_diagram_guide": False}
            if not evidence:
                local = {"api_base": server.url, "auth": "none", "model": "offline-start", "reasoning_effort": "high"}
                profile = {"name": "本地测试", "config": local, "models": ["offline-start", "offline-review"]}
                other = {"name": "编辑组", "config": {**local, "model": "offline-other"}}
                recent = Path(tmp) / "离线项目"
                recent.mkdir()
                config.update(**local, active_connection="current", connections={"current": profile, "other": other},
                              web_projects={"added": [str(recent)]})
            (home / "config.json").write_text(json.dumps(config))
            keep = {"HOME", "PATH", "LANG", "TMPDIR", "DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR",
                    "NOIC_TOUR_QUICK"}
            env = {k: v for k, v in os.environ.items() if k in keep}
            env.update(NOIC_HOME=str(home), NOIC_UI_TOUR="evidence" if evidence else "1", NOIC_WEB_IDLE_S="25",
                       NO_PROXY="*", NOIC_WINDOW_TEST=str(home), NOIC_WINDOW_FAKE=server.url)
            env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
            try:
                subprocess.run([exe], cwd=tmp, env=env, check=True, timeout=240)
                assert (home / "tour.ok").exists()
                if evidence:
                    assert len(server.requests) == 2
                    assert all("核对这两个附件" not in json.dumps(r, ensure_ascii=False) for r in server.requests)
                    print(f"{theme}: withdrawal, test totals, post-test comparison and turn diff OK", flush=True)
                    return
                assert json.loads((home / "config.json").read_text())["active_connection"] == "current"
                assert len(server.requests) == len(questions), f"expected 15 requests, got {len(server.requests)}"
                for i, body in enumerate(server.requests, 1):
                    assert body["model"] == "offline-review"
                    assert body["reasoning"]["effort"] == "low"
                    turns = [item for item in body["input"] if item.get("role") in ("user", "assistant")]
                    sent = [item["content"][0]["text"].rsplit("</context>\n\n", 1)[-1] for item in turns]
                    assert [text.rpartition("\n\n")[0] for text in sent[::2]] == questions[:i]
                    assert sent[1::2] == answers[:i - 1]
                    assert all("plantuml" not in text for text in sent[::2])
                print(f"{theme}: 15 Enter submissions, ordered history and session reopen OK", flush=True)
            finally:
                for image in home.glob("*.png"):
                    (build / f"native-{theme}-{image.name}").write_bytes(image.read_bytes())
    finally:
        server.close()


if __name__ == "__main__":
    out = ROOT / "build"
    target = out / "native-target"
    subprocess.run(["cargo", "build", "--locked", "--manifest-path", "native/Cargo.toml", "--target-dir", target,
                    "--features", "window-test"], cwd=ROOT, check=True)
    for appearance in sys.argv[1:] or ["dark", "light"]:
        if appearance not in ("dark", "light"):
            raise SystemExit("Choose dark or light")
        print(f"Native UI: {appearance}", flush=True)
        tour(appearance, target / "debug/noic-desktop", out)
        tour(appearance, target / "debug/noic-desktop", out, evidence=True)
