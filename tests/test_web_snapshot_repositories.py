"""Real browser protection messages, with no model requests or mocked restore responses."""
import json

import pytest

from browser_ui import click, review_screenshots
from test_server import project as project_fixture
from test_snapshot_repositories import contents
from test_snapshot_repository_api import nested_turn
from test_web_workbench import start
import test_web_e2e as e2e

project = project_fixture
chrome_page = e2e.chrome_page


def open_changes(page):
    page.eval("void showChanges()")
    page.wait_for("Boolean(document.querySelector('.undo-these'))")


def set_language(page, language):
    page.eval(f"freehandLanguage({json.dumps(language)})")


@pytest.mark.parametrize("language", ["en", "zh"])
def test_undo_explains_the_block_and_individual_files_can_still_be_restored(project, chrome_page, language):
    c, page = nested_turn(project), chrome_page
    before, entries = contents(c.cwd), c.snaps.entries()
    start(page, project, c.dir.name)
    page.wait_for("view.stream?.readyState === EventSource.OPEN && sessionReady === null")
    set_language(page, language)
    open_changes(page)
    click(page, ".undo-these")
    page.wait_for("dialog.open && Boolean(dialog.querySelector('.row button:last-child'))")
    click(page, "#dialog .row button:last-child")
    words = "checkpoints were kept" if language == "en" else "检查点已保留"
    page.wait_for(f"!dialog.open && document.querySelector('#notice').textContent.includes({json.dumps(words)})")
    assert "tools/helper" in page.eval("document.querySelector('#notice').textContent")
    assert contents(c.cwd) == before and c.snaps.entries() == entries
    review_screenshots(page, f"nested-repo-undo-blocked-{language}")
    # The suggested escape hatch uses the actual per-file control, not a bypass of the backend check.
    click(page, "#notice .close")
    click(page, '.d-file[data-path="homepage.html"] .d-tools .danger')
    page.wait_for("dialog.open && Boolean(dialog.querySelector('.row button:last-child'))")
    click(page, "#dialog .row button:last-child")
    page.wait_for("!dialog.open && diffData.data.files.length === 1 && "
                  "diffData.data.files[0].path === 'tools/helper'")
    assert (c.cwd / "homepage.html").read_text() == "<h1>Original homepage</h1>\n"
    assert contents(c.cwd / "tools") == {p.removeprefix("tools/"): v for p, v in before.items()
                                       if p.startswith("tools/")}
    assert c.snaps.entries() == entries and c.agent.meta["model_calls"] == 0
    assert not page.exceptions
    review_screenshots(page, f"nested-repo-ordinary-file-restored-{language}")


@pytest.mark.parametrize("language", ["en", "zh"])
def test_rewind_preview_explains_why_only_the_conversation_can_go_back(project, chrome_page, language):
    c, page = nested_turn(project), chrome_page
    before, entries = contents(c.cwd), c.snaps.entries()
    start(page, project, c.dir.name)
    page.wait_for("view.stream?.readyState === EventSource.OPEN && sessionReady === null && "
                  "Boolean(document.querySelector('.you .back'))")
    set_language(page, language)
    page.eval("document.querySelector('.you .back').focus()")
    click(page, ".you .back")
    words = "checkpoints were kept" if language == "en" else "检查点已保留"
    page.wait_for(f"dialog.querySelector('.rewind-status')?.textContent.includes({json.dumps(words)})")
    assert page.eval("dialog.querySelector('[name=revert-files]').disabled && "
                     "!dialog.querySelector('[name=revert-files]').checked && "
                     "!dialog.querySelector('.rewind-confirm').disabled")
    assert "tools/helper" in page.eval("dialog.textContent")
    assert contents(c.cwd) == before and c.snaps.entries() == entries
    review_screenshots(page, f"nested-repo-rewind-blocked-{language}")
    click(page, ".rewind-confirm")
    page.wait_for("!dialog.open && input.value.includes('Update the homepage')")
    assert contents(c.cwd) == before and c.snaps.entries() == entries
    assert not c.messages() and not page.exceptions and c.agent.meta["model_calls"] == 0


