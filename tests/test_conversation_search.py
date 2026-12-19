"""Search what is visible in a saved conversation, including changes made by another client."""
from __future__ import annotations

import json
import os
from concurrent.futures import ThreadPoolExecutor

from freehand import export, server, session
from test_server import Client


def recorded(tmp_path, events, *, escaped=False):
    d = session.create(tmp_path, interactive=True)
    session.set_title(d, "Monthly review")
    (d / "messages.json").write_text('[{"time": 123, "text": "Start"}]', encoding="utf-8")
    (d / "log").mkdir(exist_ok=True)
    journal = d / "log" / "journal.jsonl"
    journal.write_text("".join(json.dumps(ev, ensure_ascii=escaped) + "\n" for ev in events), encoding="utf-8")
    return d, journal


def test_search_decodes_escaped_text_and_keeps_the_original_excerpt(tmp_path):
    answer = '看一下 "v5" 版的蓝鲸 🐋。在 C:\\demo\\v5 路径下。'
    d, _ = recorded(tmp_path, [{"kind": "assistant", "text": answer}], escaped=True)
    hub = server.Hub(tmp_path)
    for word in ("蓝鲸", "🐋", '"V5"', "C:\\demo\\v5"):
        hits = hub.search(word)
        assert [(hit["id"], hit["line"]) for hit in hits] == [(d.name, answer)]


def test_replay_and_search_tolerate_bad_records_and_unicode_line_separators(tmp_path):
    d, journal = recorded(tmp_path, [
        {"kind": "user", "text": "<context>internalpreface</context>\n\nA real note"},
        {"kind": "assistant", "text": "Folded text\u2028第二段的天文台"},
    ])
    with journal.open("ab") as stream:
        stream.write(b'not-json\n42\n[1,2]\n\xff\n{"kind":"assistant","text":"tail message"}\n{"kind":')
    rows = list(export.timeline(d))
    assert [row["text"] for row in rows] == ["A real note", "Folded text\u2028第二段的天文台", "tail message"]
    hub = server.Hub(tmp_path)
    assert not hub.search("internalpreface")
    assert hub.search("天文台")[0]["line"] == "第二段的天文台"
    assert hub.search("tail message")[0]["id"] == d.name


def test_search_handles_restored_legacy_replies_and_transcript_replacement(tmp_path):
    old = "a" * export.OLD_TEXT_CUT
    d, _ = recorded(tmp_path, [{"kind": "assistant", "text": old}])
    doc = d / "transcript.json"
    hub = server.Hub(tmp_path)
    assert not hub.search("extra tail")
    doc.write_text(json.dumps({"items": [{"role": "assistant", "content": [{"text": old + " extra tail"}]}]}))
    assert "extra tail" in hub.search("extra tail")[0]["line"]
    doc.unlink()
    assert not hub.search("extra tail")


def test_shared_tool_notes_and_rewound_messages_never_leak_into_search(tmp_path):
    _, journal = recorded(tmp_path, [
        {"kind": "user", "text": "Opening message"},
        {"kind": "user", "text": "hiddenbriefing", "context_only": True},
        {"kind": "reasoning", "text": "hiddenreasoning"},
        {"kind": "tool_call", "tool": "bash", "args": '{"command":"hiddencommand"}'},
        {"kind": "tool_result", "tool": "bash", "output": "hiddenlog"},
        {"kind": "assistant", "text": "First reply"},
        {"kind": "user", "text": "Removed input"},
        {"kind": "assistant", "text": "Removed event"},
    ])
    hub = server.Hub(tmp_path)
    assert hub.search("removed input") and not hub.search("hidden")
    with journal.open("a", encoding="utf-8") as stream:
        stream.write('{"kind":"rewind","users":1}\n')
    assert hub.search("first reply") and not hub.search("removed")
    assert not hub.search("hidden")


