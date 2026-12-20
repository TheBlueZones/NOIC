"""`noic web`: the sessions of this machine in a browser window, and what the desktop app shows.

A small HTTP server on the loopback interface, standard library only. It serves the page in web/ and a JSON API over
the same sessions the terminal interface uses (control.py runs them), with one stream of events per session
(server-sent events).

Whoever can call this API can run commands as you, so three things keep it to the person who started it:
- it listens on 127.0.0.1 only;
- every request needs the token made at startup. The address `noic web` opens carries it once; the page keeps
  it in this origin's storage and sends it with each request. URLs the browser loads itself (images, PDFs,
  EventSource, downloads and the UI bootstrap) use short-lived, path-scoped tickets instead of the token;
- the Host header must be this server's own, so a foreign name that was pointed at 127.0.0.1 (DNS rebinding) is
  refused, and a request that changes something must come from this server's own page (Origin).
"""
from __future__ import annotations

import base64
import binascii
import hmac
import json
import os
import re
import secrets
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
from collections import Counter
from contextlib import ExitStack, contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any, Iterator

from freehand import (__version__, attachments, connections, export, mcp, model_lists, modelicons, presentation,
                      session, usercommands, workbench)
from freehand.chatgpt_check import ChatGPTCheck
from freehand.control import IMAGES_MAX, ControlError, Controller, history
from freehand.conversation_search import SearchCache
from freehand.html_preview import HTML_FILES, HTMLPreviews
from freehand.runtime import auth, providers
from freehand.runtime.agent import plan_signs

WEB = Path(__file__).resolve().parent / "web"
TYPES = {".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8",
         ".css": "text/css; charset=utf-8", ".svg": "image/svg+xml"}
# every file of the page, by the address it is asked for at, read once: the page a server hands out is the one it
# was started with, so an update on disk does not pair a new page with the old API until the server restarts
STATIC = {"/" + ("" if p.name == "index.html" else p.name): (p.read_bytes(), TYPES[p.suffix])
          for p in sorted(WEB.iterdir()) if p.suffix in TYPES}


def login_method(config: dict[str, Any]) -> str:
    """Suggest a local login step without exposing endpoints, account identifiers or credentials."""
    provider = providers.get(config["provider"])
    mode = config.get("auth") or "auto"
    if mode == "google":
        return "google"
    if config.get("gateway") or mode == "none":
        return "connection"
    if provider.name == providers.COPILOT:
        return "copilot"
    if provider.name not in (providers.RESPONSES, providers.ANTHROPIC):
        return "connection"
    if str(config.get("api_base") or provider.api_base).rstrip("/") != provider.api_base.rstrip("/"):
        return "connection"
    env = config.get("api_key_env")
    if provider.name == providers.RESPONSES and mode in ("chatgpt", "auto"):
        if plan_signs(config) or not providers.api_key(env):
            return "chatgpt"
    if env and env != provider.api_key_env:
        return "connection"
    return "openai" if provider.name == providers.RESPONSES else "anthropic"


def themed(page: bytes) -> bytes:
    """The page with the chosen theme already on it: the opening animation and the first paint come before the
    script that asks for the settings, and would otherwise be in the system's colours."""
    try:
        theme = session.load_settings().get("web_theme") or "dark"
    except Exception:  # noqa: BLE001 - keep the default when settings cannot be read
        theme = "dark"
    if theme not in ("light", "dark"):
        return page
    return page.replace(b'<html lang="en">', b'<html lang="en" data-theme="' + theme.encode() + b'">', 1)


PING_S = 15.0                  # a comment line this often keeps an idle event stream open through proxies and sleeps
TICKET_TTL_S = 1800.0          # a short-lived, path-scoped ticket for URLs that cannot carry an Authorization header
TICKET_ROUTES = frozenset({"images", "queued-images", "file", "pdf", "events"})
BODY_MAX = 64_000_000          # a message may carry a few images
IMAGE_MAX = attachments.OUTPUT_MAX       # prepared attachments and local file previews
FILES_MAX = 20000              # files looked through for an @ mention
# what the page may change in config.json, and the values each takes (None: back to the default)
RECENT_READS = 16
RECENT_READ_BYTES = 32 * 1024 * 1024
MAX_LISTED = 60                                   # projects in the sidebar, and sessions sent for each, at first
# the page's own slash commands: a command file or skill of the same name does not take their place
PAGE_COMMANDS = ("new", "model", "effort", "diff", "undo", "rewind", "context", "rename", "export", "copy", "mcp",
                 "skills", "login", "settings", "help", "pin", "archive")
SETTINGS = {"show_thinking": (None, "titles", "full", "off"), "web_theme": (None, "system", "light", "dark"),
            "notify": (None, "bell", "system", "off"), "progress_updates": (None, False, True),
            "next_question": (None, False, True)}
KEYS = {name: (f"{spec['label']} API key", spec["provider"], spec["api_key_env"])
        for name, spec in session.SERVICES.items() if spec.get("api_key_env")}


class ApiError(Exception):
    def __init__(self, status: int, message: str, code: str = "error", **extra: Any) -> None:
        super().__init__(message)
        self.status, self.payload = status, {"error": message, "code": code, **extra}


def history_revision(c: Controller) -> str:
    try:
        return session.review_revision(c.dir)
    except OSError:
        raise ApiError(409, "This conversation changed. Check for new messages before rewinding.",
                       "history_changed") from None


@contextmanager
def history_edit(c: Controller, request: dict) -> Iterator[None]:
    # A checkpoint can need c.lock to complete. Wait first, then rule out a new turn or checkpoint.
    c._wait_snapshot()
    with c.lock, ExitStack() as locks:
        c.idle()
        if c.shell_proc is not None or (c._last_snap is not None and not c._last_snap.is_set()):
            raise ApiError(409, "This conversation is still working. Try again in a moment.")
        try:
            locks.enter_context(session.edit_lock(c.dir, action="rewinding"))
        except (OSError, RuntimeError) as exc:
            raise ApiError(409, str(exc)) from None
        if "history_revision" in request and request["history_revision"] != history_revision(c):
            raise ApiError(409, "This conversation changed. Check for new messages before rewinding.",
                           "history_changed")
        yield


def saved_picture(c: Controller, name: str, limit: int) -> bytes:
    path = export.stored_image(c.dir, name)
    if path is not None:
        try:
            size = path.stat().st_size
            if size > limit:
                raise ApiError(413, f"An image is larger than {limit // 1_000_000} MB.")
            with path.open("rb") as f:
                data = f.read(size + 1)
            if len(data) == size:
                return data
        except OSError:
            pass
    raise ApiError(404, "An image of that message is no longer there.")


def checked_picture(name: str, data: bytes) -> tuple[str, bytes]:
    if len(data) > IMAGE_MAX:
        raise ApiError(413, f"{name} is larger than 4 MB.")
    if not attachments.image_mime(data):
        raise ApiError(400, f"{name} is not a PNG, JPEG, GIF or WebP image.")
    return name, data


# A reply may point at a document, not launch a program. Unknown types can still be revealed or downloaded.
PREVIEW_FILES = {".pdf", ".png", ".jpg", ".jpeg", ".gif", ".webp", ".tif", ".tiff", ".bmp", ".heic"}
OPEN_FILES = PREVIEW_FILES | {".txt", ".md", ".csv", ".tsv", ".json", ".log", ".rtf", ".docx", ".xlsx", ".pptx",
                              ".odt", ".ods", ".odp", ".svg"}
EDITOR_FILES = {".txt", ".md", ".markdown", ".json", ".jsonl", ".log", ".csv", ".tsv", ".yaml", ".yml", ".toml",
                ".ini", ".cfg", ".xml", ".svg", ".css", ".scss", ".less", ".js", ".mjs", ".cjs", ".jsx", ".ts", ".tsx",
                ".py", ".pyi", ".rb", ".go", ".rs", ".java", ".c", ".h", ".cpp", ".hpp", ".cs", ".swift", ".kt",
                ".sh", ".bash", ".zsh", ".sql", ".r", ".vue", ".svelte"} | HTML_FILES
DOWNLOAD_MAX = 100_000_000
TEXT_PREVIEW_MAX = 2_000_000


def linked_file(c: Controller, raw: str) -> Path:
    """Use the session's actual cwd (also for No project), never the server's launch directory.

    Resolve symlinks before checking the same roots and registered Git worktrees used for reply images.
    A link in a reply is not permission to read or open unrelated files elsewhere on the machine.
    """
    if not isinstance(raw, str) or not raw or any(ord(ch) < 32 for ch in raw):
        raise ApiError(400, "That is not a local file path.")
    if raw.lower().startswith("file:"):
        try:
            url = urllib.parse.urlsplit(raw)
        except ValueError:
            raise ApiError(400, "That is not a local file path.") from None
        if url.netloc not in ("", "localhost") or not url.path.startswith("/"):
            raise ApiError(400, "That is not a local file path.")
        raw = url.path
        if os.name == "nt" and re.match(r"^/[a-zA-Z]:/", raw):
            raw = raw[1:]
    elif (re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:", raw)
          and not (os.name == "nt" and re.match(r"^[a-zA-Z]:[/\\]", raw))):
        raise ApiError(400, "That is not a local file path.")
    raw = urllib.parse.unquote(raw)
    if raw.startswith(("//", "\\")) or any(ord(ch) < 32 for ch in raw):
        raise ApiError(400, "That is not a local file path.")
    workdir = Path(c.agent.cfg.get("workdir") or c.cwd).expanduser().resolve()
    roots = {workdir, c.dir.resolve(), Path(tempfile.gettempdir()).resolve(), Path("/tmp").resolve()}
    try:
        path = Path(raw).expanduser()
        path = (path if path.is_absolute() else workdir / path).resolve()
        if (not any(path == r or r in path.parents for r in roots)
                and not workbench.in_related_worktree(workdir, path)):
            raise ApiError(404, "This file is outside the session's working directory, its Git worktrees, "
                           "and the session or temporary directories.")
        if not path.is_file():
            raise ApiError(404, "This file no longer exists, or is not a regular file.")
        return path
    except (OSError, ValueError, RuntimeError):
        raise ApiError(404, "This file could not be found or read.") from None


