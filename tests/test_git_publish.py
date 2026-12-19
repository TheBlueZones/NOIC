"""A Git action publishes exactly the branch reviewed in the workbench. All remotes are local bare repositories."""
from __future__ import annotations

import pytest

import test_gitflow as flow
from test_workbench import create, get, git, post


client = flow.client


def another(root, tmp_path, name="team"):
    target = tmp_path / (name + ".git")
    target.mkdir()
    git(target, "init", "--bare", "-b", "main")
    git(root, "remote", "add", name, str(target))
    return target


@pytest.mark.parametrize("action", ["push", "push-auto", "commit-push"])
def test_matching_branches_and_follow_tags_cannot_expand_the_confirmed_push(client, tmp_path, action):
    root, target = client.hub.cwd, tmp_path / "remote.git"
    flow.repo(root, target)
    sid = create(client)
    git(root, "switch", "-c", "private")
    git(root, "push", "origin", "private")
    original = git(target, "rev-parse", "private")
    git(root, "commit", "--allow-empty", "-m", "work in progress")
    git(root, "switch", "main")
    git(root, "commit", "--allow-empty", "-m", "ready for review")
    git(root, "tag", "-a", "draft-tag", "-m", "not published")
    git(root, "config", "push.default", "matching")
    git(root, "config", "push.followTags", "true")
    if action == "commit-push":
        (root / "file").write_text("release")
    view = get(client, "git", sid, guard=1)[1]
    status, result = post(client, "git", sid, action=action, guard=view["guard"], confirm=True, message="release")
    assert status == 200, result
    assert git(target, "rev-parse", "main") == git(root, "rev-parse", "main")
    assert git(target, "rev-parse", "private") == original
    assert not git(target, "tag").strip()


@pytest.mark.parametrize("action", ["push-auto", "commit-push", "create-pr"])
def test_choose_a_remote_before_any_commit_when_no_upstream_is_configured(client, tmp_path, action, monkeypatch):
    monkeypatch.setattr(flow.gitflow.shutil, "which", lambda _: None)
    root = client.hub.cwd
    flow.repo(root)
    main = another(root, tmp_path, "origin")
    alternate = another(root, tmp_path)
    sid = create(client)
    git(root, "switch", "-c", "feature")
    (root / "new").write_text("private")
    head = git(root, "rev-parse", "HEAD")
    state = get(client, "git-summary", sid, pr="0")[1]
    assert state["quick"]["action"] == "commit"
    view = get(client, "git", sid, guard=1)[1]
    status, result = post(client, "git", sid, guard=view["guard"], action=action, confirm=True, message="keep")
    assert status in (400, 409) and "remote" in result["error"].lower()
    assert head == git(root, "rev-parse", "HEAD")
    assert not git(root, "diff", "--cached", "--name-only")
    assert not git(main, "branch") and not git(alternate, "branch")
    status, result = post(client, "git", sid, action="push", upstream="team", guard=view["guard"], confirm=True)
    assert status == 200, result
    assert git(alternate, "rev-parse", "feature") == head
    assert not git(main, "branch")


def test_custom_push_destination_is_reviewed_and_guarded_separately_from_pull(client, tmp_path):
    root, origin = client.hub.cwd, tmp_path / "remote.git"
    flow.repo(root, origin)
    other = another(root, tmp_path)
    sid = create(client)
    old = git(origin, "rev-parse", "main")
    previous = get(client, "git", sid, guard=1)[1]
    git(root, "config", "branch.main.pushRemote", "team")
    view = get(client, "git", sid, guard=1)[1]
    assert view["upstream"] == "origin/main" and view["push_to"] == "team/main"
    assert view["guard"] != previous["guard"]
    status, _ = post(client, "git", sid, guard=previous["guard"], action="push", confirm=True)
    assert status == 409 and not git(other, "branch")
    (root / "new").write_text("for the fork")
    view = get(client, "git", sid, guard=1)[1]
    status, result = post(client, "git", sid, action="commit-push", guard=view["guard"], confirm=True, message="ok")
    assert status == 200, result
    assert git(other, "rev-parse", "main") == git(root, "rev-parse", "main")
    assert git(origin, "rev-parse", "main") == old
    assert git(root, "rev-parse", "--abbrev-ref", "@{upstream}").strip() == "origin/main"


