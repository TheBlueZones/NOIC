"""The person's workbench: files, Git, terminals and app management. No agent tools or context changes."""
from __future__ import annotations

import csv
import hashlib
import io
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit

from freehand import __version__, attachments, git_output, limits, session, workbench_state
from freehand.git_output import PATCH_CHARS
from freehand.runtime import auth
from freehand.terminals import Terminal


class WorkbenchError(ValueError):
    def __init__(self, message: str, status: int = 400, *, code: str = "workbench", **extra: Any) -> None:
        super().__init__(message)
        self.status = status
        self.code = code
        self.payload = {"error": message, "code": code, **extra}


def require(condition: Any, message: str, status: int = 400) -> None:
    if not condition:
        raise WorkbenchError(message, status)


def read_json(path: Path) -> dict:
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
        return value if isinstance(value, dict) else {}
    except (OSError, ValueError):
        return {}


def inside(root: Path, raw: str = ".", exists: bool = True) -> Path:
    require(isinstance(raw, str) and not any(ord(c) < 32 for c in raw), "Invalid path.")
    root = root.resolve()
    try:
        # Python 3.13+ leaves loops unresolved in non-strict mode. Only a missing path can name a new file.
        try:
            path = (root / raw).resolve(strict=True)
        except FileNotFoundError:
            path = (root / raw).resolve()
    except (OSError, RuntimeError) as e:
        raise WorkbenchError("That path could not be resolved.", 403) from e
    require(path == root or root in path.parents, "That path is outside this working folder.", 403)
    require(not exists or path.exists(), "That path no longer exists.", 404)
    return path


FOLDER_LIMIT = 2000


def folder_view(base: Path, data: dict, changed: set[str] | None = None) -> dict:
    base = base.resolve()
    folder = inside(base, data.get("path") or ".")
    require(folder.is_dir(), "Select a directory.")
    query, page = data.get("q", ""), str(data.get("page", 0))
    require(isinstance(query, str) and len(query) <= 256, "Invalid file filter.")
    require(re.fullmatch(r"[0-9]{1,8}", page), "Invalid folder page.")
    raw_limit = str(data.get("limit", FOLDER_LIMIT))
    require(re.fullmatch(r"[1-9][0-9]{0,6}", raw_limit), "Invalid folder page size.")
    limit = min(FOLDER_LIMIT, int(raw_limit))
    recently = data.get("order") == "modified"
    term = query.lower()
    entries = []
    # Scandir can tell us the type of ordinary entries without a stat or a full path resolution.
    # Follow links only after checking where they lead. One broken or cyclic link must not hide a folder.
    with os.scandir(folder) as listing:
        for entry in listing:
            name = entry.name
            if name == ".git" or term not in name.lower() or re.search(r"[\x00-\x1f\ud800-\udfff]", name):
                continue
            try:
                if entry.is_symlink():
                    target = Path(entry.path).resolve(strict=True)
                    if target != base and base not in target.parents:
                        continue
                directory = entry.is_dir()
                if directory or (entry.is_file() and (changed is None or entry.path in changed)):
                    modified = -entry.stat().st_mtime_ns if recently else 0
                    entries.append((not directory, modified, name.lower(), name, entry))
            except (OSError, RuntimeError):
                continue
    entries.sort(key=lambda row: row[:-1])
    total = len(entries)
    number = min(int(page), max(0, total - 1) // limit)
    start = number * limit
    rows = []
    for is_file, _, _, name, entry in entries[start:start + limit]:
        try:
            stat = entry.stat()
            rows.append({"name": name, "path": entry.path, "directory": not is_file, "bytes": stat.st_size,
                         "modified": stat.st_mtime, "symlink": entry.is_symlink()})
        except OSError:
            continue
    return {"root": str(base), "folder": str(folder), "items": rows, "cut": start + limit < total,
            "page": number, "limit": limit, "total": total, "q": query}


# Workbench edits never use a preview: tables can be truncated and reply links may point outside the project.
DOCUMENT_LIMIT = 2_000_000


def sheet_preview(text: str, path: Path) -> dict:
    """Keep quoted line breaks intact and disclose both bounds of a partial table."""
    delimiter = "\t" if path.suffix.lower() == ".tsv" else ","
    rows: list[list[str]] = []
    cut_columns = False
    cut_rows = False
    try:
        for row in csv.reader(io.StringIO(text, newline=""), delimiter=delimiter):
            if len(rows) == 1000:
                cut_rows = True
                break
            cut_columns |= len(row) > 100
            rows.append(row[:100])
    except csv.Error:
        raise WorkbenchError("The CSV could not be parsed.", 415) from None
    return {"rows": rows, "cut": cut_rows or cut_columns, "cut_rows": cut_rows, "cut_columns": cut_columns}


def document_path(cwd: Path, raw: str) -> Path:
    require(isinstance(raw, str) and raw, "Select a file.")
    path = inside(cwd, raw, exists=False)
    require(path != cwd and path == cwd / raw and not any(
        part.casefold() == ".git" for part in path.relative_to(cwd).parts),
        "Only ordinary files inside the working folder can be edited.", 403)
    return path


def read_document(path: Path) -> dict:
    require(path.is_file(), "The original file is no longer available.", 409)
    with path.open("rb") as f:
        raw = f.read(DOCUMENT_LIMIT + 1)
    require(len(raw) <= DOCUMENT_LIMIT, "Text editing is limited to 2 MB.", 413)
    try:
        text = raw.decode("utf-8-sig")
    except UnicodeError:
        raise WorkbenchError("Only UTF-8 text can be edited.", 415) from None
    require(not any(ord(c) < 32 and c not in "\n\r\t\f" for c in text), "Not an editable text file.", 415)
    eol = "\r\n" if "\r\n" in text else "\r" if "\r" in text else "\n"
    normalized = text.replace(eol, "\n")
    require("\r" not in normalized and text == normalized.replace("\n", eol),
            "Mixed line endings. Use an external editor to keep them intact.", 415)
    return {"path": str(path), "text": normalized, "revision": hashlib.sha256(raw).hexdigest(),
            "bom": raw.startswith(b"\xef\xbb\xbf"), "eol": eol}


def save_document(cwd: Path, data: dict) -> dict:
    path = document_path(cwd, data.get("path"))
    create = data.get("create") is True
    text = data.get("text")
    require(isinstance(text, str) and not any(ord(c) < 32 and c not in "\n\t\f" for c in text),
            "Save UTF-8 text with LF line breaks.")
    require(path.parent.is_dir(), "The folder no longer exists.", 409)
    conflict = "The file changed on disk. Copy your draft and reload before saving."
    if create:
        require(not path.exists(), "This file already exists. Choose a different name.", 409)
        eol = data.get("eol", "\n")
        bom = data.get("bom", False)
        require(eol in ("\n", "\r", "\r\n") and isinstance(bom, bool), "Invalid text encoding options.")
        raw = text.replace("\n", eol).encode("utf-8-sig" if bom else "utf-8")
    else:
        original = read_document(path)
        require(original["revision"] == data.get("revision"), conflict, 409)
        mode = path.stat().st_mode
        require(mode & 0o222 and os.access(path, os.W_OK), "The file is read-only.", 403)
        raw = text.replace("\n", original["eol"]).encode("utf-8-sig" if original["bom"] else "utf-8")
    require(len(raw) <= DOCUMENT_LIMIT, "Text editing is limited to 2 MB.", 413)
    # The workbench lock serializes saves. Check the on-disk version again just before publishing the temp file.
    temp = None
    try:
        with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".noic-", delete=False) as f:
            temp = Path(f.name)
            f.write(raw)
            f.flush()
            os.fsync(f.fileno())
        require(document_path(cwd, str(path)) == path, conflict, 409)
        if create:
            os.link(temp, path)  # unlike replace(), a concurrent new file wins
        else:
            temp.chmod(mode & 0o777)
            require(read_document(path)["revision"] == data["revision"], conflict, 409)
            os.replace(temp, path)
    except OSError as exc:
        raise WorkbenchError("Unable to save this file. Check permissions and reload.", 409) from exc
    finally:
        if temp is not None:
            temp.unlink(missing_ok=True)
    return {"path": str(path), "revision": hashlib.sha256(raw).hexdigest()}


