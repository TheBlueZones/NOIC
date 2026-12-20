"""Offline cleanup and diagnostics must stay inside the selected profile."""
from __future__ import annotations

import os
import time

import pytest

from freehand import cli, session


def age(path):
    old = time.time() - 40 * 86400
    os.utime(path, (old, old))


@pytest.mark.parametrize("linked", ["sessions", "sessions/one", "sessions/one/log", "sessions/one/log/outputs",
                                    "snapshots", "snapshots/store", "snapshots/store/workdir"])
def test_cleanup_does_not_cross_a_link_in_the_profile(tmp_path, isolated_home, linked, capsys):
    target = tmp_path / "elsewhere"
    link = isolated_home / linked
    link.parent.mkdir(parents=True)
    marker = linked.endswith("/workdir")
    if not marker:
        target.mkdir()
    else:
        target.write_text(str(tmp_path / "missing") + "\n")
    link.symlink_to(target, target_is_directory=not marker)
    if linked.startswith("sessions"):
        entry = isolated_home / "sessions/one"
        output = entry / "log/outputs/one.log"
        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_text("keep")
        age(entry)
    else:
        entry = isolated_home / "snapshots/store"
        entry.mkdir(parents=True, exist_ok=True)
        output = entry / "workdir"
        if not marker:
            output.write_text(str(tmp_path / "missing") + "\n")
        age(entry)
    for args in (["--dry-run"], []):
        assert cli.main(["gc", *args]) == 0
        assert link.is_symlink() and output.is_file()
        assert "remove" not in capsys.readouterr().out


def test_cleanup_leaves_active_tool_output_and_unrelated_files_intact(isolated_home, capsys):
    active = session.create(None, interactive=True)
    out = active / "log/outputs/large.txt"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("pending")
    other = isolated_home / "web.log.notes"
    other.write_text("retain")
    directory = isolated_home / "web.log.2"
    directory.mkdir()
    with session.edit_lock(active):
        assert cli.main(["gc", "--days", "0"]) == 0
        assert out.exists() and other.exists() and directory.is_dir()
        assert "remove" not in capsys.readouterr().out
    assert cli.main(["gc", "--days", "0"]) == 0
    assert not out.exists() and other.exists() and directory.is_dir()


@pytest.mark.parametrize("invalid", ["nan", "inf", "-1"])
def test_invalid_retention_never_becomes_remove_everything(isolated_home, invalid):
    log = isolated_home / "web.log.1"
    log.parent.mkdir(exist_ok=True)
    log.write_text("keep")
    assert cli.main(["gc", "--days", invalid]) != 0
    assert log.exists()


def test_invalid_and_ambiguous_missing_workdir_markers_are_retained(tmp_path, isolated_home):
    markers = [b"", b"relative\n", b"\xff\n", b"/first\n/second\n", b"/path\0\n", b"/" + b"a" * 16000]
    project = tmp_path / "real folder "
    project.mkdir()
    markers.append(os.fsencode(project) + b"\n")
    root = isolated_home / "snapshots"
    for i, value in enumerate(markers):
        repo = root / f"repo-{i}"
        repo.mkdir(parents=True)
        (repo / "workdir").write_bytes(value)
        age(repo)
    assert cli.main(["gc"]) == 0
    assert len(list(root.iterdir())) == len(markers)


def test_doctor_reports_manual_copies_and_ignores_symbolic_links(tmp_path, isolated_home, capsys, monkeypatch):
    monkeypatch.chdir(tmp_path)
    drafts = isolated_home / "native-drafts"
    drafts.mkdir(parents=True)
    (drafts / ("0" * 64 + ".copy")).write_bytes(b"x" * 400)
    (drafts / ("1" * 64 + ".txt")).write_bytes(b"x" * 100)
    far = tmp_path / "far"
    far.mkdir()
    (far / "unrelated").write_bytes(b"z" * 8192)
    (drafts / ("2" * 64 + ".copy")).symlink_to(far / "unrelated")
    (isolated_home / "snapshots").symlink_to(far, target_is_directory=True)
    (drafts / "subdir").symlink_to(far, target_is_directory=True)
    cli.main(["doctor"])
    out = capsys.readouterr().out
    assert "native-drafts 500 B" in out and "1 text, 1 complete" in out
    assert "8.0 KB" not in out and "unrelated" not in out and "0" * 64 not in out
    assert cli.main(["gc", "--days", "0"]) == 0
    assert len(list(drafts.iterdir())) == 4


def test_cleanup_revalidates_the_selected_tree_after_calculating_size(tmp_path, isolated_home, monkeypatch):
    from freehand import local_storage
    folder = isolated_home / "sessions/old"
    log = folder / "log"
    outside = tmp_path / "unrelated"
    for root in log, outside:
        (root / "outputs").mkdir(parents=True)
        (root / "outputs/data.txt").write_text("keep")
    age(folder)
    measure = local_storage.size

    def swap(path):
        result = measure(path)
        if path == log / "outputs":
            log.rename(folder / "previous")
            log.symlink_to(outside, target_is_directory=True)
        return result

    monkeypatch.setattr(local_storage, "size", swap)
    assert cli.main(["gc"]) == 0
    assert log.is_symlink()
    assert (outside / "outputs/data.txt").exists()
    assert (folder / "previous/outputs/data.txt").exists()


