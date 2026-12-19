"""Observe journals from other clients without keeping one sleeping thread per opened conversation."""
from __future__ import annotations

import gc
import json
import os
import threading
import weakref

from freehand import control, server, session
from repl_driver import wait_until


def create(folder, answer):
    d = session.create(folder, interactive=True)
    path = d / "log" / "journal.jsonl"
    path.parent.mkdir(exist_ok=True)
    replace(path, answer)
    return d, path


def replace(path, answer):
    other = path.with_suffix(".next")
    other.write_text(json.dumps({"kind": "assistant", "text": answer}) + "\n")
    other.replace(path)


def test_watching_many_conversations_is_bounded_and_does_not_hold_unused_sessions_alive(tmp_path):
    before = set(threading.enumerate())
    controllers = [control.Controller(create(tmp_path, str(i))[0], tmp_path) for i in range(24)]
    refs = [weakref.ref(c) for c in controllers]
    added = [t for t in threading.enumerate() if t not in before and t.name.startswith("freehand-watch")]
    assert len(added) <= 1
    controllers.clear()

    def released():
        gc.collect()
        return all(ref() is None for ref in refs)

    wait_until(released, timeout=3, what="abandoned controllers to be collected")


def test_atomic_same_length_journal_replacement_reaches_the_other_window(tmp_path):
    d, journal = create(tmp_path, "before")
    c = control.Controller(d, tmp_path)
    seen = []
    c.listeners.append(seen.append)
    try:
        previous = journal.stat()
        replace(journal, "latest")
        os.utime(journal, ns=(previous.st_atime_ns, previous.st_mtime_ns))
        assert journal.stat().st_size == previous.st_size
        wait_until(lambda: any(e["type"] == "external" for e in seen), timeout=3, what="replaced journal")
        assert seen[-1]["history"][-1]["text"] == "latest"
    finally:
        c.closed = True


def test_a_slow_read_cannot_hold_up_another_conversation(tmp_path, monkeypatch):
    first, path1 = create(tmp_path, "first")
    second, path2 = create(tmp_path, "second")
    a, b = (control.Controller(d, tmp_path) for d in (first, second))
    entered, release = threading.Event(), threading.Event()
    read = control.history

    def stalled(d):
        if d == first:
            entered.set()
            release.wait(7)
        return read(d)

    monkeypatch.setattr(control, "history", stalled)
    seen = []
    b.listeners.append(seen.append)
    try:
        replace(path1, "first updated")
        assert entered.wait(3)
        replace(path2, "second updated")
        wait_until(lambda: bool(seen), timeout=3, what="other session while one reload is blocked")
        assert seen[-1]["history"][-1]["text"] == "second updated"
    finally:
        release.set()
        a.closed = b.closed = True


def test_moving_an_open_conversation_to_trash_elsewhere_disconnects_it_until_restored(tmp_path):
    d, _ = create(tmp_path, "keep")
    hub = server.Hub(tmp_path)
    c = hub.controller(d.name)
    seen = []
    c.listeners.append(seen.append)
    trashed = session.trash(d)
    wait_until(lambda: any(e["type"] == "deleted" for e in seen), timeout=3, what="external deletion")
    assert c.closed and not d.exists()
    trashed.rename(d)
    reopened = hub.controller(d.name)
    assert reopened is not c and not reopened.closed
    assert reopened.snapshot()["history"][-1]["text"] == "keep"


def test_a_late_save_during_an_external_move_cannot_recreate_a_conversation(tmp_path):
    import pytest

    d, _ = create(tmp_path, "saved")
    c = control.Controller(d, tmp_path)
    try:
        pending = {"turn": "turn", "status": "pending", "text": ""}
        c.suggestions.save(pending)
        with c.lock:
            moved = session.trash(d)
            with pytest.raises(FileNotFoundError):
                c.suggestions.save({**pending, "status": "ready"})
            with pytest.raises(FileNotFoundError):
                c.save_messages([{"text": "stale"}])
            c.emit({"type": "turn_end", "status": "done"})
            assert not d.exists()
        assert (moved / "session.json").is_file()
    finally:
        c.closed = True


