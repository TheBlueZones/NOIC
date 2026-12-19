"""Human-side UI state, independent of the HTTP port. Never part of a model's context."""
from __future__ import annotations

import contextlib
import json
import sqlite3
from pathlib import Path
from typing import Any, Iterator

from freehand.runtime import auth

LIMIT = 48_000_000
TOTAL_LIMIT = 96_000_000


@contextlib.contextmanager
def connect() -> Iterator[sqlite3.Connection]:
    root = auth.home()
    root.mkdir(parents=True, exist_ok=True, mode=0o700)
    path = root / "workbench.sqlite3"
    db = sqlite3.connect(path, timeout=10)
    path.chmod(0o600)
    db.execute("CREATE TABLE IF NOT EXISTS ui (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
    db.execute("CREATE TABLE IF NOT EXISTS revisions (key TEXT, client TEXT, seq INTEGER, PRIMARY KEY (key, client))")
    try:
        with db:
            yield db
    finally:
        db.close()


def read() -> dict[str, str]:
    with connect() as db:
        return dict(db.execute("SELECT key, value FROM ui"))


def _dictionary(db: sqlite3.Connection, key: str) -> dict[str, Any]:
    row = db.execute("SELECT value FROM ui WHERE key = ?", (key,)).fetchone()
    try:
        data = json.loads(row[0]) if row else {}
    except (ValueError, RecursionError):
        return {}
    return data if isinstance(data, dict) else {}


def read_seen() -> dict[str, float]:
    # Polling the inbox should not hydrate every draft attachment. Retain valid entries in an older, damaged map.
    with connect() as db:
        values = _dictionary(db, "noic.seen")
    return {key: at for key, at in values.items() if type(at) in (int, float) and 0 <= at <= 2**53 - 1}


def patch(changes: dict[str, Any], client: str = "", seq: int = 0) -> dict[str, bool]:
    if not isinstance(changes, dict) or len(changes) > 100:
        raise ValueError("Invalid UI state patch.")
    if not isinstance(client, str) or len(client) > 80 or type(seq) is not int or seq < 0:
        raise ValueError("Invalid draft revision.")
    with connect() as db:
        db.execute("BEGIN IMMEDIATE")

        def newer(key: str) -> bool:
            if not client:
                return True
            old = db.execute("SELECT seq FROM revisions WHERE key = ? AND client = ?", (key, client)).fetchone()
            if old and old[0] >= seq:
                return False
            db.execute("INSERT OR REPLACE INTO revisions VALUES (?, ?, ?)", (key, client, seq))
            return True
        for key, value in changes.items():
            if not isinstance(key, str) or len(key) > 200 or not key.startswith("noic."):
                raise ValueError("Unknown UI state key.")
            if isinstance(value, dict):
                # Patch individual drafts, not the whole dictionary: two tabs can save different sessions safely.
                merged = _dictionary(db, key)
                for name, item in value.items():
                    if not newer(key + "\x1f" + name):
                        continue
                    if item is None:
                        merged.pop(name, None)
                    else:
                        merged[name] = item
                value = json.dumps(merged, ensure_ascii=False)
            elif not newer(key):
                continue
            if value is None:
                db.execute("DELETE FROM ui WHERE key = ?", (key,))
            elif isinstance(value, str) and len(value.encode()) <= LIMIT:
                db.execute("INSERT OR REPLACE INTO ui VALUES (?, ?)", (key, value))
            else:
                raise ValueError("UI state is too large or invalid.")
        # octet_length reads a column's byte count from the record header. Casting to a BLOB first
        # loads every attachment into memory, even when the patch only updates a few words.
        if sqlite3.sqlite_version_info >= (3, 43, 0):
            size = db.execute("SELECT COALESCE(SUM(octet_length(value)), 0) FROM ui").fetchone()[0]
        else:
            size = db.execute("SELECT COALESCE(SUM(length(CAST(value AS BLOB))), 0) FROM ui").fetchone()[0]
        if size > TOTAL_LIMIT:
            raise ValueError("Saved drafts exceed 96 MB. Remove some attachments before saving more.")
    return {"ok": True}


def size() -> int:
    path: Path = auth.home() / "workbench.sqlite3"
    return path.stat().st_size if path.exists() else 0
