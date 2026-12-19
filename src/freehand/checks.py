"""File comparisons for direct test invocations. No command is ever executed by this module."""
from __future__ import annotations

import hashlib
import re
import shlex
import time
import uuid
from typing import Any

from freehand.snapshots import SnapshotError, Snapshots

_RUNNER = re.compile(
    r"^(?:[\w.-]+=\S+\s+)*(?:(?:uv run|poetry run|npx|env)\s+(?:--[\w-]+\s+)*)?"
    r"(?:\S*/)?(?:python[\d.]*\s+-m\s+)?(?:pytest|unittest|cargo\s+(?:\+\S+\s+)?test|"
    r"go\s+test|(?:npm|pnpm|yarn|bun)\s+(?:run\s+)?test(?:[:.-]\S+)?|node\s+--test|"
    r"vitest|jest|mvnw?\s+(?:-\S+\s+)*test|gradlew?\s+test)(?:\s|$)"
)
_OID = re.compile(r"(?:[0-9a-f]{40}|[0-9a-f]{64})")


def is_test(command: str) -> bool:
    # A compound command may edit files before the runner starts or run in another folder.
    if not _RUNNER.match(command.strip()) or any(c in command for c in "\r\n;&|$<>()" + chr(96)):
        return False
    try:
        args = shlex.split(command)
    except ValueError:
        return False
    return not any(word in {"--help", "-h", "--version", "--collect-only", "--no-run"} for word in args)


class Checks:
    def __init__(self, snaps: Snapshots) -> None:
        self.snaps = snaps
        self.runs: list[dict[str, Any]] = []
        self.pending: dict[str, Any] | None = None

    def _tree(self) -> str:
        try:
            return self.snaps.probe_tree()
        except (OSError, SnapshotError):
            return ""

    def begin(self, command: str, call: int) -> None:
        self.pending = None
        if not self.snaps.disabled and is_test(command):
            tree = self._tree()
            if tree:
                digest = hashlib.sha256(command.encode("utf-8", "replace")).hexdigest()
                self.pending = {"id": uuid.uuid4().hex, "call": call, "digest": digest, "tree": tree}

    def completed(self) -> None:
        run, self.pending = self.pending, None
        if run:
            after = self._tree()
            if after:
                run["state"] = "same" if after == run["tree"] else "during"
                self.runs.append(run)

    def finish(self, end: str) -> list[dict[str, Any]]:
        if not self.runs:
            return []
        try:
            last = self.snaps._git("rev-parse", end + "^{tree}").strip()
        except (OSError, SnapshotError):
            last = ""
        for run in self.runs:
            if run["state"] == "same" and run["tree"] != last:
                run["state"] = "later" if last else "unknown"
        return [{k: run[k] for k in ("id", "call", "digest", "state")} for run in self.runs]

    def compare(self, key: str) -> dict[str, Any] | None:
        # The local session index, not a supplied Git revision, identifies the version for this run.
        run = next((r for entry in reversed(self.snaps.entries()) for r in entry.get("checks", [])
                    if r.get("id") == key), None)
        if run is None:
            return None
        tree = run.get("tree")
        if not isinstance(tree, str) or not _OID.fullmatch(tree):
            raise SnapshotError("Invalid test snapshot.")
        now = self.snaps.probe_tree()
        result = self.snaps.diff(tree, now)
        status = "different" if result["files"] else "same"
        if run["state"] == "during":
            status = "during"
        return {k: result[k] for k in ("files", "patch", "cut")} | {"status": status, "checked_at": time.time()}