def linked_file_info(path: Path) -> dict[str, Any]:
    # The executable bit is not meaningful on Windows; the extension allowlist still applies there.
    can_open = path.suffix.lower() in OPEN_FILES and (os.name == "nt" or not os.access(path, os.X_OK))
    return {"path": str(path), "name": path.name, "can_open": can_open,
            "can_browse": path.suffix.lower() in HTML_FILES,
            "can_edit": path.suffix.lower() in EDITOR_FILES or path.name in ("Makefile", "Dockerfile"),
            "can_preview": can_open and sys.platform == "darwin" and path.suffix.lower() in PREVIEW_FILES,
            "reveal_label": "Show in Finder" if sys.platform == "darwin" else "Show in folder"}


def file_preview(path: Path) -> dict[str, Any]:
    """Only data; executable documents are served separately by HTMLPreviews."""
    info = linked_file_info(path)
    image = path.suffix.lower() in {".png", ".jpg", ".jpeg", ".gif", ".webp"}
    if path.suffix.lower() in {".docx", ".xlsx", ".pptx", ".odt", ".ods", ".odp", ".zip"}:
        raise ApiError(415, "This document type has no inline preview. "
                       "Download it or open it with an app instead.", file=info)
    if path.suffix.lower() == ".pdf":
        if path.stat().st_size > 30_000_000:
            raise ApiError(413, "PDF preview is limited to 30 MB. Use Download or Open in app.", file=info)
        with path.open("rb") as stream:
            if not stream.read(5).startswith(b"%PDF-"):
                raise ApiError(415, "This file does not look like a PDF.", file=info)
        return {**info, "kind": "pdf", "size": path.stat().st_size}
    limit = IMAGE_MAX if image else TEXT_PREVIEW_MAX
    try:
        size = path.stat().st_size
        if size > limit:
            raise ApiError(413, f"This file is too large to preview (limit {limit // 1_000_000} MB). "
                           "Download it or open it with an app instead.", file=info)
        if image:
            return {**info, "kind": "image", "size": size}
        with path.open("rb") as f:
            data = f.read(limit + 1)
        if len(data) > limit:
            raise ApiError(413, "This file grew beyond the preview limit. Download it instead.", file=info)
        text = data.decode("utf-8-sig")
        if any(ord(c) < 32 and c not in "\n\r\t\f" for c in text):
            raise ValueError
    except (UnicodeError, ValueError):
        raise ApiError(415, "This is a binary file or not UTF-8 text. "
                       "Download it or open it with an app instead.", file=info) from None
    except OSError:
        raise ApiError(404, "This file could not be found or read.") from None
    if path.suffix.lower() in (".csv", ".tsv"):
        try:
            table = workbench.sheet_preview(text, path)
        except workbench.WorkbenchError as exc:
            raise ApiError(exc.status, str(exc), file=info) from None
        return {**info, "kind": "csv", "size": len(data), **table}
    return {**info, "kind": "html" if info["can_browse"] else "text", "size": len(data), "text": text}


def linked_file_action(path: Path, action: str, *, browser_url: str = "", editor: str = "code") -> None:
    info = linked_file_info(path)
    if action not in ("open", "reveal", "preview", "browser", "editor"):
        raise ApiError(400, "Unknown file action.")
    if action == "open" and not info["can_open"]:
        raise ApiError(415, "This type of file is not opened automatically. Use Show in folder or Download instead.")
    if action == "preview" and not info["can_preview"]:
        raise ApiError(415, "Preview is available for PDFs and images on macOS.")
    if action == "browser" and (not info["can_browse"] or not browser_url):
        raise ApiError(415, "Open in browser is available for HTML pages.")
    if action == "editor" and (not info["can_edit"] or editor not in ("code", "cursor", "windsurf", "zed")):
        raise ApiError(415, "Choose a supported editor and a text or code file.")
    target = browser_url if action == "browser" else str(path)
    if action == "editor":
        apps = {"code": "Visual Studio Code", "cursor": "Cursor", "windsurf": "Windsurf", "zed": "Zed"}
        # GUI installations on macOS need not install the optional shell command.
        args = ["/usr/bin/open", "-a", apps[editor], str(path)] if sys.platform == "darwin" else [editor, str(path)]
    elif sys.platform == "darwin":
        args = ["/usr/bin/open", *({"reveal": ["-R"], "preview": ["-a", "Preview"]}.get(action, [])), target]
    elif sys.platform == "win32":
        args = ["explorer.exe", "/select,", str(path)]
    else:
        args = ["xdg-open", str(path.parent) if action == "reveal" else target]
    try:
        if sys.platform == "win32" and action in ("open", "browser"):
            os.startfile(target)
            return
        # Paths are absolute, separate argv entries: spaces, quotes and shell syntax are just filename characters.
        result = subprocess.run(args, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL, timeout=10)
        if result.returncode:
            raise ApiError(409, "The system could not open this file. Check that a suitable application is installed.")
    except (OSError, subprocess.TimeoutExpired):
        raise ApiError(409, "The system could not open this file. Use Download or Copy path instead.") from None


