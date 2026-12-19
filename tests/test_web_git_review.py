"""Exercise review, delayed previews and stale confirmations against a real temporary repository."""
from __future__ import annotations

import json

import test_workbench as wb
import test_web_e2e as e2e
from test_web_workbench import start
from test_workbench import create, git

chrome_page = e2e.chrome_page
client = wb.client


def changed(client, page, *, pair=False, staged=False):
    sid = create(client)
    root = client.hub.cwd
    git(root, "init", "-b", "main")
    for key, value in (("user.name", "Test"), ("user.email", "test@example.invalid"), ("commit.gpgsign", "false")):
        git(root, "config", key, value)
    names = ["alpha.txt", "beta.txt"] if pair else ["alpha.txt"]
    for name in names:
        (root / name).write_text("before\n")
    git(root, "add", ".")
    git(root, "commit", "-m", "initial")
    for name in names:
        (root / name).write_text("review " + name + "\n")
    if staged:
        git(root, "add", ".")
    start(page, client, sid)
    page.eval("""
        window.originalReview = api;
        window.writeState = '';
        api = async (path, body) => {
          if (path !== '/api/workbench/git' || !body) return originalReview(path, body);
          try {
            const result = await originalReview(path, body);
            window.writeState = 'saved';
            return result;
          } catch (e) {
            window.writeState = e.message;
            throw e;
          }
        };
    """)
    return root


def button(page, name, scope=".workbench"):
    page.eval(f"[...document.querySelectorAll('{scope} button')]"
              f".find(b => b.textContent === {json.dumps(name)}).click()")


def test_old_discard_confirmation_cannot_erase_a_new_edit(client, chrome_page):
    page = chrome_page
    root = changed(client, page)
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("document.querySelector('.git-patch')?.textContent.includes('review alpha')")
    page.eval("document.querySelector('.git-files input').click()")
    button(page, "Discard unstaged…")
    page.wait_for("dialog.open")
    (root / "alpha.txt").write_text("an unexpected change")
    button(page, "Discard", "#dialog")
    page.wait_for("!!window.writeState")
    assert "changed" in page.eval("writeState")
    assert (root / "alpha.txt").read_text() == "an unexpected change"
    assert not page.exceptions


def test_quick_commit_uses_the_checkout_from_before_typing_the_message(client, chrome_page):
    page = chrome_page
    root = changed(client, page)
    page.eval("freehandPanels.refresh({pr:false});")
    page.eval("document.querySelector('.workspace-menu').click()")
    page.wait_for("document.querySelector('.git-action')?.textContent.trim() === 'Commit'")
    page.eval("document.querySelector('.git-action').click()")
    page.wait_for("dialog.open && document.querySelector('#dialog input')?.value === 'Update alpha.txt'")
    git(root, "switch", "-c", "different")
    page.eval("document.querySelector('#dialog form').requestSubmit()")
    page.wait_for("!!window.writeState")
    assert "changed" in page.eval("writeState")
    assert git(root, "log", "-1", "--format=%s").strip() == "initial"
    assert not git(root, "diff", "--cached", "--name-only").strip()
    assert not page.exceptions


def test_a_late_diff_cannot_replace_the_next_selection(client, chrome_page):
    page = chrome_page
    changed(client, page, pair=True)
    page.eval("""
        window.beforeDiff = api;
        api = async (path, body) => {
          const data = await beforeDiff(path, body);
          if (path.includes('git-diff?') && path.includes('alpha.txt')) {
            await new Promise(resolve => {window.resumePreview = resolve;});
          }
          return data;
        };
    """)
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!window.resumePreview")
    page.eval("document.querySelectorAll('.git-files .file-name')[1].click()")
    page.wait_for("document.querySelector('.git-patch')?.textContent.includes('review beta')")
    page.eval("resumePreview(); new Promise(done => requestAnimationFrame(() => done(true)))")
    assert page.eval("document.querySelector('.git-files .on').dataset.path") == "beta.txt"
    assert "review beta" in page.eval("document.querySelector('.git-patch').textContent")
    assert not page.exceptions


def test_staged_only_row_opens_its_staged_diff_first(client, chrome_page):
    page = chrome_page
    changed(client, page, staged=True)
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!document.querySelector('.git-patch')")
    assert "review alpha" in page.eval("document.querySelector('.git-patch').textContent")
    assert not page.exceptions
