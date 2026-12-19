"""Replay saved tool calls without loading an entire workspace log or an unrelated model transcript."""
from __future__ import annotations

import json
from pathlib import Path

import pytest

from freehand import control, export


def saved_tool(d, command, output):
    (d / "log").mkdir()
    call = {"kind": "tool_call", "tool": "bash", "args": json.dumps({"command": command})}
    result = {"kind": "tool_result", "tool": "bash", "exit_code": 0, "output": str(d / "out.txt")}
    (d / "log" / "journal.jsonl").write_text(json.dumps(call) + "\n" + json.dumps(result) + "\n")
    (d / "out.txt").write_bytes(output)


@pytest.mark.parametrize("raw", [
    b"", b"$ example\n", b"no newline", b"\r\n", b"$ wrong\r\nok\xff\n",
    b"$ example\n" + b"x" * 20000, b"$ example\n" + b"x" * 20001,
    b"$ example\n" + b"\n" * 380000,
    b"$ example\r\nbegin\n" + b"\r\n" * 300000 + b"end" + b"\n" * 260000,
    b"$ example\n" + b"x" * 65535 + "🌊晚安\r\n".encode() * 19000 + b"\xe6",
    b"$ example\n" + "猫".encode() * 450000 + b"\n" * 370000,
    b"$ different" + b"x" * 210000 + b"\npass\n", b"x" * 200000,
], ids=lambda raw: f"{len(raw)}-bytes")
def test_log_preview_matches_full_replay_for_chunk_boundaries_and_old_headers(tmp_path, raw):
    saved_tool(tmp_path, "example", raw)
    full = (tmp_path / "out.txt").read_text(encoding="utf-8", errors="replace").split("\n", 1)[-1]
    assert export.bash_output(next(export.timeline(tmp_path))) == full
    assert control.history(tmp_path)[0]["output"] == control.clip(full.rstrip("\n"))


def test_preview_of_multiline_commands_strips_the_whole_header(tmp_path):
    command = "for file in *.rs; do\n" + "  echo \"$file\"\n" * 9000 + "done"
    saved_tool(tmp_path, command, f"$ {command}\nmain.rs\nlib.rs\n\n".encode())
    assert control.history(tmp_path)[0]["output"] == "main.rs\nlib.rs"


def test_replay_without_truncation_uses_only_the_journal(tmp_path, monkeypatch):
    saved_tool(tmp_path, "example", b"$ example\nok\n")
    monkeypatch.setattr(export, "_known_calls", lambda _: pytest.fail("unneeded transcript read"))
    assert control.history(tmp_path)[0]["output"] == "ok"


def test_replay_still_recovers_a_cut_off_call_from_an_old_transcript(tmp_path):
    command = "潮位" * 950
    saved_tool(tmp_path, command, f"$ {command}\nok\n".encode())
    path = tmp_path / "log" / "journal.jsonl"
    first, last = path.read_text().splitlines()
    call = json.loads(first)
    path.write_text(json.dumps({**call, "args": call["args"][:3000]}) + "\n" + last + "\n")
    (tmp_path / "transcript.json").write_text(json.dumps({"items": [{"arguments": call["args"]}]}))
    assert control.history(tmp_path)[0]["args"] == {"command": command}


def test_interface_never_requests_the_entire_log_for_a_preview(tmp_path, monkeypatch):
    body = b"A" + b"\n" * (1 << 21) + b"Z"
    saved_tool(tmp_path, "example", b"$ example\n" + body)
    original = Path.open

    def bounded_open(path, *args, **kwargs):
        stream = original(path, *args, **kwargs)
        if path.name == "out.txt":
            original_read = stream.read

            def read(size=-1):
                assert 0 < size <= 256 * 1024
                return original_read(size)

            stream.read = read
        return stream

    monkeypatch.setattr(Path, "open", bounded_open)
    assert control.history(tmp_path)[0]["output"] == control.clip(body.decode())


def test_html_keeps_only_the_edges_of_an_exceptional_line_and_escapes_them(tmp_path):
    raw = b"<first>" + b"x" * (4 << 20) + b"&last"
    saved_tool(tmp_path, "test", b"$ test\n" + raw + b"\n")
    page = export.export_html(tmp_path)
    assert len(page) < 400_000
    assert "&lt;first&gt;" in page and "&amp;last" in page and " characters …" in page
    assert (tmp_path / "out.txt").read_bytes() == b"$ test\n" + raw + b"\n"


def test_html_line_limit_remains_accurate_and_keeps_both_ends(tmp_path):
    raw = "\n".join(f"Data {i}." for i in range(603))
    saved_tool(tmp_path, "test", f"$ test\n{raw}\n".encode())
    page = export.export_html(tmp_path)
    assert "Data 199.\n… 203 lines …\nData 403." in page
    assert "Data 300." not in page and "Data 0." in page and "Data 602." in page


def test_html_does_not_open_an_image_above_the_existing_embedding_limit(tmp_path, monkeypatch):
    path = tmp_path / "too-big.png"
    with path.open("wb") as stream:
        stream.truncate(9_000_000)
    monkeypatch.setattr(Path, "open", lambda *_a, **_kw: pytest.fail("oversize file opened"))
    assert not export._img(path)
