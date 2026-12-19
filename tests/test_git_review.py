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


def at_folder(client, folder):
    bench.session.set_trust(folder, True)
    status, made = client.request("/api/sessions", {"cwd": str(folder)})
    assert status == 200, made
    return made["id"]


@pytest.mark.parametrize("child_busy", [True, False])
def test_git_waits_for_a_busy_conversation_in_the_same_checkout(client, child_busy):
    parent, root = initial(client)
    folder = root / "src"
    folder.mkdir()
    child = at_folder(client, folder)
    busy, other = (child, parent) if child_busy else (parent, child)
    (root / "old.txt").write_text("in progress")
    controller = client.hub.controller(busy)
    controller.busy = True
    try:
        status, _ = post(client, "git", other, action="discard", paths=["old.txt"], confirm=True)
        assert status == 409 and (root / "old.txt").read_text() == "in progress"
        assert get(client, "git-diff", other, path="old.txt")[0] == 200
    finally:
        controller.busy = False
    assert post(client, "git", other, action="stage", paths=["old.txt"])[0] == 200


def test_a_separate_checkout_can_be_busy_without_blocking_the_parent(client):
    parent, root = initial(client)
    folder = root / "src"
    folder.mkdir()
    git(folder, "init", "-b", "main")
    controlled = client.hub.controller(at_folder(client, folder))
    (root / "old.txt").write_text("ready")
    controlled.busy = True
    try:
        assert post(client, "git", parent, action="stage", paths=["old.txt"])[0] == 200
        assert git(root, "diff", "--cached", "--name-only") == "old.txt\n"
    finally:
        controlled.busy = False


def test_summary_reports_nested_unicode_paths_and_preserves_literal_arrow_in_names(client):
    sid, root = initial(client)
    folder = root / "航次"
    folder.mkdir()
    (folder / "本周.md").write_text("two\n")
    (root / "old -> copy.md").write_text("one\n")
    view = get(client, "git-summary", sid, pr=0)[1]
    assert view["changes"] == 2
    assert set(view["changed"]) == {"航次/本周.md", "old -> copy.md"}


def test_removing_a_clean_worktree_keeps_conversations_inside_subfolders(client, tmp_path):
    parent, root = initial(client)
    second = tmp_path / "second"
    git(root, "worktree", "add", "-b", "side", str(second))
    (second / "src").mkdir()
    at_folder(client, second / "src")
    status, _ = post(client, "git", parent, action="worktree-remove", path=str(second), confirm=True)
    assert status == 409 and (second / "src").is_dir()


def test_merge_back_waits_for_the_destination_checkout_as_well_as_the_source(client, tmp_path):
    parent, root = initial(client)
    git(root, "config", "user.name", "Test")
    git(root, "config", "user.email", "test@example.invalid")
    second = tmp_path / "work"
    git(root, "worktree", "add", "-b", "side", str(second))
    linked = at_folder(client, second)
    (second / "old.txt").write_text("change from branch")
    git(second, "commit", "-am", "work")
    other = client.hub.controller(parent)
    original = git(root, "rev-parse", "HEAD")
    other.busy = True
    try:
        status, _ = post(client, "git", linked, action="merge-back", confirm=True)
        assert status == 409 and git(root, "rev-parse", "HEAD") == original
    finally:
        other.busy = False
    assert post(client, "git", linked, action="merge-back", confirm=True)[0] == 200
    assert (root / "old.txt").read_text() == "change from branch"


def test_an_unresolved_merge_is_not_aborted_by_merging_back_from_another_worktree(client, tmp_path):
    _, root = initial(client)
    git(root, "config", "user.name", "Test")
    git(root, "config", "user.email", "test@example.invalid")
    second = tmp_path / "side"
    git(root, "worktree", "add", "-b", "side", str(second))
    linked = at_folder(client, second)
    git(second, "commit", "--allow-empty", "-m", "new work")
    git(root, "switch", "-c", "separate")
    git(root, "commit", "--allow-empty", "-m", "empty")
    git(root, "switch", "main")
    git(root, "merge", "--no-commit", "--no-ff", "separate")
    previous = git(root, "rev-parse", "--revs-only", "MERGE_HEAD")
    assert previous
    assert post(client, "git", linked, action="merge-back", confirm=True)[0] == 409
    assert git(root, "rev-parse", "--revs-only", "MERGE_HEAD") == previous