def inventory(root: Path) -> tuple[int, int, bool]:
    size = count = 0
    for folder, dirs, files in os.walk(root, followlinks=False):
        dirs[:] = [d for d in dirs if not (Path(folder) / d).is_symlink()]
        for name in files:
            path = Path(folder) / name
            if path.is_symlink():
                continue
            try:
                size += path.stat().st_size
                count += 1
            except OSError:
                pass
            if count >= 200_000:
                return size, count, True
    return size, count, False


def all_records(trash: bool = False) -> list[dict]:
    root = auth.home() / ("trash" if trash else "sessions")
    return [{**session.info(p), "id": p.name, "trash": trash} for p in root.glob("*")
            if p.is_dir() and not p.is_symlink() and (p / "session.json").is_file()]


def workspace_records() -> list[dict]:
    # A restore between these two scans would leave a workspace looking unowned.
    with session.trash_lock():
        return all_records() + all_records(True)


def workspace_owners() -> dict[str, list[dict]]:
    """A session in any subfolder (even in Trash) still needs the containing workspace."""
    root = (auth.home() / "workspaces").resolve()
    owners: dict[str, list[dict]] = {}
    for record in workspace_records():
        folder = Path(record.get("cwd") or "/").resolve()
        if root in folder.parents:
            key = folder.relative_to(root).parts[0]
            owners.setdefault(key, []).append({"id": record["id"], **session.title_fields(record),
                                               "trash": record["trash"]})
    return owners


def trash_entry(name: Any) -> Path:
    require(isinstance(name, str) and name not in (".", "..") and re.fullmatch(r"[A-Za-z0-9_.-]+", name),
            "Invalid trash entry.")
    folder = auth.home() / "trash" / name
    require(not folder.is_symlink() and not folder.parent.is_symlink(), "Not a session.")
    if not folder.is_dir() or not (folder / "session.json").is_file():
        raise WorkbenchError("The Trash entry has changed. Refresh and try again.", 409, code="trash_changed")
    return folder


def trash_list() -> list[dict]:
    items = []
    root = auth.home() / "trash"
    with session.trash_lock():
        require(not root.is_symlink(), "Cannot read a linked Trash folder.")
        for record in all_records(True):
            try:
                stamp = session.trash_metadata(root / record["id"])
            except OSError:
                continue
            items.append({**stamp, "id": record["id"], **session.title_fields(record), "cwd": record.get("cwd"),
                          "project": session.project_path(record), "updated": record.get("updated"),
                          "archived": bool(record.get("archived"))})
    return sorted(items, key=lambda item: item["deleted_at"], reverse=True)


def change_trash(action: str, data: dict) -> dict:
    name = data.get("id")
    with session.trash_lock():
        source = trash_entry(name)
        if "revision" in data and data["revision"] != session.trash_metadata(source)["revision"]:
            raise WorkbenchError("The Trash entry has changed. Refresh and try again.", 409, code="trash_changed")
        if action == "restore":
            target = session.sessions_dir() / name
            require(not target.exists() and not target.is_symlink(),
                    "A session already has this name; nothing was overwritten.", 409)
            target.parent.mkdir(parents=True, exist_ok=True)
            source.rename(target)
            return {"id": name}
        require(action == "purge" and data.get("confirm") == name, "Type the session ID to permanently delete it.")
        shutil.rmtree(source)
        return {"ok": True}


def run(cwd: Path, args: list[str], timeout: int = 20, *, limit: int | None = None) -> str:
    try:
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env["GIT_TERMINAL_PROMPT"] = "0"
        result = git_output.capture(args, cwd=cwd, env=env, timeout=timeout, limit=limit)
    except subprocess.TimeoutExpired:
        raise WorkbenchError("The operation timed out. Check the terminal before trying it again.", 409) from None
    except OSError:
        raise WorkbenchError(f"Could not start {args[0]}. Is it installed?", 409) from None
    require(result.returncode == 0, (result.stderr or result.stdout or "The operation failed.")[-4000:], 409)
    return result.stdout[:1_000_000]


GIT = [*session.GIT, "-c", "credential.interactive=false"]


