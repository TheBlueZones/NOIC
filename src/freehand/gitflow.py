"""Git actions the person starts from the page's header and composer: the one-click action (commit, push, open a
pull request), the branch, and a worktree of its own for a new conversation. Nothing here runs for the model."""
from __future__ import annotations

import hashlib
import json
import re
import shutil
import threading
import time
from pathlib import Path
from typing import Any, NamedTuple
from urllib.parse import quote

from freehand.runtime import auth
from freehand.workbench import WorkbenchError, git, git_files, git_root, registered_trees, require, run

_PRS: dict[tuple[str, str], tuple[float, dict[str, Any] | None]] = {}
_PRS_LOCK = threading.Lock()
PR_TTL = 60.0


def web_url(remote: str) -> str | None:
    """The web page of a GitHub (or GitHub-like) remote, for its compare and pull request pages."""
    remote = remote.strip()
    found = (re.fullmatch(r"[\w.-]+@([\w.-]+):([\w./-]+?)(?:\.git)?/?", remote)
             or re.fullmatch(r"(?:https|ssh)://(?:[^@/]+@)?([\w.-]+)(?::\d+)?/([\w./-]+?)(?:\.git)?/?", remote))
    return f"https://{found.group(1)}/{found.group(2)}" if found else None


def _try(root: Path, *args: str) -> str:
    try:
        return git(root, *args).strip()
    except WorkbenchError:
        return ""


def default_branch(root: Path, remote: str) -> str:
    head = _try(root, "symbolic-ref", "--quiet", "--short", f"refs/remotes/{remote}/HEAD") if remote else ""
    if head:
        return head.split("/", 1)[-1]
    branches = set(_try(root, "for-each-ref", "--format=%(refname:short)", "refs/heads").splitlines())
    return next((b for b in ("main", "master", "trunk") if b in branches), "")


def pull_request(root: Path, branch: str) -> dict[str, Any] | None:
    """The open or last pull request of *branch*, through the GitHub CLI when it is installed and signed in. A
    minute's cache: the header asks after every turn, and `gh` asks the network."""
    if not branch or branch.startswith("-") or not shutil.which("gh"):
        return None
    key = (str(root), branch)
    with _PRS_LOCK:
        cached = _PRS.get(key)
        if cached and time.monotonic() - cached[0] < PR_TTL:
            return cached[1]
    found = None
    try:
        out = run(root, ["gh", "pr", "view", branch, "--json", "number,url,state,title"], timeout=8)
        data = json.loads(out)
        if isinstance(data, dict) and data.get("url"):
            found = {k: data.get(k) for k in ("number", "url", "state", "title")}
    except (WorkbenchError, ValueError):
        found = None
    with _PRS_LOCK:
        _PRS[key] = (time.monotonic(), found)
    return found


def forget_pull_request(root: Path, branch: str) -> None:
    with _PRS_LOCK:
        _PRS.pop((str(root), branch), None)


def main_worktree(root: Path) -> Path:
    trees = registered_trees(root)
    return Path(trees[0]["worktree"]).resolve() if trees else root


def summary(cwd: Path, pr: bool = True) -> dict[str, Any]:
    """What the header and the composer show about the repository *cwd* is in, and the one action offered."""
    try:
        root = git_root(cwd)
    except WorkbenchError:
        return {"repo": False}
    branch = _try(root, "branch", "--show-current")
    files = git_files(root, "all")
    remotes = _try(root, "remote").splitlines()
    upstream = _try(root, "rev-parse", "--abbrev-ref", "@{upstream}")
    ahead = behind = 0
    if upstream:
        counts = _try(root, "rev-list", "--left-right", "--count", "HEAD...@{upstream}").split()
        if len(counts) == 2:
            ahead, behind = int(counts[0]), int(counts[1])
    else:
        ahead = int(_try(root, "rev-list", "--count", "HEAD") or 0) if branch else 0
    target = push_target(root, branch, remotes, upstream)
    remote = next((r for r in sorted(remotes, key=len, reverse=True) if upstream.startswith(r + "/")), target.remote)
    base = default_branch(root, remote)
    main = main_worktree(root)
    out = {"repo": True, "root": str(root), "branch": branch, "changes": len(files), "upstream": upstream,
           "changed": [file["path"] for file in files[:20]], "push_to": target.name,
           "can_pr": target.can_pr(branch, upstream),
           "ahead": ahead, "behind": behind, "remote": remote, "default": base,
           "web": web_url(_try(root, "remote", "get-url", remote)) if remote else None,
           "worktree": main != root, "main": str(main), "gh": bool(shutil.which("gh")),
           "branches": _try(root, "for-each-ref", "--sort=-committerdate",
                            "--format=%(refname:short)", "refs/heads").splitlines(),
           "pr": pull_request(root, branch) if pr and remote and branch and branch != base else None}
    out["quick"] = quick_action(out)
    return out


