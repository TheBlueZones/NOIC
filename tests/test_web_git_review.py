"""Exercise review, delayed previews and stale confirmations against a real temporary repository."""
from __future__ import annotations

import json
import subprocess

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


def filter_by(page, query):
    page.eval(f"""(() => {{
        const search = document.querySelector('.git-filter input[type=search]');
        search.value = {json.dumps(query)};
        search.dispatchEvent(new Event('input'));
    }})()""")


def test_large_review_filters_before_paging_and_keeps_only_visible_selections(client, chrome_page):
    page = chrome_page
    root = changed(client, page)
    folder = root / "reports"
    folder.mkdir()
    for i in range(1200):
        (folder / f"日报-{i:04}.txt").write_text(f"Test report {i}\n")
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("document.querySelector('.git-patch')?.textContent.includes('review alpha')")
    assert 5 < page.eval("document.querySelectorAll('.git-files .wb-row').length") <= 100
    page.eval("document.querySelector('.git-files input').click()")
    assert not page.eval("document.querySelector('.git-selection').hidden")
    button(page, "Next", ".git-pager")
    assert not page.eval("document.querySelector('.git-files').textContent.includes('alpha.txt')")
    filter_by(page, "REPORTS/日报-119")
    assert page.eval("document.querySelector('.git-selection').hidden")
    assert page.eval("document.querySelectorAll('.git-files .wb-row').length") == 10
    assert not page.eval("document.querySelector('.git-patch')?.textContent.includes('review alpha')")
    button(page, "Select all matches", ".git-filter")
    assert page.eval("document.querySelectorAll('.git-files input:checked').length") == 10
    assert page.eval("document.querySelector('.git-selection .danger').disabled")
    for width in [320, 390, 1240]:
        page.set_viewport(width, 750)
        assert page.eval("""['.git-content','.git-files','.git-filter','.git-selection'].every(s => {
          const node = document.querySelector(s);
          return node.clientWidth > 0 && node.scrollWidth <= node.clientWidth + 1;
        })""")
    button(page, "Stage selected")
    page.wait_for("window.writeState === 'saved'")
    page.wait_for("document.querySelectorAll('.git-files input[type=checkbox]:not(:checked)').length===10")
    assert page.eval("document.querySelector('.git-filter input').value") == "REPORTS/日报-119"
    assert len(git(root, "diff", "--cached", "--name-only").splitlines()) == 10
    assert git(root, "diff", "--name-only").strip() == "alpha.txt"
    assert not page.exceptions


def test_rename_review_understands_both_names_and_separates_eligible_actions(client, chrome_page):
    page = chrome_page
    root = changed(client, page, pair=True)
    (root / "alpha.txt").write_text("before\n")
    git(root, "mv", "alpha.txt", "改名.txt")
    (root / "untracked").write_text("new")
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!document.querySelector('.git-files')")
    assert "alpha.txt" in page.eval("document.querySelector('.git-files').textContent")
    page.set_viewport(320, 620)
    assert page.eval("""(() => {
        const bar = document.querySelector('.workbench .wb-tabs');
        const line = [...document.querySelectorAll('.git-files .wb-row')].find(r => r.dataset.path === '改名.txt');
        const path = line.querySelector('.git-path'), tag = line.querySelector('button:last-child');
        return bar.scrollWidth <= bar.clientWidth + 1 && path.clientWidth > tag.clientWidth;
    })()""")
    filter_by(page, "ALPHA")
    assert page.eval("document.querySelector('.git-files .file-name').textContent.includes('改名.txt')")
    page.eval("document.querySelector('.git-files input').click()")
    assert page.eval("document.querySelector('.git-selection button').disabled")
    assert page.eval("document.querySelector('.git-selection .danger').disabled")
    filter_by(page, "")
    button(page, "Select all matches", ".git-filter")
    button(page, "Discard unstaged…")
    page.wait_for("dialog.open")
    review = page.eval("document.querySelector('#dialog').textContent")
    assert "beta.txt" in review
    assert not any(name in review for name in ["alpha.txt", "改名.txt", "untracked"])
    button(page, "Discard", "#dialog")
    page.wait_for("window.writeState === 'saved'")
    assert (root / "beta.txt").read_text() == "before\n"
    assert (root / "untracked").read_text() == "new"
    assert (root / "改名.txt").read_text() == "before\n"
    assert not page.exceptions


def test_large_branch_list_includes_a_filter_and_no_actions_on_the_current_branch(client, chrome_page):
    page = chrome_page
    root = changed(client, page)
    commit = git(root, "rev-parse", "HEAD").strip()
    updates = "".join(f"create refs/heads/topic/交接-{i:03} {commit}\n" for i in range(301))
    subprocess.run(["git", "update-ref", "--stdin"], input=updates, text=True, check=True, cwd=root)
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!document.querySelector('.git-files')")
    button(page, "Branches")
    assert 1 < page.eval("document.querySelectorAll('.git-content code').length") <= 100
    filter_by(page, "main")
    assert page.eval("document.querySelector('.git-content code').textContent") == "main"
    assert not page.eval("!!document.querySelector('.git-content code').parentElement.querySelector('button')")
    filter_by(page, "TOPIC/交接-300")
    assert page.eval("document.querySelector('.git-content code').textContent") == "topic/交接-300"
    button(page, "Delete…")
    page.wait_for("dialog.open")
    assert "topic/交接-300" in page.eval("document.querySelector('#dialog').textContent")
    button(page, "Cancel", "#dialog")
    assert not page.exceptions


