"""The local UI cache counts UTF-8 bytes without loading unrelated drafts on new SQLite versions."""
from __future__ import annotations

import sqlite3

import pytest

from freehand import workbench_state as storage


@pytest.mark.parametrize("legacy", [True, False])
def test_measure_stored_bytes_and_roll_back_the_entire_save_at_the_combined_limit(isolated_home, monkeypatch, legacy):
    if legacy:
        monkeypatch.setattr(sqlite3, "sqlite_version_info", (3, 40, 1))
    monkeypatch.setattr(storage, "TOTAL_LIMIT", 24)
    text = "草\0稿🌱"
    assert len(text.encode("utf-8")) == 11
    before = {"noic.first": text, "noic.second": "x" * 13}
    storage.patch(before, "one", 1)
    with pytest.raises(ValueError, match="Saved drafts exceed"):
        storage.patch({"noic.first": "lost", "noic.extra": "12345678"}, "one", 2)
    assert storage.read() == before
    # A failed transaction must also roll back the revision so a shorter retry can succeed.
    storage.patch({"noic.first": "草", "noic.extra": "12345678"}, "one", 2)
    assert storage.read()["noic.first"] == "草"
    storage.patch({"noic.second": None, "noic.first": text}, "one", 3)
    assert storage.read() == {"noic.first": text, "noic.extra": "12345678"}


def test_only_an_undo_of_the_current_read_marker_can_move_backwards(isolated_home):
    storage.patch({"noic.seen": {"a": 111, "b": 102}}, "first", 1)
    storage.patch({"noic.seen": {"a": 110, "b": 104}}, "late", 6)
    assert storage.read_seen() == {"a": 111, "b": 104}
    storage.patch({"noic.seen": {"a": 101, "b": 0}}, "late", 7, seen_before={"a": 110, "b": 104})
    assert storage.read_seen() == {"a": 111, "b": 0}
    storage.patch({"noic.seen": {"b": 120}}, "late", 6)
    assert storage.read_seen() == {"a": 111, "b": 0}
    with pytest.raises(ValueError):
        storage.patch({"noic.seen": {"a": 0}}, "late", 8, seen_before=[])
    with pytest.raises(ValueError):
        storage.patch({"noic.seen": {"a": 112}}, "late", 2 ** 80)
    assert storage.read_seen() == {"a": 111, "b": 0}
