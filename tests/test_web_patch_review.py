"""What is visible in the diff and where a line comment points have to agree."""
from __future__ import annotations

import json
import re

import pytest

import test_web_git_review as review
from test_workbench import git
from test_web_panels import run

client = review.client
chrome_page = review.chrome_page


def test_diff_does_not_swallow_content_that_looks_like_a_file_header():
    patch = ("diff --git a/sample.txt b/sample.txt\nindex abc..def 100644\n--- a/sample.txt\n+++ b/sample.txt\n"
             "@@ -13,3 +21,3 @@\n--- old title\n+++ new title\n--- heading\n+++ replacement\n unchanged\n"
             "\\ No newline at end of file\n")
    for split in ("true", "false"):
        markup = run(f"diffHtml({json.dumps(patch)}, {split})", "md.js")
        assert all(text in markup for text in ["-- old title", "++ new title", "-- heading", "++ replacement"])
        numbers = [int(i) for i in re.findall(r'data-line="(\d+)"', markup)]
        assert numbers == [13, 21, 14, 22, 23] + ([23] if split == "true" else [])
        assert "No newline at end of file" in markup


def test_renames_and_mode_only_changes_are_notes_instead_of_line_zero():
    patch = ("diff --git a/old.txt b/new.txt\nsimilarity index 100%\nrename from old.txt\nrename to new.txt\n"
             "diff --git a/run b/run\nold mode 100644\nnew mode 100755\n")
    markup = run(f"diffHtml({json.dumps(patch)})", "md.js")
    assert "rename from old.txt" in markup and "rename to new.txt" in markup
    assert "old mode 100644" in markup and "new mode 100755" in markup
    assert "data-line=" not in markup


@pytest.mark.parametrize("content,expected", [
    (b"", "Empty file"),
    (b"test\x00data", "Binary file"),
    ("第一行\n第二行：<script>text()</script>\n".encode(), "第二行：<script>text()</script>"),
])
def test_untracked_preview_is_never_an_empty_panel(client, chrome_page, content, expected):
    page = chrome_page
    root = review.changed(client, page)
    path = "示例 50%.txt"
    (root / path).write_bytes(content)
    (root / "alpha.txt").write_text("before\n")
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!document.querySelector('.git-patch')")
    assert expected in page.eval("document.querySelector('.git-patch').textContent")
    assert not page.eval("!!document.querySelector('.git-patch script')")
    if expected.startswith("第"):
        assert page.eval("document.querySelector('.git-patch .d-file').dataset.path") == path
        assert page.eval("[...document.querySelectorAll('.git-patch .d-num')].map(n => n.dataset.line)") == ["1", "2"]
    assert not page.exceptions


def test_quoted_renamed_path_and_the_old_name_are_readable_in_chinese(client, chrome_page):
    page = chrome_page
    root = review.changed(client, page)
    (root / "alpha.txt").write_text("before\n")
    name = "记录 “第2期” 50%.txt"
    git(root, "mv", "alpha.txt", name)
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!document.querySelector('.git-patch .d-file')")
    assert page.eval("document.querySelector('.git-patch .d-file').dataset.path") == name
    assert "rename from alpha.txt" in page.eval("document.querySelector('.git-patch').textContent")
    assert not page.eval("!!document.querySelector('.git-patch .d-num')")
    assert not page.exceptions


def test_snapshot_path_decodes_git_quoting_without_treating_percent_as_an_escape():
    name = '50%2F "text" 新.txt'
    encoded = r'50%2F \"text\" \346\226\260.txt'
    patch = (f'diff --git "a/{encoded}" "b/{encoded}"\n--- "a/{encoded}"\n+++ "b/{encoded}"\n'
             '@@ -1 +1 @@\n-one\n+two\n')
    assert run(f"diffFiles({json.dumps(patch)})[0].path", "md.js") == name


def test_a_line_number_in_git_review_adds_only_that_line_to_the_current_draft(client, chrome_page):
    page = chrome_page
    review.changed(client, page)
    sid = page.eval("view.session")
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!document.querySelector('.git-patch .d-add .d-num')")
    page.eval("document.querySelector('.git-patch .d-add .d-num').click()")
    assert page.eval("dialog.open")
    page.eval("dialog.querySelector('input').value = '保留这项改动'; "
              "dialog.querySelector('form').requestSubmit()")
    page.wait_for("input.value.includes('保留这项改动')")
    draft = page.eval("input.value")
    assert "alpha.txt:1" in draft and "review alpha" in draft and "before" not in draft
    assert client.hub.controller(sid).agent.meta["model_calls"] == 0
    assert not page.exceptions
