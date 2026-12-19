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
