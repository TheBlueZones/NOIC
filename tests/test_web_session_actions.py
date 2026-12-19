"""Edits, configuration receipts and a rewind belong to the session that started them."""
from __future__ import annotations

import json

import pytest

import test_web_daily as journeys
import test_web_e2e as e2e
from repl_driver import wait_until
from test_web_e2e_more import PNG
import test_workbench as wb

chrome_page = e2e.chrome_page
client = wb.client
daily = journeys.daily
hold_requests = journeys.hold_requests


@pytest.mark.parametrize("action", ["undo", "revert-files"])
def test_confirmation_cannot_restore_files_in_a_later_session(daily, client, action):
    page = daily
    second = wb.create(client, True)
    # Intercept writes even if the recipient is wrong. The prompt belongs to the old session.
    hold_requests(page, "path.endsWith('/undo') || path.endsWith('/revert-files')")
    page.eval("""confirmDialog = () => new Promise(resolve => window.confirmUndo = resolve);
        window.before = api;
        api = (path, body) => path.endsWith('/changes')
            ? Promise.resolve({files:[{path:'first.txt',status:'M'}], label:'first turn'}) : before(path, body)""")
    page.eval("void undo()" if action == "undo" else "void revertFiles(['first.txt'])")
    page.wait_for("typeof window.confirmUndo === 'function'")
    page.eval(f"openSession({json.dumps(second)})")
    page.eval("confirmUndo(true); new Promise(resolve => requestAnimationFrame(() => resolve(true)))")
    assert page.eval("held.length") == 0
    assert page.eval("view.state.id") == second


def test_delayed_change_list_never_prompts_after_navigation(daily, client):
    page = daily
    second = wb.create(client, True)
    hold_requests(page, "path.endsWith('/changes') && !body")
    page.eval("void undo()")
    page.wait_for("held.length === 1")
    page.eval(f"openSession({json.dumps(second)})")
    page.eval("""held[0].resolve({files:[{path:'old.txt',status:'M'}], label:'old turn'});
                 new Promise(resolve => requestAnimationFrame(() => resolve(true)))""")
    assert not page.eval("dialog.open")
    assert page.eval("view.state.id") == second


@pytest.mark.parametrize("action", ["model", "effort", "rename", "branch"])
def test_an_old_reply_cannot_replace_the_open_sessions_identity(daily, client, action):
    page = daily
    second = wb.create(client, True)
    hold_requests(page, "['config','title','branch'].some(op => path.endsWith('/'+op))")
    page.eval("window.original = view.state")
    page.eval({
        "model": "void chooseModel('other-model')",
        "effort": "void setEffort('low')",
        "rename": "$('title').click(); $('title').textContent = 'before switch'; $('title').blur()",
        "branch": "void (window.branchDone = branch(1))",
    }[action])
    page.wait_for("held.length === 1")
    page.eval(f"openSession({json.dumps(second)})")
    page.eval("""held[0].resolve({id:original.id, state:{...original, title:'Old receipt'}});
        new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))""")
    if action == "branch":
        page.eval("branchDone")
    assert page.eval("view.session") == second == page.eval("view.state.id")
    assert page.eval("$('title').textContent") != "Old receipt"


@pytest.mark.parametrize("stage", ["rewind", "retry"])
def test_retry_after_switch_keeps_the_rewound_text_path_and_picture_in_its_own_draft(daily, client, stage):
    page = daily
    first = page.eval("view.session")
    second = wb.create(client, True)
    hold_requests(page, "path.endsWith('/rewind') || path.endsWith('/message')")
    images = client.hub.controller(first).dir / "images"
    images.mkdir(exist_ok=True)
    (images / "0001.png").write_bytes(PNG)
    page.eval("""window.before = view.state;
        window.complete = false;
        void tryAgain(1, "revised\\n\\n/tmp/retry.txt").finally(() => window.complete = true)""")
    page.wait_for("held.length === 1")
    if stage == "rewind":
        page.eval(f"openSession({json.dumps(second)})")
    page.eval("held[0].resolve({history:[], state:before, pictures:['0001.png']})")
    if stage == "retry":
        page.wait_for("held.length === 2")
        page.eval(f"openSession({json.dumps(second)})")
        page.eval("held[1].reject(new Error('delivery failed'))")
    page.wait_for("window.complete || held.length > 2")
    assert page.eval("held.length") == (1 if stage == "rewind" else 2)
    assert page.eval("view.session") == second
    assert page.eval("!input.value && !view.files.length && !view.images.length")
    page.eval(f"openSession({json.dumps(first)})")
    assert page.eval("input.value") == "revised\n\nUnsent daily draft"
    assert page.eval("view.files.map(f => f.name)") == ["retry.txt"]
    assert page.eval("view.images.map(f => f.name)") == ["0001.png"]
    assert page.eval("view.images[0].size") == len(PNG)


def test_an_open_restore_prompt_closes_when_the_session_changes(daily, client):
    page = daily
    second = wb.create(client, True)
    hold_requests(page, "path.endsWith('/revert-files')")
    page.eval("void revertFiles(['before.txt'])")
    page.wait_for("dialog.open")
    page.eval(f"openSession({json.dumps(second)})")
    assert not page.eval("dialog.open")
    assert page.eval("held.length") == 0


def test_saved_conversation_uses_the_title_format_and_selected_interface_language(daily, client, tmp_path):
    page = daily
    sid = page.eval("view.state.id")
    assert client.request(f"/api/sessions/{sid}/title", {"title": "岸线：清单 / 一"})[0] == 200
    downloads = tmp_path / "downloads"
    downloads.mkdir()
    page.call("Browser.setDownloadBehavior", {"behavior": "allow", "downloadPath": str(downloads)})
    page.eval("document.documentElement.lang = 'zh-CN'")
    page.eval("exportSession(view.state.id)")
    page.eval("exportSession(view.state.id, 'md')")
    files = [downloads / f"noic-岸线：清单-一.{ext}" for ext in ("html", "md")]
    wait_until(lambda: all(p.exists() for p in files), what="both session downloads")
    html, md = [p.read_text(encoding="utf-8") for p in files]
    assert '<html lang="zh-CN">' in html and "返回顶部" in html
    assert "岸线：清单 / 一" in md and "NOIC" in md
