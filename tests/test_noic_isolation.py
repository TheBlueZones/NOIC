"""Only synthetic profiles: no real Freehand configuration or NOIC account is involved."""
import json
import os
from pathlib import Path
import subprocess
import sys

from freehand import __version__, daemon, session, snapshots, ui
from freehand.runtime import auth


def test_legacy_home_and_daemon_are_never_selected(tmp_path, monkeypatch):
    old = tmp_path / '.freehand'
    old.mkdir(mode=0o755)
    (old / 'config.json').write_text('{"theme":"light"}')
    (old / 'web.json').write_text('{"pid":42}')
    (old / 'sessions' / 'legacy').mkdir(parents=True)
    monkeypatch.setenv('HOME', str(tmp_path))
    monkeypatch.setenv('FREEHAND_HOME', str(old))
    monkeypatch.delenv('NOIC_HOME', raising=False)
    home = tmp_path / '.noic'
    assert auth.home() == home
    assert session.settings_path() == home / 'config.json'
    assert daemon.state_path() == home / 'web.json'
    assert session.sessions_dir() == home / 'sessions'
    assert snapshots.store_for(tmp_path).is_relative_to(home)
    assert session.find('legacy') is None
    assert auth.Store().root == home
    assert not (home / 'config.json').exists() and not (home / 'sessions' / 'legacy').exists()
    session.save_setting('theme', 'dark')
    assert json.loads((old / 'config.json').read_text()) == {'theme': 'light'}
    assert (old / 'web.json').read_text() == '{"pid":42}'
    assert home.stat().st_mode & 0o777 == 0o700
    custom = tmp_path / 'custom'
    monkeypatch.setenv('NOIC_HOME', str(custom))
    assert session.sessions_dir() == custom / 'sessions'
    assert daemon.state_path() == custom / 'web.json'
    assert auth.Store().root == custom
    assert not (custom / 'config.json').exists()


def test_self_command_ignores_freehand(monkeypatch, tmp_path):
    monkeypatch.setattr(sys, 'executable', str(tmp_path / 'python'))
    monkeypatch.setenv('PATH', str(tmp_path))
    for command in ('freehand', 'noic'):
        path = tmp_path / command
        path.touch(mode=0o755)
        if command == 'freehand':
            assert session.own_command() != 'freehand'
    assert session.own_command() == 'noic'


def test_cli_ignores_inherited_freehand_profile(tmp_path):
    root = Path(__file__).resolve().parents[1]
    env = dict(os.environ, HOME=str(tmp_path), PYTHONPATH=str(root / 'src'), FREEHAND_HOME=str(tmp_path / 'old'),
               NOIC_HOME=str(tmp_path / 'new'), FREEHAND_SESSION=str(tmp_path / 'legacy-session'))
    help_text = subprocess.check_output([sys.executable, '-m', 'freehand', '--help'], env=env, cwd=tmp_path, text=True)
    assert 'usage: noic ' in help_text and '~/.freehand' not in help_text
    subprocess.run([sys.executable, '-m', 'freehand', 'sessions', '--all'], env=env, cwd=tmp_path, check=True,
                   capture_output=True)
    assert (tmp_path / 'new').exists()
    assert not (tmp_path / 'old').exists() and not (tmp_path / 'legacy-session').exists()


def test_login_points_to_the_matching_noic_gateway_guide():
    assert ui.GATEWAY_DOC == f"https://github.com/TheBlueZones/NOIC/blob/noic-v{__version__}/docs/gateway.md"


def test_desktop_uses_its_own_smoke_flag_and_bundle():
    root = Path(__file__).resolve().parents[1]
    desktop = json.loads((root / "desktop/package.json").read_text())
    assert "NOIC_DESKTOP_SMOKE=1" in desktop["scripts"]["smoke"]
    assert desktop["build"]["appId"] == "app.noic.electron"
    assert desktop["build"]["extraResources"][0]["from"] == "runtime/noic"
    workflow = (root / ".github/workflows/desktop-release.yml").read_text()
    assert desktop["productName"] + ".app" in workflow


def test_nested_profile_is_invisible_to_checkpoints_even_when_its_files_change(tmp_path, monkeypatch):
    profile = tmp_path / "data" / "本机 [1]*"
    monkeypatch.setenv("NOIC_HOME", str(profile))
    draft = profile / "draft"
    sibling = profile.with_name("本机 1")
    sibling.mkdir(parents=True)
    source = sibling / "readme"
    source.write_text("project")
    d = session.create(tmp_path, interactive=False)
    draft.write_text("unsent")
    snaps = snapshots.Snapshots(d, tmp_path)
    start = snaps.checkpoint("read")
    assert start
    names = snaps._git("ls-tree", "-r", "-z", "--name-only", start).split("\0")
    assert names == ["data/本机 1/readme", ""]
    tree = snaps.probe_tree()
    draft.write_text("a newer draft")
    assert snaps.probe_tree() == tree == snaps._git("rev-parse", start + "^{tree}").strip()
    for _ in range(3):
        assert snaps.changes_since(start) == []
    source.write_text("changed")
    change = snaps.diff(start)
    assert [f["path"] for f in change["files"]] == ["data/本机 1/readme"]
    snaps.finish(start, change["to"])
    assert snaps.undo(require_end=True)[1] == [("M", "data/本机 1/readme")]
    assert source.read_text() == "project"
    assert draft.read_text() == "a newer draft"