class Hub:
    """What one server process holds: the token, the folder it was started in, and the sessions it has open."""

    def __init__(self, cwd: Path) -> None:
        self.cwd = cwd.resolve()
        self.token = secrets.token_urlsafe(24)
        self.tickets: dict[str, tuple[str, float]] = {}
        self.controllers: dict[str, Controller] = {}
        self._readers: Counter[Controller] = Counter()
        self._recent: dict[Controller, int] = {}
        self._resume_at: dict[str, int] = {}
        self.lock = threading.Lock()
        self.chatgpt_check = ChatGPTCheck()
        self._signin_lock = threading.Lock()
        self._signin_sequence = 0
        self._signin_cancel = threading.Event()
        self.signin: dict[str, Any] = {}             # the ChatGPT sign-in under way, if any: its address, how it ended
        self.build = ""                              # set by a background server (daemon.py), for its client
        self.active = time.time()                    # the last request: a background server ends once idle
        self.workbench = workbench.Workbench(self)
        self.html_previews = HTMLPreviews()
        self._search_cache = SearchCache()
        self._session_index = session.SessionIndex()
        self._lifecycle = threading.RLock()
        self._stopping = False
        self._writes = 0
        self.on_shutdown: Any = None                 # a background server: how /api/shutdown stops it

    def issue_ticket(self, scope: str, held: str = "") -> str:
        """A value for one GET scope, so an image/PDF/EventSource URL does not have to carry the session token.

        *held* is the ticket the page already has for this scope. While it is still good it is given more time
        rather than replaced, so the URLs the page built with it (an image not loaded yet, the event stream when it
        reconnects) stay good for as long as the page is open, and run out once it stops asking."""
        with self.lock:
            now = time.time()
            self.tickets = {value: item for value, item in self.tickets.items() if item[1] > now}
            ticket = held if held and self.tickets.get(held, ("", 0.0))[0] == scope else secrets.token_urlsafe(24)
            self.tickets[ticket] = (scope, now + TICKET_TTL_S)
        return ticket

    def ticket_allows(self, ticket: str, path: str) -> bool:
        with self.lock:
            item = self.tickets.get(ticket)
            if not item or item[1] <= time.time():
                self.tickets.pop(ticket, None)
                return False
            scope = item[0]
        if scope == "/api/workbench/bootstrap.js":
            return path == scope
        if scope.startswith("/api/sessions/") and scope.endswith("/") and path.startswith(scope):
            # A ticket that ends up in a copied image URL must not read the whole session.
            return path[len(scope):].split("/", 1)[0] in TICKET_ROUTES
        return False

    @contextmanager
    def changing(self) -> Iterator[None]:
        # Fence admission, not execution: an interrupt must run concurrently with the command it stops.
        with self._lifecycle:
            if self._stopping:
                raise ApiError(503, "The local service is stopping. Reconnect before retrying.")
            self._writes += 1
        try:
            yield
        finally:
            with self._lifecycle:
                self._writes -= 1

    def begin_shutdown(self, idle: float | None = None) -> bool:
        # No POST can start between the last busy check and the end of the HTTP serve loop.
        with self._lifecycle:
            ready = not self.busy() if idle is None else self.idle_for() >= idle
            if self._stopping or not ready:
                return False
            self._stopping = True
            return True

    def busy(self) -> bool:
        """A build replacement must not interrupt a write, turn, command, terminal or browser sign-in."""
        with self._lifecycle:
            if self._writes:
                return True
        with self.lock:
            running = any(c.busy or c.shell_proc is not None for c in self.controllers.values())
        return running or self.workbench.terminals_running() or self._signing_in()

    def idle_for(self) -> float:
        """How long nothing has run and no page has been open (0 while either)."""
        with self.lock:
            watched = any(c.streams or c.listeners for c in self.controllers.values())
        if self.busy() or watched:
            self.active = time.time()
            return 0.0
        return time.time() - self.active

    def folder(self, raw: Any) -> Path:
        path = Path(str(raw)).expanduser() if raw else self.cwd
        if not path.exists():
            raise ApiError(400, f"{path} does not exist.")
        if not path.is_dir():
            raise ApiError(400, f"{path} is not a folder.")
        return path.resolve()

    def location(self, data: dict[str, Any]) -> Path | None:
        """An explicit No project selection is different from omitting cwd (the server's launch folder)."""
        if data.get("no_project") in (True, "1") or ("project" in data and data["project"] is None):
            return None
        return self.folder(data.get("cwd"))

    def _lookup(self, sid: str) -> Controller:
        """Called under the hub lock. Reopening a retired session requires a fresh snapshot, even at cursor 0."""
        c = self.controllers.get(sid)
        if c is not None and not c.closed:
            return c
        if c is not None:
            del self.controllers[sid]
            self._recent.pop(c, None)
            self._readers.pop(c, None)
        d = session.sessions_dir() / sid
        if "/" in sid or sid in (".", "..") or not (d / "session.json").is_file():
            raise ApiError(404, "No such session.")
        c = self.controllers[sid] = Controller(d, Path(session.info(d).get("cwd") or self.cwd))
        c.seq = self._resume_at.pop(sid, 0)
        self._readers[c] = 0
        return c

    def controller(self, sid: str) -> Controller:
        """A writer may have queued edits, an undo checkpoint or other state that cannot be reloaded from disk."""
        with self.lock:
            c = self._lookup(sid)
            self._readers.pop(c, None)
            self._recent.pop(c, None)
            return c

    @contextmanager
    def view(self, sid: str) -> Iterator[Controller]:
        """Only read-only visits may expire. Hold a reference until the HTTP response or event stream ends."""
        with self.lock:
            c = self._lookup(sid)
            if c in self._readers:
                self._readers[c] += 1
                self._recent.pop(c, None)
        try:
            yield c
        finally:
            with self.lock:
                if c in self._readers:
                    self._readers[c] -= 1
                    if not self._readers[c]:
                        self._cache_read(c)

    def _cache_read(self, current: Controller) -> None:
        try:
            size = (current.dir / "transcript.json").stat().st_size
        except OSError:
            size = 0
        self._recent[current] = size
        total = sum(self._recent.values())
        # Even a large snapshot needs to live until the subsequent event subscription can attach.
        for c, weight in list(self._recent.items()):
            if len(self._recent) <= RECENT_READS and total <= RECENT_READ_BYTES:
                break
            if c is current or not c.lock.acquire(blocking=False):
                continue
            try:
                if c.busy or c.elsewhere or c.streams or c.listeners or c.shell_proc is not None:
                    continue
                c.closed = True
                sid = c.dir.name
                self._resume_at[sid] = c.seq + 1
                del self.controllers[sid], self._recent[c], self._readers[c]
                total -= weight
            finally:
                c.lock.release()

    def listed_sessions(self) -> list[dict[str, Any]]:
        found = session.all_sessions(self._session_index)
        known = {s["id"] for s in found}
        with self.lock:                     # a first message being set up (snapshot, files) is not on disk yet
            starting = [c for c in self.controllers.values() if c.busy and c.dir.name not in known]
        for c in starting:
            s = session.info(c.dir)
            if s:
                found.append({**s, "asked": c.asked_at or s["asked"]})
        found.sort(key=lambda s: s["asked"], reverse=True)
        return found

    def projects(self, cwd: Path | None, limit: int = MAX_LISTED, every: Any = (),
                 found: list[dict[str, Any]] | None = None, *,
                 settings: dict[str, Any] | None = None) -> list[dict[str, Any]]:
        """The sidebar's projects, each a folder with its sessions: every folder an interactive session was started
        in and every folder added by hand, less the ones taken off the list. *cwd*, the folder being looked at, is
        always there. Folders with sessions come first, the one written to last at the top (a session that is working
        does not move it), then folders without a session yet. The first *limit* projects are listed, each with its
        first MAX_LISTED sessions, or all of them for a folder in *every* (the page asked for them); pinned sessions
        come first in their project, and archived ones are left out (search finds them)."""
        saved = (session.load_settings() if settings is None else settings).get("web_projects") or {}
        rows: dict[str, list[dict[str, Any]]] = {}
        found = self.listed_sessions() if found is None else found
        archived: dict[str, int] = {}
        for s in found:
            folder = session.project_path(s)
            if s.get("interactive") and folder:          # a worktree's conversations are listed under its project
                if s.get("archived"):
                    archived[folder] = archived.get(folder, 0) + 1
                    rows.setdefault(folder, [])
                    continue
                rows.setdefault(folder, []).append(self.row(s))
        for listed in rows.values():
            listed.sort(key=lambda r: not r["pinned"])         # stable: pinned first, each part newest first
        fresh = [p for p in dict.fromkeys(([str(cwd)] if cwd else []) + list(reversed(saved.get("added") or [])))
                 if p not in rows and Path(p).is_dir()]
        hidden = set(saved.get("hidden") or []) - {str(cwd)}
        every = set(every)
        shown = [p for p in list(rows) + fresh if p not in hidden]
        # two folders of one name (~/a/proj, ~/b/proj) read as two "proj": the one above tells them apart
        names = [Path(p).name or p for p in shown]
        counts = Counter(names)
        return [{"path": p, "name": f"{Path(p).parent.name}/{n}" if counts[n] > 1 and Path(p).parent.name else n,
                 "missing": not Path(p).is_dir(),
                 "sessions": rows.get(p, []) if p in every else rows.get(p, [])[:MAX_LISTED],
                 "count": len(rows.get(p, [])), "archived": archived.get(p, 0)}
                for p, n in list(zip(shown, names))[:max(limit, 1)]]

    def row(self, s: dict[str, Any]) -> dict[str, Any]:
        """A session as the sidebar lists it."""
        c = self.controllers.get(s["id"])
        folder = session.project_path(s)
        return {"id": s["id"], **session.title_fields(s), "updated": s["updated"], "asked": s["asked"],
                "project": Path(folder).name if folder else "No project",
                "branch": (s.get("worktree") or {}).get("branch") or "",
                "calls": s.get("turns", 0), "busy": bool(c and (c.busy or c.elsewhere)),
                "pinned": bool(s.get("pinned")), "archived": bool(s.get("archived"))}

    def flag(self, sid: str, name: str, on: bool) -> None:
        """Pin a session to the top of its project, or archive it out of the list (search still finds it). Kept in
        its session.json, as its title is."""
        c = self.controller(sid)
        with c.lock:
            c.ensure_open()
            path = c.dir / "session.json"
            data = json.loads(path.read_text(encoding="utf-8"))
            if on:
                data[name] = True
            else:
                data.pop(name, None)
            if name == "archived" and on:
                data.pop("pinned", None)                         # an archived session is out of the list, pins too
            session.write_existing_json(path, data)
            c.emit({"type": "flags", "state": c.state()})

    def search(self, q: str, limit: int = 40, *, found: list[dict[str, Any]] | None = None) -> list[dict[str, Any]]:
        """Search titles, project names and visible messages, including archived sessions, newest first."""
        needle = q.strip().lower()
        if not needle or limit <= 0:
            return []
        hits: list[dict[str, Any]] = []
        for s in self.listed_sessions() if found is None else found:
            if not (s.get("interactive") and s.get("cwd")):
                continue
            row = self.row(s)
            line = ""
            if (needle not in row["title"].lower() and needle not in row["project"].lower()
                    and not (row.get("image_title") and needle in session.display_title(row, True))):
                line = self._search_cache.excerpt(s["path"], needle)
                if not line:
                    continue
            hits.append({**row, "line": line})
            if len(hits) >= limit:
                break
        return hits

    def search_results(self, q: str, cwd: Path | None) -> dict[str, Any]:
        if not q.strip():
            return {"hits": [], "projects": []}
        found = self.listed_sessions()
        return {"hits": self.search(q, found=found), "projects": self.found_projects(q, cwd, found=found)}

    def list_project(self, raw: Any, listed: bool) -> str:
        """Put a folder on the sidebar's list of projects, or take it off. Its sessions are not touched."""
        path = str(self.folder(raw)) if listed else str(raw or "")
        if not path:
            raise ApiError(400, "Which folder?")
        saved = session.load_settings().get("web_projects") or {}
        added = [p for p in saved.get("added") or [] if p != path]
        hidden = [p for p in saved.get("hidden") or [] if p != path]
        session.save_setting("web_projects", {"added": added + [path] if listed else added,
                                              "hidden": hidden if listed else hidden + [path]})
        return path

    def found_projects(self, q: str, cwd: Path | None, *,
                       found: list[dict[str, Any]] | None = None) -> list[dict[str, Any]]:
        """The sidebar's projects whose folder name has *q* in it, for the search to offer them."""
        needle = q.strip().lower()
        if not needle:
            return []
        return [{"path": p["path"], "name": p["name"], "count": p["count"]}
                for p in self.projects(cwd, limit=10**6, found=found)
                if needle in p["name"].lower() and not p["missing"]][:10]

    def overview(self, cwd: Path | None, limit: int = MAX_LISTED, every: Any = (),
                 *, include_choices: bool = False) -> dict[str, Any]:
        found = self.listed_sessions()
        # The folder can become a repository and its trust can change between requests.
        settings = session.load_settings()
        root, in_git = session.project_location(cwd) if cwd else (None, False)
        projects = self.projects(cwd, limit=10**6, every=every, found=found, settings=settings)
        listed = {p["path"] for p in projects}           # a project taken off the sidebar takes its pins with it
        loose = [s for s in found if s.get("interactive") and session.project_path(s) is None]
        archived = sum(bool(s.get("archived")) for s in loose)
        loose = sorted((self.row(s) for s in loose if not s.get("archived")), key=lambda r: not r["pinned"])
        no_project = {"path": None, "name": "No project", "missing": False,
                      "sessions": loose if None in every else loose[:MAX_LISTED],
                      "count": len(loose), "archived": archived}
        # every pinned conversation, from any project or none, also above both lists: newest first, as found is
        pinned = [self.row(s) for s in found if s.get("interactive") and s.get("pinned") and not s.get("archived")
                  and (session.project_path(s) is None or session.project_path(s) in listed)]
        total, projects = len(projects), projects[:max(limit, 1)]
        rows = next((p["sessions"] for p in projects if p["path"] == str(cwd)), []) if cwd else no_project["sessions"]
        fresh = session.new_config(cwd or self.cwd, interactive=True, settings=settings)
        ready, method = self.ready(settings), login_method(fresh)
        extra = {}
        if include_choices:
            extra["connection_choices"] = [item for cid, p in settings.get("connections", {}).items()
                                           if (item := connections.choice(cid, p)) is not None]
        return {**extra, "version": __version__, "message_modes": ["steer", "queue"],
                "cwd": str(cwd) if cwd else None, "no_project": no_project,
                "home": str(Path.home()), "sessions": rows,
                "image_input_max": attachments.INPUT_MAX, "image_max_bytes": attachments.budget(fresh),
                "model": fresh.get("model"), "reasoning_effort": fresh.get("reasoning_effort"),
                "models_scope": presentation.models_scope(fresh), "service": presentation.service_text(fresh),
                "connection": fresh.get("connection_id") or "current",
                # An open conversation can still use a different connection from the new-session default.
                "connection_names": {cid: profile["name"] for cid, profile in settings.get("connections", {}).items()
                                     if isinstance(profile, dict) and isinstance(profile.get("name"), str)},
                "projects": projects, "projects_total": total, "pinned": pinned,
                "trust": session.project_trust(root, settings) if root else None,
                "project": str(root) if root else None,
                "efforts": session.model_efforts(fresh), "default_efforts": list(presentation.EFFORTS),
                "theme": settings.get("web_theme") or "dark",
                "native_diagram_guide": settings.get("native_diagram_guide") is not False,
                # not set, the page shows thoughts as text (the terminal, short of room, shows their titles); the
                # work of a turn is folded into one line either way
                "show_thinking": settings.get("show_thinking") or "full",
                "ready": ready, "login_method": method,
                "chatgpt_check": self.chatgpt_check.offer(fresh) if ready and method == "chatgpt" else None,
                "git": in_git}

    def ready(self, settings: dict[str, Any]) -> bool:
        """Whether a new session would have something to sign its requests with."""
        cfg = {k: settings.get(k) for k in ("provider", "api_base", "api_key_env", "auth")}
        if settings.get("gateway"):
            return True
        if settings.get("active_connection"):
            from freehand import connections
            return connections.credential(settings)["ready"]
        return session.credentials_problem({k: v for k, v in cfg.items() if v is not None}) is None

    def credentials(self) -> list[dict[str, Any]]:
        """Every credential Freehand could use; never the credentials themselves."""
        store = auth.Store()
        acct = store.active() or {}
        signed_in = bool(acct.get("refresh_token"))
        rows = [{"id": "chatgpt", "label": "ChatGPT", "present": signed_in, "source": "sign-in" if signed_in else "",
                 "detail": str(acct.get("email") or acct.get("plan") or "") if signed_in else "", "primary": True}]
        rows[0]["name"] = "ChatGPT"
        from freehand.runtime import copilot
        ready = copilot.ready()
        rows.append({"id": "copilot", "name": "GitHub Copilot", "label": "GitHub Copilot",
                     "present": ready, "source": "sign-in" if ready else "",
                     "detail": copilot.cached_status().get("login", ""), "provider": providers.COPILOT,
                     "primary": True})
        saved = store.api_keys()
        for name, (label, prov, env) in KEYS.items():
            source = "environment" if os.environ.get(env) else "saved" if saved.get(env) else ""
            rows.append({"id": name, "label": label, "name": session.SERVICES[name]["label"], "present": bool(source),
                         "source": source, "detail": env, "provider": prov,
                         "primary": name in ("openai", "anthropic")})
        google = auth.google_problem() is None                  # Vertex AI: the Google Cloud sign-in, no key
        for name, spec in session.SERVICES.items():
            if spec.get("auth") == "google":
                rows.append({"id": name, "label": spec["label"], "name": spec["label"], "present": google,
                             "source": "sign-in" if google else "", "detail": "Google Cloud sign-in",
                             "provider": spec["provider"], "primary": False})
        return rows

    @staticmethod
    def current_service(s: dict[str, Any]) -> str | None:
        """Which row of credentials() new sessions use: None for a gateway or an endpoint of the person's own."""
        if s.get("gateway"):
            return None
        name = str(s.get("provider") or providers.RESPONSES)
        try:
            own = providers.get(name).api_base.rstrip("/")
        except Exception:                       # a provider this version does not know: not one of the rows
            return None
        base = str(s.get("api_base") or own).rstrip("/")
        if name == providers.COPILOT:
            return "copilot"
        if name == providers.RESPONSES and base == own:
            return "chatgpt" if plan_signs(s) else "openai"
        return session.service_of(name, base)

    def settings(self, cwd: Path | None) -> dict[str, Any]:
        """What the settings panel shows: credentials, the defaults of new sessions, MCP servers, skills."""
        from freehand import connections
        s = session.load_settings()
        user = session.user_file()
        root = session.project_location(cwd)[0] if cwd and s.get("projects") else None
        trusted = root is not None and session.project_trust(root, s) is True
        return {"credentials": self.credentials(),
                "signin": {k: self.signin.get(k) for k in ("url", "error", "done", "code", "service")},
                "provider": s.get("provider") or providers.RESPONSES,
                "model": session.new_config(cwd or self.cwd, interactive=True, settings=s).get("model"),
                "current": self.current_service(s),
                "gateway": bool(s.get("gateway")), "api_base": s.get("api_base"),
                "connection_name": (s.get("connections", {}).get(s.get("active_connection")) or {}).get("name"),
                "connection_credential": connections.credential(s),
                "values": {k: s.get(k) for k in SETTINGS},
                "mcp": [{"name": n, "target": mcp.describe(spec), "kind": "url" if spec.get("url") else "command"}
                        for n, spec in mcp.servers(s).items()],
                "skills": session.skills(cwd or auth.home(), project=trusted, project_root=root),
                "instructions": str(user) if user else None, "home": str(auth.home()), "version": __version__,
                "paths": {"config": str(session.settings_path()), "sessions": str(session.sessions_dir())}}

    def save_key(self, service: str, key: str, make_default: bool = False) -> None:
        """An API key typed into the page: kept in auth.json like `noic login <service>` keeps it. The only
        credential there is (or when *make_default* is set) becomes what new sessions use."""
        if service not in KEYS or not key.strip():
            raise ApiError(400, "No key was given.")
        _, provider, env = KEYS[service]
        store = auth.Store()
        from freehand.runtime import copilot
        others = store.has_login() or copilot.ready() or any(providers.api_key(v[2]) for v in KEYS.values())
        preset = self.preset(service) if make_default or not others else None
        store.set_api_key(env, key.strip())
        if preset is not None:
            session.set_default_provider(provider, preset)

    def use_service(self, service: str) -> None:
        """Make an already-configured built-in service (or chatgpt) the default for new sessions."""
        if service == "copilot":
            session.set_default_provider(providers.COPILOT)
            return
        if service == "chatgpt":
            session.set_default_provider(providers.RESPONSES, self.preset(service))
            return
        if service not in KEYS:
            raise ApiError(400, f"Unknown service {service!r}.")
        session.set_default_provider(KEYS[service][1], self.preset(service))

    @staticmethod
    def preset(service: str) -> dict[str, Any]:
        """The settings that pick *service* out of the others on its provider. The sign-in and an OpenAI key share
        one provider, and auth says which of the two signs (without it the sign-in always would)."""
        if service == "chatgpt":
            return {"auth": "auto"}
        if service == "openai":
            return {"auth": "api_key"}
        try:
            return session.service_settings(service)
        except ValueError as exc:            # an Azure resource's name: asked for where a connection is added
            raise ApiError(400, f"{exc} Add it in Settings → Models.") from None

    def sign_out(self, service: str) -> None:
        store = auth.Store()
        if service in KEYS:
            store.set_api_key(KEYS[service][2], None)
        elif service == "copilot":
            from freehand.runtime import copilot
            try:
                copilot.invoke("logout")
            except copilot.CopilotError as exc:
                raise ApiError(400, str(exc)) from None
        elif service == "chatgpt":
            auth.logout(store)
        else:
            raise ApiError(400, "There is no such credential.")

    def sign_in_copilot(self, allow_plaintext: bool = False) -> dict[str, Any]:
        from freehand.runtime import copilot
        if not copilot.available():
            raise ApiError(400, copilot.INSTALL)
        if not allow_plaintext:
            # Nothing is started: the page asks first, so that no device code is issued for a sign-in that the
            # runtime, its keychain turned off, could then only keep in a file the person never agreed to.
            return {"service": "copilot", "consent": str(copilot.storage()), "url": None, "code": None,
                    "error": None, "done": False}
        state: dict[str, Any] = {"url": None, "code": None, "error": None, "done": False, "service": "copilot"}
        ready = threading.Event()

        def notify(message: dict) -> None:
            if message.get("login"):
                state.update(message["login"])
                ready.set()

        def run() -> None:
            try:
                result = copilot.invoke("login", notify=notify, timeout=600, data={"allow_plaintext": True})
                if not result.get("authenticated"):
                    raise copilot.CopilotError("GitHub Copilot sign-in was not completed.")
                state["done"] = True
            except copilot.CopilotError as exc:
                state["error"] = str(exc)
            except Exception:
                state["error"] = "Could not sign in with GitHub Copilot. Check the SDK installation and network."
            finally:
                ready.set()
        with self._signin_lock:
            if self._signing_in():
                if self.signin.get("service") != "copilot":
                    raise ApiError(409, "Finish the pending sign-in first.", code="signin_in_progress")
                return dict(self.signin)
            self.signin = state
        threading.Thread(target=run, name="freehand-copilot-signin", daemon=True).start()
        ready.wait(1)
        return dict(state)

    def _signing_in(self) -> bool:
        return bool(self.signin) and not (self.signin.get("done") or self.signin.get("error"))

    def signin_status(self) -> dict[str, Any]:
        """Poll the attempt without transmitting a browser link, device code, account or credential."""
        with self._signin_lock:
            if not self.signin:
                return {"phase": "idle"}
            if self.signin.get("service") == "copilot":
                phase = "pending" if self._signing_in() else "done" if self.signin.get("done") else "failed"
                return {"service": "copilot", "phase": phase}
            return {key: self.signin.get(key) for key in ("attempt", "service", "phase", "error_code")}

    def cancel_signin(self, attempt: Any) -> dict[str, Any]:
        with self._signin_lock:
            if (type(attempt) is not int or not self._signing_in() or self.signin.get("service") != "chatgpt"
                    or self.signin.get("attempt") != attempt):
                raise ApiError(409, "This sign-in is no longer pending.", code="signin_changed")
            self._signin_cancel.set()
            self.signin.update(phase="cancelling", url=None)
            return {"attempt": attempt, "phase": "cancelling", "service": "chatgpt"}

    def sign_in(self) -> dict[str, Any]:
        """Start the ChatGPT browser flow once. Separate windows may share its pending callback."""
        ready = threading.Event()
        cancel = threading.Event()
        with self._signin_lock:
            if self._signing_in():
                if self.signin.get("service") != "chatgpt":
                    raise ApiError(409, "Finish the pending sign-in first.", code="signin_in_progress")
                return dict(self.signin)
            self._signin_sequence += 1
            state: dict[str, Any] = {"url": None, "error": None, "done": False, "phase": "pending",
                                     "attempt": self._signin_sequence, "service": "chatgpt"}
            self.signin = state
            self._signin_cancel = cancel

        def opened(url: str) -> None:
            with self._signin_lock:
                if not cancel.is_set():
                    state["url"] = url
            ready.set()

        def run() -> None:
            try:
                auth.login(auth.Store(), open_browser=opened, notify=lambda text: None, cancel=cancel)
            except Exception as exc:  # Do not expose callback parameters or the body of a provider error.
                error, code = "Could not sign in with ChatGPT. Please try again.", "sign_in_failed"
                if isinstance(exc, auth.AuthError) and "timed out" in str(exc):
                    error, code = "ChatGPT sign-in timed out.", "timeout"
                elif isinstance(exc, auth.AuthError) and "different account" in str(exc):
                    error, code = "Use the same account or run noic login --new-account.", "different_account"
                with self._signin_lock:
                    if cancel.is_set():
                        state.update(phase="cancelled", error="Sign-in cancelled.", error_code="cancelled", url=None)
                    else:
                        state.update(phase="failed", error=error, error_code=code, url=None)
            else:
                with self._signin_lock:
                    state.update(phase="done", done=True, url=None)
            finally:
                ready.set()

        threading.Thread(target=run, name="freehand-signin", daemon=True).start()
        ready.wait(2)
        with self._signin_lock:
            return dict(state)

    def removable(self, c: Controller) -> list[workbench.Terminal]:
        c.idle()
        if c.shell_proc is not None:
            raise ApiError(409, "Stop the shell command before deleting this session.")
        owned = [t for t in list(self.workbench.terminals.values()) if t.owner == c.dir.name]
        if any(t.process.poll() is None for t in owned):
            raise ApiError(409, "Close this conversation's integrated terminals before deleting it.")
        return owned

    def removal_preview(self, c: Controller) -> dict:
        with c.lock:
            self.removable(c)
            try:
                before = session.review_revision(c.dir)
                record = session.info(c.dir)
                if not record or before != session.review_revision(c.dir):
                    raise session.RemovalChanged()
            except (OSError, session.RemovalChanged):
                raise ApiError(409, str(session.RemovalChanged()), "session_changed") from None
            return {"id": c.dir.name, **session.title_fields(record), "project": session.project_path(record),
                    "revision": before}

    def remove(self, sid: str, expected: str | None = None, *, preserve_id: bool = False) -> dict[str, str]:
        """Take a session out of the list. Its directory is moved to trash/ under Freehand's home, not deleted."""
        c = self.controller(sid)
        with c.lock:
            owned = self.removable(c)
            try:
                target, revision = session.trash_with_receipt(c.dir, expected, preserve_id=preserve_id)
            except session.TrashCollision as exc:
                raise ApiError(409, str(exc), "trash_collision") from None
            except session.RemovalChanged as exc:
                raise ApiError(409, str(exc), "session_changed") from None
            except (OSError, RuntimeError) as exc:
                raise ApiError(409, f"Could not move this session to trash. {exc}") from None
            for terminal in owned:
                self.workbench.terminals.pop(terminal.id, None)
            c.closed = True
            c.suggestions.detach()
            c.emit({"type": "deleted"})
        with self.lock:
            if self.controllers.get(sid) is c:
                del self.controllers[sid]
        return {"id": target.name, "revision": revision}

    def files(self, cwd: Path, q: str) -> list[str]:
        """Paths in *cwd* that match what was typed after an @, best first: git's own list where there is one."""
        try:
            # -z: without it Git quotes and escapes a name with non-ASCII bytes, a quote, a backslash or a tab
            out = subprocess.run([*session.GIT, "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
                                 cwd=cwd, capture_output=True, encoding="utf-8", errors="replace", timeout=10)
            names = [n for n in out.stdout.split("\0") if n] if out.returncode == 0 else None
        except (OSError, subprocess.TimeoutExpired):
            names = None
        if names is None:
            names = []
            for root, dirs, found in os.walk(cwd):
                dirs[:] = [d for d in dirs if not d.startswith(".") and d not in ("node_modules", "__pycache__")]
                names += [os.path.relpath(os.path.join(root, f), cwd) for f in found]
                if len(names) > FILES_MAX:
                    break
        q = q.lower()
        hits = [n for n in names[:FILES_MAX] if q in n.lower()]
        hits.sort(key=lambda n: (q not in os.path.basename(n).lower(), not os.path.basename(n).lower().startswith(q),
                                 len(n)))
        return hits[:30]

    def commands(self, cwd: Path | None, c: Controller | None) -> list[dict[str, str]]:
        """The slash commands that are messages (usercommands.py), for the page's `/` menu: the project's own only
        where the session (or, before there is one, the folder) is trusted, as for its skills."""
        project = (c.agent.cfg.get("project_instructions", True) is not False if c
                   else cwd is not None and session.trust(cwd) is True)
        return [{k: cmd[k] for k in ("name", "description", "kind")}
                for cmd in usercommands.available(c.cwd if c else cwd or auth.home(), project, PAGE_COMMANDS)]

    def expand(self, c: Controller, text: str) -> str:
        """A message that starts with the name of a command (`/review this`): the text it stands for. Anything else
        is sent as it was written."""
        if not text.lstrip().startswith("/"):
            return text
        project = c.agent.cfg.get("project_instructions", True) is not False
        return usercommands.expand(c.cwd, text, project, PAGE_COMMANDS) or text

    def create(self, cwd: Path | None, worktree: Any = None) -> Controller:
        """A new session in *cwd*, started as the terminal interface starts one: whether the folder's AGENTS.md and
        skills are loaded follows whether it is trusted, and a folder nobody has decided about is asked about first
        (code "needs_trust")."""
        if self.workbench.config_problem():
            raise ApiError(409, "Fix the invalid configuration in Service health before starting a conversation.")
        if cwd is not None and session.trust(cwd) is None:
            raise ApiError(409, "Do you trust the files in this folder?", "needs_trust",
                           project=session.project_key(cwd))
        if worktree and cwd is not None:              # a branch and folder of its own, then the session in it
            if not isinstance(worktree, dict):
                raise ApiError(400, "Invalid worktree.")
            from freehand import gitflow
            base = str(worktree.get("base") or "")
            target = gitflow.new_worktree(cwd, worktree.get("branch"), base)
            d = session.create(target, interactive=True, worktree={"project": cwd, "branch": worktree["branch"],
                                                                   "base": base}, web=True)
        else:
            d = session.create(cwd, interactive=True, web=True)
        if str(cwd) in ((session.load_settings().get("web_projects") or {}).get("hidden") or []):
            self.list_project(cwd, True)              # worked in again: it is a project of the sidebar again
        with self.lock:
            self.controllers[d.name] = Controller(d, Path(session.info(d)["cwd"]))
            return self.controllers[d.name]


def unexpected(exc: Exception) -> dict[str, Any]:
    """A failure nobody planned for, said as one: what to do first, and the technical detail kept apart for a bug
    report rather than shown as the message."""
    return {"error": "Something went wrong in Freehand's local service. Try again; if it happens again, Service "
                     "health in Settings has diagnostics to copy.",
            "detail": f"{exc.__class__.__name__}: {exc}"[:2000], "code": "error"}


class Handler(BaseHTTPRequestHandler):
    server_version = "freehand"
    protocol_version = "HTTP/1.1"
    # The desktop reuses a loopback connection. Don't hold a small JSON body until the headers' ACK arrives.
    disable_nagle_algorithm = True
    hub: Hub

    def handle_one_request(self) -> None:
        # A tab may drop an idle keep-alive socket while the HTTP parser waits for the next request line.
        try:
            super().handle_one_request()
        except (ConnectionResetError, ConnectionAbortedError, BrokenPipeError):
            self.close_connection = True

    def log_message(self, *args: Any) -> None:     # the terminal that started the server stays quiet
        pass

    # ---- who is asking -------------------------------------------------------------------------------------------- #
    def own_origin(self) -> set[str]:
        port = self.server.server_address[1]
        return {f"http://127.0.0.1:{port}", f"http://localhost:{port}"}

    def own_host(self) -> bool:
        """The Host header must be this server's own, before any static file is served too (DNS rebinding)."""
        return f"http://{self.headers.get('Host', '')}" in self.own_origin()

    def allowed(self, changing: bool, query: dict[str, str] | None = None, path: str = "") -> bool:
        if not self.own_host():
            return False
        origin = self.headers.get("Origin")
        if origin is not None and origin not in self.own_origin():
            return False
        if changing and (self.headers.get("Content-Type") or "").split(";")[0].strip() != "application/json":
            return False                              # a plain form posted from another page cannot be JSON
        if not changing and query:
            ticket = str(query.get("ticket") or "")
            if ticket and self.hub.ticket_allows(ticket, path):
                return True                           # EventSource, images, PDF frames and downloads cannot set headers
        given = ""
        bearer = self.headers.get("Authorization") or ""
        if bearer.startswith("Bearer "):
            given = bearer[7:]
        return hmac.compare_digest(given.encode(), self.hub.token.encode())

    # ---- replies -------------------------------------------------------------------------------------------------- #
    def reply(self, status: int, body: bytes, content_type: str, headers: dict[str, str] | None = None) -> None:
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        if self.close_connection:                     # so the browser opens another for what it sends next
            self.send_header("Connection", "close")
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        # The operation has finished. Sending a second error response on a closed socket cannot report it.
        try:
            self.end_headers()
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            self.close_connection = True

    def json(self, payload: Any, status: int = 200) -> None:
        self.reply(status, json.dumps(payload, ensure_ascii=False).encode("utf-8"), "application/json; charset=utf-8")

    def body(self) -> dict[str, Any]:
        raw_len = (self.headers.get("Content-Length") or "0").strip()
        try:
            n = int(raw_len)
        except ValueError:
            raise ApiError(400, "Invalid Content-Length header.") from None
        if n < 0:
            raise ApiError(400, "Invalid Content-Length header.")
        if n > BODY_MAX:
            raise ApiError(413, "The request is too large.")
        try:
            data = json.loads(self.rfile.read(n) or b"{}")
        except ValueError:
            raise ApiError(400, "The request body is not JSON.") from None
        if not isinstance(data, dict):
            raise ApiError(400, "The request body must be a JSON object.")
        return data

    # ---- routes --------------------------------------------------------------------------------------------------- #
    def do_GET(self) -> None:
        self.hub.active = time.time()
        url = urllib.parse.urlsplit(self.path)
        query = {k: v[0] for k, v in urllib.parse.parse_qs(url.query).items()}
        if not self.own_host():
            self.reply(403, b"Not this server's host.\n", "text/plain; charset=utf-8")
            return
        if url.path.startswith("/api/model-icons/") and url.path.endswith(".svg"):
            body = modelicons.svg(url.path[len("/api/model-icons/"):-4])
            if body is None:
                self.reply(404, b"No such icon.\n", "text/plain; charset=utf-8")
                return
            # Public brand assets; still behind Host so a rebound name cannot read them.
            self.reply(200, body, "image/svg+xml", {"Cache-Control": "max-age=604800",
                                                    "Content-Security-Policy": "sandbox; default-src 'none'; "
                                                                               "style-src 'unsafe-inline'"})
            return
        if url.path in STATIC:
            if url.path == "/" and "token" in query:
                ok = hmac.compare_digest(query["token"].encode(), self.hub.token.encode())
                if not ok:
                    self.reply(403, b"This link is not valid for the running server.\n", "text/plain; charset=utf-8")
                    return
            data, kind = STATIC[url.path]
            if url.path == "/":
                data = themed(data)
            self.reply(200, data, kind, {
                "Content-Security-Policy": "default-src 'self'; img-src 'self' data: blob: "
                                           # site icons of web links in replies (md.js `webIcon`)
                                           "https://www.google.com https://*.gstatic.com; "
                                           "frame-src 'self' blob: http://localhost:* http://127.0.0.1:*; "
                                           "frame-ancestors 'none'"})
            return
        if not self.allowed(changing=False, query=query, path=url.path):
            self.reply(403, b"Open NOIC with the address `noic web` printed; this one carries no sign-in.\n",
                       "text/plain; charset=utf-8")
            return
        try:
            with ExitStack() as reads:
                self.get(url.path, query, reads)
        except workbench.WorkbenchError as exc:
            self.json(exc.payload, exc.status)
        except ApiError as exc:
            self.json(exc.payload, exc.status)
        except (ControlError, session.SettingsError) as exc:
            self.json({"error": str(exc), "code": "refused", "detail": getattr(exc, "detail", "")}, 409)
        except (BrokenPipeError, ConnectionResetError):
            pass
        except Exception as exc:  # noqa: BLE001
            self.json(unexpected(exc), 500)

    def get(self, path: str, query: dict[str, str], reads: ExitStack) -> None:
        hub = self.hub

        def view(sid: str) -> Controller:
            return reads.enter_context(hub.view(sid))

        parts = [p for p in path.split("/") if p]
        if parts == ["api", "ticket"]:
            scope = str(query.get("scope") or "")
            if not (scope == "/api/workbench/bootstrap.js"
                    or re.fullmatch(r"/api/sessions/[A-Za-z0-9_.-]+/", scope)):
                raise ApiError(400, "That scope cannot receive a ticket.")
            self.json({"ticket": hub.issue_ticket(scope, str(query.get("held") or "")), "expires_in": TICKET_TTL_S})
        elif parts == ["api", "workbench", "bootstrap.js"]:
            values = json.dumps(workbench.workbench_state.read(), ensure_ascii=True).replace("<", "\\u003c")
            self.reply(200, ("window.freehandSavedState=" + values + ";").encode(), "text/javascript; charset=utf-8")
        elif len(parts) == 3 and parts[:2] == ["api", "workbench"]:
            self.json(hub.workbench.get(parts[2], query))
        elif len(parts) == 4 and parts[:2] == ["api", "sessions"] and parts[3] == "pdf":
            file = linked_file(view(parts[2]), query.get("path", ""))
            info = file_preview(file)
            if info["kind"] != "pdf":
                raise ApiError(415, "Not a PDF.")
            with file.open("rb") as stream:
                body = stream.read(30_000_001)
            if len(body) > 30_000_000:
                raise ApiError(413, "PDF is too large.")
            self.reply(200, body, "application/pdf", {"Content-Disposition": "inline",
                       "Content-Security-Policy": "sandbox; frame-ancestors 'self'"})
        elif parts == ["api", "ping"]:              # desktop heartbeat and build replacement safety
            self.json({"build": hub.build, "version": __version__,
                       "busy": hub.busy(), "pid": os.getpid()})
        elif parts == ["api", "state"]:
            limit = int(query["projects"]) if str(query.get("projects") or "").isdigit() else MAX_LISTED
            every = [p for p in str(query.get("all") or "").split("\n") if p]
            if query.get("all_no_project") == "1":
                every.append(None)
            self.json(hub.overview(hub.location(query), limit, every,
                                   include_choices=query.get("connection_choices") == "1"))
        elif parts == ["api", "models"]:              # before there is a session: what one started here could use
            cid = query.get("connection")
            if cid:                                   # another saved connection's models, grouped in the picker
                cfg = connections.picker_config(cid, hub.location(query) or hub.cwd)
            else:
                cfg = session.new_config(hub.location(query) or hub.cwd, interactive=True)
            try:
                self.json(model_lists.models_reply(cfg))
            except Exception as exc:  # noqa: BLE001  (no key, no network, a service without a model list)
                code, message = connections.discovery_error(exc)
                raise ApiError(502, message, code="discovery_" + code) from None
        elif parts == ["api", "archived"]:            # a project's archived sessions, which the list leaves out
            project = None if query.get("no_project") == "1" else str(query.get("path") or "")
            self.json({"hits": [hub.row(s) for s in hub.listed_sessions()
                                if s.get("archived") and s.get("interactive") and session.project_path(s) == project]})
        elif parts == ["api", "commands"]:
            sid = str(query.get("session") or "")
            self.json({"commands": hub.commands(hub.location(query), view(sid) if sid else None)})
        elif parts == ["api", "login"]:
            self.json({"signin": hub.signin_status()})
        elif parts == ["api", "settings"]:
            self.json(hub.settings(hub.location(query)))
        elif parts == ["api", "search"]:
            q = str(query.get("q") or "")[:200]
            self.json(hub.search_results(q, hub.location(query)))
        elif parts == ["api", "files"]:
            cwd = hub.location(query)
            self.json({"files": hub.files(cwd, query.get("q", "")) if cwd else []})
        elif len(parts) == 4 and parts[:2] == ["api", "mcp"] and parts[3] == "tools":
            spec = mcp.servers(session.load_settings()).get(parts[2])
            if spec is None:
                raise ApiError(404, "No such MCP server.")
            try:
                with mcp.open_client(parts[2], spec, timeout=30) as client:
                    tools = client.tools()
            except mcp.McpError as exc:
                raise ApiError(502, f"{parts[2]}: {exc}") from None
            self.json({"tools": [{"name": t["name"], "description": str(t.get("description") or "").strip()[:400]}
                                 for t in tools]})
        elif len(parts) == 3 and parts[:2] == ["api", "sessions"]:
            c = view(parts[2])
            self.json({"history_revision": history_revision(c), **c.snapshot(),
                       "asset_ticket": hub.issue_ticket(f"/api/sessions/{parts[2]}/"),
                       "asset_ticket_expires_in": TICKET_TTL_S})
        elif len(parts) == 5 and parts[:2] == ["api", "sessions"] and parts[3] in ("images", "queued-images"):
            c = view(parts[2])
            if parts[3] == "queued-images":
                body = c.queued_picture(parts[4])
                if body is None or not (mime := attachments.image_mime(body)):
                    raise ApiError(404, "No such image.")
                self.reply(200, body, mime, {"Cache-Control": "no-store"})
            else:
                body = saved_picture(c, parts[4], attachments.INPUT_MAX)
                kind = {"png": "image/png", "jpg": "image/jpeg", "gif": "image/gif", "webp": "image/webp"}
                self.reply(200, body, kind[parts[4].split(".")[-1]], {"Cache-Control": "private, max-age=86400"})
        elif len(parts) == 4 and parts[:2] == ["api", "sessions"] and parts[3] == "removal":
            self.json(hub.removal_preview(view(parts[2])))
        elif len(parts) == 4 and parts[:2] == ["api", "sessions"] and parts[3] == "file":
            data, kind = view(parts[2]).image_file(query.get("path", ""))
            self.reply(200, data, kind, {"Cache-Control": "no-store"})
        elif (len(parts) == 4 and parts[:2] == ["api", "sessions"]
              and parts[3] in ("file-info", "file-preview", "download")):
            path = linked_file(view(parts[2]), query.get("path", ""))
            if parts[3] == "file-info":
                self.json(linked_file_info(path))
            elif parts[3] == "file-preview":
                info = file_preview(path)
                if info["kind"] == "html":
                    info["preview_url"] = hub.html_previews.url(path)
                self.json(info)
            else:
                try:
                    with path.open("rb") as f:
                        if path.stat().st_size > DOWNLOAD_MAX:
                            raise ApiError(413, "This file is too large to download here. Use Show in folder instead.")
                        body = f.read(DOWNLOAD_MAX + 1)
                    if len(body) > DOWNLOAD_MAX:
                        raise ApiError(413, "This file is too large to download here. Use Show in folder instead.")
                except OSError:
                    raise ApiError(404, "This file could not be found or read.") from None
                # Never serve model-written HTML/SVG as our page's origin, even when opened outside the UI.
                self.reply(200, body, "application/octet-stream", {
                    "Content-Disposition": "attachment; filename=download; filename*=UTF-8''"
                                           + urllib.parse.quote(path.name, safe=""),
                    "Content-Security-Policy": "sandbox; default-src 'none'; frame-ancestors 'none'",
                })
        elif len(parts) == 4 and parts[:2] == ["api", "sessions"] and parts[3] == "check-changes":
            key = query.get("id", "")
            if not re.fullmatch("[0-9a-f]{32}", key):
                raise ApiError(400, "Invalid test run.")
            result = view(parts[2]).check_changes(key)
            if result is None:
                raise ApiError(404, "No snapshot for this test run in this session.")
            self.json(result)
        elif len(parts) == 4 and parts[:2] == ["api", "sessions"] and parts[3] == "changes":
            c = view(parts[2])
            sha = re.compile(r"[0-9a-f]{7,64}")
            for name in ("commit", "to"):
                if query.get(name) and not sha.fullmatch(query[name]):
                    raise ApiError(400, "That is not a checkpoint.")
            self.json(c.changes(query.get("commit"), query.get("to")))
        elif len(parts) == 4 and parts[:2] == ["api", "sessions"] and parts[3] == "rewind-preview":
            c = view(parts[2])
            preview = c.rewind_preview(int(query.get("n", -1)))
            try:
                hub.workbench.idle_folder(Path(c.agent.cfg.get("workdir") or c.cwd))
            except (ControlError, workbench.WorkbenchError):
                preview = {"files": [], "off": "Another conversation is working in this folder. "
                           "Only the conversation will be undone."}
            self.json(preview)
        elif len(parts) == 4 and parts[:2] == ["api", "sessions"] and parts[3] == "context":
            self.json(view(parts[2]).context())
        elif len(parts) == 4 and parts[:2] == ["api", "sessions"] and parts[3] == "export":
            c = view(parts[2])
            md = query.get("format") == "md"
            zh = query.get("lang") == "zh"
            body = session.export_markdown(c.dir, zh=zh) if md else export.export_html(c.dir, zh=zh)
            ext = "md" if md else "html"
            # named after the session's title, cleaned of what a file name cannot hold; an ASCII name for old browsers
            title = session.display_title(session.info(c.dir), zh)
            clean = re.sub(r'[\\/:*?"<>|\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069]+', "", title)
            title = re.sub(r"[\s.]+", "-", clean).strip("-_")[:80]
            title = title.encode("utf-8")[:200].decode("utf-8", errors="ignore").rstrip("-_")
            plain = re.sub(r"[^A-Za-z0-9_-]+", "", title).strip("-_") or c.dir.name
            wide = urllib.parse.quote(f"noic-{title or c.dir.name}.{ext}", safe="")
            self.reply(200, body.encode("utf-8"), "text/markdown; charset=utf-8" if md else "text/html; charset=utf-8",
                       {"Content-Disposition": f'attachment; filename="noic-{plain}.{ext}"; '
                                               f"filename*=UTF-8''{wide}",
                        "Content-Security-Policy": "sandbox"})
        elif len(parts) == 4 and parts[:2] == ["api", "sessions"] and parts[3] == "models":
            c = view(parts[2])
            try:
                cfg = c.agent.cfg.copy()
                self.json(model_lists.models_reply(cfg))
            except Exception as exc:  # noqa: BLE001  (no key, no network, a service without a model list)
                code, message = connections.discovery_error(exc)
                raise ApiError(502, message, code="discovery_" + code) from None
        elif len(parts) == 4 and parts[:2] == ["api", "sessions"] and parts[3] == "events":
            raw_after = self.headers.get("Last-Event-ID") or query.get("after")
            after = int(raw_after) if raw_after and re.fullmatch(r"[0-9]{1,20}", raw_after) else None
            self.events(view(parts[2]), after=after)
        else:
            raise ApiError(404, "Not found.")

    def events(self, c: Controller, after: int | None = None) -> None:
        """Server-sent events: the session's state first, then any missed buffered events (Last-Event-ID), then live."""
        def write(event: dict[str, Any], seq: int) -> None:
            data = f"id: {seq}\ndata: {json.dumps(event, ensure_ascii=False)}\n\n"
            self.wfile.write(data.encode("utf-8"))
            self.wfile.flush()

        # The shared ring is also the live queue. Slow clients can't grow a second, unbounded queue or
        # receive concurrent emitters' callbacks out of order. Never hold the controller lock over I/O.
        with c.lock:
            missed = c.replay_after(after) if after is not None else None
            cursor = after if after is not None and missed is not None else c.seq
            hello = {"type": "hello", "state": c.state(), "resumed": missed is not None, "seq": c.seq}
            c.streams += 1
        try:
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream; charset=utf-8")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Connection", "close")
            self.end_headers()
            self.close_connection = True
            # A disconnect during replay must resume at the last delivered event, not the current head.
            write(hello, cursor)
            pending = missed or []
            while True:
                for event in pending:
                    cursor = event["seq"]
                    write(event, cursor)
                    if event.get("type") == "deleted":
                        return
                with c.events_ready:
                    c.events_ready.wait_for(lambda: c.seq > cursor or c.closed, timeout=PING_S)
                    batch = c.replay_after(cursor)
                    if batch is None or (not batch and c.closed):
                        return  # a reader that fell outside the buffer needs a fresh snapshot
                    pending = batch
                if not pending:
                    self.wfile.write(b": ping\n\n")
                    self.wfile.flush()
        except OSError:
            pass
        finally:
            with c.lock:
                c.streams -= 1

    def do_POST(self) -> None:
        self.hub.active = time.time()
        if not self.allowed(changing=True):
            # the body is not read: the connection cannot carry another request, which would start inside it
            self.close_connection = True
            self.json({"error": "This request did not come from Freehand's own page.", "code": "forbidden"}, 403)
            return
        try:
            parts = [p for p in urllib.parse.urlsplit(self.path).path.split("/") if p]
            body = self.body()
            if parts == ["api", "shutdown"]:
                self.shutdown()
            else:
                with self.hub.changing():
                    self.json(self.post(parts, body))
        except ApiError as exc:
            if exc.status in (400, 413):              # perhaps refused before the body was read: as above
                self.close_connection = True
            self.json(exc.payload, exc.status)
        except workbench.WorkbenchError as exc:
            self.json(exc.payload, exc.status)
        except (ControlError, session.SettingsError) as exc:
            self.json({"error": str(exc), "code": "refused", "detail": getattr(exc, "detail", "")}, 409)
        except Exception as exc:  # noqa: BLE001
            self.json(unexpected(exc), 500)

    def shutdown(self) -> None:
        stop = self.hub.on_shutdown
        if stop is None:
            raise ApiError(404, "Not found.")
        if not self.hub.begin_shutdown():
            raise ApiError(409, "Something is running here.")
        # The request thread is daemonic. Once the main loop exits it may never write the response.
        self.close_connection = True
        try:
            self.json({"ok": True})
            self.wfile.flush()
        except OSError:
            pass  # the caller already requested shutdown and disconnected
        finally:
            stop()

    def post(self, parts: list[str], data: dict[str, Any]) -> dict[str, Any]:
        hub = self.hub
        if parts == ["api", "model-icons"]:          # the brand icons of model names, asked for in one batch
            asked = data.get("models") if isinstance(data.get("models"), list) else []
            names = [str(n)[:200] for n in asked[:1000] if n]
            return {"icons": modelicons.icons_for(names)}
        if len(parts) == 3 and parts[:2] == ["api", "workbench"]:
            try:
                return hub.workbench.post(parts[2], data)
            except ValueError as exc:
                if isinstance(exc, workbench.WorkbenchError):
                    raise
                raise workbench.WorkbenchError(str(exc)) from None
        if parts == ["api", "trust"]:
            session.set_trust(hub.folder(data.get("cwd")), bool(data.get("trusted")))
            return {"ok": True}
        if parts == ["api", "sessions"]:
            cwd = hub.location(data)
            # Refuse a stale picker before a new worktree or session reaches disk. Clients also compare the
            # resulting session to the picker before sending content, in case settings change during creation.
            expected = data.get("expected_models_scope")
            if expected is not None:
                current = presentation.models_scope(session.new_config(cwd or hub.cwd, interactive=True))
                if expected != current:
                    raise ApiError(409, "The default connection changed. Check the connection before sending again.",
                                   code="connection_changed")
            return {"id": hub.create(cwd, data.get("worktree")).dir.name}
        if parts == ["api", "projects"]:
            return {"path": hub.list_project(data.get("path"), not data.get("remove"))}
        if parts == ["api", "settings"]:
            key, value = str(data.get("key")), data.get("value")
            if (key not in SETTINGS or value not in SETTINGS[key]
                    or (key in ("progress_updates", "next_question")
                        and value is not None and type(value) is not bool)):
                raise ApiError(400, f"{key} cannot be set to that here.")
            if value is None:
                kept = session.read_settings()
                kept.pop(key, None)
                session.write_settings(kept)
            else:
                session.save_setting(key, value)
            return hub.settings(hub.location(data))
        if parts == ["api", "login", "check"]:
            return hub.chatgpt_check.run(data, lambda: session.new_config(hub.cwd, interactive=True))
        if parts == ["api", "login", "cancel"]:
            return {"signin": hub.cancel_signin(data.get("attempt"))}
        if parts == ["api", "login"]:
            if data.get("service") == "chatgpt":
                return {"signin": hub.sign_in()}
            if data.get("service") == "copilot":
                return {"signin": hub.sign_in_copilot(data.get("allow_plaintext") is True)}
            hub.save_key(str(data.get("service")), str(data.get("key") or ""),
                         make_default=bool(data.get("default")))
            return hub.settings(hub.location(data))
        if parts == ["api", "provider"]:
            hub.use_service(str(data.get("service") or ""))
            return hub.settings(hub.location(data))
        if parts == ["api", "logout"]:
            hub.sign_out(str(data.get("service")))
            return hub.settings(hub.location(data))
        if parts == ["api", "mcp"]:
            name, raw = str(data.get("name") or ""), session.read_settings().get("mcp_servers")
            raw = raw if isinstance(raw, dict) else {}
            if data.get("remove"):
                session.save_setting("mcp_servers", {k: v for k, v in raw.items() if k != name})
                return hub.settings(hub.location(data))
            if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]*", name):
                raise ApiError(400, "A server's name is letters, digits, `_`, `.` and `-`.")
            if "command_line" in data or "pairs_line" in data:
                argv, pairs = workbench.parse_mcp(str(data.get("command_line") or ""),
                                                   str(data.get("pairs_line") or ""))
                data = {**data, "argv": argv, "pairs": pairs}
            pairs = {k: v for k, v in (data.get("pairs") or {}).items() if isinstance(k, str) and isinstance(v, str)}
            if str(data.get("url") or "").startswith(("http://", "https://")):
                spec: dict[str, Any] = {"url": str(data["url"]), **({"headers": pairs} if pairs else {})}
            elif isinstance(data.get("argv"), list) and data["argv"] and all(isinstance(a, str) for a in data["argv"]):
                spec = {"command": data["argv"][0], "args": data["argv"][1:], **({"env": pairs} if pairs else {})}
            else:
                raise ApiError(400, "Give the command that starts the server, or its http(s) address.")
            session.save_setting("mcp_servers", {**raw, name: spec})
            return hub.settings(hub.location(data))
        if len(parts) == 4 and parts[:2] == ["api", "sessions"]:
            c, action = hub.controller(parts[2]), parts[3]
            if action == "file-action":
                path = linked_file(c, data.get("path", ""))
                action = str(data.get("action", ""))
                url = hub.html_previews.url(path) if action == "browser" and path.suffix.lower() in HTML_FILES else ""
                linked_file_action(path, action, browser_url=url, editor=str(data.get("editor", "code")))
                return {"ok": True}
            if action == "message":
                uploads = data.get("images", [])
                pictures = data.get("pictures", [])
                if not isinstance(uploads, list) or not isinstance(pictures, list):
                    raise ApiError(400, "Expected lists of images and pictures.")
                if len(uploads) + len(pictures) > IMAGES_MAX:
                    raise ApiError(400, f"Send at most {IMAGES_MAX} images per message.")
                images = []
                for img in uploads:
                    try:
                        raw = base64.b64decode(str(img.get("data") or ""), validate=True)
                    except (binascii.Error, ValueError, AttributeError):
                        raise ApiError(400, "An image could not be read.") from None
                    images.append(checked_picture(str(img.get("name") or "image"), raw))
                for name in pictures:
                    images.append(checked_picture(str(name), saved_picture(c, str(name), IMAGE_MAX)))
                mode = data.get("mode", "steer")
                if mode not in ("steer", "queue"):
                    raise ApiError(400, "Message mode must be steer or queue.")
                message = hub.expand(c, str(data.get("text") or ""))
                sizes = data.get("reply_bytes")
                if sizes is not None and (
                    not isinstance(sizes, list) or len(sizes) > 1024 or not message.startswith("> ")
                    or not all(type(n) is int and n > 0 for n in sizes) or sum(sizes) > len(message.encode("utf-8"))
                ):
                    raise ApiError(400, "Invalid quoted reply lengths.")
                return {"result": c.send(message, images, mode=mode, reply_bytes=sizes)}
            if action == "shell":
                return c.shell(str(data.get("command") or ""), share=data.get("share") is not False)
            review = None
            if action in ("revert-files", "undo", "rewind") and "review" in data:
                shown = data["review"]
                oid = re.compile(r"(?:[0-9a-f]{40}|[0-9a-f]{64})")
                if not isinstance(shown, dict) or any(not isinstance(shown.get(k), str) or not oid.fullmatch(shown[k])
                                                      for k in ("commit", "to")):
                    raise ApiError(400, "Review the changes before restoring files.")
                review = (shown["commit"], shown["to"])
            if action == "revert-files":
                paths = data.get("paths")
                if not (isinstance(paths, list) and paths and all(isinstance(p, str) for p in paths)):
                    raise ApiError(400, "Choose the files to put back.")
                hub.workbench.idle_folder(Path(c.agent.cfg.get("workdir") or c.cwd))
                return c.revert_files(paths, review)
            if action == "put-back":
                hub.workbench.idle_folder(Path(c.agent.cfg.get("workdir") or c.cwd))
                return {**c.put_back(), "state": c.state()}
            if action == "undo":
                hub.workbench.idle_folder(Path(c.agent.cfg.get("workdir") or c.cwd))
                return {**c.undo(review), "state": c.state()}
            if action == "rewind":
                c.idle()
                if data.get("what") in ("code", "both"):
                    try:
                        hub.workbench.idle_folder(Path(c.agent.cfg.get("workdir") or c.cwd))
                    except (ControlError, workbench.WorkbenchError):
                        raise ApiError(409, "Another conversation is working in this folder. "
                                       "Uncheck ‘Revert file changes’ to undo the conversation only, "
                                       "or stop that conversation first.", code="folder_busy") from None
                with history_edit(c, data):
                    n = int(data.get("n", -1))
                    asked = [e for e in history(c.dir) if e["type"] == "user" and e.get("n") == n]
                    done = c.rewind(n, str(data.get("what")), force=data.get("force") is True, review=review)
                    # the message's images, for the input (or to send again): they stay in the session's folder
                    pictures = asked[0].get("pictures", []) if asked and done["conversation"] else []
                    return {**done, "pictures": pictures, "state": c.state(), "history": history(c.dir)}
            if action == "flag":
                name = str(data.get("name"))
                if name not in ("pinned", "archived"):
                    raise ApiError(400, "A session is pinned or archived.")
                hub.flag(parts[2], name, bool(data.get("on")))
                return {"state": c.state()}
            if action == "branch":
                return {"id": c.branch(int(data.get("n", -1))).name}
            if action == "delete":
                revision = data.get("revision")
                if "revision" in data and (not isinstance(revision, str) or not revision):
                    raise ApiError(400, "Review this conversation before moving it to Trash.")
                receipt = hub.remove(parts[2], revision, preserve_id=data.get("preserve_id") is True)
                return {"ok": True, "trash": receipt} if data.get("receipt") is True else {"ok": True}
            if action == "interrupt":
                c.interrupt()
                return {"ok": True}
            if action == "unqueue":
                c.unqueue(str(data.get("text") or ""), queue_id=str(data.get("queue_id") or ""))
                return {"state": c.state()}
            if action == "suggestion":
                return c.suggest(str(data.get("turn") or ""), cancel=data.get("cancel") is True)
            if action == "config":
                c.configure(str(data.get("key")), data.get("value"))
                return {"state": c.state()}
            if action == "title":
                with c.lock:
                    c.ensure_open()
                    session.set_title(c.dir, " ".join(str(data.get("title") or "").split())[:200])
                    c.emit({"type": "title", **session.title_fields(c.state())})
                    return {"state": c.state()}
        raise ApiError(404, "Not found.")


def make_server(cwd: Path, port: int = 0) -> tuple[ThreadingHTTPServer, Hub]:
    hub = Hub(cwd)
    handler = type("FreehandHandler", (Handler,), {"hub": hub})
    httpd = ThreadingHTTPServer(("127.0.0.1", port), handler)
    httpd.daemon_threads = True
    close = httpd.server_close

    def close_workbench() -> None:
        for controller in list(hub.controllers.values()):
            with controller.events_ready:
                controller.closed = True
                controller.events_ready.notify_all()
            controller.suggestions.cancel()
        hub.workbench.close()
        hub.html_previews.close()
        close()

    httpd.server_close = close_workbench
    return httpd, hub


def address(httpd: ThreadingHTTPServer, hub: Hub) -> str:
    return f"http://127.0.0.1:{httpd.server_address[1]}/?token={hub.token}"