def test_read_only_snapshots_expire_and_resume_from_disk_with_a_fresh_event_cursor(tmp_path, monkeypatch):
    from test_server import Client
    monkeypatch.setattr(server, "RECENT_READS", 2)
    client = Client(tmp_path)
    try:
        sessions = [create(tmp_path, f"reply {i}") for i in range(6)]
        for i, (d, _) in enumerate(sessions):
            status, snapshot = client.request(f"/api/sessions/{d.name}")
            assert status == 200 and snapshot["history"][-1]["text"] == f"reply {i}"
            if not i:
                previous = snapshot["seq"]
            assert client.request(f"/api/commands?session={d.name}")[0] == 200
        wait_until(lambda: len(client.hub.controllers) <= 2, timeout=2, what="read cache to shrink")
        first, journal = sessions[0]
        assert first.name not in client.hub.controllers
        replace(journal, "answer while closed")
        with client.hub.view(first.name) as current:
            assert current.replay_after(previous) is None
            assert current.snapshot()["history"][-1]["text"] == "answer while closed"
    finally:
        client.close()


def test_cache_pressure_never_retires_subscribers_active_reads_or_sessions_used_for_writes(tmp_path, monkeypatch):
    monkeypatch.setattr(server, "RECENT_READS", 1)
    hub = server.Hub(tmp_path)
    first, second, third, fourth = (create(tmp_path, str(i))[0].name for i in range(4))
    with hub.view(first) as held, hub.view(second) as watched:
        watched.streams = 1
        with hub.view(first) as also:
            assert held is also
        with hub.view(third) as promoted:
            assert hub.controller(third) is promoted
    with hub.view(first) as held:
        with hub.view(fourth):
            pass
        assert not held.closed and hub.controllers[first] is held
        assert not promoted.closed and hub.controllers[third] is promoted
        assert not watched.closed and hub.controllers[second] is watched
        watched.streams = 0
    with hub.view(fourth):
        pass
    assert set(hub.controllers) == {third, fourth}


def test_read_cache_accounts_for_transcript_size_and_refreshes_recently_read_entries(tmp_path, monkeypatch):
    monkeypatch.setattr(server, "RECENT_READ_BYTES", 100)
    hub = server.Hub(tmp_path)
    folders = [create(tmp_path, "large")[0] for _ in range(4)]
    for d in folders:
        (d / "transcript.json").write_text(json.dumps({"items": [], "padding": "x" * 20}))
    for i in (0, 1, 0, 2):
        with hub.view(folders[i].name):
            pass
    assert set(hub.controllers) == {folders[0].name, folders[2].name}


def test_an_event_stream_after_cache_eviction_requests_a_snapshot_and_remains_live(tmp_path, monkeypatch):
    from freehand import live
    from test_server import Client
    monkeypatch.setattr(server, "RECENT_READS", 1)
    client = Client(tmp_path)
    try:
        first, journal = create(tmp_path, "before")
        other, _ = create(tmp_path, "another")
        path = "/api/sessions/" + first.name
        seq = client.request(path)[1]["seq"]
        assert client.request("/api/sessions/" + other.name)[0] == 200
        wait_until(lambda: first.name not in client.hub.controllers, timeout=2, what="first session to expire")
        replace(journal, "another client edited this")
        connection = live.Connection({"url": client.base, "token": client.hub.token}, first.name)
        with connection.subscribe(seq) as stream:
            feed = live.events(stream)
            hello = next(feed)
            assert not hello["resumed"] and hello["seq"] > seq
            assert client.request(path)[1]["history"][-1]["text"] == "another client edited this"
            for i in range(3):
                sid = create(tmp_path, str(i))[0].name
                assert client.request("/api/sessions/" + sid)[0] == 200
            replace(journal, "arrived during the stream")
            event = next(feed)
            assert event["type"] == "external" and event["history"][-1]["text"] == "arrived during the stream"
    finally:
        client.close()