def git(cwd: Path, *args: str, timeout: int = 20, preview: bool = False) -> str:
    # stash -u passes its own :/ pathspec to clean. Literal matching would leave untracked files behind.
    literal = [] if args[0] == "stash" else ["--literal-pathspecs"]
    # Background reviews should not take index.lock just to refresh file timestamps in the index.
    readonly = ["--no-optional-locks"] if args[0] in {"status", "diff"} else []
    return run(cwd, [*GIT, *literal, *readonly, *args], timeout, limit=PATCH_CHARS + 1 if preview else None)


def registered_trees(cwd: Path, timeout: int = 20) -> list[dict[str, str]]:
    # The line-based format can quote paths. An incomplete record may be missing a prunable or bare flag.
    listing = git(cwd, "worktree", "list", "--porcelain", "-z", timeout=timeout)
    require(len(listing) < 1_000_000 and listing.endswith("\0\0"),
            "Incomplete Git worktree list. Refresh before continuing.", 409)
    entries = []
    for block in listing[:-2].split("\0\0"):
        fields = dict(line.partition(" ")[::2] for line in block.split("\0"))
        if fields.get("worktree"):
            entries.append(fields)
    return entries


def in_related_worktree(cwd: Path, path: Path) -> bool:
    """Allow a resolved reply file only in another live, registered worktree of cwd's repository."""
    def identity(folder: Path) -> tuple[Path, Path] | None:
        lines = git(folder, "rev-parse", "--show-toplevel", "--git-common-dir", timeout=2).splitlines()
        if len(lines) != 2 or not all(lines):
            return None
        return (folder / lines[0]).resolve(), (folder / lines[1]).resolve()

    try:
        for fields in registered_trees(cwd, timeout=2):
            if "bare" in fields or "prunable" in fields:
                continue
            root = Path(fields["worktree"]).resolve()
            if root not in path.parents:
                continue
            source = identity(cwd)
            if not source or root == source[0]:
                continue
            # A stale registration or a replaced/symlinked directory is not an authorization.
            return identity(root) == (root, source[1])
    except (WorkbenchError, OSError, ValueError, RuntimeError):
        return False
    return False


def git_root(cwd: Path) -> Path:
    return Path(git(cwd, "rev-parse", "--show-toplevel").removesuffix("\n")).resolve()


def git_path(root: Path, raw: str) -> str:
    """Git operates on the link at the selected path. Never substitute its destination."""
    require(isinstance(raw, str) and not any(ord(c) < 32 for c in raw), "Invalid Git path.")
    path = Path(raw)
    require(path.parts and not path.is_absolute() and ".." not in path.parts
            and not any(part.casefold() == ".git" for part in path.parts), "Select a file in this repository.", 403)
    require(inside(root, str(path.parent), exists=False) == root / path.parent, "Invalid Git path.", 403)
    return path.as_posix()


def untracked_patch(file: Path) -> str:
    if file.is_symlink():
        return "+" + os.readlink(file)
    require(file.is_file(), "That file is no longer available.", 404)
    try:
        # Universal newlines preserve empty lines. One extra character distinguishes an exact fit from a cut.
        with file.open("r", encoding="utf-8") as stream:
            text = stream.read(PATCH_CHARS + 1)
        if not text:
            return "Empty file."
        if "\0" not in text:
            return "+" + text.removesuffix("\n").replace("\n", "\n+")
    except UnicodeError:
        pass
    return "Binary file. Open the file preview instead."


def git_files(root: Path, untracked: str) -> list[dict]:
    status = git(root, "status", "--porcelain=v1", "-z", f"--untracked-files={untracked}")
    require(len(status) < 1_000_000 and (not status or status.endswith("\0")), "Too many changes to show safely.", 409)
    fields = iter(status.split("\0"))
    rows = []
    for row in fields:
        if not row:
            continue
        require(len(row) > 3 and row[2] == " ", "Incomplete Git status. Refresh and try again.", 409)
        old = None
        if row[0] in "RC" or row[1] in "RC":
            old = next(fields, None)
            require(old, "Incomplete Git rename. Refresh and try again.", 409)
        rows.append({"index": row[0], "worktree": row[1], "path": row[3:], "from": old})
    return rows


def staged_paths(root: Path, paths: list[str], state: dict | None = None) -> list[str]:
    # Addressing only the destination shows an addition and leaves a staged deletion on unstage.
    files = state["files"] if state else git_files(root, "no")
    renames = {row["path"]: row["from"] for row in files if row["index"] == "R"}
    before = [renames[path] for path in paths if path in renames]
    return list(dict.fromkeys(paths + before))


def git_status(cwd: Path, *, guard: bool = False) -> dict:
    root = git_root(cwd)
    rows = git_files(root, "all" if guard else "normal")
    branch = git(root, "branch", "--show-current").strip()
    branches = git(root, "for-each-ref", "--format=%(refname:short)", "refs/heads").splitlines()
    worktrees = registered_trees(root)
    head = git(root, "rev-parse", "--revs-only", "HEAD^{commit}").strip()
    log = git(root, "log", "-30", "--format=%h%x09%an%x09%ar%x09%s", head, "--") if head else ""
    upstream, ahead, behind = "", 0, 0
    try:
        upstream = git(root, "rev-parse", "--abbrev-ref", "@{upstream}").strip()
        ahead, behind = map(int, git(root, "rev-list", "--left-right", "--count", "HEAD...@{upstream}").split())
    except WorkbenchError:
        pass
    from freehand.gitflow import push_target
    remotes = git(root, "remote").splitlines()
    target = push_target(root, branch, remotes, upstream)
    result = {"root": str(root), "branch": branch, "branches": branches, "files": rows, "log": log,
              "push_to": target.name, "can_pr": target.can_pr(branch, upstream),
              "upstream": upstream, "ahead": ahead, "behind": behind, "worktrees": worktrees,
              "remotes": remotes, "stashes": git(root, "stash", "list").splitlines()}
    if guard:
        # Status letters alone stay the same if the user stages another version in their IDE.
        index = git(root, "diff", "--cached", "--raw", "--no-abbrev", "--no-renames", "-z", "--")
        require(len(index) < 1_000_000, "Too many staged changes. Review them outside the workbench.", 409)
        stamps = []
        for item in rows:
            try:
                stat = (root / item["path"]).lstat()
                stamps.append((stat.st_dev, stat.st_ino, stat.st_mode, stat.st_size,
                               stat.st_mtime_ns, stat.st_ctime_ns))
            except OSError:
                stamps.append(None)
        # Exclude relative log times ("a minute ago"); the worktree records already include HEAD.
        stable = {key: value for key, value in result.items() if key != "log"}
        # Never send remote URLs to the UI. A name alone does not identify a fetch/push target.
        destinations = git(root, "remote", "-v")
        result["guard"] = hashlib.sha256(json.dumps([stable, index, stamps, destinations]).encode()).hexdigest()
    return result


