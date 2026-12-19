"""The quickstart is executable without credentials or an existing profile."""
import os
from pathlib import Path
import subprocess
import sys

from freehand import __version__


def test_quickstart_verifies_two_clients_and_a_later_edit_without_touching_the_users_files(tmp_path):
    root = Path(__file__).resolve().parents[1]
    demo = root / "scripts" / "try_noic.py"
    here = tmp_path / "shipping.py"
    here.write_text("do not edit")
    profile = tmp_path / "private"
    profile.mkdir()
    cfg = profile / "config.json"
    cfg.write_text('{"theme":"light"}')
    env = dict(os.environ, HOME=str(tmp_path), NOIC_HOME=str(profile), PYTHONDONTWRITEBYTECODE="1")
    result = subprocess.run([sys.executable, str(demo)], env=env, cwd=tmp_path, timeout=100,
                            capture_output=True, text=True, encoding="utf-8")
    assert result.returncode == 0, result.stderr
    assert f"NOIC {__version__}" in result.stdout
    assert "2 passed / 1 failed at 100" in result.stdout
    assert "3 passed / 0 failed" in result.stdout
    assert "-    if subtotal > 100:" in result.stdout
    assert "+    if subtotal >= 100:" in result.stdout
    assert "Changed since testing" in result.stdout and "+    return 6" in result.stdout
    assert "2 passed / 1 failed at 99" in result.stdout
    assert "PASS  One session, two clients, three test runs" in result.stdout
    assert here.read_text() == "do not edit"
    assert list(profile.iterdir()) == [cfg] and cfg.read_text() == '{"theme":"light"}'
