"""Listing and searching a saved library while other clients change or move sessions."""
from __future__ import annotations

import json
import math
import os
import shutil
from concurrent.futures import ThreadPoolExecutor

import pytest

from freehand import server, session


def saved(cwd, title="Call for review", asked=11):
    d = session.create(cwd, interactive=True)
    if title:
        session.set_title(d, title)
    else:
        write(d / "transcript.json", [{"role": "user", "content": "Any suggestions?"}])
    write(d / "messages.json", [{"time": asked, "text": "Status"}])
    return d


def write(path, data):
    path.parent.mkdir(exist_ok=True)
    path.write_text(json.dumps(data), encoding="utf-8")


def test_unchanged_sessions_are_not_parsed_again_but_a_new_message_moves_the_right_one(tmp_path, monkeypatch):
    a, b = saved(tmp_path, "First", 1), saved(tmp_path, "Second", 2)
    hub = server.Hub(tmp_path)
    reads = []
    original = session.info

    def observe(path):
        reads.append(path)
        return original(path)

    monkeypatch.setattr(session, "info", observe)
    assert [row["id"] for row in hub.listed_sessions()] == [b.name, a.name]
    assert [row["title"] for row in hub.search_results("first", tmp_path)["hits"]] == ["First"]
    assert len(reads) == 2
    write(a / "messages.json", [{"time": 3, "text": "Newest question"}])
    assert [row["id"] for row in hub.listed_sessions()] == [a.name, b.name]
    assert reads[2:] == [a]
    write(b / ".state" / "meta.json", {"turn": 3})
    assert hub.listed_sessions()[1]["turns"] == 3
    assert reads[3:] == [b]
    shutil.rmtree(b)
    assert [row["id"] for row in hub.listed_sessions()] == [a.name]


def test_title_fallback_replacement_and_archives_are_visible_to_an_already_open_window(tmp_path):
    path = saved(tmp_path, "")
    other, hub = server.Hub(tmp_path), server.Hub(tmp_path)
    assert hub.listed_sessions()[0]["title"] == "Any suggestions?"
    transcript = path / "transcript.json"
    stamp = transcript.stat()
    changed = path / "incoming"
    changed.write_bytes(transcript.read_bytes().replace(b"Any suggestions?", b"Our suggestions."))
    assert stamp.st_size == changed.stat().st_size
    os.utime(changed, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
    changed.replace(transcript)
    assert hub.listed_sessions()[0]["title"] == "Our suggestions."
    session.set_title(path, "Review")
    assert hub.listed_sessions()[0]["title"] == "Review"
    other.flag(path.name, "archived", True)
    assert not hub.projects(tmp_path)[0]["sessions"]
    assert hub.search_results("Review", tmp_path)["hits"][0]["archived"]


def test_concurrent_scans_cannot_reuse_deleted_rows(tmp_path):
    rows = [saved(tmp_path, f"Item {i}", i + 1) for i in range(10)]
    hub = server.Hub(tmp_path)
    with ThreadPoolExecutor(max_workers=5) as pool:
        def titles(_):
            return [row["title"] for row in hub.listed_sessions()]

        assert list(pool.map(titles, range(12))) == [[f"Item {i}" for i in reversed(range(10))]] * 12
        shutil.rmtree(rows[4])
        assert all("Item 4" not in result for result in pool.map(titles, range(12)))


@pytest.mark.parametrize("field,bad", [
    ("id", []), ("project", 10), ("title", ["abc"]), ("worktree", "main"), ("cwd", {}),
])
def test_malformed_session_field_cannot_hide_healthy_projects(tmp_path, field, bad):
    healthy = saved(tmp_path)
    broken = saved(tmp_path, "Bad")
    details = broken / "session.json"
    data = json.loads(details.read_text())
    data[field] = bad
    write(details, data)
    hub = server.Hub(tmp_path)
    assert any(row["id"] == healthy.name for row in hub.listed_sessions())
    assert [row["id"] for row in hub.search_results("call for review", tmp_path)["hits"]] == [healthy.name]
    assert any(row["id"] == healthy.name for row in hub.projects(tmp_path)[0]["sessions"])
    assert json.loads(details.read_text()) == data


@pytest.mark.parametrize("timestamp", ["NaN", "Infinity", 10**500], ids=["nan", "infinite", "too-large"])
def test_invalid_message_timestamp_does_not_break_json_or_hide_the_session(tmp_path, timestamp):
    path = saved(tmp_path, asked=timestamp)
    row = session.info(path)
    assert row["has_messages"] and math.isfinite(row["asked"]) and row["asked"] == row["updated"]


def test_session_removed_while_metadata_is_being_read_does_not_break_the_whole_scan(tmp_path, monkeypatch):
    from pathlib import Path

    healthy, other = saved(tmp_path), saved(tmp_path, "Disappearing")
    original = Path.read_text

    def move_during_read(p, *args, **kwargs):
        raw = original(p, *args, **kwargs)
        if p == other / "session.json":
            shutil.rmtree(other)
        return raw

    monkeypatch.setattr(Path, "read_text", move_during_read)
    hub = server.Hub(tmp_path)
    assert [item["id"] for item in hub.listed_sessions()] == [healthy.name]


def test_a_copied_record_always_targets_its_own_directory(tmp_path):
    original = saved(tmp_path)
    copied = original.with_name("copy")
    shutil.copytree(original, copied)
    hub = server.Hub(tmp_path)
    assert {item["id"] for item in hub.listed_sessions()} == {copied.name, original.name}
    hub.flag(copied.name, "archived", True)
    assert [row["id"] for row in hub.projects(tmp_path)[0]["sessions"]] == [original.name]
    assert not session.info(original).get("archived")


def test_cache_limits_do_not_limit_visible_results(tmp_path):
    paths = [saved(tmp_path, f"Record {i}", i + 1) for i in range(5)]
    index = session.SessionIndex(limit=2)
    for _ in range(3):
        found = session.all_sessions(index)
        assert [row["id"] for row in found] == [path.name for path in reversed(paths)]
        assert len(index._rows) <= 2
    for path in paths:
        shutil.rmtree(path)
    assert not session.all_sessions(index) and not index._rows