def quick_action(s: dict[str, Any]) -> dict[str, Any]:
    """The header's one button, after the state of the branch: what most people do next with it. The person still
    confirms what it does (a commit asks for its message, a push or a pull request says where it goes)."""
    def hint(label: str, why: str) -> dict[str, Any]:
        return {"label": label, "action": None, "hint": why}

    if not s.get("repo"):
        return hint("Commit", "This folder is not a Git repository.")
    if not s["branch"]:
        return hint("Commit", "Switch to a branch first (the repository is on a detached HEAD).")
    open_pr = bool(s.get("pr") and str(s["pr"].get("state", "")).upper() == "OPEN")
    on_default = s["branch"] == s.get("default")
    skip_pr = open_pr or on_default or not s.get("can_pr", True)
    if s["changes"]:
        if not s.get("push_to", s["remote"]) or s["behind"]:
            return {"label": "Commit", "action": "commit"}
        if skip_pr:
            return {"label": "Commit & push", "action": "commit-push"}
        return {"label": "Commit, push & PR", "action": "commit-push-pr"}
    if not s["remote"]:
        return hint("Commit", "Nothing to commit, and no remote to push to.")
    if s["behind"] and s["ahead"]:
        return hint("Sync", "The branch and its upstream have diverged: pull or rebase in the terminal.")
    if s["behind"]:
        return {"label": "Pull", "action": "pull"}
    if s["ahead"] and s.get("push_to", s["remote"]):
        if skip_pr:
            return {"label": "Push", "action": "push"}
        return {"label": "Push & create PR", "action": "push-pr"}
    if open_pr:
        return {"label": "View PR", "action": "view-pr"}
    if not skip_pr and s.get("upstream"):
        return {"label": "Create PR", "action": "pr"}
    return hint("Up to date", "Nothing to commit or push.")


def commit_all(root: Path, message: str) -> str:
    require(isinstance(message, str) and message.strip(), "Write a commit message.")
    git(root, "add", "--all")
    return git(root, "commit", "-m", message[:10000], timeout=120)


class Target(NamedTuple):
    remote: str
    branch: str

    @property
    def name(self) -> str:
        return f"{self.remote}/{self.branch}" if self.remote else ""

    def can_pr(self, branch: str, upstream: str) -> bool:
        return bool(self.name and self.branch == branch and (not upstream or upstream == self.name))


def push_target(root: Path, branch: str, remotes: list[str], upstream: str) -> Target:
    """Describe only a named branch on a configured remote, never a raw URL from local configuration."""
    unknown = Target("", "")
    if not remotes or not branch:
        return unknown
    if not upstream:
        # First publication also sets the upstream. With two remotes, leave this to the person's picker.
        return Target(remotes[0], branch) if len(remotes) == 1 else unknown
    # Git can be set up to pull from one project and push to a fork. Names may include slashes.
    fmt = "%(upstream:remotename)%00%(upstream:remoteref)%00%(push:remotename)%00%(push:remoteref)%00%(push)"
    fields = _try(root, "for-each-ref", "--format=" + fmt, "refs/heads/" + branch).split("\0")
    if len(fields) != 5:
        return unknown
    source, tracked, remote, ref, pushed = fields
    remote = remote or source
    if remote not in remotes or remote.startswith("-"):
        return unknown
    if ref:
        return Target(remote, ref.removeprefix("refs/heads/")) if ref.startswith("refs/heads/") else unknown
    prefix = f"refs/remotes/{remote}/"
    if pushed.startswith(prefix):
        return Target(remote, pushed[len(prefix):])
    if remote != source or tracked == "refs/heads/" + branch:
        return Target(remote, branch)
    return unknown


