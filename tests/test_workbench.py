"""Workbench actions are offline, user-triggered, scoped and recoverable."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess
import time
from urllib.parse import quote

import pytest

from freehand import session, workbench, workbench_state
from freehand.runtime import auth
from freehand.snapshots import SnapshotError
from repl_driver import wait_until
from test_server import Client


@pytest.fixture()
def client(tmp_path):
    c = Client(tmp_path / "project")
    session.set_trust(c.hub.cwd, True)
    yield c
    c.close()


def create(client, no_project=False):
    status, data = client.request("/api/sessions", {"project": None} if no_project else {})
    assert status == 200, data
    return data["id"]


def get(client, action, sid=None, **data):
    args = {**({"session": sid} if sid else {}), **data}
    query = "&".join(f"{key}={quote(str(value))}" for key, value in args.items())
    return client.request(f"/api/workbench/{action}?{query}")


def post(client, route, sid=None, **data):
    return client.request(f"/api/workbench/{route}", {"session": sid, **data})


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                           "-c", "commit.gpgsign=false", *args], cwd=cwd, capture_output=True,
                          text=True, check=True).stdout


def test_state_survives_server_ports_and_merges_separate_drafts(client, tmp_path):
    assert post(client, "state", changes={"noic.drafts": {"a": "first"}, "noic.sideWidth": "333"})[0] == 200
    assert post(client, "state", changes={"noic.drafts": {"b": "second"}})[0] == 200
    assert post(client, "state", changes={"noic.drafts": {"a": "new"}})[0] == 200
    other = Client(tmp_path / "another")
    try:
        data = get(other, "state")[1]
        assert json.loads(data["noic.drafts"]) == {"a": "new", "b": "second"}
        assert data["noic.sideWidth"] == "333" and client.base != other.base
        assert other.request("/api/workbench/state", token=False)[0] == 403
        assert other.request("/api/workbench/state", {"changes": {}}, headers={"Origin": "https://bad.test"})[0] == 403
        assert post(other, "state", changes={"not-a-preference": "x"})[0] == 400
        assert (auth.home() / "workbench.sqlite3").stat().st_mode & 0o777 == 0o600
    finally:
        other.close()
    assert post(client, "state", changes={"noic.drafts": {"a": None}})[0] == 200
    assert json.loads(get(client, "state")[1]["noic.drafts"]) == {"b": "second"}


def test_explorer_independent_of_replies_and_symlink_boundaries(client, tmp_path):
    sid = create(client, True)
    cwd = client.hub.controller(sid).cwd
    (cwd / "notes").mkdir()
    (cwd / "notes" / "report.csv").write_text('name,value\n"A,B","<script>"\n', encoding="utf-8")
    (cwd / "outside").symlink_to(tmp_path)
    status, data = get(client, "files", sid)
    assert status == 200 and [f["name"] for f in data["items"]] == ["notes"]
    assert get(client, "files", sid, path="outside")[0] == 403
    assert get(client, "files", sid, path="../")[0] == 403
    info = client.request(f"/api/sessions/{sid}/file-preview?path=notes/report.csv")[1]
    assert info["kind"] == "csv" and info["rows"][1] == ["A,B", "<script>"]
    assert not (client.hub.cwd / "notes").exists()
    assert get(client, "files", sid, root="session")[1]["root"].endswith(sid)


@pytest.mark.parametrize("name,delimiter", [("sensor.csv", ","), ("sensor.tsv", "\t")])
def test_sheet_previews_disclose_each_truncated_dimension_and_keep_quoted_newlines(client, name, delimiter):
    sid = create(client, True)
    path = client.hub.controller(sid).cwd / name
    linked = f"/api/sessions/{sid}/file-preview?path={name}"
    for columns, count in ((101, 3), (100, 1000), (3, 1001), (101, 1001)):
        row = delimiter.join(['"海\r\n岸"', *map(str, range(1, columns))])
        path.write_bytes(b"\xef\xbb\xbf" + ((row + "\r") * count).encode())
        for status, preview in [client.request(linked), get(client, "csv", sid, path=name)]:
            assert status == 200
            assert len(preview["rows"]) == min(1000, count)
            assert len(preview["rows"][0]) == min(100, columns)
            assert preview["rows"][0][:2] == ["海\r\n岸", "1"]
            assert preview["cut"] == (columns > 100 or count > 1000)
            assert preview["cut_rows"] == (count > 1000)
            assert preview["cut_columns"] == (columns > 100)
    path.write_bytes(b"x" * 200_000)
    assert get(client, "csv", sid, path=name)[0] == 415
    assert client.request(linked)[0] == 415


def test_folder_pages_are_ordered_and_filter_all_entries_before_paginating(client, monkeypatch):
    monkeypatch.setattr(workbench, "FOLDER_LIMIT", 3, raising=False)
    sid = create(client, True)
    root = client.hub.controller(sid).cwd
    for name in ("cheese.txt", "Z-Note.txt", "test.txt", "A.txt", "笔记.txt"):
        (root / name).write_text(name, encoding="utf-8")
    (root / "work").mkdir()
    (root / ".git").mkdir()
    first = get(client, "files", sid)[1]
    assert [f["name"] for f in first["items"]] == ["work", "A.txt", "cheese.txt"]
    assert first["page"] == 0 and first["cut"] and first["total"] == 6
    last = get(client, "files", sid, page=1)[1]
    assert [f["name"] for f in last["items"]] == ["test.txt", "Z-Note.txt", "笔记.txt"]
    assert last["page"] == 1 and not last["cut"] and last["total"] == 6
    assert get(client, "files", sid, page=999)[1] == last
    assert get(client, "files", sid, page=1, q="note.TXT")[1]["items"] == [last["items"][1]]
    assert get(client, "files", sid, q="笔")[1]["items"] == [last["items"][2]]
    assert get(client, "files", sid, q="absent")[1]["total"] == 0
    assert get(client, "files", sid, page=-1)[0] == 400
    assert get(client, "files", sid, page="1.5")[0] == 400
    assert get(client, "files", sid, q="a" * 300)[0] == 400


def test_folder_view_orders_recent_files_and_applies_changes_across_all_pages(client, monkeypatch):
    import os
    sid = create(client, True)
    controller = client.hub.controller(sid)
    root = controller.cwd
    for i in range(5):
        path = root / f"Note {i}.txt"
        path.write_text(str(i))
        os.utime(path, (i + 1, i + 1))
    (root / "notes").mkdir()
    first = get(client, "files", sid, limit=2, order="modified")[1]
    assert [f["name"] for f in first["items"]] == ["notes", "Note 4.txt"]
    assert first["cut"] and first["limit"] == 2 and first["total"] == 6
    assert get(client, "files", sid, limit=0)[0] == 400
    monkeypatch.setattr(controller, "changes", lambda: {"files": [{"path": "Note 4.txt"}]})
    filtered = get(client, "files", sid, limit=2, mode="changed")[1]
    assert [f["name"] for f in filtered["items"]] == ["notes", "Note 4.txt"]
    assert filtered["total"] == 2 and not filtered["cut"]


def test_folder_view_handles_broken_looping_and_internal_links(client, tmp_path):
    sid = create(client, True)
    root = client.hub.controller(sid).cwd
    (root / "notes").mkdir()
    (root / "notes" / "file.txt").write_text("ok")
    (root / "nested").symlink_to(root / "notes")
    (root / "file").symlink_to(root / "notes" / "file.txt")
    (root / "bad").symlink_to(root / "bad")
    (root / "other").symlink_to(root / "missing")
    (root / "outside").symlink_to(tmp_path)
    status, data = get(client, "files", sid)
    assert status == 200
    assert [f["name"] for f in data["items"]] == ["nested", "notes", "file"]
    assert [f["symlink"] for f in data["items"]] == [True, False, True]
    assert get(client, "files", sid, path="nested")[1]["items"][0]["name"] == "file.txt"
    assert get(client, "files", sid, path="bad")[0] in (403, 404)
    for loop in ("bad", "bad/sub.txt"):
        assert get(client, "document", sid, path=loop)[0] == 403
        assert post(client, "document", sid, path=loop, text="draft", create=True)[0] == 403
    assert (root / "bad").is_symlink()
    assert get(client, "document", sid, path="removed.txt")[0] == 409
    assert post(client, "document", sid, path="notes/new.txt", text="draft", create=True)[0] == 200
    assert (root / "notes" / "new.txt").read_text() == "draft"


def test_edit_text_keeps_encoding_mode_and_refuses_previous_revision(client):
    sid = create(client)
    path = client.hub.cwd / "代码 50%.py"
    path.write_bytes("\ufefffirst\r\nsecond\r\n".encode())
    path.chmod(0o755)
    status, doc = get(client, "document", sid, path=path.name)
    assert status == 200 and doc["text"] == "first\nsecond\n"
    change = dict(path=str(path), revision=doc["revision"], text="第一行\n第二行\n")
    status, result = post(client, "document", sid, **change)
    assert status == 200 and result["revision"] != doc["revision"]
    assert path.read_bytes() == "\ufeff第一行\r\n第二行\r\n".encode()
    assert path.stat().st_mode & 0o777 == 0o755
    assert post(client, "document", sid, **change)[0] == 409
    change.update(revision=result["revision"], text="")
    assert post(client, "document", sid, **change)[0] == 200
    assert path.read_bytes() == b"\xef\xbb\xbf"


@pytest.mark.parametrize("eol,bom", [("\r", False), ("\r\n", True), ("\n", True)])
def test_save_as_uses_the_source_line_breaks_without_overwriting_an_existing_destination(client, eol, bom):
    sid = create(client)
    source = client.hub.cwd / "原文.txt"
    dest = client.hub.cwd / "校样.txt"
    original = ("一" + eol + "二" + eol).encode("utf-8-sig" if bom else "utf-8")
    source.write_bytes(original)
    _, base = get(client, "document", sid, path=source.name)
    body = dict(path=dest.name, create=True, text=base["text"], eol=base["eol"], bom=base["bom"])
    assert post(client, "document", sid, **body)[0] == 200
    assert dest.read_bytes() == source.read_bytes() == original
    body["text"] = "another edit"
    assert post(client, "document", sid, **body)[0] == 409
    assert dest.read_bytes() == original


def test_new_document_validates_encoding_options_and_checks_converted_byte_size(client):
    sid = create(client)
    path = client.hub.cwd / "new.txt"
    for options in ({"eol": "\n!"}, {"eol": None}, {"eol": []}, {"bom": "true"}, {"bom": 1}):
        assert post(client, "document", sid, path=path.name, create=True, text="a\n", **options)[0] == 400
    assert post(client, "document", sid, path=path.name, create=True, text="\n" * 999_999,
                eol="\r\n", bom=True)[0] == 413
    assert not path.exists()


def test_editor_refuses_replaced_external_binary_and_busy_files(client, tmp_path):
    sid = create(client)
    folder = client.hub.cwd
    path = folder / "data.csv"
    path.write_text("a,b\n" * 1200)
    status, doc = get(client, "document", sid, path="data.csv")
    assert status == 200 and doc["text"].count("\n") == 1200
    change = dict(path=path.name, text="not saved", revision=doc["revision"])
    path.write_text("other editor")
    assert post(client, "document", sid, **change)[0] == 409
    assert path.read_text() == "other editor"
    other = tmp_path / "other"
    other.write_text("original")
    (folder / "link").symlink_to(other)
    (folder / ".git").mkdir(exist_ok=True)
    (folder / ".git" / "config").write_text("git config")
    for raw in ("../other", "link", ".git/config", str(other)):
        assert get(client, "document", sid, path=raw)[0] == 403
        assert post(client, "document", sid, path=raw, text="bad", create=True)[0] == 403
    assert other.read_text() == "original"
    for bad in (b"\xff", b"binary\0file", b"a" * 2_000_001):
        path.write_bytes(bad)
        assert get(client, "document", sid, path=path.name)[0] in (413, 415)
        assert post(client, "document", sid, **change)[0] != 200
        assert path.read_bytes() == bad
    c = client.hub.controller(sid)
    c.busy = True
    try:
        assert post(client, "document", sid, path="note", text="wait", create=True)[0] == 409
        assert not (folder / "note").exists()
    finally:
        c.busy = False


def test_editor_never_replaces_an_internal_symlink_or_read_only_file(client):
    sid = create(client)
    cwd = client.hub.cwd
    path = cwd / "source"
    path.write_text("preserve")
    link = cwd / "link"
    link.symlink_to(path)
    doc = get(client, "document", sid, path="source")[1]
    assert get(client, "document", sid, path="link")[0] == 403
    path.chmod(0o444)
    for dest in (link, path):
        assert post(client, "document", sid, path=str(dest), revision=doc["revision"], text="changed")[0] == 403
    assert path.read_text() == "preserve" and link.is_symlink()


def test_new_document_is_exclusive_and_failed_replacement_keeps_original(client, monkeypatch):
    sid = create(client)
    path = client.hub.cwd / "new.txt"
    assert post(client, "document", sid, path=path.name, text="missing revision")[0] != 200
    assert not path.exists()
    status, result = post(client, "document", sid, path=path.name, text="first", create=True)
    assert status == 200
    assert post(client, "document", sid, path=path.name, text="again", create=True)[0] == 409
    before = set(path.parent.iterdir())

    def reject(*args, **kwargs):
        raise PermissionError("simulated failure")

    monkeypatch.setattr(workbench.os, "replace", reject)
    status, _ = post(client, "document", sid, path=path.name, text="new", revision=result["revision"])
    assert status != 200 and path.read_text() == "first" and set(path.parent.iterdir()) == before


def test_native_git_snapshot_rejects_changed_index_and_branch(client):
    sid = create(client)
    cwd = client.hub.cwd
    git(cwd, "init", "-b", "main")
    (cwd / "file").write_text("original")
    git(cwd, "add", "file")
    status, view = get(client, "git", sid, guard=1)
    assert status == 200 and view.get("guard")
    (cwd / "file").write_text("other")
    git(cwd, "add", "file")
    status, err = post(client, "git", sid, action="commit", guard=view["guard"], message="stale")
    assert status == 409 and "refresh" in err["error"].lower()
    git(cwd, "commit", "-m", "initial")
    (cwd / "file").write_text("edit")
    snap = get(client, "git", sid, guard=1)[1]["guard"]
    git(cwd, "switch", "-c", "another")
    assert post(client, "git", sid, guard=snap, action="discard", paths=["file"], confirm=True)[0] == 409
    assert (cwd / "file").read_text() == "edit"
    snap = get(client, "git", sid, guard=1)[1]["guard"]
    (cwd / "file").write_text("second edit")
    assert post(client, "git", sid, guard=snap, action="discard", paths=["file"], confirm=True)[0] == 409
    assert (cwd / "file").read_text() == "second edit"


def test_pdf_is_data_only_with_size_and_magic_checks(client):
    sid = create(client)
    path = client.hub.cwd / "report.pdf"
    path.write_bytes(b"%PDF-1.4\n%%EOF")
    assert client.request(f"/api/sessions/{sid}/file-preview?path=report.pdf")[1]["kind"] == "pdf"
    headers, data = client.raw(f"/api/sessions/{sid}/pdf?path=report.pdf")
    assert data == path.read_bytes() and headers["Content-Type"] == "application/pdf"
    assert "sandbox" in headers["Content-Security-Policy"]
    path.write_text("<script>evil()</script>")
    assert client.request(f"/api/sessions/{sid}/pdf?path=report.pdf")[0] == 415
    path.write_bytes(b"%PDF-" + b"x" * 30_000_000)
    assert client.request(f"/api/sessions/{sid}/file-preview?path=report.pdf")[0] == 413


def test_export_and_project_promotion_preserve_old_context(client, tmp_path):
    sid = create(client, True)
    c = client.hub.controller(sid)
    (c.cwd / "a.txt").write_text("hello")
    old_cfg = (c.dir / "config.json").read_bytes()
    c.agent.save_transcript()
    old_transcript = (c.dir / "transcript.json").read_bytes()
    target = tmp_path / "copy.txt"
    assert post(client, "save-as", sid, path="a.txt", destination=str(target))[0] == 200
    assert target.read_text() == "hello"
    assert post(client, "save-as", sid, path="a.txt", destination=str(target))[0] == 409
    project = tmp_path / "promoted"
    assert post(client, "promote", sid, destination=str(project))[0] == 200
    assert (project / "a.txt").read_text() == "hello" and (c.cwd / "a.txt").exists()
    assert (c.dir / "config.json").read_bytes() == old_cfg
    assert (c.dir / "transcript.json").read_bytes() == old_transcript
    assert session.trust(project) is None


def test_empty_and_trashed_sessions_keep_workspace_ownership(client):
    sid = create(client, True)
    cwd = client.hub.controller(sid).cwd
    (cwd / "asset").write_bytes(b"12345")
    row = get(client, "workspaces")[1]["items"][0]
    assert row["owners"][0]["id"] == sid and row["bytes"] == 5
    assert post(client, "cleanup", id=cwd.name, confirm=cwd.name)[0] == 409
    client.request(f"/api/sessions/{sid}/delete", {})
    row = get(client, "workspaces")[1]["items"][0]
    assert row["owners"][0]["trash"]
    assert post(client, "cleanup", id=cwd.name, confirm=cwd.name)[0] == 409
    assert post(client, "restore", id=sid)[1]["id"] == sid
    assert (session.sessions_dir() / sid).is_dir() and (cwd / "asset").read_bytes() == b"12345"
    client.request(f"/api/sessions/{sid}/delete", {})
    assert post(client, "purge", id=sid, confirm="wrong")[0] == 400
    assert post(client, "purge", id=sid, confirm=sid)[0] == 200
    assert post(client, "cleanup", id=cwd.name, confirm=cwd.name)[0] == 200
    assert not cwd.exists()


def test_mcp_quotes_advanced_settings_and_skill_management(client):
    assert client.request("/api/mcp", {"name": "space", "command_line": '"/path with spaces/server" "one two" ""',
                                       "pairs_line": 'HOME="a b" ARG="a=b"'})[0] == 200
    spec = session.read_settings()["mcp_servers"]["space"]
    assert spec == {"command": "/path with spaces/server", "args": ["one two", ""], "env": {"HOME": "a b",
      "ARG": "a=b"}}
    assert client.request("/api/mcp", {"name": "bad", "command_line": '"unterminated'})[0] == 400
    config = {"provider": "openai-chat", "api_base": "https://gateway.example/v1", "api_key_env": "CUSTOM_API_KEY",
              "request_extra": {"temperature": 0.1}, "bash_timeout_s": 30}
    assert post(client, "advanced", values=config)[0] == 200
    assert get(client, "advanced")[1]["values"]["request_extra"] == {"temperature": 0.1}
    for value in ("http://remote.example/v1", "https://user:password@example.com", "file:///tmp/api"):
        assert post(client, "advanced", values={"api_base": value})[0] == 400
    assert post(client, "advanced", values={"unknown": True})[0] == 400
    assert post(client, "skill", name="writer", text="# Writer\nUseful skill")[0] == 200
    assert post(client, "skill", name="writer", text="replacement")[0] == 409
    assert post(client, "skill", name="writer", text="replacement", replace=True)[0] == 200
    assert get(client, "skills")[1]["items"][0]["text"] == "replacement"
    assert post(client, "skill", name="../escape", text="bad")[0] == 400
    assert post(client, "skill", name="writer", remove=True, confirm=True)[0] == 200
    assert not get(client, "skills")[1]["items"]


def test_native_git_guard_detects_a_retargeted_remote_without_exposing_its_address(client):
    sid = create(client)
    cwd = client.hub.cwd
    git(cwd, "init", "-b", "main")
    git(cwd, "remote", "add", "origin", "https://example.invalid/first.git")
    view = get(client, "git", sid, guard=1)[1]
    assert "example.invalid" not in json.dumps(view)
    git(cwd, "remote", "set-url", "--push", "origin", "https://example.invalid/other.git")
    other = get(client, "git", sid, guard=1)[1]
    assert other["guard"] != view["guard"]
    assert post(client, "git", sid, guard=view["guard"], action="remote-remove", name="origin", confirm=True)[0] == 409
    assert git(cwd, "remote").strip() == "origin"


def test_stash_removes_untracked_entries_without_interpreting_selected_globs(client):
    sid = create(client)
    cwd = client.hub.cwd
    git(cwd, "init", "-b", "main")
    git(cwd, "config", "user.name", "Test")
    git(cwd, "config", "user.email", "test@example.invalid")
    git(cwd, "commit", "--allow-empty", "-m", "initial")
    for name in ("[a].txt", "a.txt"):
        (cwd / name).write_text(name)
    assert post(client, "git", sid, action="stage", paths=["[a].txt"])[0] == 200
    assert git(cwd, "diff", "--cached", "--name-only").strip() == "[a].txt"
    assert post(client, "git", sid, action="stash")[0] == 200
    assert not git(cwd, "status", "--porcelain")
    assert post(client, "git", sid, action="stash-pop")[0] == 200
    assert (cwd / "a.txt").read_text() == "a.txt" and (cwd / "[a].txt").read_text() == "[a].txt"


def test_list_worktrees_keeps_real_paths_and_rejects_incomplete_records(client, monkeypatch):
    sid = create(client)
    root = client.hub.cwd
    git(root, "init", "-b", "main")
    git(root, "commit", "--allow-empty", "-m", "initial")
    other = root.parent / "分支 测试"
    git(root, "worktree", "add", "-b", "isolated", str(other))
    git(root, "config", "core.quotePath", "true")
    code, data = get(client, "git", sid)
    assert code == 200
    assert [t["worktree"] for t in data["worktrees"]] == [str(root.resolve()), str(other.resolve())]
    real = workbench.git

    def truncated(cwd, *args, **kwargs):
        out = real(cwd, *args, **kwargs)
        return out[:-1] if args[:2] == ("worktree", "list") else out

    monkeypatch.setattr(workbench, "git", truncated)
    assert get(client, "git", sid)[0] == 409


def test_git_operations_and_isolated_worktree(client):
    sid = create(client)
    cwd = client.hub.cwd
    git(cwd, "init", "-b", "main")
    (cwd / "a space.txt").write_text("first\n")
    assert post(client, "git", sid, action="stage", paths=["a space.txt"])[0] == 200
    assert get(client, "git", sid)[1]["files"][0]["index"] == "A"
    assert post(client, "git", sid, action="unstage", paths=["a space.txt"])[0] == 200
    assert get(client, "git", sid)[1]["files"][0]["index"] == "?"
    git(cwd, "add", ".")
    git(cwd, "commit", "-m", "initial")
    (cwd / "a space.txt").write_text("second\n")
    diff = get(client, "git-diff", sid, path="a space.txt")[1]
    assert "+second" in diff["patch"] and "-first" in diff["patch"]
    assert post(client, "git", sid, action="discard", paths=["a space.txt"])[0] == 400
    assert post(client, "git", sid, action="discard", paths=["a space.txt"], confirm=True)[0] == 200
    assert (cwd / "a space.txt").read_text() == "first\n"
    assert post(client, "git", sid, action="stage", paths=["../outside"])[0] == 403
    status, new = post(client, "git", sid, action="worktree-add", branch="task-isolated")
    assert status == 200, new
    path = Path(new["path"])
    assert path.is_dir() and path != cwd
    (path / "a space.txt").write_text("isolated\n")
    assert (cwd / "a space.txt").read_text() == "first\n"
    assert post(client, "git", sid, action="worktree-remove", path=str(path), confirm=True)[0] == 409
    git(path, "restore", "a space.txt")
    assert post(client, "git", sid, action="worktree-remove", path=str(path), confirm=True)[0] == 200
    assert not path.exists()


def test_terminal_interaction_interrupt_and_owner_isolation(client):
    sid, other = create(client), create(client, True)
    status, terminal = post(client, "terminal", sid, action="start")
    assert status == 200, terminal
    tid = terminal["id"]
    assert post(client, "terminal", other, action="input", id=tid, text="echo wrong\n")[0] == 404
    assert post(client, "terminal", sid, action="input", id=tid, text="printf 'term-%s\\n' ready\n")[0] == 200
    def output():
        return get(client, "terminals", sid, id=tid)[1]["items"][0]["output"]
    wait_until(lambda: "term-ready" in output(), what="interactive terminal output")
    assert post(client, "terminal", sid, action="resize", id=tid, rows=40, cols=110)[0] == 200
    post(client, "terminal", sid, action="input", id=tid, text="sleep 30\n")
    time.sleep(0.2)
    assert post(client, "terminal", sid, action="input", id=tid, text="\x03")[0] == 200
    post(client, "terminal", sid, action="input", id=tid, text="printf 'after-%s\\n' interrupt\n")
    wait_until(lambda: "after-interrupt" in output(), what="terminal interrupt")
    assert post(client, "terminal", sid, action="close", id=tid)[0] == 200
    assert not get(client, "terminals", sid)[1]["items"]
    assert client.hub.controller(sid).agent.meta["model_calls"] == 0


def test_safe_undo_preserves_other_files_and_refuses_same_file_edit(client):
    sid = create(client)
    c = client.hub.controller(sid)
    file = c.cwd / "mine.txt"
    file.write_text("before")
    commit = c.snaps.checkpoint("turn A")
    file.write_text("after A")
    c.report_changes(commit)
    (c.cwd / "external.txt").write_text("not the model")
    assert client.request(f"/api/sessions/{sid}/undo", {})[0] == 200
    assert file.read_text() == "before" and (c.cwd / "external.txt").read_text() == "not the model"
    commit = c.snaps.checkpoint("another A")
    file.write_text("A")
    c.report_changes(commit)
    file.write_text("later editor")
    status, data = client.request(f"/api/sessions/{sid}/undo", {})
    assert status == 409 and "changed after" in data["error"]
    assert file.read_text() == "later editor"


def test_safe_undo_refuses_ambiguous_overlapping_turns(client):
    a, b = [client.hub.controller(create(client)) for _ in range(2)]
    ca = a.snaps.checkpoint("A start")
    cb = b.snaps.checkpoint("B start")
    (a.cwd / "shared.txt").write_text("overlap")
    b.report_changes(cb)
    a.report_changes(ca)
    with pytest.raises(SnapshotError, match="overlapped"):
        a.snaps.undo()
    assert (a.cwd / "shared.txt").read_text() == "overlap"


def test_health_invalid_config_backup_and_no_model_calls(client):
    session.settings_path().write_text("{broken")
    data = get(client, "health")[1]
    assert not data["config_ok"] and data["git"]
    assert client.request("/api/sessions", {"project": None})[0] == 409
    status, done = post(client, "repair-config", confirm=True)
    assert status == 200 and Path(done["backup"]).read_text() == "{broken"
    assert session.read_settings() == {} and get(client, "health")[1]["config_ok"]
    assert get(client, "usage")[1]["items"] == []
    assert get(client, "tasks")[1]["items"] == []
    assert get(client, "not-a-route")[0] == 409


def test_state_bad_values_are_transactional():
    workbench_state.patch({"noic.drafts": {"A": "kept"}})
    with pytest.raises(ValueError):
        workbench_state.patch({"noic.drafts": {"A": "bad"}, "noic.large": 123})
    assert json.loads(workbench_state.read()["noic.drafts"])["A"] == "kept"
    with pytest.raises(workbench.WorkbenchError):
        workbench.parse_mcp("test", "missing-equals")


def test_out_of_order_unload_writes_cannot_replace_newer_draft():
    workbench_state.patch({"noic.drafts": {"A": "new"}}, "tab", 2)
    workbench_state.patch({"noic.drafts": {"A": "old", "B": "other"}}, "tab", 1)
    assert json.loads(workbench_state.read()["noic.drafts"]) == {"A": "new", "B": "other"}
    workbench_state.patch({"noic.drafts": {"A": None}}, "tab", 3)
    workbench_state.patch({"noic.drafts": {"A": "new"}}, "tab", 2)
    assert json.loads(workbench_state.read()["noic.drafts"]) == {"B": "other"}


def test_explicit_project_move_leaves_original_context_and_empty_folder(client, tmp_path):
    sid = create(client, True)
    c = client.hub.controller(sid)
    (c.cwd / "a.txt").write_text("move me")
    destination = tmp_path / "moved-project"
    assert post(client, "promote", sid, destination=str(destination), move=True)[0] == 400
    status, data = post(client, "promote", sid, destination=str(destination), move=True, confirm=True)
    assert status == 200 and not data["original_kept"]
    assert (destination / "a.txt").read_text() == "move me" and c.cwd.is_dir() and not list(c.cwd.iterdir())
    assert session.info(c.dir)["cwd"] == str(c.cwd)


def test_legacy_or_unfinished_undo_is_not_assumed_to_be_this_sessions_work(client):
    sid = create(client)
    c = client.hub.controller(sid)
    c.snaps.checkpoint("no recorded turn end")
    (c.cwd / "external.txt").write_text("unknown authorship")
    status, data = client.request(f"/api/sessions/{sid}/undo", {})
    assert status == 409 and "authorship" in data["error"]
    assert (c.cwd / "external.txt").read_text() == "unknown authorship"


def test_git_commit_branch_remote_configuration_and_history(client):
    sid = create(client)
    cwd = client.hub.cwd
    git(cwd, "init", "-b", "main")
    git(cwd, "config", "user.name", "Workbench test")
    git(cwd, "config", "user.email", "workbench@example.invalid")
    git(cwd, "config", "commit.gpgsign", "false")
    git(cwd, "config", "core.hooksPath", str(cwd / "no-hooks"))
    (cwd / "note.txt").write_text("hello\n")
    assert post(client, "git", sid, action="stage", paths=["note.txt"])[0] == 200
    assert post(client, "git", sid, action="commit", message="Workbench commit")[0] == 200
    state = get(client, "git", sid)[1]
    sha = state["log"].split("\t")[0]
    assert "+hello" in get(client, "git-commit", sid, commit=sha)[1]["patch"]
    assert get(client, "git-commit", sid, commit="--help")[0] == 400
    assert post(client, "git", sid, action="branch", branch="review")[0] == 200
    assert post(client, "git", sid, action="switch", branch="main")[0] == 200
    assert post(client, "git", sid, action="branch-delete", branch="review", confirm=True)[0] == 200
    assert post(client, "git", sid, action="remote-add", name="origin", url="https://example.invalid/repo.git",
                confirm=True)[0] == 200
    assert get(client, "git", sid)[1]["remotes"] == ["origin"]
    assert post(client, "git", sid, action="remote-remove", name="origin", confirm=True)[0] == 200
    assert not get(client, "git", sid)[1]["remotes"]
    assert post(client, "git", sid, action="remote-add", name="bad", url="ext::echo bad", confirm=True)[0] == 400
    assert post(client, "git", sid, action="push")[0] == 400  # no network operation without an explicit user action


def test_editor_argv_and_busy_folder_writes(client, monkeypatch):
    sid = create(client)
    c = client.hub.controller(sid)
    (c.cwd / "a space.py").write_text("pass\n")
    calls = []
    monkeypatch.setattr(workbench, "run", lambda cwd, args, timeout=20: calls.append(args) or "")
    assert post(client, "editor", sid, editor="code", path="a space.py", line=7)[0] == 200
    assert calls == [["code", "--goto", str(c.cwd / "a space.py") + ":7"]]
    assert post(client, "editor", sid, editor="arbitrary-executable")[0] == 400
    calls.clear()
    monkeypatch.setattr(workbench.sys, "platform", "darwin")
    monkeypatch.setattr(workbench.shutil, "which", lambda name: None)

    def missing_cli_then_open(cwd, args, timeout=20):
        calls.append(args)
        if args[0] == "code":
            raise workbench.WorkbenchError("Could not start code. Is it installed?", 409)
        return ""

    monkeypatch.setattr(workbench, "run", missing_cli_then_open)
    assert post(client, "editor", sid, editor="code", path="a space.py", line=7)[0] == 200
    assert calls == [["code", "--goto", str(c.cwd / "a space.py") + ":7"],
                     ["/usr/bin/open", "-a", "Visual Studio Code", str(c.cwd / "a space.py")]]
    c.busy = True
    try:
        assert post(client, "save-as", sid, path="a space.py", destination=str(c.cwd.parent / "out"))[0] == 409
    finally:
        c.busy = False


def test_app_inbox_keeps_outcomes_and_usage_is_local(client):
    from test_no_project import record
    sid = create(client, True)
    c = client.hub.controller(sid)
    record(c.dir, "Failed task", 1)
    c.emit({"type": "turn_end", "status": "error"})
    client.hub.controllers.pop(sid)
    rows = get(client, "tasks")[1]["items"]
    assert rows[0]["id"] == sid and rows[0]["status"] == "error"
    assert client.request(f"/api/sessions/{sid}")[1]["state"]["updated"] == rows[0]["updated"]
    assert get(client, "usage")[1]["items"][0]["id"] == sid


def test_activity_recovers_from_bad_read_markers_without_loading_drafts(client, monkeypatch):
    from test_no_project import record
    first, second = create(client), create(client)
    for sid in (first, second):
        record(client.hub.controller(sid).dir, sid)
    workbench_state.patch({"noic.draftFiles": {"A": ["attachment"]}})

    # Activity is polled frequently, while drafts with attachments can span tens of megabytes.
    full_reads = []
    monkeypatch.setattr(workbench_state, "read", lambda: full_reads.append(True) or {})
    for raw in ("null", "{", "[]", "[" * 1200 + "]" * 1200):
        workbench_state.patch({"noic.seen": raw})
        assert {row["seen"] for row in get(client, "tasks")[1]["items"]} == {0}
    for malformed in (True, -1, "123", [], None, 1e300, float("inf")):
        workbench_state.patch({"noic.seen": json.dumps({first: 10.75, second: malformed})})
        for action in ("tasks", "usage"):
            assert {r["id"]: r["seen"] for r in get(client, action)[1]["items"]} == {first: 10.75, second: 0}
    assert not full_reads


def test_active_terminal_keeps_its_session_and_workspace(client, tmp_path):
    sid = create(client, True)
    t = post(client, "terminal", sid, action="start")[1]["id"]
    try:
        assert client.request(f"/api/sessions/{sid}/delete", {})[0] == 409
        assert post(client, "promote", sid, destination=str(tmp_path / "move"), move=True, confirm=True)[0] == 409
        assert client.hub.idle_for() == 0
        assert client.request("/api/ping")[1]["busy"]
    finally:
        post(client, "terminal", sid, action="close", id=t)
    assert client.request(f"/api/sessions/{sid}/delete", {})[0] == 200


def test_compaction_settings_defaults_validation_and_current_session(client):
    sid = create(client)
    config = {"enabled": True, "threshold_tokens": 100000, "reserve_tokens": 16384, "keep_recent_tokens": 20000,
              "model_overrides": {"anthropic/claude-opus-5-5": {"threshold_tokens": 150000}}}
    assert not client.hub.controller(sid).agent.cfg["compaction"]["enabled"]
    assert post(client, "advanced", values={"compaction": config})[0] == 200
    assert get(client, "advanced")[1]["values"]["compaction"] == config
    assert session.new_config(client.hub.cwd, interactive=True)["compaction"] == config
    assert not client.hub.controller(sid).agent.cfg["compaction"]["enabled"]
    for value in (True, {"enabled": "true"}, {"threshold_tokens": -1}, {"model_overrides": {"x": {}}}):
        assert post(client, "advanced", values={"compaction": value})[0] == 400
        assert client.request(f"/api/sessions/{sid}/config", {"key": "compaction", "value": value})[0] == 409
    status, data = client.request(f"/api/sessions/{sid}/config", {"key": "compaction", "value": config})
    assert status == 200 and data["state"]["compaction"] == config
    controller = client.hub.controller(sid)
    assert json.loads((controller.dir / "config.json").read_text())["compaction"] == config
    controller.busy = True
    try:
        controller.configure("compaction", {"enabled": False})
        assert controller.agent.cfg["compaction"]["enabled"]
        assert controller.pending["compaction"] == {"enabled": False}
    finally:
        controller.busy = False
    assert controller.agent.meta["model_calls"] == 0


def test_tasks_count_only_other_running_sessions_in_the_same_resolved_folder(client, tmp_path):
    from test_no_project import record
    first, second = create(client), create(client)
    # Identical display names in unrelated parent directories must not trigger a warning.
    separate = tmp_path / "other" / "project"
    separate.mkdir(parents=True)
    session.set_trust(separate, True)
    third = client.request("/api/sessions", {"cwd": str(separate)})[1]["id"]
    alias = tmp_path / "alias"
    alias.symlink_to(client.hub.cwd)
    fourth = client.request("/api/sessions", {"cwd": str(alias)})[1]["id"]
    for sid in [first, second, third, fourth]:
        record(client.hub.controller(sid).dir, sid)
    active = [client.hub.controller(sid) for sid in [second, third, fourth]]
    try:
        for controller in active:
            controller.busy = True
        tasks = get(client, "tasks")[1]["items"]
        assert {t["id"]: t["active_peers"] for t in tasks} == {first: 2, second: 1, third: 0, fourth: 1}
        assert not any("workdir" in t or "cwd" in t for t in tasks)
    finally:
        for controller in active:
            controller.busy = False
    assert all(t["active_peers"] == 0 for t in get(client, "tasks")[1]["items"])


def test_nested_sessions_keep_their_workspace_through_moves_and_trash(client, tmp_path):
    owner = create(client, True)
    folder = client.hub.controller(owner).cwd
    nested = folder / "source"
    nested.mkdir()
    (nested / "kept.md").write_text("keep this work")
    session.set_trust(nested, True)
    status, made = client.request("/api/sessions", {"cwd": str(nested)})
    assert status == 200
    child = made["id"]
    row = get(client, "workspaces")[1]["items"][0]
    assert {item["id"] for item in row["owners"]} == {owner, child}
    to = tmp_path / "another"
    assert post(client, "promote", owner, destination=str(to), move=True, confirm=True)[0] == 409
    assert not to.exists()
    for sid in (owner, child):
        assert client.request(f"/api/sessions/{sid}/delete", {})[0] == 200
    assert post(client, "purge", id=owner, confirm=owner)[0] == 200
    row = get(client, "workspaces")[1]["items"][0]
    assert [(s["id"], s["trash"]) for s in row["owners"]] == [(child, True)]
    assert post(client, "cleanup", id=folder.name, confirm=folder.name)[0] == 409
    assert (nested / "kept.md").read_text() == "keep this work"
    assert post(client, "purge", id=child, confirm=child)[0] == 200
    assert post(client, "cleanup", id=folder.name, confirm=folder.name)[0] == 200


def test_trash_shortcuts_cannot_restore_or_remove_the_wrong_session(client):
    sid = create(client)
    assert client.request(f"/api/sessions/{sid}/delete", {})[0] == 200
    trash = auth.home() / "trash"
    link = trash / "alias"
    try:
        link.symlink_to(trash / sid, target_is_directory=True)
    except OSError:
        pytest.skip("symlinks unavailable")
    for operation in ("restore", "purge"):
        assert post(client, operation, id="alias", confirm="alias")[0] in (400, 403, 404)
        assert (trash / sid / "session.json").is_file()
        assert not (session.sessions_dir() / "alias").exists()


def test_restore_and_purge_recheck_the_exact_trash_entry_a_window_saw(client):
    sid = create(client, True)
    path = f"/api/sessions/{sid}"
    assert client.request(path + "/title", {"title": "订单 ①"})[0] == 200
    assert client.request(path + "/delete", {})[0] == 200
    first, = get(client, "trash")[1]["items"]
    assert first["title"] == "订单 ①" and first["deleted_at"] > 0 and first["revision"]
    assert first["project"] is None and first["cwd"]
    seen = {"id": sid, "revision": first["revision"]}
    assert post(client, "restore", **seen) == (200, {"id": sid})
    assert client.request(path + "/title", {"title": "订单 ②"})[0] == 200
    assert client.request(path + "/delete", {})[0] == 200
    second, = get(client, "trash")[1]["items"]
    assert second["revision"] != first["revision"] and second["title"] == "订单 ②"
    for action in ("purge", "restore"):
        code, data = post(client, action, confirm=sid, **seen)
        assert code == 409 and data["code"] == "trash_changed"
        assert get(client, "trash")[1]["items"] == [second]
    assert post(client, "restore", id=sid, revision=second["revision"])[0] == 200
    assert client.request(path)[1]["state"]["title"] == "订单 ②"


def test_trash_restoration_never_merges_two_session_folders_and_accepts_legacy_entries(client):
    sid = create(client)
    assert client.request(f"/api/sessions/{sid}/delete", {})[0] == 200
    source = auth.home() / "trash" / sid
    (source / session.TRASHED_AT).unlink()
    row, = get(client, "trash")[1]["items"]
    assert row["project"] == str(client.hub.cwd.resolve())
    target = session.sessions_dir() / sid
    target.mkdir()
    saved = target / "existing.txt"
    saved.write_text("keep")
    assert post(client, "restore", id=sid, revision=row["revision"])[0] == 409
    assert list(target.iterdir()) == [saved] and saved.read_text() == "keep"
    saved.unlink()
    target.rmdir()
    assert post(client, "restore", id=sid, revision=row["revision"]) == (200, {"id": sid})
    assert (target / "session.json").is_file() and not source.exists()


def test_parallel_restore_across_services_keeps_one_intact_session(client, tmp_path):
    from concurrent.futures import ThreadPoolExecutor
    import threading

    sid = create(client)
    assert client.request(f"/api/sessions/{sid}/delete", {})[0] == 200
    row, = get(client, "trash")[1]["items"]
    second = Client(tmp_path / "second")
    barrier = threading.Barrier(2)

    def restore(c):
        barrier.wait(5)
        return post(c, "restore", id=sid, revision=row["revision"])[0]

    try:
        with ThreadPoolExecutor(max_workers=2) as pool:
            assert sorted(pool.map(restore, [client, second])) == [200, 409]
    finally:
        second.close()
    assert (session.sessions_dir() / sid / "session.json").is_file()
    assert not (session.sessions_dir() / sid / sid).exists()
    assert not get(client, "trash")[1]["items"]


def test_trash_confirmation_expires_on_edit_or_restore_even_with_the_same_title(client):
    sid = create(client)
    path = f"/api/sessions/{sid}"
    assert client.request(path + "/title", {"title": "first draft"})[0] == 200
    status, preview = client.request(path + "/removal")
    assert status == 200
    assert preview["id"] == sid and preview["title"] == "first draft"
    assert client.request(path + "/title", {"title": "reviewed draft"})[0] == 200
    stale = {"revision": preview["revision"], "receipt": True}
    status, refusal = client.request(path + "/delete", stale)
    assert status == 409 and refusal["code"] == "session_changed"
    assert not get(client, "trash")[1]["items"]

    current = client.request(path + "/removal")[1]
    assert current["title"] == "reviewed draft"
    request = {"revision": current["revision"], "receipt": True}
    status, done = client.request(path + "/delete", request)
    assert status == 200 and done["ok"]
    entry = get(client, "trash")[1]["items"][0]
    assert done["trash"] == {"id": sid, "revision": entry["revision"]}
    assert post(client, "restore", **done["trash"])[0] == 200
    assert client.request(path + "/delete", request)[0] == 409
    assert client.request(path + "/delete", {"revision": None})[0] == 400
    assert client.request(path + "/removal")[1]["title"] == "reviewed draft"


def test_trash_confirmation_also_checks_the_history_and_stops_for_live_shells(client):
    sid = create(client)
    path = f"/api/sessions/{sid}"
    controller = client.hub.controller(sid)
    status, preview = client.request(path + "/removal")
    assert status == 200
    (controller.dir / "transcript.json").write_text('{"items": []}', encoding="utf-8")
    assert client.request(path + "/delete", {"revision": preview["revision"]})[0] == 409
    controller.shell_proc = []
    try:
        assert client.request(path + "/removal")[0] == 409
    finally:
        controller.shell_proc = None
    assert (controller.dir / "session.json").exists()


def test_client_with_drafts_keyed_by_session_can_require_the_same_id_after_restore(client):
    import shutil
    sid = create(client)
    path = f"/api/sessions/{sid}"
    older = session.sessions_dir().parent / "trash" / sid
    shutil.copytree(session.sessions_dir() / sid, older)
    session.set_title(older, "previous")
    review = client.request(path + "/removal")[1]
    status, error = client.request(path + "/delete", {"revision": review["revision"], "preserve_id": True})
    assert status == 409 and error["code"] == "trash_collision"
    assert client.request(path + "/removal")[1]["revision"] == review["revision"]
    assert [row["title"] for row in get(client, "trash")[1]["items"]] == ["previous"]


@pytest.mark.parametrize("undo_first,clean", [(True, False), (False, False), (True, True), (False, True)])
def test_discarding_a_conversation_never_assigns_its_edits_to_an_overlapping_turn(client, undo_first, clean):
    a, b = [client.hub.controller(create(client)) for _ in range(2)]
    path = a.cwd / "shared.txt"
    path.write_text("before")
    ca = a.snaps.checkpoint("A start")
    cb = b.snaps.checkpoint("B start")
    path.write_text("shared work")
    b.report_changes(cb)
    a.report_changes(ca)
    keep, remove = (a, b) if undo_first else (b, a)
    assert client.request(f"/api/sessions/{remove.dir.name}/delete", {})[0] == 200
    if clean:
        name = remove.dir.name
        assert post(client, "purge", id=name, confirm=name)[0] == 200
    status, data = client.request(f"/api/sessions/{keep.dir.name}/undo", {})
    assert status == 409 and "overlapped" in data["error"]
    assert path.read_text() == "shared work" and keep.snaps.entries()


def test_rewind_around_another_sessions_nonoverlapping_turn_preserves_its_edits(client):
    a, b = [client.hub.controller(create(client)) for _ in range(2)]
    start = a.snaps.checkpoint("A first")
    (a.cwd / "a.txt").write_text("A first")
    a.report_changes(start)
    middle = b.snaps.checkpoint("B middle")
    (a.cwd / "b.txt").write_text("B middle")
    b.report_changes(middle)
    last = a.snaps.checkpoint("A last")
    (a.cwd / "a.txt").write_text("A last")
    a.report_changes(last)
    a.snaps.restore_to(start, require_end=True)
    assert not (a.cwd / "a.txt").exists()
    assert (a.cwd / "b.txt").read_text() == "B middle"


def test_legacy_overlapping_peer_is_still_considered_while_in_trash(client):
    a, b = [client.hub.controller(create(client)) for _ in range(2)]
    ca = a.snaps.checkpoint("A start")
    cb = b.snaps.checkpoint("B start")
    (a.cwd / "shared.txt").write_text("overlap")
    b.report_changes(cb)
    a.report_changes(ca)
    for c in [a, b]:
        entries = c.snaps.entries()
        for item in entries:
            item.pop("start_seq", None)
            item.pop("end_seq", None)
        c.snaps._save(entries)
    (a.snaps.git_dir / "turns.sqlite3").unlink(missing_ok=True)
    assert client.request(f"/api/sessions/{b.dir.name}/delete", {})[0] == 200
    with pytest.raises(SnapshotError, match="overlapped"):
        a.snaps.undo()
    assert (a.cwd / "shared.txt").read_text() == "overlap"


def test_storage_scan_is_explicit_bounded_to_the_profile_and_does_not_change_a_session(client, tmp_path, monkeypatch):
    from freehand import storage_report
    sid = create(client)
    calls = []
    original = storage_report.collect

    def run():
        calls.append(1)
        return original()

    monkeypatch.setattr(storage_report, "collect", run)
    assert get(client, "health")[0] == 200
    assert not calls
    assert get(client, "storage", path=str(tmp_path))[0] == 400
    assert get(client, "storage", sid, write=True)[0] == 400
    before = get(client, "state")[1]
    status, data = get(client, "storage", sid)
    assert calls == [1] and status == 200 and data["sizes"]["sessions"] > 0
    assert sid not in json.dumps(data) and str(tmp_path) not in json.dumps(data)
    assert get(client, "state")[1] == before
    assert not client.request(f"/api/sessions/{sid}")[1]["history"] and not client.hub.busy()


def test_storage_scan_does_not_queue_and_a_failed_scan_can_be_retried(client, monkeypatch):
    from freehand import storage_report
    service = client.hub.workbench
    original = storage_report.collect

    def blocked():
        assert get(client, "storage")[0] == 409
        raise OSError("private-name")

    monkeypatch.setattr(storage_report, "collect", blocked)
    status, body = get(client, "storage")
    assert status == 503 and "private-name" not in json.dumps(body)
    monkeypatch.setattr(storage_report, "collect", original)
    assert service.get("storage", {})["history"]["stores"] == 0
