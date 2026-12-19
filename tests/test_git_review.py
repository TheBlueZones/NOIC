"""Git actions must affect exactly the entries the person reviewed, including renames and links."""
from __future__ import annotations

import os

import pytest

import test_workbench as bench
from test_workbench import create, get, git, post

client = bench.client


def initial(client):
    sid = create(client)
    root = client.hub.cwd
    git(root, "init", "-b", "main")
    (root / "old.txt").write_text("a\nb\nc\nd\ne\n")
    (root / "elsewhere.txt").write_text("kept\n")
    git(root, "add", ".")
    git(root, "commit", "-m", "initial")
    return sid, root


def test_unstage_both_sides_of_a_rename_and_preserve_other_staged_files(client):
    sid, root = initial(client)
    git(root, "mv", "old.txt", "new [1].txt")
    (root / "elsewhere.txt").write_text("independent change\n")
    git(root, "add", "elsewhere.txt")
    _, view = get(client, "git", sid, guard=1)
    rename = next(f for f in view["files"] if f["index"] == "R")
    assert rename["from"] == "old.txt"
    status, result = post(client, "git", sid, action="unstage", paths=[rename["path"]], guard=view["guard"])
    assert status == 200, result
    assert git(root, "diff", "--cached", "--name-status") == "M\telsewhere.txt\n"
    assert git(root, "diff", "--name-status") == "D\told.txt\n"
    assert (root / "new [1].txt").read_text() == "a\nb\nc\nd\ne\n"


def test_staged_rename_preview_is_the_rename_not_a_whole_new_file(client):
    sid, root = initial(client)
    git(root, "mv", "old.txt", "new.txt")
    (root / "new.txt").write_text("a\nb\nc\nd\nchanged\n")
    git(root, "add", "new.txt")
    (root / "new.txt").write_text("new unstaged text\n")
    status, staged = get(client, "git-diff", sid, path="new.txt", staged=1)
    assert status == 200 and "rename from old.txt" in staged["patch"] and "rename to new.txt" in staged["patch"]
    assert "+changed" in staged["patch"] and "unstaged text" not in staged["patch"]
    status, working = get(client, "git-diff", sid, path="new.txt", staged=0)
    assert status == 200 and "+new unstaged text" in working["patch"] and "rename from" not in working["patch"]


def test_discard_rechecks_a_same_length_edit_even_when_an_editor_kept_the_timestamp(client):
    sid, root = initial(client)
    file = root / "old.txt"
    file.write_text("edit 1")
    stamp = file.stat()
    status, view = get(client, "git", sid, guard=1)
    assert status == 200
    file.write_text("edit 2")
    os.utime(file, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
    status, _ = post(client, "git", sid, action="discard", confirm=True, paths=[file.name], guard=view["guard"])
    assert status == 409
    assert file.read_text() == "edit 2"


def test_git_diff_compares_a_link_itself_instead_of_showing_the_target_contents(client):
    sid, root = initial(client)
    link = root / "alias"
    try:
        link.symlink_to("old.txt")
    except OSError:
        pytest.skip("symlinks unavailable")
    git(root, "add", "alias")
    git(root, "commit", "-m", "link")
    (root / "elsewhere.txt").write_text("target text never selected")
    link.unlink()
    link.symlink_to("elsewhere.txt")
    status, diff = get(client, "git-diff", sid, path="alias", staged=0)
    assert status == 200 and diff["path"] == "alias"
    assert "+elsewhere.txt" in diff["patch"] and "target text never selected" not in diff["patch"]
    other = root / "untracked"
    other.symlink_to("elsewhere.txt")
    status, diff = get(client, "git-diff", sid, path="untracked", untracked=1)
    assert status == 200 and "+elsewhere.txt" in diff["patch"]
    assert "target text never selected" not in diff["patch"]


def test_git_status_on_a_new_orphan_branch_does_not_read_the_previous_history(client):
    sid, root = initial(client)
    git(root, "switch", "--orphan", "empty")
    (root / "fresh.txt").write_text("start")
    status, view = get(client, "git", sid, guard=1)
    assert status == 200 and view["branch"] == "empty" and view["log"] == ""
    assert [f["path"] for f in view["files"]] == ["fresh.txt"]


def test_never_follow_path_aliases_or_stage_an_entire_repository_as_one_file(client):
    sid, root = initial(client)
    folder = root / "inside"
    folder.mkdir()
    (folder / "test.txt").write_text("do not stage")
    try:
        (root / "alias").symlink_to("inside", target_is_directory=True)
    except OSError:
        pytest.skip("symlinks unavailable")
    for name in ("alias/test.txt", "inside/../old.txt", ".", "", ".git/config"):
        assert post(client, "git", sid, action="stage", paths=[name])[0] in (400, 403), name
    assert get(client, "git-diff", sid, path="alias/test.txt", untracked=1)[0] == 403
    assert get(client, "git-diff", sid, path=".git/config", untracked=1)[0] == 403
    assert not git(root, "diff", "--cached", "--name-only")


def test_untracked_binary_and_empty_files_are_not_empty_text_diffs(client):
    sid, root = initial(client)
    for path, contents in (("binary.bin", b"start\x00end"), ("empty.txt", b"")):
        (root / path).write_bytes(contents)
        status, data = get(client, "git-diff", sid, path=path, untracked=1)
        assert status == 200
        assert ("Binary" if contents else "Empty") in data["patch"]
        assert "\x00" not in data["patch"]


def test_unstage_failure_never_falls_through_to_removing_a_tracked_file(client, monkeypatch):
    sid, root = initial(client)
    (root / "old.txt").write_text("saved changes")
    git(root, "add", "old.txt")
    original = bench.workbench.git

    def interrupted(path, *args, **options):
        if args[0] == "restore":
            raise bench.workbench.WorkbenchError("File was busy", 409)
        return original(path, *args, **options)

    monkeypatch.setattr(bench.workbench, "git", interrupted)
    status, _ = post(client, "git", sid, action="unstage", paths=["old.txt"])
    assert status == 409
    assert git(root, "diff", "--cached", "--name-status") == "M\told.txt\n"


def test_stage_and_restore_a_symlink_only_operate_on_the_selected_git_entry(client):
    sid, root = initial(client)
    link = root / "shortcut"
    try:
        link.symlink_to("old.txt")
    except OSError:
        pytest.skip("symlinks unavailable")
    (root / "old.txt").write_text("new work")
    result = post(client, "git", sid, action="stage", paths=["shortcut"])
    assert result[0] == 200, result
    assert git(root, "diff", "--cached", "--name-status") == "A\tshortcut\n"
    link.unlink()
    link.symlink_to("elsewhere.txt")
    status, view = get(client, "git", sid, guard=1)
    assert status == 200
    result = post(client, "git", sid, action="discard", confirm=True, paths=["shortcut"], guard=view["guard"])
    assert result[0] == 200, result
    assert link.is_symlink() and link.readlink().name == "old.txt"
    assert (root / "old.txt").read_text() == "new work"
