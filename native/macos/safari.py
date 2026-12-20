"""Verify first launch in Safari's isolated automation window on a disposable Mac runner."""
from __future__ import annotations

from contextlib import contextmanager
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import tempfile
import time
from urllib.parse import quote


class Failure(Exception):
    """Only fixed stage names from this module may appear in annotations."""


def wait(stage, poll):
    until = time.monotonic() + 25
    while time.monotonic() < until:
        if value := poll():
            return value
        time.sleep(.1)
    raise Failure(stage)


def url(home, child):
    state = home / "web.json"
    if child.poll() is not None or not state.is_file():
        return None
    data = json.loads(state.read_text(encoding="utf-8"))
    match = re.fullmatch(r"http://127\.0\.0\.1:(\d{1,5})/\?token=([a-zA-Z0-9_-]{32})", data.get("url", ""))
    if (match and 0 < int(match[1]) <= 65535 and match[2] == data.get("token")
            and child.pid == data.get("pid")):
        return data["url"]
    return None


def command(port, method, path, data=None):
    # Bypass proxies and never follow redirects or include raw WebDriver errors in the job log.
    client = HTTPConnection("127.0.0.1", port, timeout=35)
    try:
        client.request(method, path, None if data is None else json.dumps(data), {"Content-Type": "application/json"})
        result = client.getresponse()
        if not 200 <= result.status < 300:
            stage = path.rsplit("/", 1)[-1]
            if stage not in {"session", "status", "url", "sync", "element", "click", "value", "clear"}:
                stage = "close"
            raise Failure("WebDriver " + stage)
        return json.loads(result.read(1 << 20))["value"]
    finally:
        client.close()


def exercise(request, address):
    session = request("POST", "/session", {"capabilities": {"alwaysMatch": {"browserName": "safari"}}})
    prefix = "/session/" + quote(session["sessionId"], safe="")
    try:
        capabilities = session["capabilities"]
        version = capabilities.get("browserVersion", "")
        if capabilities.get("browserName", "").lower() != "safari" or not re.fullmatch(r"\d+(\.\d+){0,3}", version):
            raise Failure("browser identity")

        def post(path, data):
            return request("POST", prefix + path, data)

        def script(source):
            return post("/execute/sync", {"script": "return " + source, "args": []})

        post("/url", {"url": address})
        landing = Path(__file__).with_name("landing.js").read_text(encoding="utf-8")
        wait("first launch", lambda: script(landing) is True)
        field = post("/element", {"using": "css selector", "value": "#input"})
        target = "/element/" + quote(field["element-6066-11e4-a52e-4f735466cecf"], safe="")
        post(target + "/click", {})
        # Real keyboard input in addition to the DOM-only WebKit test. No Enter, account or model.
        sample = "NOIC offline"
        post(target + "/value", {"text": sample})
        value = 'document.querySelector("#input").value'
        if script(value) != sample:
            raise Failure("typing")
        post(target + "/clear", {})
        if script(value) != "":
            raise Failure("clearing")
        return {"browser": "Safari", "version": version, "checks": ["landing", "input", "clear"]}
    finally:
        request("DELETE", prefix)


@contextmanager
def running(args, folder, env):
    with subprocess.Popen(args, cwd=folder, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL, env=env) as child:
        try:
            yield child
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    child.kill()


def check(core):
    if sys.platform != "darwin" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise Failure("disposable macOS runner required")
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as folder:
        env = {"HOME": folder, "NOIC_HOME": folder, "PATH": "/usr/bin:/bin"}
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]

        def ready():
            if driver.poll() is not None:
                raise Failure("driver start")
            try:
                return command(port, "GET", "/status").get("ready") is True
            except OSError:
                return False

        with running(["/usr/bin/safaridriver", "-p", str(port)], folder, None) as driver:
            wait("driver ready", ready)
            with running([core, "web", "--daemon"], folder, env) as child:
                address = wait("bundled service", lambda: url(Path(folder), child))
                return exercise(lambda *args: command(port, *args), address)


def main(core):
    try:
        proof = check(core)
        path = Path(os.environ["RUNNER_TEMP"]) / "noic-safari.json"
        path.write_text(json.dumps(proof), encoding="utf-8")
        print(f"::notice title=NOIC Safari::Safari {proof['version']} first launch, input and clear OK")
        return 0
    except Exception as exc:
        stage = str(exc) if isinstance(exc, Failure) else "driver or local service"
        print(f"::error title=NOIC Safari::Could not verify {stage}")
        return 1


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1]).resolve()))
