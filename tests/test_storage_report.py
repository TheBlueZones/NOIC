"""Read-only, opt-in history checks. Fixtures contain only synthetic project data."""
from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess

import pytest

from freehand import cli, snapshots


def sample(tmp_path, monkeypatch, *, historical, legacy=False):
    root = tmp_path / "private-project"
    home = root / "personal[1]"
    home.mkdir(parents=True)
    old = tmp_path / "earlier" if historical else home
    history = old / "sessions/private-conversation"
    history.mkdir(parents=True)
    monkeypatch.setenv("NOIC_HOME", str(old))
    work = snapshots.Snapshots(history, root)
    if historical:
        # The private store used to be outside the project. This ordinary file predates moving the profile here.
        (home / "old-sample").write_text("inert marker")
    (root / "outside.txt").write_text("hello")
    assert work.checkpoint("initial")
    if historical:
        (home / "old-sample").unlink()
        home.rmdir()
        old.rename(home)
        history = home / "sessions/private-conversation"
        monkeypatch.setenv("NOIC_HOME", str(home))
    work = snapshots.Snapshots(history, root)
    assert work.checkpoint("after the fix")
    if legacy:
        work.git_dir.rename(history / "snapshots.git")
        work = snapshots.Snapshots(history, root)
    return work


def state(root):
    return {path.relative_to(root): (path.stat().st_size, path.stat().st_mtime_ns) for path in root.rglob("*")}


@pytest.mark.parametrize("historical", [False, True])
@pytest.mark.parametrize("legacy", [False, True])
def test_history_check_is_read_only_and_finds_removed_profile_paths(tmp_path, monkeypatch, historical, legacy):
    from freehand import storage_report

    sample(tmp_path, monkeypatch, historical=historical, legacy=legacy)
    before = state(tmp_path)
    report = storage_report.collect()
    assert report["history"] == {"stores": 1, "nested": 1, "found": int(historical), "unknown": 0, "busy": 0}
    assert not report["partial"]
    assert report["sizes"]["sessions"] > 0
    for name in ("private-project", "private-conversation", "old-sample", "personal[1]", "inert marker"):
        assert name not in json.dumps(report)
    assert state(tmp_path) == before


def test_snapshot_scan_cannot_follow_links_include_unknown_directories_or_start_a_model(tmp_path, monkeypatch):
    from freehand import storage_report

    work = sample(tmp_path, monkeypatch, historical=False)
    home = Path(os.environ["NOIC_HOME"])
    outside = tmp_path / "unrelated"
    outside.mkdir()
    (outside / "x").write_text("irrelevant")
    (home / "trace").symlink_to(outside, target_is_directory=True)
    (home / "snapshots" / "linked").symlink_to(outside, target_is_directory=True)
    (work.git_dir / "objects/linked").symlink_to(outside, target_is_directory=True)
    (home / "snapshots/unknown").mkdir()
    (home / "unrelated").write_bytes(b"z" * 1024)
    (home / "native-drafts").mkdir()
    (home / "native-drafts" / ("0" * 64 + ".copy")).write_bytes(b"12345")
    (home / "native-drafts" / ("1" * 64 + ".txt")).write_bytes(b"a")

    def forbidden(*args, **kwargs):
        raise AssertionError("must not try git for an unsafe or unidentified store")

    monkeypatch.setattr(subprocess, "run", forbidden)
    report = storage_report.collect()
    assert report["partial"]
    assert report["history"]["unknown"] >= 2 and report["history"]["found"] == 0
    assert report["drafts"] == {"text": 1, "complete": 1}
    assert report["sizes"]["native-drafts"] == 6
    assert not report["sizes"]["trace"] and "unrelated" not in report["sizes"]


def test_doctor_checks_profile_history_only_by_request(tmp_path, monkeypatch, capsys):
    sample(tmp_path, monkeypatch, historical=True)
    monkeypatch.chdir(tmp_path)
    cli.main(["doctor"])
    assert "snapshot history" not in capsys.readouterr().out
    cli.main(["doctor", "--snapshots"])
    captured = capsys.readouterr()
    assert "snapshot history" in captured.out and "1 with profile paths" in captured.out
    for name in ("old-sample", "private-project", "private-conversation", "inert marker"):
        assert name not in captured.out + captured.err


def test_unavailable_busy_and_truncated_histories_are_not_reported_as_clean(tmp_path, monkeypatch):
    fcntl = pytest.importorskip("fcntl")
    from freehand import storage_report

    work = sample(tmp_path, monkeypatch, historical=True)
    with (work.git_dir / "freehand.lock").open() as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        report = storage_report.collect()
        assert report["history"]["busy"] == 1 and not report["history"]["found"]

    def timed_out(command, **kwargs):
        assert command[0] == "git" and "rev-list" in command
        assert kwargs["timeout"] <= 3 and kwargs["env"]["GIT_ALLOW_PROTOCOL"] == ""
        raise subprocess.TimeoutExpired(command, 3)

    monkeypatch.setattr(subprocess, "run", timed_out)
    report = storage_report.collect()
    assert report["history"]["unknown"] == 1 and not report["history"]["found"]
    assert storage_report.collect(limit=2)["partial"]


def test_scanning_workspaces_counts_regular_files_once_and_reports_the_entry_budget(isolated_home):
    root = isolated_home / "workspaces/demo"
    root.mkdir(parents=True)
    for i in range(70):
        (root / f"unit{i}.txt").write_bytes(b"abc")
    (root / "link").symlink_to(root, target_is_directory=True)
    (root / "also").symlink_to(root / "unit3.txt")
    from freehand import storage_report
    entire = storage_report.collect()
    assert not entire["partial"] and entire["sizes"]["workspaces"] == 210
    cut = storage_report.collect(limit=24)
    assert cut["partial"] and 0 < cut["sizes"]["workspaces"] < 210
    assert storage_report.collect(seconds=0)["partial"]