def test_mobile_discard_reviews_the_whole_filter_without_hiding_the_cancel_button(client, chrome_page):
    page = chrome_page
    root = changed(client, page)
    names = [f"sheet-{i:03}.csv" for i in range(96)]
    for name in names:
        (root / name).write_text("before\n")
    git(root, "add", "--", *names)
    git(root, "commit", "-m", "source data")
    for name in names:
        (root / name).write_text("after\n")
    page.set_viewport(320, 620)
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!document.querySelector('.git-files')")
    filter_by(page, "sheet")
    button(page, "Select all matches", ".git-filter")
    button(page, "Discard unstaged…")
    page.wait_for("dialog.open")
    assert page.eval("""(() => {
        const bounds = dialog.getBoundingClientRect();
        const cancel = dialog.querySelector('button').getBoundingClientRect();
        const title = dialog.querySelector('h2').getBoundingClientRect();
        return title.top >= bounds.top && cancel.top >= bounds.top && cancel.bottom <= bounds.bottom;
    })()""")
    review = page.eval("dialog.textContent")
    assert all(name in review for name in names) and "alpha.txt" not in review
    button(page, "Cancel", "#dialog")
    assert all((root / name).read_text() == "after\n" for name in names)
    assert not page.exceptions


def test_staged_submit_requires_a_message_and_shows_what_is_in_scope(client, chrome_page):
    page = chrome_page
    root = changed(client, page, staged=True)
    (root / "new-file.txt").write_text("keep out")
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!document.querySelector('.git-files')")
    commit = "document.querySelector('.git-content > .btn')"
    assert page.eval(f"{commit}.disabled")
    page.eval("""(() => {
        const msg = document.querySelector('.git-content .wb-field input');
        msg.value = 'Verify scope before commit';
        msg.dispatchEvent(new Event('input'));
    })()""")
    assert not page.eval(f"{commit}.disabled")
    button(page, "Commit staged")
    page.wait_for("dialog.open")
    actual = page.eval("dialog.textContent")
    assert all(item in actual for item in ["main", "alpha.txt", "Verify scope before commit"])
    assert "new-file.txt" not in actual
    button(page, "Cancel", "#dialog")
    assert not page.exceptions


def test_clean_git_review_has_one_unambiguous_empty_state(client, chrome_page):
    page = chrome_page
    root = changed(client, page)
    (root / "alpha.txt").write_text("before\n")
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("document.querySelector('.git-content')?.textContent.includes('Working tree clean')")
    assert "No matches" not in page.eval("document.querySelector('.git-content').textContent")
    assert not page.exceptions


def test_header_and_review_show_a_fork_push_target_even_when_pulling_from_origin(client, chrome_page, tmp_path):
    page = chrome_page
    root = client.hub.cwd
    git(root, "init", "-b", "main")
    git(root, "commit", "--allow-empty", "-m", "start")
    for name in ("origin", "team"):
        directory = tmp_path / name
        directory.mkdir()
        git(directory, "init", "--bare", "-b", "main")
        git(root, "remote", "add", name, str(directory))
    git(root, "push", "-u", "origin", "main")
    git(root, "config", "branch.main.pushRemote", "team")
    (root / "to-publish").write_text("test\n")
    start(page, client, create(client))
    page.eval("freehandPanels.refresh({pr:false})")
    page.eval("document.querySelector('.workspace-menu').click()")
    page.wait_for("!!document.querySelector('.git-action')")
    assert "team/main" in page.eval("document.querySelector('.git-action').title")
    page.eval("document.querySelector('.git-action').click()")
    page.wait_for("dialog.open && !!dialog.querySelector('form')")
    page.eval("dialog.querySelector('form').requestSubmit()")
    page.wait_for("dialog.open && dialog.textContent.includes('Commit and push?')")
    assert "team/main" in page.eval("dialog.textContent")
    button(page, "Cancel", "#dialog")
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!document.querySelector('.git-options')")
    page.eval("document.querySelector('.git-options').click()")
    button(page, "Push", ".pop")
    page.wait_for("dialog.open")
    assert "team/main" in page.eval("dialog.textContent")
    button(page, "Cancel", "#dialog")
    assert not git(tmp_path / "team", "branch")
    assert not page.exceptions


def test_push_failure_offers_push_after_a_local_commit_instead_of_committing_again(client, chrome_page, tmp_path):
    import test_gitflow as flow

    page = chrome_page
    root, target = client.hub.cwd, tmp_path / "remote.git"
    flow.repo(root, target)
    (root / "new").write_text("keep me")
    target.rename(tmp_path / "offline")
    start(page, client, create(client))
    page.eval("freehandPanels.refresh({pr:false})")
    page.eval("document.querySelector('.workspace-menu').click()")
    page.wait_for("document.querySelector('.git-action')?.textContent.trim()==='Commit & push'")
    page.eval("document.querySelector('.git-action').click()")
    page.wait_for("dialog.open && !!dialog.querySelector('form')")
    page.eval("dialog.querySelector('form').requestSubmit()")
    page.wait_for("dialog.open && dialog.textContent.includes('Commit and push?')")
    button(page, "Commit & push", "#dialog")
    page.wait_for("document.querySelector('#notice')?.textContent.includes('saved locally')")
    assert git(root, "rev-list", "--count", "HEAD").strip() == "2"
    page.eval("document.querySelector('.workspace-menu').click()")
    page.wait_for("document.querySelector('.git-action')?.textContent.trim()==='Push'")
    assert not page.exceptions
