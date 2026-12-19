"""Compare the working folder with a test run, without rerunning the command or touching the user's index."""
import json
import os
import subprocess

import pytest

from fakes import FakeResponses, call, say
from freehand import session, snapshots
from repl_driver import wait_until
from test_rewind_preview import conversation
from test_server import project as project_fixture

project = project_fixture

CHECK = "PYTHONDONTWRITEBYTECODE=1 python3 -m unittest -q test_example"
SUITE = """import unittest
from pathlib import Path


class Example(unittest.TestCase):
    def test_amount(self):
        self.assertEqual(Path("amount").read_text(), "8")
"""


def run(client, *commands):
    srv = FakeResponses([[call("bash", i, command=cmd) for i, cmd in enumerate(commands, 1)], [say("Done.")]])
    try:
        session.save_setting("api_base", srv.url)
        c = conversation(client)
        seen = []
        c.listeners.append(seen.append)
        at = f"/api/sessions/{c.dir.name}"
        assert client.request(at + "/message", {"text": "Check the amount"})[0] == 200
        wait_until(lambda: any(ev["type"] == "idle" for ev in seen), what="the test run")
        history = client.request(at)[1]["history"]
        live = [e["items"] for e in seen if e["type"] == "checks"]
        saved = [e["items"] for e in history if e["type"] == "checks"]
        assert live == saved
        assert all("tree" not in json.dumps(event) for event in live)
        assert "check-changes" not in json.dumps(srv.requests)
        return c, at, saved[0] if saved else []
    finally:
        srv.close()


def test_review_against_the_tested_files_even_without_a_turn_diff(project):
    cwd = project.hub.cwd
    subprocess.run(["git", "init", "-q"], cwd=cwd, check=True)
    (cwd / "test_example.py").write_text(SUITE)
    (cwd / "amount").write_text("8")
    (cwd / ".gitignore").write_text("cache/\n")
    subprocess.run(["git", "add", "amount"], cwd=cwd, check=True)
    index = (cwd / ".git/index").read_bytes()
    c, at, runs = run(project, CHECK)
    assert [(r["call"], r["state"]) for r in runs] == [(1, "same")]
    url = f"{at}/check-changes?id={runs[0]['id']}"
    entries = c.snaps.entries()
    assert len(entries) == 1
    head = c.snaps._git("rev-parse", "HEAD")
    private_index = (c.snaps.git_dir / "index").read_bytes()
    (cwd / "cache").mkdir()
    (cwd / "cache/ignored").write_text("cache")
    (cwd / "large").write_bytes(b"x" * (snapshots.MAX_FILE_BYTES + 1))
    status, same = project.request(url)
    assert status == 200 and same["status"] == "same" and not same["files"]
    assert same["checked_at"] > 0
    (cwd / "amount").write_text("6")
    (cwd / "新增.md").write_text("untracked")
    (cwd / "test_example.py").unlink()
    status, changed = project.request(url)
    assert status == 200 and changed["status"] == "different"
    assert sorted((f["status"], f["path"]) for f in changed["files"]) == [
        ("A", "新增.md"), ("D", "test_example.py"), ("M", "amount")]
    assert "-8" in changed["patch"] and "+6" in changed["patch"]
    assert c.snaps.entries() == entries and c.snaps._git("rev-parse", "HEAD") == head
    assert (cwd / ".git/index").read_bytes() == index
    assert (c.snaps.git_dir / "index").read_bytes() == private_index
    assert c.snaps.diff(entries[0]["commit"], entries[0]["end"])["files"] == []
    assert project.request(url, token=False)[0] in (401, 403)
    assert project.request(at + "/check-changes?id=../foo")[0] == 400
    assert project.request(at + "/check-changes?id=" + "0" * 32)[0] == 404
    other = conversation(project)
    assert project.request(url.replace(c.dir.name, other.dir.name))[0] == 404


def test_each_run_is_bound_to_its_own_version_and_later_edits_are_visible(project):
    cwd = project.hub.cwd
    (cwd / "test_example.py").write_text(SUITE)
    (cwd / "amount").write_text("7")
    c, at, runs = run(project, CHECK, "printf 8 > amount", CHECK)
    assert [(r["call"], r["state"]) for r in runs] == [(1, "later"), (3, "same")]
    assert runs[0]["id"] != runs[1]["id"]
    (cwd / "amount").write_text("6")
    for run_info, amount in zip(runs, ("7", "8")):
        status, diff = project.request(f"{at}/check-changes?id={run_info['id']}")
        assert status == 200 and diff["status"] == "different"
        assert f"-{amount}" in diff["patch"] and "+6" in diff["patch"]
    first = c.snaps.entries()[0]
    patch = project.request(f"{at}/changes?commit={first['commit']}&to={first['end']}")[1]["patch"]
    assert "-7" in patch and "+8" in patch and "+6" not in patch