def test_active_snapshots_and_non_regular_locks_are_not_maintained_or_removed(tmp_path, isolated_home):
    fcntl = pytest.importorskip("fcntl")
    root = isolated_home / "snapshots"
    for n in ["occupied", "other"]:
        repo = root / n
        repo.mkdir(parents=True)
        (repo / "workdir").write_text(str(tmp_path / "offline") + "\n")
    (root / "other/freehand.lock").symlink_to(root / "occupied/workdir")
    (root / "occupied/freehand.lock").touch()
    age(root / "occupied")
    age(root / "other")
    with (root / "occupied/freehand.lock").open() as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        assert cli.main(["gc"]) == 0
        assert len(list(root.iterdir())) == 2
    assert cli.main(["gc"]) == 0
    assert list(root.iterdir()) == [root / "other"]


def test_active_snapshot_maintenance_ignores_ambient_git_routing_and_unsafe_stores(tmp_path, monkeypatch):
    import subprocess
    from freehand import snapshots

    project = tmp_path / "project"
    project.mkdir()
    history = tmp_path / "session"
    history.mkdir()
    repo = snapshots.Snapshots(history, project)
    assert repo.checkpoint("start")
    calls = []

    def capture(args, **kwargs):
        assert "GIT_DIR" not in kwargs["env"]
        assert f"--git-dir={repo.git_dir}" in args
        assert f"core.hooksPath={os.devnull}" in args and "gc.autoDetach=false" in args
        calls.append(args)

    monkeypatch.setenv("GIT_DIR", str(tmp_path / "elsewhere"))
    monkeypatch.setattr(subprocess, "run", capture)
    assert cli.main(["gc", "--dry-run"]) == 0
    assert not calls
    assert cli.main(["gc"]) == 0
    assert len(calls) == 1
    (repo.git_dir / "objects/test-link").symlink_to(tmp_path, target_is_directory=True)
    assert cli.main(["gc"]) == 0
    assert len(calls) == 1


def old_store(home, folder):
    repo = home / "snapshots" / "old"
    repo.mkdir(parents=True)
    (repo / "workdir").write_text(str(folder) + "\n")
    age(repo)
    return repo


@pytest.mark.parametrize("why", ["missing-parent", "offline-volume", "dangling-link"])
def test_cleanup_only_treats_a_missing_project_on_an_available_drive_as_deleted(
        tmp_path, isolated_home, capsys, monkeypatch, why):
    from freehand import local_storage

    drive = tmp_path / "Volumes" / "Travel"
    folder = drive / "Notes"
    if why != "missing-parent":
        drive.mkdir(parents=True)
    if why == "offline-volume":
        monkeypatch.setattr(local_storage, "VOLUME_ROOTS", (drive.parent,))
    if why == "dangling-link":
        folder.symlink_to(tmp_path / "not-here", target_is_directory=True)
    repo = old_store(isolated_home, folder)
    assert cli.main(["gc", "--dry-run"]) == 0
    assert "would remove" not in capsys.readouterr().out
    assert cli.main(["gc"]) == 0
    assert (repo / "workdir").is_file()
    if why == "offline-volume":
        monkeypatch.setattr(type(drive), "is_mount", lambda path: path == drive)
        assert cli.main(["gc"]) == 0
        assert not repo.exists()


@pytest.mark.parametrize("change", ["restored", "remounted", "reassigned"])
def test_cleanup_rechecks_a_missing_project_after_measuring_an_old_store(
        tmp_path, isolated_home, monkeypatch, change):
    from freehand import local_storage

    drive = tmp_path / "Travel"
    drive.mkdir()
    folder = drive / "Notes"
    repo = old_store(isolated_home, folder)
    measure = local_storage.size
    changes = []

    def during_measurement(path):
        size = measure(path)
        if path == repo:
            changes.append(change)
            if change == "restored":
                folder.mkdir()
            elif change == "remounted":
                drive.rename(tmp_path / "detached")
                drive.mkdir()
            else:
                (repo / "workdir").write_text(str(drive / "Another") + "\n")
        return size

    monkeypatch.setattr(local_storage, "size", during_measurement)
    assert cli.main(["gc"]) == 0
    assert changes == [change]
    assert (repo / "workdir").is_file()


@pytest.mark.parametrize("change", ["replaced-volume", "unreadable", "same-drive"])
def test_new_snapshot_stores_remember_the_mount_even_outside_standard_locations(tmp_path, isolated_home, change):
    from freehand import snapshots

    drive = tmp_path / "accounts"
    project = drive / "receipts"
    project.mkdir(parents=True)
    session_dir = isolated_home / "sessions" / "one"
    session_dir.mkdir(parents=True)
    store = snapshots.Snapshots(session_dir, project)
    assert store.checkpoint("saved")
    repo = store.git_dir
    if change == "replaced-volume":
        drive.rename(tmp_path / "detached")
        drive.mkdir()
    else:
        project.rmdir()
        if change == "unreadable":
            (repo / "workdir.parent").write_bytes(b"\xff")
    age(repo)
    assert cli.main(["gc"]) == 0
    assert repo.is_dir() == (change != "same-drive")
