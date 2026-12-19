"""Interrupted commands must not absorb later messages or usage totals into a code fence."""
from __future__ import annotations

import json

import pytest
from markdown_it import MarkdownIt

from freehand import session


@pytest.mark.parametrize("continued", [False, True])
def test_markdown_export_closes_a_command_that_never_received_a_result(tmp_path, continued):
    saved = session.create(tmp_path, interactive=True)
    (saved / "log").mkdir(exist_ok=True)
    (saved / ".state").mkdir(exist_ok=True)
    (saved / ".state" / "meta.json").write_text('{"model_calls": 1}')
    entries = [{"kind": "tool_call", "tool": "bash", "args": json.dumps({"command": "sleep 10"})}]
    if continued:
        entries += [{"kind": "interrupt"}, {"kind": "assistant", "text": "The command was stopped."}]
    (saved / "log" / "journal.jsonl").write_text("\n".join(json.dumps(item) for item in entries))
    tokens = MarkdownIt().parse(session.export_markdown(saved))
    code = [token.content for token in tokens if token.type == "fence"]
    assert code == ["$ sleep 10\n"]
    assert any(token.type == "inline" and "1 model calls" in token.content for token in tokens)
    if continued:
        assert any(token.type == "inline" and token.content == "The command was stopped." for token in tokens)


def entries(tmp_path, rows):
    saved = session.create(tmp_path, interactive=True)
    (saved / "log").mkdir(exist_ok=True)
    (saved / "log" / "journal.jsonl").write_text("".join(json.dumps(x, ensure_ascii=False) + "\n" for x in rows))
    return saved


def test_markdown_never_includes_withdrawn_messages_or_their_commands(tmp_path):
    saved = entries(tmp_path, [
        {"kind": "user", "text": "<context>local</context>Question"},
        {"kind": "assistant", "text": "Answer"},
        {"kind": "user", "text": "withdrawn request"},
        {"kind": "user", "text": "withdrawn queue", "queued": True},
        {"kind": "tool_call", "tool": "bash", "args": json.dumps({"command": "withdrawn command"})},
        {"kind": "assistant", "text": "withdrawn answer"},
        {"kind": "rewind", "users": 1},
        {"kind": "user", "text": "修正\u2028后一行"},
    ])
    md = session.export_markdown(saved)
    assert "withdrawn" not in md and "<context>" not in md
    assert "Question" in md and "Answer" in md and "修正\u2028后一行" in md
    assert str(tmp_path) not in md and "NOIC" in md


def test_markdown_fences_multiline_tools_and_shared_output_without_swallowing_later_content(tmp_path):
    command = "printf 'start'\nprintf 'end'"
    raw = "first\n``````\n# Keep inside code\nlast\n"
    log = tmp_path / "tool.out"
    log.write_text(f"$ {command}\n{raw}")
    saved = entries(tmp_path, [
        {"kind": "user", "text": raw, "context_only": True},
        {"kind": "tool_call", "tool": "bash", "args": json.dumps({"command": command})},
        {"kind": "tool_result", "tool": "bash", "output": str(log), "exit_code": 0, "duration_s": 1},
        {"kind": "assistant", "text": "After the command."},
    ])
    tokens = MarkdownIt().parse(session.export_markdown(saved))
    assert [t.content for t in tokens if t.type == "fence"] == [raw, f"$ {command}\n{raw}[exit 0, 1s]\n"]
    assert any(t.type == "inline" and t.content == "After the command." for t in tokens)


def test_markdown_skips_corrupt_records_and_clips_a_long_single_line(tmp_path):
    log = tmp_path / "capture"
    log.write_text("$ demo\nstart" + "a" * 800_000 + "end\n")
    saved = entries(tmp_path, [
        {"kind": "tool_call", "tool": "bash", "args": json.dumps({"command": "demo"})},
        {"kind": "tool_result", "tool": "bash", "exit_code": 0, "duration_s": 0.2, "output": str(log)},
    ])
    with (saved / "log" / "journal.jsonl").open("ab") as stream:
        stream.write(b'\xff\nnull\n{"kind": "assistant", "text": "after"}\n')
    md = session.export_markdown(saved)
    assert len(md) < 400_000 and all(part in md for part in ("start", "end", " characters …", "after"))


@pytest.mark.parametrize("name", ["custom_tool", "assistant", "user", "rewind"])
def test_unfamiliar_tool_names_do_not_turn_into_session_events(tmp_path, name):
    saved = entries(tmp_path, [
        {"kind": "user", "text": "Start"},
        {"kind": "tool_call", "tool": name, "args": '{"id": 123}'},
        {"kind": "tool_result", "tool": name},
        {"kind": "assistant", "text": "Final answer"},
    ])
    md = session.export_markdown(saved)
    assert name in md and '"id": 123' in md and "Final answer" in md and "Start" in md
