"""The browser interface's server kept running in the background, for the desktop app.

Quitting the app (or closing its window) leaves the server, and every turn running in it, going; opening the app
again finds the server through ~/.noic/web.json and shows the same page. The server ends by itself once nothing
has run in it and no page has been open for IDLE_S. A server of an older build is replaced when it is idle, and
kept (and used) while it is working, so an update never cuts a running turn.
"""
from __future__ import annotations

import errno
import hashlib
import http.client
import json
import os
import re
import stat
import subprocess
import sys
import threading
import time
import urllib.error
from pathlib import Path
from typing import Any

from freehand.runtime import auth

# a server with nothing running and no page open this long ends (NOIC_WEB_IDLE_S: for tests)
IDLE_S = max(0.1, float(os.environ.get("NOIC_WEB_IDLE_S") or 600))
START_TIMEOUT_S = 45.0


def state_path() -> Path:
    return auth.home() / "web.json"


def build_id() -> str:
    """What this installation's code is: changes with any file of the package, unlike the version number."""
    if os.environ.get("NOIC_WEB_BUILD"):          # for tests: two builds without two installations
        return os.environ["NOIC_WEB_BUILD"]
    root = Path(__file__).resolve().parent
    h = hashlib.sha256()
    if getattr(sys, "frozen", False):
        with open(sys.executable, "rb") as binary:
            for block in iter(lambda: binary.read(1_000_000), b""):
                h.update(block)
    for p in sorted(root.rglob("*")):
        if p.is_file() and "__pycache__" not in p.parts and p.suffix not in (".pyc",):
            h.update(str(p.relative_to(root)).encode())
            h.update(p.read_bytes())
    return h.hexdigest()[:16]


def read_state() -> dict[str, Any] | None:
    try:
        state = json.loads(state_path().read_text(encoding="utf-8"))
        return state if isinstance(state, dict) and state.get("url") and state.get("token") else None
    except (FileNotFoundError, ValueError):
        return None


class _InvalidAddress(ValueError):
    pass


def _call(state: dict[str, Any], path: str, body: dict[str, Any] | None = None, timeout: float = 3.0) -> Any:
    # This private address is written by server.address. Never send the bearer through environment
    # proxies, to a host supplied by DNS or to the target of a redirect.
    match = re.fullmatch(r"http://127\.0\.0\.1:([0-9]{1,5})/\?token=([-A-Za-z0-9_]+)", str(state.get("url")))
    if not match or match[2] != state.get("token") or not 0 < int(match[1]) <= 65535:
        raise _InvalidAddress("invalid background server address")
    conn = http.client.HTTPConnection("127.0.0.1", int(match[1]), timeout=timeout)
    try:
        conn.request("GET" if body is None else "POST", path,
                     body=None if body is None else json.dumps(body).encode(),
                     headers={"Authorization": f"Bearer {match[2]}", "Content-Type": "application/json"})
        resp = conn.getresponse()
        if not 200 <= resp.status < 300:
            raise urllib.error.HTTPError(path, resp.status, "Local service request failed", resp.headers, None)
        result = json.loads(resp.read() or b"{}")
        if not isinstance(result, dict):
            raise ValueError("invalid background server response")
        return result
    finally:
        conn.close()


def _probe(state: dict[str, Any]) -> dict[str, Any]:
    answer = _call(state, "/api/ping")
    if (not isinstance(answer.get("busy"), bool) or not isinstance(answer.get("build"), str)
            or (state.get("pid") and answer.get("pid") != state["pid"])):
        raise ValueError("invalid local service status")
    return answer


def ping(state: dict[str, Any]) -> dict[str, Any] | None:
    """A valid status, or None if this attempt failed."""
    try:
        return _probe(state)
    except (OSError, ValueError, http.client.HTTPException):
        return None


def _before_start(state: dict[str, Any]) -> dict[str, Any] | None:
    """A slow or partial reply is not a stopped server. Retry before overwriting its rendezvous file."""
    answer = ping(state)
    if answer is not None:
        return answer
    try:
        return _probe(state)
    except (_InvalidAddress, ConnectionRefusedError):
        return None
    except (OSError, ValueError, http.client.HTTPException):
        if read_state() is None:                         # orderly exit during the second request
            return None
        raise RuntimeError("cannot confirm the previous local service has stopped; try again shortly") from None