def test_missing_remote_after_commit_reports_the_saved_commit_and_keeps_it_for_retry(client, tmp_path):
    root, target = client.hub.cwd, tmp_path / "removed.git"
    flow.repo(root, target)
    sid = create(client)
    target.rename(tmp_path / "unavailable")
    (root / "change").write_text("publish this")
    status, failure = post(client, "git", sid, action="commit-push", message="ready", confirm=True)
    assert status == 409
    saved = git(root, "rev-parse", "--short", "HEAD").strip()
    assert "saved locally" in failure["error"] and saved in failure["error"]
    assert failure["revision"] == saved
    assert not git(root, "status", "--porcelain")
    (tmp_path / "unavailable").rename(target)
    status, result = post(client, "git", sid, action="push-auto", confirm=True)
    assert status == 200, result
    assert git(target, "rev-list", "--count", "main").strip() == "2"
    assert git(target, "rev-parse", "--short", "main").strip() == saved


def test_ambiguous_remote_push_urls_are_refused_before_staging_or_committing(client, tmp_path):
    root, origin = client.hub.cwd, tmp_path / "remote.git"
    flow.repo(root, origin)
    other = another(root, tmp_path)
    sid = create(client)
    git(root, "remote", "set-url", "--push", "origin", str(origin))
    git(root, "remote", "set-url", "--add", "--push", "origin", str(other))
    (root / "local").write_text("keep this")
    status, result = post(client, "git", sid, action="commit-push", message="review", confirm=True)
    assert status == 409 and "multiple" in result["error"]
    assert git(root, "rev-parse", "HEAD") == git(origin, "rev-parse", "main")
    assert not git(root, "diff", "--cached", "--name-only")
    assert not git(other, "branch")


def test_pr_failure_distinguishes_an_already_published_branch(client, tmp_path, monkeypatch):
    root, origin = client.hub.cwd, tmp_path / "remote.git"
    flow.repo(root, origin)
    sid = create(client)
    git(root, "switch", "-c", "feature")
    (root / "new").write_text("for review")
    monkeypatch.setattr(flow.gitflow.shutil, "which", lambda _: "offline-gh")

    def failed_pr(cwd, args, timeout):
        assert args[:3] == ["gh", "pr", "create"]
        raise flow.gitflow.WorkbenchError("Could not create the pull request", 409)

    monkeypatch.setattr(flow.gitflow, "run", failed_pr)
    status, result = post(client, "git", sid, action="create-pr", message="work", confirm=True)
    assert status == 409 and result["code"] == "git_pr_pending"
    assert "pushed" in result["error"] and "pull request" in result["error"]
    assert git(root, "rev-parse", "HEAD") == git(origin, "rev-parse", "feature")
    assert not git(root, "status", "--porcelain")


def test_commit_hook_cannot_redirect_the_following_push(client, tmp_path, monkeypatch):
    root, target = client.hub.cwd, tmp_path / "remote.git"
    flow.repo(root, target)
    other = another(root, tmp_path)
    sid = create(client)
    expected = git(target, "rev-parse", "main")
    (root / "change").write_text("local only")
    original = flow.gitflow.commit_all

    def changed(cwd, message):
        commit = original(cwd, message)
        git(cwd, "remote", "set-url", "--push", "origin", str(other))
        return commit

    monkeypatch.setattr(flow.gitflow, "commit_all", changed)
    status, result = post(client, "git", sid, action="commit-push", message="ready", confirm=True)
    assert status == 409 and result["code"] == "git_push_pending"
    assert git(target, "rev-parse", "main") == expected and not git(other, "branch")
    assert git(root, "rev-list", "--count", "HEAD").strip() == "2"