def test_a_test_that_writes_files_never_claims_a_stable_version(project):
    cwd = project.hub.cwd
    (cwd / "test_example.py").write_text(SUITE + '        Path("written").touch()\n')
    (cwd / "amount").write_text("8")
    _, at, runs = run(project, CHECK)
    assert [r["state"] for r in runs] == ["during"]
    (cwd / "written").unlink()
    status, diff = project.request(f"{at}/check-changes?id={runs[0]['id']}")
    assert status == 200 and diff["status"] == "during"


def test_unavailable_snapshot_never_blocks_the_test_or_invents_a_match(project, monkeypatch):
    def broken(self):
        raise snapshots.SnapshotError("not available")

    monkeypatch.setattr(snapshots.Snapshots, "probe_tree", broken)
    cwd = project.hub.cwd
    (cwd / "test_example.py").write_text(SUITE)
    (cwd / "amount").write_text("8")
    _, at, runs = run(project, CHECK)
    assert not runs or runs[0]["state"] == "unknown"
    history = project.request(at)[1]["history"]
    command = next(e for e in history if e["type"] == "tool")
    assert command["ok"] and "Ran 1 test" in command["output"]


@pytest.mark.parametrize("cmd,expected", [
    (CHECK, True), ("uv run --no-sync pytest -q tests", True), ("cargo +stable test --lib", True),
    ("go test ./...", True), ("npm run test:unit", True), ("pnpm test", True), ("node --test", True),
    ("./gradlew test", True), ("npx vitest run", True), ("python -m unittest discover", True),
    ("printf '1 passed in 1s'", False), ("cd demo && pytest", False), ("pytest; touch later", False),
    ("pytest | cat", False), ("cat <<EOF\npytest\nEOF", False), ("echo 'try npm test'", False),
    ("pytest $(touch x)", False), ("pytest -q > out", False), ("pytest --help", False),
])
def test_only_direct_test_commands_get_a_snapshot(cmd, expected):
    from freehand.checks import is_test
    assert is_test(cmd) is expected


def test_user_hook_still_blocks_commands_before_any_file_probe(project, monkeypatch):
    def unexpected(self):
        pytest.fail("A blocked test must not produce a test snapshot.")

    monkeypatch.setattr(snapshots.Snapshots, "probe_tree", unexpected)
    session.save_setting("hooks", {"pre_bash": ["echo 'paused' >&2 && exit 2"]})
    controller, at, runs = run(project, CHECK)
    assert runs == []
    event = next(e for e in controller.buffer if e["type"] == "tool_end")
    assert not event["ok"] and event["status"] == "not run" and "paused" in event["output"]
    history = project.request(at)[1]["history"]
    assert any(e["type"] == "tool" and not e["done"] and not e["ok"] for e in history)


def test_branch_inherits_only_its_test_runs_and_its_own_lookup_survives_an_undo(project):
    cwd = project.hub.cwd
    (cwd / "test_example.py").write_text(SUITE)
    (cwd / "amount").write_text("8")
    c, at, runs = run(project, CHECK)
    status, branch = project.request(at + "/branch", {"n": 0})
    assert status == 200
    check = f"/check-changes?id={runs[0]['id']}"
    assert project.request(at + "/undo", {})[0] == 200
    assert project.request(at + check)[0] == 404
    status, result = project.request(f"/api/sessions/{branch['id']}" + check)
    assert status == 200 and result["status"] == "same"
    assert not c.snaps.entries()


def test_missing_test_tree_does_not_silently_fall_back_to_the_end_of_the_turn(project):
    cwd = project.hub.cwd
    (cwd / "test_example.py").write_text(SUITE)
    (cwd / "amount").write_text("8")
    c, at, runs = run(project, CHECK)
    checks = c.snaps.entries()
    for invalid in ("0" * 40, "HEAD", ""):
        checks[0]["checks"][0]["tree"] = invalid
        c.snaps._save(checks)
        status, error = project.request(f"{at}/check-changes?id={runs[0]['id']}")
        assert status == 409 and "unavailable" in error["error"]


def test_a_probe_preserves_gits_racy_timestamp_check_for_a_same_size_edit(tmp_path):
    folder = tmp_path / "work"
    session_dir = tmp_path / "session"
    folder.mkdir()
    session_dir.mkdir()
    snaps = snapshots.Snapshots(session_dir, folder)
    amount = folder / "amount"
    amount.write_text("7")
    stamp = 1_600_000_000
    os.utime(amount, (stamp, stamp))
    before = snaps.checkpoint("start")
    assert before
    # Simulate a coarse filesystem where two saves and the checkpoint all have the same timestamp.
    snaps._git("config", "core.trustctime", "false")
    index = snaps.git_dir / "index"
    os.utime(index, (stamp, stamp))
    original = index.read_bytes()
    amount.write_text("8")
    os.utime(amount, (stamp, stamp))
    for _ in range(2):
        tree = snaps.probe_tree()
        assert snaps._git("show", tree + ":amount") == "8"
    assert index.read_bytes() == original and index.stat().st_mtime == stamp
    assert snaps._git("show", before + ":amount") == "7"