def endpoint(value: Any) -> str:
    require(isinstance(value, str), "An endpoint must be a URL.")
    try:
        parsed = urlsplit(value)
        require(parsed.scheme in ("http", "https") and parsed.hostname and not parsed.username
                and not parsed.password and not parsed.query and not parsed.fragment,
                "Use an http(s) endpoint without credentials, query parameters or fragments.")
        require(parsed.scheme == "https" or parsed.hostname in ("127.0.0.1", "localhost", "::1"),
                "Remote endpoints must use HTTPS. HTTP is allowed only on loopback.")
    except ValueError:
        raise WorkbenchError("Invalid endpoint URL.") from None
    return value.rstrip("/")


def parse_mcp(command: str, pairs: str) -> tuple[list[str], dict[str, str]]:
    try:
        argv, entries = shlex.split(command), shlex.split(pairs)
    except ValueError as exc:
        raise WorkbenchError(f"Check the quotes: {exc}") from None
    require(all("=" in item and item.split("=", 1)[0] for item in entries), "Use NAME=VALUE for each entry.")
    return argv, dict(item.split("=", 1) for item in entries)


def scripts(project: str | None) -> list[dict]:
    """The person's own commands for a project (Run in the header), from their config.json, never from the
    repository: opening a folder runs nothing from it."""
    saved = session.load_settings().get("project_scripts")
    items = saved.get(project) if project and isinstance(saved, dict) else None
    return [i for i in items if isinstance(i, dict)] if isinstance(items, list) else []


def save_scripts(project: str, items: Any) -> list[dict]:
    require(isinstance(items, list) and len(items) <= 30, "Save up to 30 scripts.")
    clean = []
    for item in items:
        require(isinstance(item, dict), "Invalid script.")
        name, command = str(item.get("name") or "").strip(), str(item.get("command") or "").strip()
        require(name and command and len(name) <= 60 and len(command) <= 4000 and "\n" not in command,
                "Each script needs a name (up to 60 characters) and one command line.")
        clean.append({"name": name, "command": command, "setup": bool(item.get("setup"))})
    saved = session.load_settings().get("project_scripts")
    saved = dict(saved) if isinstance(saved, dict) else {}
    if clean:
        saved[project] = clean
    else:
        saved.pop(project, None)
    session.save_setting("project_scripts", saved)
    return clean


ADVANCED = {"provider", "model", "api_base", "api_key_env", "auth", "reasoning_effort", "gateway",
            "request_extra", "bash_timeout_s", "retry_budget_s", "shell_environment_policy", "request_max_retries",
            "stream_max_retries", "unbounded_connection_retries", "stream_idle_timeout_ms", "compaction",
            "context_window", "max_output_tokens", "image_max_bytes", "model_options", "service_tier"}


def validate_advanced(values: dict) -> None:
    for key, value in values.items():
        if value is None:
            continue
        if key == "compaction":
            from freehand.runtime.compaction import validate
            validate(value)
        elif key == "api_base":
            endpoint(value)
        elif key == "gateway":
            require(isinstance(value, dict)
                    and set(value) <= {"api_base", "api_key_env", "accounts", "anthropic_api_base"},
                    "Gateway uses api_base, api_key_env, accounts and optional anthropic_api_base.")
            endpoint(value.get("api_base"))
            if "anthropic_api_base" in value:
                endpoint(value["anthropic_api_base"])
            accounts = value.get("accounts", {})
            require(isinstance(accounts, dict) and len(accounts) <= 100
                    and all(isinstance(k, str) and isinstance(v, str) for k, v in accounts.items()),
                    "Gateway accounts must map model prefixes to account names.")
            key_env = value.get("api_key_env", "OPENAI_API_KEY")
            require(isinstance(key_env, str) and re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", key_env),
                    "Choose the environment variable containing the gateway key.")
        elif key == "provider":
            from freehand.runtime import providers
            require(value in providers.PROVIDERS, "Unknown provider.")
        elif key == "auth":
            require(value in ("auto", "chatgpt", "api_key", "google", "none"), "Unknown authentication method.")
        elif key == "api_key_env":
            require(isinstance(value, str) and re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", value),
                    "Choose the environment variable containing the API key.")
        elif key == "service_tier":
            require(isinstance(value, str) and 0 < len(value) <= 100 and not any(c.isspace() for c in value),
                    "Service tier must be a nonempty name, or null to leave it unspecified.")
        elif key in ("context_window", "max_output_tokens"):
            require(type(value) is int and 1 <= value <= 100_000_000, f"Invalid {key} token limit.")
        elif key == "image_max_bytes":
            require(type(value) is int and attachments.OUTPUT_MIN <= value <= attachments.OUTPUT_MAX,
                    "Invalid image byte limit.")
        elif key == "model_options":
            require(isinstance(value, dict) and len(value) <= 200, "Model options must be an object of model IDs.")
            allowed = {"context_window", "max_output_tokens", "image_max_bytes", "reasoning_effort",
                       "request_extra", "service_tier"}
            for model, options in value.items():
                require(isinstance(model, str) and 0 < len(model) <= 1000 and isinstance(options, dict)
                        and set(options) <= allowed, "Invalid model options.")
                validate_advanced(options)
        elif key in ("request_extra", "shell_environment_policy"):
            require(isinstance(value, dict), f"{key} must be a JSON object.")
        elif key in ("bash_timeout_s", "retry_budget_s"):
            require(type(value) in (int, float) and 1 <= value <= 86400, f"{key} must be 1–86400 seconds.")
        elif key in ("request_max_retries", "stream_max_retries"):
            require(type(value) is int and 0 <= value <= 100, f"{key} must be 0–100 retries.")
        elif key == "stream_idle_timeout_ms":
            require(type(value) is int and 1 <= value <= 86400000, f"{key} must be 1–86400000 milliseconds.")
        elif key == "unbounded_connection_retries":
            require(type(value) is bool, f"{key} must be true or false.")
        else:
            require(isinstance(value, str) and len(value) <= 1000, f"Invalid {key}.")