def test_previously_tracked_profile_is_never_shown_or_restored_from_an_old_snapshot(tmp_path, isolated_home):
    d = session.create(tmp_path, interactive=False)
    original = tmp_path / "file"
    original.write_text("before")
    snaps = snapshots.Snapshots(d, tmp_path)
    start = snaps.checkpoint("earlier client")
    assert start
    draft = isolated_home / "draft"
    draft.write_text("old text")
    original.write_text("after")
    name = draft.relative_to(tmp_path).as_posix()
    # Simulate an old client's private snapshot which also staged data that belonged to the app.
    snaps._git("add", "-f", "--", name, "file")
    snaps._git("commit", "-qm", "older snapshot")
    end = snaps._git("rev-parse", "HEAD").strip()
    snaps.finish(start, end)
    draft.write_text("keep this draft")
    old = snaps.diff(start, end)
    assert [f["path"] for f in old["files"]] == ["file"]
    assert "old text" not in old["patch"] and not snaps.diff(start, end, path=name)["patch"]
    assert not snaps.diff(start, end, paths=[name])["files"]
    assert not snaps._git("ls-tree", "-r", "--name-only", snaps.probe_tree(), "--", name)
    assert not snaps.changes_since(end)
    assert not snaps._git("ls-files", "--", name)
    assert snaps.restore_paths(start, [name]) == []
    assert [f["path"] for f in snaps.preview_restore_to(start)] == ["file"]
    assert snaps.undo(require_end=True, force=True)[1] == [("M", "file")]
    assert draft.read_text() == "keep this draft"
    assert original.read_text() == "before"


def test_profile_link_and_its_resolved_directory_stay_out_of_the_work_tree(tmp_path, monkeypatch):
    target = tmp_path / "data"
    target.mkdir()
    link = tmp_path / "profile"
    link.symlink_to(target, target_is_directory=True)
    monkeypatch.setenv("NOIC_HOME", str(link))
    d = session.create(tmp_path, interactive=False)
    (tmp_path / "file").write_text("real")
    snaps = snapshots.Snapshots(d, tmp_path)
    start = snaps.checkpoint("linked profile")
    assert start and snaps._git("ls-tree", "-r", "--name-only", start).splitlines() == ["file"]


def test_undo_is_disabled_at_the_profile_root_but_works_inside_a_temporary_workspace(isolated_home):
    d = session.create(None, interactive=False)
    root = snapshots.Snapshots(d, isolated_home)
    assert root.disabled and root.checkpoint("profile") is None
    work = Path(json.loads((d / "session.json").read_text())["cwd"])
    file = work / "notes"
    file.write_text("typed")
    snaps = snapshots.Snapshots(d, work)
    assert snaps.checkpoint("edit")
    file.write_text("updated")
    assert snaps.undo()[1] == [("M", "notes")]
    assert file.read_text() == "typed"


def test_relative_profile_is_interpreted_from_the_launch_directory(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    work = tmp_path / "job"
    work.mkdir()
    (work / "project").write_text("kept")
    for profile in ("job/profile", "job/../outside"):
        monkeypatch.setenv("NOIC_HOME", profile)
        d = session.create(work, interactive=False)
        snaps = snapshots.Snapshots(d, work)
        start = snaps.checkpoint("read")
        assert start, snaps.disabled
        assert snaps.git_dir.is_absolute() and not (work / "job").exists()
        assert snaps.changes_since(start) == []
    assert snaps.git_dir.resolve().is_relative_to(tmp_path / "outside")


def test_profile_below_a_link_in_the_project_does_not_disable_undo(tmp_path, monkeypatch):
    outside = tmp_path / "data"
    outside.mkdir()
    work = tmp_path / "project"
    work.mkdir()
    link = work / "link"
    link.symlink_to(outside, target_is_directory=True)
    monkeypatch.setenv("NOIC_HOME", str(link / "profile"))
    d = session.create(work, interactive=False)
    file = work / "notes"
    file.write_text("first")
    snaps = snapshots.Snapshots(d, work)
    start = snaps.checkpoint("read")
    assert start and snaps._git("ls-tree", "-r", "--name-only", start).splitlines() == ["notes"]
    file.write_text("second")
    assert snaps.undo()[1] == [("M", "notes")]
    assert link.is_symlink() and file.read_text() == "first"