class Publication(NamedTuple):
    local: str
    target: Target
    first: bool
    endpoint: bytes


def prepare_push(root: Path, selected: str = "") -> Publication:
    branch = git(root, "branch", "--show-current").strip()
    require(branch, "Switch to a branch before pushing.")
    require(not branch.startswith("-"), "Invalid branch name.")
    remotes = git(root, "remote").splitlines()
    upstream = _try(root, "rev-parse", "--abbrev-ref", "@{upstream}")
    if selected:
        require(not upstream, "This branch already has an upstream. Refresh the Git panel.", 409)
        require(selected in remotes and not selected.startswith("-"), "Choose a configured remote.")
        target = Target(selected, branch)
    else:
        target = push_target(root, branch, remotes, upstream)
    require(target.remote and not target.remote.startswith("-"),
            "Choose a remote in the Git panel or explicitly push this branch from a terminal.")
    git(root, "check-ref-format", "refs/heads/" + target.branch)
    urls = git(root, "remote", "get-url", "--push", "--all", target.remote).splitlines()
    require(len(urls) == 1, "This remote has multiple push destinations. Choose one in the terminal.", 409)
    return Publication(branch, target, not upstream, hashlib.sha256(urls[0].encode()).digest())


def push(root: Path, selected: str = "", *, expected: Publication | None = None) -> str:
    plan = prepare_push(root, selected)
    require(not expected or plan == expected, "Git push destination changed. Review the branch and remote.", 409)
    # A plain push may follow tags or publish every matching branch. The dialog confirms just one ref.
    args = ["--set-upstream"] if plan.first else []
    refspec = f"refs/heads/{plan.local}:refs/heads/{plan.target.branch}"
    return git(root, "push", "--no-follow-tags", "--recurse-submodules=no", *args,
               "--", plan.target.remote, refspec, timeout=120)


def commit_and_push(root: Path, message: str) -> tuple[str, str]:
    plan = prepare_push(root)
    commit = commit_all(root, message)
    try:
        return commit, push(root, expected=plan)
    except WorkbenchError:
        revision = _try(root, "rev-parse", "--short", "refs/heads/" + plan.local) or "HEAD"
        # A timeout may also mean the remote received the commit but the acknowledgement was lost.
        raise WorkbenchError(f"Commit {revision} was saved locally. Push was not confirmed. "
                             "Refresh Git before retrying Push.", 409, code="git_push_pending",
                             revision=revision) from None


def create_pr(root: Path, title: str = "", body: str = "", *, message: str = "") -> dict[str, Any]:
    """A pull request of the current branch into the default one: with the GitHub CLI when there is one, else the
    compare page in the browser, where the person writes it."""
    s = summary(root, pr=False)
    require(s["branch"] and s["branch"] != s["default"],
            f"Create a branch for this work first: pull requests go into {s['default'] or 'the default branch'}.")
    require(s["can_pr"], "Choose a matching remote branch before opening a pull request from this panel.")
    require(s["gh"] or s["web"], "Install the GitHub CLI or configure a GitHub remote to open a pull request.")
    commit = ""
    if message.strip():
        commit, _ = commit_and_push(root, message)
    elif not s["upstream"] or s["ahead"]:
        push(root)
    forget_pull_request(root, s["branch"])
    if s["gh"]:
        args = ["gh", "pr", "create", "--head", s["branch"]]
        args += ["--base", s["default"]] if s["default"] else []
        args += ["--title", title[:300], "--body", body[:20000]] if title.strip() else ["--fill"]
        try:
            out = run(root, args, timeout=120)
        except WorkbenchError as exc:
            if not (commit or not s["upstream"] or s["ahead"]):
                raise
            raise WorkbenchError("The branch was pushed. Check the remote for an existing pull request "
                                 "before trying again.", 409, code="git_pr_pending") from exc
        url = next((w for w in reversed(out.split()) if w.startswith("https://")), "")
        return {"url": url, "output": out, "created": True, "commit": commit}
    base, head = quote(s["default"] or "main", safe=""), quote(s["branch"], safe="")
    return {"url": f"{s['web']}/compare/{base}...{head}?expand=1", "created": False, "commit": commit}