@pytest.mark.parametrize("risk,warning", [
    ("directory", "未选中的文件"),
    ("overlap", "工作时段重叠"),
    ("missing", "快照索引不可用"),
])
def test_file_recovery_explains_unreviewed_edits_in_chinese(project, chrome_page, risk, warning):
    from test_rewind_preview import conversation, message
    c, page = conversation(project), chrome_page
    file = c.cwd / "review.txt"
    file.write_text("before")
    start_turn = message(c, "修改说明")
    if risk == "overlap":
        peer = conversation(project)
        other = peer.snaps.checkpoint("修改同一个文件")
        file.write_text("both")
        peer.report_changes(other)
        project.hub.remove(peer.dir.name)
    elif risk == "directory":
        file.unlink()
        file.mkdir()
        (file / "notes.pyc").write_text("kept outside snapshots")
    else:
        file.write_text("changed")
    c.report_changes(start_turn)
    c.mine()
    if risk == "missing":
        (c.snaps.git_dir / "turns.sqlite3").unlink()
    before, entries = contents(c.cwd), c.snaps.entries()
    start(page, project, c.dir.name)
    page.wait_for("view.stream?.readyState === EventSource.OPEN && sessionReady === null")
    set_language(page, "zh")
    open_changes(page)
    click(page, ".undo-these")
    page.wait_for("dialog.open && Boolean(dialog.querySelector('.row button:last-child'))")
    click(page, "#dialog .row button:last-child")
    page.wait_for(f"!dialog.open && $('notice').textContent.includes({json.dumps(warning)})")
    assert contents(c.cwd) == before and c.snaps.entries() == entries
    assert not page.exceptions


@pytest.mark.parametrize("action", ["undo", "one"])
def test_a_stale_file_prompt_cannot_change_a_newer_version(project, chrome_page, action):
    from test_rewind_preview import conversation, message
    c, page = conversation(project), chrome_page
    file = c.cwd / "doc.txt"
    file.write_text("original")
    first = message(c, "调整说明")
    file.write_text("reviewed")
    c.report_changes(first)
    c.mine()
    start(page, project, c.dir.name)
    page.wait_for("view.stream?.readyState === EventSource.OPEN && sessionReady === null")
    set_language(page, "zh")
    open_changes(page)
    click(page, ".undo-these" if action == "undo" else '.d-file[data-path="doc.txt"] .d-tools .danger')
    page.wait_for("dialog.open && Boolean(dialog.querySelector('.row button:last-child'))")
    if action == "undo":
        later = c.snaps.checkpoint("同一会话里的下一轮")
    file.write_text("from another editor")
    if action == "undo":
        c.report_changes(later)
    before = c.snaps.entries()
    click(page, "#dialog .row button:last-child")
    page.wait_for("!dialog.open && $('notice').textContent.includes('重新核对')")
    assert file.read_text() == "from another editor" and c.snaps.entries() == before
    assert not c.agent.notes and not page.exceptions


def test_a_rewind_conflict_cannot_be_forced_after_the_file_changed_again(project, chrome_page):
    from test_rewind_preview import conversation, message
    c, page = conversation(project), chrome_page
    file = c.cwd / "draft.md"
    file.write_text("original\n")
    first = message(c, "修改草稿")
    file.write_text("first change\n")
    c.report_changes(first)
    c.mine()
    file.write_text("second change\n")
    start(page, project, c.dir.name)
    page.wait_for("view.stream?.readyState === EventSource.OPEN && sessionReady === null && "
                  "Boolean(document.querySelector('.you .back'))")
    set_language(page, "zh")
    page.eval("document.querySelector('.you .back').focus()")
    click(page, ".you .back")
    page.wait_for("Boolean(dialog.querySelector('.rewind-conflict')) && "
                  "!dialog.querySelector('.rewind-confirm').disabled")
    file.write_text("third change\n")
    before = c.messages(), c.snaps.entries()
    click(page, ".rewind-confirm")
    page.wait_for("!dialog.open && $('notice').textContent.includes('重新核对')")
    assert file.read_text() == "third change\n"
    assert (c.messages(), c.snaps.entries()) == before and not page.exceptions


def test_history_only_confirmation_protects_a_message_added_in_another_window(project, chrome_page):
    from test_rewind_preview import conversation, message
    c, page = conversation(project), chrome_page
    first = message(c, "我要核对这段话")
    c.report_changes(first)
    c.mine()
    start(page, project, c.dir.name)
    page.wait_for("view.stream?.readyState === EventSource.OPEN && sessionReady === null && "
                  "Boolean(document.querySelector('.you .back'))")
    set_language(page, "zh")
    page.eval("document.querySelector('.you .back').focus()")
    click(page, ".you .back")
    page.wait_for("dialog.querySelector('[name=revert-files]')?.disabled && "
                  "!dialog.querySelector('.rewind-confirm').disabled")
    later = message(c, "保留这条最新消息")
    c.report_changes(later)
    c.mine()
    saved = c.messages()
    click(page, ".rewind-confirm")
    page.wait_for("!dialog.open && (input.value || $('notice').textContent)")
    assert c.messages() == saved
    page.wait_for("$('notice').textContent.includes('新的消息')")
    assert not page.eval("input.value") and not page.exceptions
