"""Follow the same NOIC session from a terminal and the desktop API.

uv run --locked --python 3.12 python scripts/try_noic.py

The model replies are scripted on loopback. A real terminal, local session
service, Python tests and two saved checkpoints do the rest. The script
runs fixed commands in a disposable work folder. It needs macOS or Linux,
Python, bash, Git and a trusted checkout. This is not a security sandbox.
"""
import contextlib
import json
import os
from pathlib import Path
import pty
import select
import subprocess
import sys
import tempfile
import time
from unittest.mock import patch
from urllib.parse import urlencode

SOURCE = """def shipping(subtotal):
    if subtotal > 100:
        return 0
    return 8
"""
TESTS = """import unittest
from shipping import shipping


class Shipping(unittest.TestCase):
    def test_99(self):
        self.assertEqual(shipping(99), 8)

    def test_100(self):
        self.assertEqual(shipping(100), 0)

    def test_101(self):
        self.assertEqual(shipping(101), 0)
"""
CHECK = "PYTHONDONTWRITEBYTECODE=1 python3 -m unittest -v test_shipping"
FIX = ("""python3 -c "from pathlib import Path; p = Path('shipping.py'); """
       """p.write_text(p.read_text().replace('> 100', '>= 100'))" """)
FIRST = "满 100 元免运费，为什么刚好 100 元还收 8 元？先复现，别改文件。"
SECOND = "只修正免运费的临界值，再跑同一组测试。"
ANSWER1 = "复现了。订单金额恰好为 **100 元** 时仍收了 8 元。其余两项通过，文件保持原样。"
ANSWER2 = "已把条件从 `> 100` 改为 `>= 100`。99 元仍收 8 元，100 元和 101 元都免运费。**3 项测试全部通过。**"


def check(ok, message):
    if not ok:
        raise RuntimeError(message)


def wait_for(get, label, timeout=35):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        result = get()
        if result:
            return result
        time.sleep(0.05)
    raise RuntimeError(f"Timed out waiting for {label}")


@contextlib.contextmanager
def child(args, cwd, tty=None):
    with subprocess.Popen(args, cwd=cwd, stdin=tty if tty is not None else subprocess.DEVNULL,
                          stdout=tty if tty is not None else subprocess.DEVNULL, stderr=subprocess.STDOUT) as proc:
        try:
            yield proc
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    proc.kill()


def terminal_read(fd, marker):
    data = bytearray()
    until = time.monotonic() + 30
    while time.monotonic() < until:
        if select.select([fd], [], [], 0.25)[0]:
            chunk = os.read(fd, 4096)
            if not chunk:
                break
            data.extend(chunk)
            if marker.encode() in data:
                return data.decode("utf-8", errors="replace")
    raise RuntimeError("The terminal did not receive the expected event")


