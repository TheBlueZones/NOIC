"""Filesystem checks shared by the offline storage report and cleanup."""
from __future__ import annotations

import contextlib
import os
from pathlib import Path
import stat
from typing import Iterator

from freehand.runtime import auth

VOLUME_ROOTS = tuple(map(Path, ("/Volumes", "/media", "/mnt", "/run/media"))) if os.name == "posix" else ()


def _parent_stamp(parent: os.stat_result) -> bytes:
    return f"{parent.st_dev}:{parent.st_ino}\n".encode("ascii")


def record_parent(repo: Path, folder: Path) -> None:
    """A mount can be replaced by an empty directory, even outside the standard mount locations."""
    try:
        with (repo / "workdir.parent").open("xb") as marker:
            parent = folder.parent.stat()
            if folder.stat().st_dev == parent.st_dev:
                marker.write(_parent_stamp(parent))
            # An empty marker conservatively preserves a project that is itself the root of a drive.
    except OSError:
        pass  # A missing cleanup hint must not prevent undo.


def missing_project_parent(repo: Path, folder: Path) -> bytes | None:
    """Identify the containing directory only when a single project entry is missing on an available volume."""
    try:
        folder.lstat()
    except FileNotFoundError:
        pass
    except OSError:
        return None
    else:
        return None
    if ".." in folder.parts or not directory(folder.parent):
        return None
    try:
        for root in VOLUME_ROOTS:
            if folder.is_relative_to(root):
                if not any(p.is_mount() for p in folder.parents if p != root and p.is_relative_to(root)):
                    return None
        info = folder.parent.lstat()
        if not stat.S_ISDIR(info.st_mode):
            return None
        current = _parent_stamp(info)
        marker = repo / "workdir.parent"
        try:
            marker.lstat()
        except FileNotFoundError:
            return current  # Older stores have no hint.
        if regular(marker) and _read_marker(marker, 128) == current:
            return current
    except OSError:
        pass
    return None


def directory(path: Path) -> bool:
    """Check one level at a time so no child is reached via a link."""
    try:
        return stat.S_ISDIR(path.lstat().st_mode) and not (hasattr(path, "is_junction") and path.is_junction())
    except OSError:
        return False


def regular(path: Path) -> bool:
    try:
        return stat.S_ISREG(path.lstat().st_mode)
    except OSError:
        return False


def inside(path: Path) -> bool:
    home = auth.home()
    if path == home or not path.is_relative_to(home):
        return False
    parts = path.relative_to(home).parts
    if ".." in parts:
        return False
    current = home
    for part in parts[:-1]:
        current /= part
        if not directory(current):
            return False
    return directory(path) or regular(path)


def size(path: Path) -> int:
    total = 0
    pending = [path]
    while pending:
        current = pending.pop()
        try:
            info = current.lstat()
            if stat.S_ISREG(info.st_mode):
                total += info.st_size
            elif stat.S_ISDIR(info.st_mode) and directory(current):
                pending.extend(current.iterdir())
        except OSError:
            continue
    return total


def drafts(home: Path) -> tuple[int, int]:
    folder = home / "native-drafts"
    if not directory(folder):
        return 0, 0
    counts = {".txt": 0, ".copy": 0}
    try:
        for p in folder.iterdir():
            if p.suffix in counts and len(p.stem) == 64 and regular(p):
                counts[p.suffix] += 1
    except OSError:
        pass
    return counts[".txt"], counts[".copy"]


def _read_marker(marker: Path, limit: int) -> bytes:
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    with os.fdopen(os.open(marker, flags), "rb") as f:
        info = os.fstat(f.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            return b""
        raw = f.read(limit + 1)
        return raw if len(raw) <= limit else b""


def workdir(repo: Path) -> Path | None:
    marker = repo / "workdir"
    if not regular(marker):
        return None
    try:
        raw = _read_marker(marker, 8192)
        # The marker has one trailing newline. A space at the end of a project name is significant.
        value = raw.decode("utf-8").removesuffix(os.linesep)
        if any(c in value for c in "\n\r\0"):
            return None
        folder = Path(value)
        return folder if folder.is_absolute() else None
    except (OSError, UnicodeError):
        return None


@contextlib.contextmanager
def idle(lock: Path) -> Iterator[bool]:
    """Try an existing session or snapshot lock without creating files in old or read-only profiles."""
    try:
        import fcntl
    except ImportError:  # pragma: no cover - same fallback as the session writer
        yield not lock.is_symlink()
        return
    fd = None
    try:
        try:
            fd = os.open(lock, os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | os.O_NONBLOCK)
            info = os.fstat(fd)
            available = stat.S_ISREG(info.st_mode) and info.st_nlink == 1
            if available:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except FileNotFoundError:
            available = True
        except OSError:
            available = False
        yield available
    finally:
        if fd is not None:
            os.close(fd)


def maintain(repo: Path, folder: Path) -> None:
    import shutil
    import subprocess
    from freehand import snapshots

    if not regular(repo / "HEAD") or not shutil.which("git"):
        return
    try:
        if snapshots.store_for(folder) != repo or not directory(repo / "objects"):
            return
        if any(path.is_symlink() for path in repo.rglob("*")):
            return
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_TERMINAL_PROMPT="0")
        subprocess.run([*snapshots.GIT, "-c", f"core.hooksPath={os.devnull}", "-c", "gc.autoDetach=false",
                        f"--git-dir={repo}", "gc", "--auto", "--quiet"], env=env,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=60)
    except (OSError, RuntimeError, subprocess.TimeoutExpired):
        pass


def _remove_tree(parent: int, name: str) -> None:
    import shutil
    import sys

    if sys.version_info >= (3, 11) and shutil.rmtree.avoids_symlink_attacks:
        shutil.rmtree(name, dir_fd=parent)
        return
    # Python 3.10's rmtree has no dir_fd. Anchor all child operations to the parent we opened.
    fd = os.open(name, os.O_DIRECTORY | os.O_NOFOLLOW | os.O_RDONLY, dir_fd=parent)
    try:
        for child in os.listdir(fd):
            if stat.S_ISDIR(os.stat(child, dir_fd=fd, follow_symlinks=False).st_mode):
                _remove_tree(fd, child)
            else:
                os.unlink(child, dir_fd=fd)
    finally:
        os.close(fd)
    os.rmdir(name, dir_fd=parent)


def remove(path: Path, selected: os.stat_result) -> bool:
    """Refuse a substituted target, even when a parent changed during the size scan."""
    if not inside(path) or not os.path.samestat(selected, path.lstat()):
        return False
    if os.name != "posix":  # pragma: no cover - dir_fd is not supported on Windows
        import shutil
        if stat.S_ISDIR(selected.st_mode):
            shutil.rmtree(path)
        else:
            path.unlink()
        return True
    home = auth.home()
    with contextlib.ExitStack() as stack:
        parent = os.open(home, os.O_DIRECTORY | os.O_RDONLY)
        stack.callback(os.close, parent)
        for part in path.relative_to(home).parts[:-1]:
            parent = os.open(part, os.O_DIRECTORY | os.O_NOFOLLOW | os.O_RDONLY, dir_fd=parent)
            stack.callback(os.close, parent)
        if not os.path.samestat(selected, os.stat(path.name, dir_fd=parent, follow_symlinks=False)):
            return False
        if stat.S_ISDIR(selected.st_mode):
            _remove_tree(parent, path.name)
        else:
            os.unlink(path.name, dir_fd=parent)
        return True