def branch_name(raw: Any) -> str:
    require(isinstance(raw, str) and raw.strip(), "Name the branch.")
    name = raw.strip()
    require(not name.startswith("-") and len(name) <= 200, "Invalid branch name.")
    return name


def new_worktree(project: Path, branch: str, base: str = "") -> Path:
    """A worktree of *project*'s repository on a new *branch* (from *base*, else from what is checked out), in
    ~/.noic/worktrees/<repository>/: its own files and index, the same history."""
    root = git_root(project)
    branch = branch_name(branch)
    git(root, "check-ref-format", "--branch", branch)
    require(branch not in _try(root, "for-each-ref", "--format=%(refname:short)", "refs/heads").splitlines(),
            f"A branch named {branch} already exists. Choose another name.", 409)
    if base:
        require(not base.startswith("-"), "Invalid base branch.")
        git(root, "rev-parse", "--verify", "--quiet", base + "^{commit}")
    parent = auth.home() / "worktrees" / (re.sub(r"[^A-Za-z0-9_.-]", "-", root.name) or "repository")
    parent.mkdir(parents=True, exist_ok=True)
    target = parent / (re.sub(r"[^A-Za-z0-9_.-]", "-", branch)[:60] + "-" + format(time.time_ns() % 16**6, "06x"))
    git(root, "worktree", "add", "-b", branch, str(target), *([base] if base else []), timeout=120)
    return target.resolve()


def merge_back(worktree: Path) -> dict[str, Any]:
    """Merge the branch of a linked worktree into the branch checked out in the repository's main folder. Refused,
    not half done, when the main folder has changes of its own; a merge that conflicts is aborted."""
    root = git_root(worktree)
    main = main_worktree(root)
    require(main != root, "This conversation is not in a linked worktree.")
    branch = _try(root, "branch", "--show-current")
    require(branch, "The worktree is not on a branch.")
    require(not branch.startswith("-"), "Invalid branch name.")
    require(not git(root, "status", "--porcelain=v1", "--untracked-files=no").strip(),
            "Commit the worktree's changes first: only commits are merged.", 409)
    target = _try(main, "branch", "--show-current")
    require(target, "The main folder is not on a branch.", 409)
    require(target != branch, "The main folder has this branch checked out already.", 409)
    require(not git(main, "status", "--porcelain=v1", "--untracked-files=no").strip(),
            f"The main folder ({main}) has uncommitted changes. Commit or stash them, then merge again.", 409)
    metadata = Path(git(main, "rev-parse", "--absolute-git-dir").removesuffix("\n"))
    markers = ("MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-apply", "rebase-merge", "sequencer")
    require(not any((metadata / marker).exists() for marker in markers),
            "Finish the Git operation in the main folder before merging.", 409)
    source = git(root, "rev-parse", "--verify", "HEAD").strip()
    before = git(main, "rev-parse", "--verify", "HEAD").strip()
    try:
        out = git(main, "merge", "--no-ff", "--no-edit", f"refs/heads/{branch}", timeout=120)
    except WorkbenchError as exc:
        # A failed merge need not have created a merge state at all. Never abort another operation.
        if (_try(main, "rev-parse", "--revs-only", "MERGE_HEAD") != source
                or _try(main, "rev-parse", "--verify", "HEAD") != before):
            raise
        try:
            git(main, "merge", "--abort")
        except WorkbenchError:
            raise WorkbenchError(f"Could not undo the merge. Inspect Git status in {main}.\n\n{exc}", 409) from None
        raise WorkbenchError(f"The merge into {target} failed and was undone. "
                             f"Merge in a terminal to resolve it.\n\n{exc}", 409) from None
    return {"output": out, "into": target, "main": str(main), "branch": branch}
