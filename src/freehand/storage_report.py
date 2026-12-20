"""An on-demand metadata report. No filenames, commit IDs, profile path or file contents leave this module."""
from __future__ import annotations

import os
from pathlib import Path
import stat
import subprocess
import time

from freehand import local_storage as storage, snapshots
from freehand.runtime import auth

CATEGORIES = ("sessions", "trace", "trash", "native-drafts", "snapshots", "workspaces", "workbench.sqlite3", "web.log")


def _has_history(repo: Path, folder: Path, paths: tuple[str, ...], seconds: float) -> bool:
    # Never fetch a missing object, acquire an optional Git lock, invoke hooks or inspect project content.
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(GIT_ALLOW_PROTOCOL="", GIT_TERMINAL_PROMPT="0", GIT_OPTIONAL_LOCKS="0", GIT_NO_LAZY_FETCH="1",
               GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_NO_REPLACE_OBJECTS="1")
    # The private Git directory can itself be under the worktree. Anchor the pathspec at the project root.
    flags = "top,icase,literal" if snapshots.ignores_case(folder) else "top,literal"
    specs = [] if "." in paths else [f":({flags}){p}" for p in paths]
    result = subprocess.run(
        [*snapshots.GIT, "-c", f"core.hooksPath={os.devnull}", f"--git-dir={repo.absolute()}",
         "rev-list", "--max-count=1", "--full-history", "--all", "--reflog", "--", *specs],
        cwd=repo, env=env, timeout=seconds, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True)
    return bool(result.stdout.strip())


def _history(home: Path, stores: dict[Path, bool], deadline: float) -> dict[str, int]:
    counts = {"stores": len(stores), "nested": 0, "found": 0, "unknown": 0, "busy": 0}
    for repo, safe in stores.items():
        try:
            if not safe or time.monotonic() >= deadline or not storage.inside(repo):
                counts["unknown"] += 1
                continue
            with storage.idle(repo / "freehand.lock") as idle:
                if not idle:
                    counts["busy"] += 1
                    continue
                folder = storage.workdir(repo)
                if (folder is None or not folder.is_dir() or not storage.regular(repo / "HEAD")
                        or (repo.parent == home / "snapshots" and snapshots.store_for(folder) != repo)):
                    counts["unknown"] += 1
                    continue
                paths = snapshots._private_paths(folder, repo)
                if paths:
                    counts["nested"] += 1
                    remaining = deadline - time.monotonic()
                    if remaining <= 0:
                        counts["unknown"] += 1
                    elif _has_history(repo, folder, paths, min(2., remaining)):
                        counts["found"] += 1
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError):
            counts["unknown"] += 1
    return counts


def collect(*, limit: int = 200_000, seconds: float = 6.) -> dict:
    """Bound a manual scan so opening the settings cannot queue an unbounded operation on a large profile."""
    home = auth.home()
    deadline = time.monotonic() + seconds
    sizes = dict.fromkeys(CATEGORIES, 0)
    drafts = {"text": 0, "complete": 0}
    stores: dict[Path, bool] = {}
    partial = False
    def incomplete(repo: Path | None) -> None:
        nonlocal partial
        partial = True
        if repo:
            stores[repo] = False

    def visit(folder: Path, group: str, depth: int = 0, repo: Path | None = None) -> None:
        nonlocal limit
        # Stream one directory at a time. Workspaces can contain tens of thousands of build products.
        if depth > 64 or not storage.directory(folder):
            incomplete(repo)
            return
        with os.scandir(folder) as children:
            for child in children:
                if limit <= 0 or time.monotonic() >= deadline:
                    incomplete(repo)
                    return
                limit -= 1
                try:
                    entry = child.stat(follow_symlinks=False)
                    if stat.S_ISREG(entry.st_mode):
                        sizes[group] += entry.st_size
                        if group == "native-drafts" and depth == 0:
                            stem, ext = os.path.splitext(child.name)
                            if len(stem) == 64 and ext in (".copy", ".txt"):
                                drafts["complete" if ext == ".copy" else "text"] += 1
                        continue
                    path = folder / child.name
                    legacy = depth == 1 and group in ("sessions", "trash") and child.name == "snapshots.git"
                    if legacy or (depth == 0 and group == "snapshots"):
                        stores[path] = stat.S_ISDIR(entry.st_mode)
                        try:
                            visit(path, "snapshots", depth + 1, path)
                        except OSError:
                            incomplete(path)
                    elif stat.S_ISDIR(entry.st_mode):
                        visit(path, group, depth + 1, repo)
                    elif repo:
                        incomplete(repo)
                except OSError:
                    incomplete(repo)

    for name in CATEGORIES:
        if limit <= 0 or time.monotonic() >= deadline:
            incomplete(None)
            break
        path = home / name
        try:
            info = path.lstat()
        except FileNotFoundError:
            continue
        except OSError:
            incomplete(None)
            continue
        if stat.S_ISREG(info.st_mode):
            sizes[name] = info.st_size
        else:
            try:
                visit(path, name)
            except OSError:
                incomplete(None)
    history = _history(home, stores, deadline)
    return {"sizes": sizes, "drafts": drafts, "history": history, "partial": partial}
