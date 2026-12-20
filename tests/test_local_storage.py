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