def test_conflict_in_this_merge_back_is_undone_without_disturbing_either_commit(client, tmp_path):
    _, root = initial(client)
    git(root, "config", "user.name", "Test")
    git(root, "config", "user.email", "test@example.invalid")
    second = tmp_path / "second"
    git(root, "worktree", "add", "-b", "side", str(second))
    linked = at_folder(client, second)
    for folder, text in ((root, "main edit"), (second, "side edit")):
        (folder / "old.txt").write_text(text)
        git(folder, "commit", "-am", text)
    status, result = post(client, "git", linked, action="merge-back", confirm=True)
    assert status == 409 and "undone" in result["error"]
    assert not git(root, "rev-parse", "--revs-only", "MERGE_HEAD")
    for folder, text in ((root, "main edit"), (second, "side edit")):
        assert not git(folder, "status", "--porcelain")
        assert (folder / "old.txt").read_text() == text
        assert git(folder, "log", "-1", "--format=%s").strip() == text


def test_background_review_does_not_refresh_the_index_under_an_ide(client):
    sid, root = initial(client)
    path = root / "old.txt"
    # A build has touched a tracked file, but the content has not changed. A normal 'git status'
    # would briefly take index.lock and update the stored stat on an otherwise read-only refresh.
    stamp = path.stat().st_mtime - 5
    os.utime(path, (stamp, stamp))
    index = root / ".git" / "index"
    before = index.read_bytes()
    status, view = get(client, "git", sid, guard=1)
    assert status == 200 and not view["files"]
    assert index.read_bytes() == before


@pytest.mark.parametrize("contents,first,cut", [
    ("开头\r\n\r\n结尾\r\n", "+开头\n+\n+结尾", False),
    ("a" * 399_999 + "\n", "+" + "a" * 399_999, False),
    ("a" * 399_999 + "\n\n", "+" + "a" * 399_999, True),
    ("🗂" * 500_000, "+" + "🗂" * 399_999, True),
    ("line\n" * 400_000, ("+line\n" * 70_000)[:400_000], True),
], ids=["crlf", "limit", "past-limit", "four-bytes", "many-lines"])
def test_untracked_preview_cuts_by_characters_without_dropping_blank_lines(client, contents, first, cut):
    sid, root = initial(client)
    (root / "new.txt").write_bytes(contents.encode())
    status, data = get(client, "git-diff", sid, path="new.txt", untracked=1)
    assert status == 200
    assert data == {"patch": first, "path": "new.txt", "cut": cut}


def test_large_tracked_working_staged_and_committed_previews_report_the_same_limit(client):
    sid, root = initial(client)
    (root / "old.txt").write_bytes(("标题\n" + "行🗂\r\n" * 240_000 + "结尾\n").encode())
    status, working = get(client, "git-diff", sid, path="old.txt")
    assert status == 200 and working["cut"] and len(working["patch"]) == 400_000
    assert "+标题\n+行🗂\n" in working["patch"] and "结尾" not in working["patch"]
    git(root, "add", "old.txt")
    status, staged = get(client, "git-diff", sid, path="old.txt", staged=1)
    assert status == 200 and staged == working
    git(root, "commit", "-m", "large edit")
    status, commit = get(client, "git-commit", sid, commit=git(root, "rev-parse", "HEAD").strip())
    assert status == 200 and commit["cut"] and len(commit["patch"]) == 400_000
    assert "+标题\n+行🗂\n" in commit["patch"] and "结尾" not in commit["patch"]