def run():
    src = Path(__file__).resolve().parents[1]
    sys.path[:0] = [str(src / "src"), str(src / "tests")]
    from fakes import FakeResponses, call, say
    core = [sys.executable, "-m", "freehand"]
    with tempfile.TemporaryDirectory(prefix="noic-demo-") as tmp, contextlib.ExitStack() as stack:
        root = Path(tmp).resolve()
        home, work = root / "profile", root / "checkout"
        work.mkdir()
        home.mkdir(mode=0o700)
        clean = dict(PATH=str(Path(sys.executable).parent) + os.pathsep + os.getenv("PATH", os.defpath),
                     HOME=str(root), NOIC_HOME=str(home), LANG="en_US.UTF-8", TERM="dumb",
                     PYTHONPATH=str(src / "src"),
                     NO_PROXY="*", PYTHONDONTWRITEBYTECODE="1", PYTHONUTF8="1",
                     GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, NOIC_WEB_IDLE_S="120")
        stack.enter_context(patch.dict(os.environ, clean, clear=True))
        from freehand import __version__, daemon, session
        target = work / "shipping.py"
        target.write_text(SOURCE)
        (work / "test_shipping.py").write_text(TESTS)
        model = FakeResponses([
            [call("bash", 1, command=CHECK, description="复现运费边界问题")],
            [say(ANSWER1)],
            [call("bash", 2, command=FIX.strip(), description="修正满 100 元免运费的条件")],
            [call("bash", 3, command=CHECK, description="复测 99、100 和 101 元")],
            [say(ANSWER2)],
        ])
        stack.callback(model.close)
        check(model.url.startswith("http://127.0.0.1:"), "Expected a local scripted responder")
        (home / "config.json").write_text(json.dumps(dict(
            api_base=model.url, session_titles="off", next_question=False,
            native_diagram_guide=False)))
        session.set_trust(work, True)
        service = stack.enter_context(child([*core, "web", "--daemon"], work))
        state = wait_for(daemon.read_state, "the local NOIC service")
        check(state["pid"] == service.pid and state["url"].startswith("http://127.0.0.1:"),
              "Not the temporary local session service")

        def api(path, body=None):
            return daemon._call(state, "/api/sessions" + path, body, timeout=10)

        sid = api("", {})["id"]
        path = "/" + sid
        api(path + "/title", {"title": "免运费的临界值"})
        master, slave = pty.openpty()
        stack.callback(os.close, master)
        stack.callback(os.close, slave)
        print(f"NOIC {__version__} / Scripted local replies / No account needed", flush=True)
        terminal = stack.enter_context(child([*core, "--live", "--resume", sid, FIRST], work, slave))
        terminal_read(master, "已完成")
        wait_for(lambda: not api(path)["state"]["busy"], "terminal turn")
        before = api(path)["history"]
        tools = [e for e in before if e["type"] == "tool"]
        check(len(tools) == 1 and not tools[0]["ok"] and "test_100" in tools[0]["output"]
              and "8 != 0" in tools[0]["output"] and "failures=1" in tools[0]["output"]
              and target.read_text() == SOURCE, "The bug was not reproduced in isolation")
        print("1  Terminal      2 passed / 1 failed at 100. The file is unchanged.", flush=True)
        check(api(path + "/message", {"text": SECOND})["result"] == "started", "Desktop API rejected turn 2")
        reply = terminal_read(master, "已完成")
        check(SECOND in reply and "3 项测试全部通过" in reply, "The terminal missed the second turn")
        wait_for(lambda: not api(path)["state"]["busy"], "desktop turn")
        full = api(path)["history"]
        check([e["text"] for e in full if e["type"] == "user"] == [FIRST, SECOND], "Unexpected turn order")
        check(len(model.requests) == 5, "Unexpected number of local model requests")
        tools = [e for e in full if e["type"] == "tool"]
        check([e["ok"] for e in tools] == [False, True, True], "Unexpected command results")
        fixed = SOURCE.replace("> 100", ">= 100")
        check(target.read_text() == fixed and "Ran 3 tests" in tools[-1]["output"]
              and "OK" in tools[-1]["output"], "The first repair did not pass")
        changes = [e for e in full if e["type"] == "changes" and e.get("files")]
        check(len(changes) == 1, "Expected a single turn to change files")
        change, = changes
        check([e["path"] for e in change["files"]] == ["shipping.py"], "Unexpected files")
        endpoint = path + "/changes?" + urlencode({"commit": change["commit"], "to": change["to"]})
        saved = api(endpoint)["patch"]
        check("+    if subtotal >= 100:" in saved and "-    if subtotal > 100:" in saved, "Missing repair")
        runs = [run for e in full if e["type"] == "checks" for run in e["items"]]
        check(len(runs) == 2, "Expected both test runs to have independent snapshots")
        compare = path + "/check-changes?" + urlencode({"id": runs[-1]["id"]})
        check(api(compare)["status"] == "same", "The verified files should still match")
        print("2  Desktop API   3 passed / 0 failed. The CLI received the same turn.")
        print(saved, flush=True)
        later = fixed.replace("return 8", "return 6")
        target.write_text(later)
        result = api(compare)
        check(result["status"] == "different" and "-    return 8" in result["patch"]
              and "+    return 6" in result["patch"] and "+    if subtotal" not in result["patch"],
              "Test comparison did not isolate the later edit")
        print("Changed since testing (before rerunning):")
        print(result["patch"], flush=True)
        again = subprocess.run(["python3", "-m", "unittest", "-v", "test_shipping"],
                               cwd=work, text=True, capture_output=True)
        current = api(path + "/changes")["patch"]
        check(again.returncode == 1 and "6 != 8" in again.stderr and "failures=1" in again.stderr,
              "The later change did not break the 99 test")
        check(api(endpoint)["patch"] == saved and "+    return 6" in current and "+    return 6" not in saved,
              "Later edits leaked into the saved diff")
        print("3  Later edit    2 passed / 1 failed at 99. The recorded turn still shows only its own change.")
        os.write(master, b"/exit\r")
        check(terminal.wait(timeout=10) == 0, "Terminal did not exit normally")
        print("PASS  One session, two clients, three test runs. The third run was outside the Agent.")


if __name__ == "__main__":
    run()