def locked(path: Path) -> bool:
    try:
        import fcntl
        with (path / ".state" / "session.lock").open("r") as stream:
            try:
                fcntl.flock(stream, fcntl.LOCK_SH | fcntl.LOCK_NB)
                fcntl.flock(stream, fcntl.LOCK_UN)
            except BlockingIOError:
                return True
    except (ImportError, OSError):
        pass
    return False


class Workbench:
    def __init__(self, hub: Any) -> None:
        self.hub = hub
        auth.home().mkdir(parents=True, exist_ok=True, mode=0o700)
        self.started = time.time()
        self.terminals: dict[str, Terminal] = {}
        self.lock = threading.RLock()
        self._storage_scan = threading.Lock()

    def context(self, data: dict) -> tuple[Any, Path]:
        sid = data.get("session")
        require(isinstance(sid, str) and sid, "Open or create a conversation first.", 409)
        c = self.hub.controller(sid)
        cwd = Path(c.agent.cfg.get("workdir") or c.cwd).resolve()
        require(cwd.is_dir(),
          "The working folder is missing. Restore it or start a conversation in another folder.", 409)
        return c, cwd

    def place(self, data: dict) -> tuple[Any, Path, str | None]:
        """A conversation's folder and project, or, before there is a conversation, a project of the sidebar."""
        if data.get("session"):
            c, cwd = self.context(data)
            return c, cwd, session.project_path(session.info(c.dir))
        raw = data.get("folder")
        require(isinstance(raw, str) and raw, "Choose a project first.", 409)
        folder = Path(raw).expanduser().resolve()
        listed = {str(Path(p["path"]).resolve()) for p in self.hub.projects(self.hub.cwd, limit=10**6)}
        require(str(folder) in listed and folder.is_dir(), "That folder is not a project of the sidebar.", 404)
        return None, folder, str(folder)

    def idle_folder(self, cwd: Path, terminals: bool = False, *, repository: bool = False) -> None:
        root = cwd.resolve()

        def affected(folder: Path) -> bool:
            if folder == root:
                return True
            if root not in folder.parents:
                return False
            # Moving a folder affects its whole subtree. Git writes stop at distinct nested repositories.
            return terminals or (repository and git_root(folder) == root)

        if terminals:
            require(not any(Path(t.cwd).resolve().is_relative_to(root) and t.process.poll() is None
                            for t in list(self.terminals.values())),
                    "Close terminals in this working folder before moving or removing it.", 409)
        for c in list(self.hub.controllers.values()):
            if c.busy and affected(Path(c.agent.cfg.get("workdir") or c.cwd).resolve()):
                c.idle()
        for record in all_records():
            folder = Path(record.get("cwd") or "/").resolve()
            if folder.is_relative_to(root) and locked(record["path"]) and affected(folder):
                raise WorkbenchError("A session is working in this folder.", 409)

    def get(self, action: str, data: dict) -> dict:
        if action == "connections":
            from freehand import connections
            return connections.overview()
        if action == "state":
            return workbench_state.read()
        if action == "storage":
            from freehand import storage_report
            require(set(data) <= {"session"}, "Storage checks always use the current local profile.")
            if not self._storage_scan.acquire(blocking=False):
                raise WorkbenchError("A local storage check is already in progress.", 409)
            try:
                return storage_report.collect()
            except OSError:
                raise WorkbenchError("Could not inspect local storage. Check permissions and retry.", 503) from None
            finally:
                self._storage_scan.release()
        if action == "health":
            return {"version": __version__, "pid": os.getpid(), "started": self.started,
                    "busy": self.hub.busy(), "build": self.hub.build, "home": str(auth.home()),
                    "git": bool(shutil.which("git")), "disk_free": shutil.disk_usage(auth.home()).free,
                    "ui_bytes": workbench_state.size(), "terminals": len(self.terminals),
                    "config_ok": self.config_problem() is None, "config_error": self.config_problem()}
        if action == "trash":
            return {"items": trash_list()}
        if action == "workspaces":
            owners = workspace_owners()
            rows = []
            for path in sorted((auth.home() / "workspaces").glob("*")):
                if not path.is_dir() or path.is_symlink():
                    continue
                size, count, cut = inventory(path)
                rows.append({"id": path.name, "path": str(path), "bytes": size, "files": count,
                             "partial": cut, "owners": owners.get(path.name, [])})
            return {"items": rows, "free": shutil.disk_usage(auth.home()).free}
        if action in ("usage", "tasks"):
            from freehand import presentation
            rows = []
            folders: dict[str, list[dict]] = {}
            resolved: dict[str, str] = {}
            seen = workbench_state.read_seen()
            for s in self.hub.listed_sessions():
                row = self.hub.row(s)
                meta = s.get("meta") or {}
                row["busy"] = row["busy"] or locked(s["path"])
                ended = read_json(s["path"] / ".state" / "workbench.json")
                outcome = ended.get("outcome")
                state = outcome or meta.get("status", "")
                if not row["busy"] and meta.get("status") == "running":
                    state = "interrupted"
                config = read_json(s["path"] / "config.json")
                folder = config.get("workdir") or s.get("cwd")
                if action == "tasks" and isinstance(folder, str) and folder:
                    if folder not in resolved:
                        try:
                            resolved[folder] = str(Path(folder).resolve())
                        except (OSError, RuntimeError, ValueError):
                            resolved[folder] = ""
                    if resolved[folder]:
                        folders.setdefault(resolved[folder], []).append(row)
                service = presentation.service_text(config, str(meta.get("auth") or ""))
                row.update({"updated": s["updated"], "cost": meta.get("cost_usd", 0),
                            "cost_known": meta.get("cost_known", True), "model": config.get("model", ""),
                            # a plan is not billed by the token: its cost is what the same use would cost by key
                            "service": service, "plan": service in presentation.PLAN_SERVICES,
                            "input": meta.get("input_tokens", 0), "output": meta.get("output_tokens", 0),
                            "status": state, "seen": seen.get(s["id"], 0),
                            "summary": str(ended.get("summary") or "") if outcome == state else ""})
                c = self.hub.controllers.get(s["id"])
                if row["busy"]:                         # for Activity: since when, and what it is at now
                    live = (c.agent.meta if c else None) or meta
                    row.update({"since": (c and (c.asked_at or c.elsewhere_since)) or s.get("asked") or s["updated"],
                                "doing": c.doing if c and c.busy else None,
                                "steps": live.get("model_calls", 0), "commands": live.get("bash_calls", 0)})
                rows.append(row)
            # The project label can be identical for unrelated clones. Share counts, not absolute paths.
            for siblings in folders.values():
                busy = sum(bool(row["busy"]) for row in siblings)
                for row in siblings:
                    row["active_peers"] = busy - int(bool(row["busy"]))
            return {"items": rows,
              "note": "Local session estimates, not a provider bill or remaining subscription quota."}
        if action == "limits":
            rows = []
            for cred in self.hub.credentials():      # a service nothing can report on has no row: none is made up
                found = limits.read(cred["id"], data.get("fresh") == "1") if cred["present"] else None
                if found:
                    rows.append({"id": cred["id"], "name": cred["name"], **found})
            return {"items": rows}
        if action == "model-metadata":
            model = data.get("model", "")
            require(isinstance(model, str) and len(model) <= 500, "Invalid model ID.")
            return {"model": model, "metadata": session.model_metadata(model)}
        if action == "advanced":
            settings = session.read_settings()
            # Arbitrary request bodies may contain credentials. Only the routing/knob allowlist is returned.
            return {"values": {k: v for k, v in settings.items() if k in ADVANCED},
                    "defaults": {"models": session.DEFAULT_MODELS,
                                 "reasoning_effort": session.DEFAULT_CONFIG["reasoning_effort"]},
                    "providers": ["openai-responses", "openai-chat", "anthropic", "copilot"]}
        if action == "skills":
            root = auth.home() / "skills"
            rows = []
            for path in sorted(root.glob("*/SKILL.md")):
                if path.is_symlink() or path.parent.is_symlink() or path.stat().st_size > 1_000_000:
                    continue
                rows.append({"name": path.parent.name, "text": path.read_text(encoding="utf-8"), "path": str(path)})
            return {"items": rows}
        if action in ("git-summary", "scripts"):
            _, cwd, project = self.place(data)
            if action == "scripts":
                return {"items": scripts(project), "project": project}
            from freehand import gitflow
            return gitflow.summary(cwd, pr=data.get("pr") != "0")
        c, cwd = self.context(data)
        if action == "files":
            if data.get("root") == "session":
                return folder_view(c.dir, data)
            changed = None
            if data.get("mode") == "changed":
                # Filter before paging. A modified file may be far beyond the first page of siblings.
                changed = {str(cwd / f["path"]) for f in c.changes()["files"]}
            return folder_view(cwd, data, changed)
        if action == "document":
            return read_document(document_path(cwd, data.get("path")))
        if action == "git":
            return git_status(cwd, guard=data.get("guard") == "1")
        if action == "git-commit":
            revision = data.get("commit", "")
            require(isinstance(revision, str) and re.fullmatch(r"[a-fA-F0-9]{4,64}", revision), "Invalid commit ID.")
            patch = git(git_root(cwd), "show", "--no-ext-diff", "--no-textconv", "--no-color", revision, "--",
                        preview=True)
            return {"patch": patch[:PATCH_CHARS], "cut": len(patch) > PATCH_CHARS}
        if action == "git-diff":
            root = git_root(cwd)
            path = git_path(root, data.get("path"))
            staged = data.get("staged") == "1"
            if data.get("untracked") == "1":
                patch = untracked_patch(root / path)
            else:
                paths = staged_paths(root, [path]) if staged else [path]
                flags = ["--cached", "--find-renames"] if staged else []
                patch = git(root, "diff", "--no-ext-diff", "--no-textconv", "--no-color",
                            *flags, "--", *paths, preview=True)
            return {"patch": patch[:PATCH_CHARS], "cut": len(patch) > PATCH_CHARS, "path": path}
        if action == "terminals":
            return {"items": [t.read(int(data.get("after") or 0)) for t in self.terminals.values()
                              if t.owner == c.dir.name and (not data.get("id") or data["id"] == t.id)]}
        if action == "csv":
            path = inside(cwd, data.get("path", ""))
            require(path.is_file(), "Select a CSV file.", 404)
            with path.open("rb") as stream:
                data = stream.read(DOCUMENT_LIMIT + 1)
            require(len(data) <= DOCUMENT_LIMIT, "CSV preview is limited to 2 MB.", 413)
            try:
                text = data.decode("utf-8-sig")
            except UnicodeError:
                raise WorkbenchError("CSV must be UTF-8 encoded.") from None
            return {"path": str(path), **sheet_preview(text, path)}
        raise WorkbenchError("Not found.", 404)

    @staticmethod
    def config_problem() -> str | None:
        try:
            session.read_settings()
        except session.SettingsError as exc:
            return str(exc)
        return None

    def post(self, action: str, data: dict) -> dict:
        if action in ("state", "endpoint-key", "advanced", "connection", "connection-models", "limits-install"):
            return self._post(action, data)
        with self.lock:
            return self._post(action, data)

    def _post(self, action: str, data: dict) -> dict:
        if action in ("connection", "connection-models"):
            from freehand import connections
            if action == "connection-models":
                return connections.models(data, self.hub.cwd)
            return connections.mutate(data)
        if action == "limits-install":           # minutes of npm: not under the lock the other actions share
            require(data.get("confirm") is True, "Confirm the installation first.")
            return limits.install(str(data.get("service") or ""))
        if action == "state":
            return workbench_state.patch(data.get("changes"), data.get("client", ""), data.get("seq", 0),
                                         seen_before=data.get("seen_before"))
        if action in ("restore", "purge"):
            return change_trash(action, data)
        if action == "cleanup":
            root = auth.home() / "workspaces"
            path = inside(root, data.get("id", ""))
            require(path.parent == root.resolve() and path.name == data.get("id") and path.is_dir(),
                    "Select a workspace.")
            require(data.get("confirm") == path.name, "Type the workspace ID to confirm removal.")
            require(not workspace_owners().get(path.name),
                    "This workspace is still owned by sessions (including Trash). Restore or remove them first.", 409)
            self.idle_folder(path, terminals=True)
            shutil.rmtree(path)
            return {"ok": True}
        if action == "endpoint-key":
            name, key = data.get("name"), data.get("key")
            require(isinstance(name, str) and re.fullmatch(r"[A-Z_][A-Z0-9_]{0,100}", name),
                    "Use an uppercase environment-variable name, such as CUSTOM_API_KEY.")
            require(key is None or isinstance(key, str) and 0 < len(key.strip()) <= 20000, "Invalid API key.")
            auth.Store().set_api_key(name, key.strip() if key else None)
            return {"ok": True}
        if action == "advanced":
            values = data.get("values")
            require(isinstance(values, dict) and not (set(values) - ADVANCED), "Unknown advanced setting.")
            require(len(json.dumps(values)) <= 100_000, "Settings are too large.")
            validate_advanced(values)
            with session._settings_lock():
                settings = session.read_settings()
                for key, value in values.items():
                    if value is None:
                        settings.pop(key, None)
                    else:
                        settings[key] = value
                session.sync_connection(settings)
                session.write_settings(settings)
            return {"ok": True}
        if action == "skill":
            name = data.get("name", "")
            require(isinstance(name, str) and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,80}", name),
                    "Use letters, numbers, dots, underscores or dashes for the skill name.")
            root = auth.home() / "skills"
            path = inside(root, name, exists=False)
            require(path.parent == root.resolve() and not path.is_symlink(), "Invalid skill folder.")
            target = path / "SKILL.md"
            require(not target.is_symlink(), "A linked skill cannot be edited here.")
            if data.get("remove"):
                require(data.get("confirm") is True, "Confirm removal.")
                target.unlink()
            else:
                text = data.get("text")
                require(isinstance(text, str) and 0 < len(text.encode()) <= 1_000_000,
                  "Skill text is empty or too large.")
                require(not target.exists() or data.get("replace") is True,
                  "This skill exists. Confirm replacement.", 409)
                path.mkdir(parents=True, exist_ok=True)
                temp = path / ".SKILL.md.tmp"
                temp.write_text(text, encoding="utf-8")
                os.replace(temp, target)
            return {"ok": True}
        if action == "repair-config":
            require(data.get("confirm") is True and self.config_problem(), "Only an invalid config can be reset here.")
            path = session.settings_path()
            backup = path.with_name(f"config.recovery-{time.time_ns()}.json")
            path.rename(backup)
            session.write_settings({})
            return {"backup": str(backup)}
        if action == "scripts":
            _, _, project = self.place(data)
            require(project, "Project scripts belong to a project; this conversation has none.", 409)
            return {"items": save_scripts(project, data.get("items"))}
        c, cwd = self.context(data)
        if action == "terminal":
            operation = data.get("action")
            if operation == "start":
                require(len(self.terminals) < 12,
                        "Close a terminal before opening another (maximum 12).", 409)
                command, name = data.get("command"), data.get("name")
                require(command is None or (isinstance(command, str) and len(command) <= 4000),
                        "A script is one command line of up to 4000 characters.")
                with c.lock:
                    c.ensure_open()
                    term = Terminal(cwd, c.dir.name)
                    term.name = str(name)[:60] if isinstance(name, str) else ""
                    self.terminals[term.id] = term
                if command:
                    term.write(command.strip() + "\r")
                return term.read()
            term = self.terminals.get(data.get("id"))
            require(term and term.owner == c.dir.name, "No such terminal in this session.", 404)
            if operation == "input":
                require(isinstance(data.get("text"), str), "Terminal input must be text.")
                term.write(data["text"])
            elif operation == "resize":
                term.resize(int(data.get("rows", 30)), int(data.get("cols", 100)))
            elif operation == "close":
                term.close()
                self.terminals.pop(term.id)
            else:
                raise WorkbenchError("Unknown terminal operation.")
            return {"ok": True}
        if action == "open-folder":
            run(cwd, ["/usr/bin/open", str(cwd)] if sys.platform == "darwin" else ["xdg-open", str(cwd)])
            return {"ok": True}
        if action == "editor":
            editor = data.get("editor") or "code"
            apps = {"code": "Visual Studio Code", "cursor": "Cursor", "windsurf": "Windsurf", "zed": "Zed"}
            require(editor in apps, "Choose a supported editor.")
            target = inside(cwd, data.get("path") or ".")
            line = int(data.get("line") or 1)
            args = [editor, str(target)]
            if target.is_file() and editor != "zed":
                args = [editor, "--goto", f"{target}:{max(1, line)}"]
            try:
                run(cwd, args)
            except WorkbenchError:
                if sys.platform != "darwin" or shutil.which(editor):
                    raise
                # GUI installations on macOS often run without optional CLI shims on PATH.
                run(cwd, ["/usr/bin/open", "-a", apps[editor], str(target)])
            return {"ok": True}
        if action in ("save-as", "promote"):
            self.idle_folder(cwd)
            source = inside(cwd, data.get("path") or ".")
            raw = data.get("destination")
            require(isinstance(raw, str) and raw.startswith(("/", "~")), "Choose an absolute destination path.")
            target = Path(raw).expanduser().resolve()
            require(not target.exists(),
              "The destination already exists. Choose a new name; nothing was overwritten.", 409)
            require(target.parent.is_dir(), "The destination's parent folder does not exist.")
            require(target != source and source not in target.parents, "Choose a destination outside the source.")
            if action == "promote":
                require(session.project_path(session.info(c.dir)) is None,
                  "Only No project workspaces can be moved here.")
                require(source == cwd, "Move the whole workspace, not a subdirectory.")
            if action == "promote" and data.get("move"):
                self.idle_folder(cwd, terminals=True)
                require(data.get("confirm") is True, "Confirm moving the files; the old conversation stays in place.")
                refs = [s for s in workspace_records()
                        if Path(s.get("cwd") or "/").resolve().is_relative_to(cwd)]
                require(len(refs) == 1, "This workspace is shared with another conversation or Trash entry. "
                        "Copy it instead, so the other conversation keeps its files.", 409)
                require(not (cwd / ".git").is_file(), "This is a linked worktree. Manage its location in Git instead.")
                shutil.move(str(cwd), str(target))
                cwd.mkdir(parents=True, exist_ok=True)
                self.hub.list_project(str(target), True)
                return {"path": str(target), "needs_trust": True, "original_kept": False}
            # Never follow links out of the selected tree while exporting an artifact.
            if source.is_dir():
                shutil.copytree(source, target, symlinks=True, ignore=shutil.ignore_patterns(".git"))
            else:
                shutil.copy2(source, target)
            if action == "promote":
                # Preserve the old working directory/context. The new project gets a fresh conversation.
                self.hub.list_project(str(target), True)
                return {"path": str(target), "needs_trust": True, "original_kept": True}
            return {"path": str(target)}
        if action == "document":
            self.idle_folder(cwd)
            return save_document(cwd, data)
        if action == "git":
            root = git_root(cwd)
            self.idle_folder(root, repository=True)
            current = git_status(root, guard=True) if "guard" in data else None
            if current is not None:
                require(data["guard"] == current["guard"],
                        "Git status changed. Refresh and review the files and branch before retrying.", 409)
            operation = data.get("action")
            paths = data.get("paths") or []
            require(isinstance(paths, list) and all(isinstance(p, str) for p in paths), "Invalid paths.")
            paths = [git_path(root, p) for p in paths]
            ref = str(data.get("branch") or "")
            if operation in ("stage", "unstage", "discard"):
                require(paths, "Select at least one file.")
                if operation == "stage":
                    out = git(root, "add", "--", *paths)
                elif operation == "unstage":
                    if git(root, "rev-parse", "--revs-only", "HEAD^{commit}").strip():
                        out = git(root, "restore", "--staged", "--", *staged_paths(root, paths, current))
                    else:
                        out = git(root, "rm", "--cached", "--", *paths)
                else:
                    require(data.get("confirm") is True, "Confirm discarding these unstaged changes.")
                    out = git(root, "restore", "--worktree", "--", *paths)
            elif operation in ("commit-all", "commit-push", "push-auto", "create-pr", "merge-back"):
                from freehand import gitflow
                out = ""
                require(operation == "commit-all" or data.get("confirm") is True, "Confirm the push.")
                message = data.get("message")
                if operation == "commit-all":
                    out = gitflow.commit_all(root, message)
                if operation == "commit-push":
                    commit, pushed = gitflow.commit_and_push(root, message)
                    out = commit + pushed
                if operation == "push-auto":
                    out = gitflow.push(root)
                if operation == "create-pr":
                    return gitflow.create_pr(root, str(data.get("title") or ""), str(data.get("body") or ""),
                                             message=message if isinstance(message, str) else "")
                if operation == "merge-back":
                    self.idle_folder(gitflow.main_worktree(root), repository=True)
                    return gitflow.merge_back(root)
                return {"output": out}
            elif operation == "commit":
                message = data.get("message")
                require(isinstance(message, str) and message.strip(), "Write a commit message.")
                out = git(root, "commit", "-m", message[:10000], timeout=120)
            elif operation in ("remote-add", "remote-remove"):
                name = data.get("name", "")
                require(isinstance(name, str) and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]*", name),
                        "Choose a valid remote name.")
                require(data.get("confirm") is True, "Confirm the remote configuration change.")
                if operation == "remote-add":
                    url = data.get("url", "")
                    require(isinstance(url, str) and (url.startswith("https://")
                            or re.fullmatch(r"[A-Za-z0-9_.-]+@[A-Za-z0-9_.-]+:[A-Za-z0-9_./-]+", url)),
                            "Use an HTTPS or user@host:repository Git URL.")
                    if url.startswith("https://"):
                        endpoint(url)
                    out = git(root, "remote", "add", name, url)
                else:
                    out = git(root, "remote", "remove", name)
            elif operation == "branch-delete":
                git(root, "check-ref-format", "--branch", ref)
                require(data.get("confirm") is True and not ref.startswith("-"), "Confirm deleting the merged branch.")
                out = git(root, "branch", "--delete", "--", ref)
            elif operation in ("fetch", "pull", "push"):
                require(data.get("confirm") is True, "Confirm the remote operation.")
                extra = ["--ff-only"] if operation == "pull" else []
                if operation == "push":
                    from freehand import gitflow
                    out = gitflow.push(root, str(data.get("upstream") or ""))
                else:
                    out = git(root, operation, *extra, timeout=120)
            elif operation in ("switch", "branch", "merge", "worktree-add"):
                git(root, "check-ref-format", "--branch", ref)
                require(not ref.startswith("-"), "Invalid branch.")
                if operation == "worktree-add":
                    parent = auth.home() / "worktrees"
                    parent.mkdir(parents=True, exist_ok=True)
                    target = parent / (re.sub(r"[^A-Za-z0-9_.-]", "-", ref)[:60] + "-" + str(time.time_ns()))
                    out = git(root, "worktree", "add", "-b", ref, str(target))
                    self.hub.list_project(str(target), True)
                    return {"output": out, "path": str(target)}
                out = git(root, *({"switch": ["switch", ref], "branch": ["switch", "-c", ref],
                                  "merge": ["merge", "--no-edit", ref]}[operation]), timeout=120)
            elif operation == "worktree-remove":
                raw = data.get("path")
                require(isinstance(raw, str), "Select a worktree.")
                target = Path(raw).resolve()
                worktrees = git_status(root)["worktrees"]
                require(any(Path(w["worktree"]).resolve() == target for w in worktrees), "Unknown worktree.")
                require(target != root, "Cannot remove the current worktree.")
                require(data.get("confirm") is True, "Confirm removing the clean worktree.")
                self.idle_folder(target, terminals=True)
                require(not any(Path(s.get("cwd") or "/").resolve().is_relative_to(target) for s in all_records()),
                        "Move active conversations to Trash before removing their worktree.", 409)
                out = git(root, "worktree", "remove", "--", str(target))
            elif operation in ("stash", "stash-pop"):
                out = git(root, "stash", *(["push", "-u"] if operation == "stash" else ["pop"]))
            else:
                raise WorkbenchError("Unknown Git operation.")
            return {"output": out}
        raise WorkbenchError("Not found.", 404)

    def terminals_running(self) -> bool:
        return any(t.process.poll() is None for t in list(self.terminals.values()))

    def close(self) -> None:
        for term in list(self.terminals.values()):
            term.close()
