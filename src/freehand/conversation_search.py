"""Bounded in-memory search over visible messages. The journal remains the source of truth."""
from __future__ import annotations

import sys
import threading
from collections import OrderedDict
from dataclasses import dataclass
from pathlib import Path

from freehand import export


def _revision(path: Path) -> tuple[int, ...]:
    stat = path.stat()
    # Atomic replacement can preserve size and modification time.
    return stat.st_dev, stat.st_ino, stat.st_size, stat.st_mtime_ns, stat.st_ctime_ns


def _version(folder: Path) -> tuple[int, ...]:
    journal = _revision(folder / "log" / "journal.jsonl")
    try:
        return journal + _revision(folder / "transcript.json")
    except FileNotFoundError:
        return journal


@dataclass(frozen=True)
class _Document:
    version: tuple[int, ...]
    text: str
    lower: str

    def size(self) -> int:
        return sys.getsizeof(self.text) + (0 if self.lower is self.text else sys.getsizeof(self.lower))

    def excerpt(self, needle: str) -> str:
        if needle not in self.lower:
            return ""
        for line in self.text.splitlines():
            line = line.strip()
            lower = line.lower()
            at = lower.find(needle)
            if at >= 0:
                # U+0130, for example, becomes two code points. Slice the original, not the folded offsets.
                if len(lower) != len(line):
                    offset = 0
                    for index, char in enumerate(line):
                        offset += len(char.lower())
                        if offset > at:
                            at = index
                            break
                return ("…" if at > 40 else "") + line[max(0, at - 40):at + max(80, len(needle))]
        return ""


class SearchCache:
    """One per local service. Invalidate on journal or legacy transcript changes, including rewinds."""

    def __init__(self, budget: int = 24 * 1024 * 1024, limit: int = 2048) -> None:
        self.budget = budget
        self.limit = limit
        self.size = 0
        self._documents: OrderedDict[Path, _Document] = OrderedDict()
        self._lock = threading.Lock()

    def _drop(self, folder: Path) -> None:
        previous = self._documents.pop(folder, None)
        if previous is not None:
            self.size -= previous.size()

    def _read(self, folder: Path) -> _Document | None:
        version = _version(folder)
        with self._lock:
            doc = self._documents.get(folder)
            if doc is not None and doc.version == version:
                self._documents.move_to_end(folder)
                return doc
            self._drop(folder)

        # A search in a large folder must not block other windows or hold the controller lock.
        text = "\n".join(row["text"] for row in export.timeline(folder, messages_only=True)
                         if row["kind"] in ("user", "assistant"))
        lower = text.lower()
        doc = _Document(version, text, text if lower == text else lower)
        if _version(folder) != version:
            return None
        if doc.size() <= self.budget and self.limit > 0:
            with self._lock:
                self._drop(folder)
                while self._documents and (self.size + doc.size() > self.budget or len(self._documents) >= self.limit):
                    self._drop(next(iter(self._documents)))
                self._documents[folder] = doc
                self.size += doc.size()
        return doc

    def excerpt(self, folder: Path, needle: str) -> str:
        try:
            # A single retry covers an append or atomic replace that raced the first read.
            doc = self._read(folder) or self._read(folder)
            return doc.excerpt(needle) if doc else ""
        except (OSError, ValueError, TypeError, OverflowError):
            with self._lock:
                self._drop(folder)
            return ""