def test_repeated_queries_read_once_and_notice_replaced_or_deleted_files(tmp_path, monkeypatch):
    d, journal = recorded(tmp_path, [{"kind": "assistant", "text": "Sandpiper selected."}])
    hub = server.Hub(tmp_path)
    before = set(d.rglob("*"))
    reads = []
    original = export.journal

    def observe(path, **kwargs):
        reads.append(path)
        yield from original(path, **kwargs)

    monkeypatch.setattr(export, "journal", observe)
    for term in ("sandpiper", "SELECTED", "Sandpiper selected."):
        assert hub.search(term)[0]["id"] == d.name
    assert reads == [d]
    assert set(d.rglob("*")) == before
    stamp = journal.stat()
    replacement = d / "replacement"
    replacement.write_bytes(journal.read_bytes().replace(b"Sandpiper", b"Blackbird"))
    os.utime(replacement, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
    replacement.replace(journal)
    assert not hub.search("Sandpiper")
    assert hub.search("Blackbird")[0]["id"] == d.name
    journal.unlink()
    assert not hub.search("Blackbird")


def test_parallel_queries_match_arbitrary_unicode_and_keep_newest_first(tmp_path):
    ids = []
    for i in range(5):
        d, _ = recorded(tmp_path, [{"kind": "assistant", "text": f"调度测量 {i} ㎒"}])
        (d / "messages.json").write_text(json.dumps([{"time": i + 1, "text": "hello"}]))
        ids.append(d.name)
    hub = server.Hub(tmp_path)
    with ThreadPoolExecutor(max_workers=5) as pool:
        results = pool.map(lambda q: [r["id"] for r in hub.search(q, 3)], ["调度测量", "㎒"] * 7)
        assert list(results) == [ids[:-4:-1]] * 14


def test_one_folder_walk_per_api_query_includes_project_and_conversation(tmp_path, monkeypatch):
    folder = tmp_path / "sample-project"
    folder.mkdir()
    d, _ = recorded(folder, [{"kind": "user", "text": "Daily check"}])
    client = Client(tmp_path)
    calls = []
    original = session.all_sessions

    def counted(index=None):
        calls.append(1)
        return original(index)

    monkeypatch.setattr(session, "all_sessions", counted)
    try:
        status, result = client.request("/api/search?q=sample-project")
        assert status == 200
        assert result["projects"][0]["name"] == "sample-project" and result["hits"][0]["id"] == d.name
        assert len(calls) == 1
    finally:
        client.close()


def test_search_bounds_history_by_memory_and_items_and_skips_oversize(tmp_path):
    from freehand.conversation_search import SearchCache

    a, _ = recorded(tmp_path, [{"kind": "assistant", "text": "antelope"}])
    b, _ = recorded(tmp_path, [{"kind": "user", "text": "buffalo"}])
    c, _ = recorded(tmp_path, [{"kind": "user", "text": "camel"}])
    large, _ = recorded(tmp_path, [{"kind": "user", "text": "x" * 50000 + " amber"}])
    cache = SearchCache(budget=4096, limit=2)
    for path, needle in [(a, "ant"), (b, "buffalo"), (a, "antelope"), (c, "camel"), (large, "amber")]:
        assert needle in cache.excerpt(path, needle)
    assert list(cache._documents) == [a, c]
    size = cache.size
    assert size == sum(doc.size() for doc in cache._documents.values()) <= cache.budget
    small = SearchCache(budget=size - 1)
    assert small.excerpt(a, "antelope") and small.excerpt(c, "camel")
    assert list(small._documents) == [c] and small.size <= small.budget
    disabled = SearchCache(limit=0)
    assert disabled.excerpt(c, "camel") and not disabled.size


def test_edit_during_first_search_does_not_cache_stale_text(tmp_path, monkeypatch):
    d, journal = recorded(tmp_path, [{"kind": "assistant", "text": "Reject this old reply."}])
    hub = server.Hub(tmp_path)
    original = export.timeline

    def racing(path, **kwargs):
        yield from original(path, **kwargs)
        if "Reject" in journal.read_text():
            journal.write_text('{"kind":"assistant","text":"Use only the newer text."}\n')

    monkeypatch.setattr(export, "timeline", racing)
    assert not hub.search("Reject")
    assert hub.search("newer")[0]["id"] == d.name


def test_invalid_numeric_fields_cannot_break_a_history_or_erase_other_messages(tmp_path):
    d, _ = recorded(tmp_path, [
        {"kind": "user", "images": {}, "text": "Head"},
        {"kind": "assistant", "text": "The first part."},
        {"kind": "rewind", "users": -40},
        {"kind": "rewind", "users": "oops"},
        {"kind": "user", "images": "NaN", "text": "Last part."},
        {"kind": "rewind", "users": 1e50},
    ])
    assert [ev["text"] for ev in export.timeline(d)] == ["Head", "The first part.", "Last part."]
    assert server.Hub(tmp_path).search("Last part.")[0]["id"] == d.name


def test_prefix_with_expanding_unicode_does_not_offset_snippet(tmp_path):
    recorded(tmp_path, [{"kind": "assistant", "text": "İ" * 100 + "special result"}])
    assert server.Hub(tmp_path).search("special result")[0]["line"] == "…" + "İ" * 40 + "special result"


def test_large_tool_output_does_not_hide_unicode_or_rewound_history(tmp_path):
    _, journal = recorded(tmp_path, [
        {"kind": "user", "text": "The first request"},
        {"kind": "tool_result", "output": "a" * 4000 + "invisible"},
        {"kind": "assistant", "text": "b" * 3000 + "visible response"},
        {"kind": "user", "text": "discarded follow up"},
        {"kind": "rewind", "users": 1},
    ])
    with journal.open("a") as fp:
        fp.write('{"text": "' + "c" * 3000 + 'special case", "\\u006bind": "assist\\u0061nt"}\n')
    hub = server.Hub(tmp_path)
    assert hub.search("special case") and hub.search("visible response")
    assert not hub.search("invisible") and not hub.search("discarded follow up")


def test_terminal_search_respects_scope_and_limits_matching_visible_replies(tmp_path, monkeypatch, capsys):
    from freehand import cli
    monkeypatch.chdir(tmp_path)
    old, _ = recorded(tmp_path, [
        {"kind": "user", "text": "Check"},
        {"kind": "assistant", "text": "复测 🐋 Shipping at 100"},
        {"kind": "tool_result", "tool": "bash", "output": "hiddencommand"},
        {"kind": "reasoning", "text": "hiddenanalysis"},
        {"kind": "user", "text": "hiddenretracted"},
        {"kind": "assistant", "text": "hiddenwithdrawn"},
        {"kind": "rewind", "users": 1},
    ])
    new, _ = recorded(tmp_path, [{"kind": "assistant", "text": "unrelated"}])
    (new / "messages.json").write_text('[{"time": 501, "text": "Unrelated"}]')
    other = tmp_path / "other"
    other.mkdir()
    remote, _ = recorded(other, [{"kind": "assistant", "text": "Shipping in another folder"}])
    session.set_title(remote, "Other folder")
    (remote / "messages.json").write_text('[{"time": 210, "text": "Search"}]')
    assert cli.main(["sessions", "--search", "SHIPPING", "--limit", "1"]) == 0
    local = capsys.readouterr().out
    assert old.name in local and "复测 🐋 Shipping at 100" in local and remote.name not in local
    assert cli.main(["sessions", "--search", "shipping", "--all"]) == 0
    everywhere = capsys.readouterr().out
    assert everywhere.index(remote.name) < everywhere.index(old.name) and new.name not in everywhere
    for query in ("Other folder", str(other), remote.name):
        assert cli.main(["sessions", "--all", "--search", query]) == 0
        assert remote.name in capsys.readouterr().out
    assert cli.main(["sessions", "--all", "--search", "hidden"]) == 0
    assert "No matching sessions" in capsys.readouterr().out


def test_terminal_session_listing_survives_damaged_counts_and_strips_control_sequences(tmp_path, monkeypatch, capsys):
    from freehand import cli
    monkeypatch.chdir(tmp_path)
    folder, _ = recorded(tmp_path, [{"kind": "assistant", "text": "receipt:\x1b[2Jproof\x07"}])
    session.set_title(folder, "a\x1b]52;fake\x07title\nsecond")
    (folder / ".state").mkdir(exist_ok=True)
    (folder / ".state" / "meta.json").write_text('{"input_tokens":{}, "model_calls":[]}')
    assert cli.main(["sessions"]) == 0
    row = capsys.readouterr().out
    assert len(row.splitlines()) == 1 and "atitle second" in row and "0 calls" in row
    assert cli.main(["sessions", "--search", "receipt"]) == 0
    hits = capsys.readouterr().out
    assert "receipt:proof" in hits and "\x1b" not in hits and "\x07" not in hits


def test_search_argument_never_turns_into_a_delete_or_export(tmp_path, capsys):
    from freehand import cli
    folder, _ = recorded(tmp_path, [{"kind": "assistant", "text": "keep this"}])
    for action in ("rm", "export"):
        assert cli.main(["sessions", action, folder.name, "--search", "mistake", "-y"]) == 2
        assert "--search" in capsys.readouterr().err and folder.exists()
