"""Exercise six real desktop windows sharing a disposable profile, then reopen it. No model calls."""
from __future__ import annotations

import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from window import ROOT, FakeResponses, probe_binary


def all_ready(workers, step):
    deadline = time.monotonic() + 75
    while missing := [folder for folder in workers if not (folder / step).exists()]:
        for folder in missing:
            assert workers[folder].poll() is None, f"{folder.name} exited before {step}"
        if time.monotonic() > deadline:
            raise AssertionError(f"Timed out at {step}: {[folder.name for folder in missing]}")
        time.sleep(0.05)
    if len(workers) > 1:
        print(f"{step}: {len(workers)} windows", flush=True)


def proceed(workers, step):
    for folder in workers:
        (folder / f"go-{step}").touch()


def saved_text(home):
    paths = list((home / "native-drafts").glob("*.txt"))
    assert len(paths) == 1, f"Expected one automatic save, found {len(paths)}"
    assert not paths[0].stat().st_mode & 0o077
    return paths[0].read_text(encoding="utf-8")


def copies(home, winner):
    saved = {}
    for file in (home / "native-drafts").glob("*.copy"):
        assert not file.stat().st_mode & 0o077
        data = file.read_bytes()
        assert file.stem == hashlib.sha256(data).hexdigest()
        header, body = map(json.loads, data.split(b"\n", 1))
        assert header["base"] is None and not body["replies"]
        title = "本机已存的草稿" if body["text"] == winner else body["text"].splitlines()[0]
        assert header["title"] == title
        assert body["text"] not in saved
        saved[body["text"]] = body["attachments"]
    return saved


def exercise(binary, root, model, theme):
    home = root / "临时资料"
    home.mkdir()
    config = {"api_base": model.url, "session_titles": "off", "next_question": False, "web_theme": theme}
    (home / "config.json").write_text(json.dumps(config), encoding="utf-8")
    keep = ("HOME", "PATH", "LANG", "TMPDIR", "DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR")
    env = {k: os.environ[k] for k in keep if k in os.environ}
    env.update(NOIC_HOME=str(home), NOIC_WEB_IDLE_S="25", NOIC_WINDOW_FAKE=model.url, NO_PROXY="*")
    writers, expected = {}, {}
    guard = None
    try:
        if theme == "light":
            # A read-only startup poll must never fail just because a different window is saving preferences.
            guard = (home / "native-recent.lock").open("ab")
            fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        for i in range(1, 7):
            folder = root / f"writer-{i}"
            folder.mkdir()
            text = f"窗口 {i} · 明天继续\n核对编号 {i} 的决定。"
            note = f"来自窗口 {i} 的附件。"
            (folder / "input.txt").write_text(text, encoding="utf-8")
            (folder / "随附笔记.txt").write_text(note, encoding="utf-8")
            expected[text] = [["随附笔记.txt", {"Text": note}]]
            writer = dict(env, NOIC_WINDOW_TEST=str(folder), NOIC_WINDOW_COMPACT="1", NOIC_UI_TOUR="draft-writer")
            writer["NOIC_WRITER_SLOT"] = str(i)
            writers[folder] = subprocess.Popen([binary], env=writer, cwd=root)
            if i == 1:
                # The first app starts the web service. The other five must join the same one.
                all_ready(writers, "ready")
        all_ready(writers, "ready")
        if guard:
            guard.close()
        assert not list((home / "native-drafts").glob("*.txt"))
        proceed(writers, "ready")
        all_ready(writers, "written")
        saved = saved_text(home)
        assert saved in expected
        for folder in writers:
            (folder / "saved.txt").write_text(saved, encoding="utf-8")
        proceed(writers, "written")
        all_ready(writers, "review")
        assert not copies(home, saved)
        proceed(writers, "review")
        all_ready(writers, "copied")
        assert saved_text(home) == saved and copies(home, saved) == expected
        proceed(writers, "copied")
        for folder, process in writers.items():
            assert process.wait(timeout=30) == 0 and (folder / "tour.ok").is_file()
        reader = root / "reader"
        reader.mkdir()
        (reader / "saved.txt").write_text(saved, encoding="utf-8")
        (reader / "note.txt").write_text(expected[saved][0][1]["Text"], encoding="utf-8")
        after = dict(env, NOIC_WINDOW_TEST=str(reader), NOIC_UI_TOUR="draft-reader")
        subprocess.run([binary], env=after, cwd=root, check=True, timeout=45)
        assert (reader / "tour.ok").is_file() and saved_text(home) == saved and copies(home, saved) == expected
        assert not model.requests and not list((home / "sessions").glob("*/messages.json"))
        for view in ("copy", "storage"):
            shot = reader / f"{view}.png"
            assert shot.stat().st_size > 12000
            (ROOT / f"build/native-{theme}-{view}.png").write_bytes(shot.read_bytes())
        print(f"{theme}: 6 writers, 1 autosave, 5 conflicts reviewed, 6 complete copies, 1 fresh reader, "
              "copy previewed and restored with exact attachment, storage verified, 0 messages", flush=True)
    finally:
        if guard:
            guard.close()
        for process in writers.values():
            if process.poll() is None:
                process.kill()
            process.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rounds", type=int, default=1, help="alternate dark and light; each run has a fresh profile")
    args = parser.parse_args()
    if not 1 <= args.rounds <= 100:
        parser.error("Use 1 to 100 rounds.")
    with tempfile.TemporaryDirectory() as tools:
        exe = probe_binary(Path(tools))
        for number in range(args.rounds):
            theme = ("dark", "light")[number % 2]
            print(f"Round {number + 1} · {theme}", flush=True)
            model = FakeResponses([])
            try:
                with tempfile.TemporaryDirectory() as tmp:
                    exercise(exe, Path(tmp), model, theme)
            finally:
                model.close()