def _wait_for_launcher(fd: int) -> None:
    deadline = time.monotonic() + START_TIMEOUT_S
    pause = 0.02
    while True:
        try:
            if os.name == "nt":
                import msvcrt
                msvcrt.locking(fd, msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return
        except OSError as exc:
            if exc.errno not in (errno.EAGAIN, errno.EACCES, errno.EDEADLK):
                raise
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise RuntimeError("another launcher is still starting the local service; try again shortly")
        time.sleep(min(pause, remaining))
        pause = min(pause * 2, 0.25)


def ensure(cwd: Path) -> dict[str, Any]:
    """The address of a background server of this build, started when there is none. {"url", "version", "reused",
    "stale"}: stale when an older build is kept because something is running in it."""
    # Two simultaneous windows can both see an empty web.json. Keep the lock through publication,
    # and let the kernel release it if the launcher stops before the new service is ready.
    home = auth.home()
    home.mkdir(parents=True, exist_ok=True, mode=0o700)
    path = home / "web-start.lock"
    flags = os.O_RDWR | os.O_CREAT | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    try:
        if not hasattr(os, "O_NOFOLLOW") and path.is_symlink():
            raise RuntimeError("invalid local service lock")
        fd = os.open(path, flags, 0o600)
    except OSError:
        raise RuntimeError("cannot open the local service lock; check the profile directory") from None
    try:
        try:
            info = os.fstat(fd)
            if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
                raise RuntimeError("invalid local service lock")
            _wait_for_launcher(fd)
            if not os.path.samestat(info, path.lstat()):
                raise RuntimeError("local service lock changed; try again shortly")
        except OSError:
            raise RuntimeError("cannot lock the local service; check the profile directory") from None
        return _ensure(cwd)
    finally:
        os.close(fd)


def _ensure(cwd: Path) -> dict[str, Any]:
    from freehand import __version__
    build = build_id()
    state = read_state()
    answer = _before_start(state) if state else None
    if answer is not None:
        if answer.get("build") == build:
            return {"url": state["url"], "version": __version__, "reused": True, "stale": False}
        if answer.get("busy"):
            return {"url": state["url"], "version": answer.get("version"), "reused": True, "stale": True}
        # Older servers can exit before the shutdown response finishes arriving.
        try:                                              # idle and out of date: replaced
            _call(state, "/api/shutdown", {})
        except urllib.error.HTTPError as exc:
            if exc.code != 409:
                raise
            # A task started after the ping: keep tracking this server rather than starting a second one.
            return {"url": state["url"], "version": answer.get("version"), "reused": True, "stale": True}
        except (OSError, ValueError, urllib.error.URLError, http.client.HTTPException):
            pass
        end = time.monotonic() + 10
        while _before_start(state) is not None:
            if time.monotonic() >= end:
                raise RuntimeError("the previous local service is still running; try again when it has stopped")
            time.sleep(0.1)
    log_path = auth.home() / "web.log"
    try:
        if log_path.exists() and log_path.stat().st_size > 5_000_000:
            os.replace(log_path, auth.home() / "web.log.1")
    except OSError:
        pass
    log_fd = os.open(log_path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
    with os.fdopen(log_fd, "ab") as log:
        prefix = [sys.executable] if getattr(sys, "frozen", False) else [sys.executable, "-m", "freehand"]
        process = subprocess.Popen([*prefix, "web", "--daemon"], cwd=str(cwd), stdin=subprocess.DEVNULL,
                                   stdout=log, stderr=log, start_new_session=True)
    end = time.monotonic() + START_TIMEOUT_S
    while time.monotonic() < end:
        state = read_state()
        if state and state.get("build") == build and ping(state) is not None:
            return {"url": state["url"], "version": __version__, "reused": False, "stale": False}
        code = process.poll()
        if code is not None:
            raise RuntimeError(f"the background server exited with status {code}, see {log_path}")
        time.sleep(0.1)
    # The service log may contain local paths or command output. Leave it on the user's machine.
    raise RuntimeError(f"the background server did not start, see {log_path}")


def serve(cwd: Path) -> int:
    """Run as the background server: say where in web.json (readable by this account only), end when idle."""
    from freehand import __version__, server
    httpd, hub = server.make_server(cwd, 0)
    build = build_id()
    hub.build = build
    state = {"url": server.address(httpd, hub), "token": hub.token, "pid": os.getpid(), "build": build,
             "version": __version__, "started": time.time()}
    path = state_path()
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    tmp = path.with_name(f".{path.name}.{os.getpid()}.tmp")
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        f.write(json.dumps(state))
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)
    os.chmod(path, 0o600)

    def watch() -> None:
        while True:
            time.sleep(min(30.0, IDLE_S / 4))
            if hub.begin_shutdown(idle=IDLE_S):
                httpd.shutdown()
                return
    threading.Thread(target=watch, name="freehand-idle", daemon=True).start()
    hub.on_shutdown = lambda: threading.Thread(target=httpd.shutdown, daemon=True).start()
    import signal
    signal.signal(signal.SIGTERM, lambda *_: threading.Thread(target=httpd.shutdown, daemon=True).start())
    try:
        httpd.serve_forever()
    finally:
        for c in list(hub.controllers.values()):         # stop what is running so every transcript is left closed
            c.interrupt()
        for c in list(hub.controllers.values()):
            if c.worker:
                c.worker.join(15)
        httpd.server_close()
        current = read_state()
        if current and current.get("pid") == os.getpid():
            path.unlink(missing_ok=True)
    return 0
