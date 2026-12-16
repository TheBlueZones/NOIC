"""Exercise the native UI through egui input events, without taking over the system pointer."""
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from window import ROOT, FakeResponses, say


def tour(theme, exe, build):
    server = FakeResponses([[say("这是一条离线测试回复。\n\n```java\nint count = 6;\n```")]])
    try:
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp) / theme
            home.mkdir()
            config = {"api_base": server.url, "web_theme": theme, "session_titles": "off", "next_question": False}
            (home / "config.json").write_text(json.dumps(config))
            keep = {"HOME", "PATH", "LANG", "TMPDIR", "DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR",
                    "NOIC_TOUR_QUICK"}
            env = {k: v for k, v in os.environ.items() if k in keep}
            env.update(NOIC_HOME=str(home), NOIC_UI_TOUR="1", NOIC_WEB_IDLE_S="25", NO_PROXY="*",
                       NOIC_WINDOW_TEST=str(home), NOIC_WINDOW_FAKE=server.url)
            env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
            try:
                subprocess.run([exe], cwd=tmp, env=env, check=True, timeout=240)
                assert (home / "tour.ok").exists() and len(server.requests) == 1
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
