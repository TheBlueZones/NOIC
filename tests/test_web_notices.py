"""Stop/rewind and save notices must describe the current view, not a stale request."""
from __future__ import annotations

import json

import pytest

from browser_ui import click
from test_web_daily import hold_requests
from test_web_workbench import start
import test_web_e2e as e2e
import test_workbench as wb

chrome_page = e2e.chrome_page
client = wb.client


@pytest.fixture()
def stopped(client, chrome_page):
    sid = wb.create(client)
    controller = client.hub.controller(sid)
    text = "Take this stopped message back"
    controller.agent.items.append(controller.agent.provider.user([{"type": "input_text", "text": text}]))
    controller.agent.journal("user", text=text)
    controller.agent.save_transcript()
    controller.agent.interrupted()
    controller.mine()  # Fixture setup is not an external edit that should redraw the page during a click.
    start(chrome_page, client, sid)
    chrome_page.wait_for("view.stream?.readyState === EventSource.OPEN && sessionReady === null")
    yield chrome_page
    assert controller.agent.meta["model_calls"] == 0
    assert not chrome_page.exceptions


def begin_rewind(page):
    click(page, ".you .back")
    page.wait_for("dialog.open && Boolean(dialog.querySelector('.rewind-confirm:not(:disabled)'))")
    if page.eval("dialog.querySelector('[name=revert-files]').checked"):
        click(page, "#dialog [name=revert-files]")
    click(page, "#dialog .rewind-confirm")


def test_rewind_refreshes_stale_busy_state_after_stop(stopped):
    stopped.eval("setState({...view.state, busy:true, stopping:true})")
    begin_rewind(stopped)
    stopped.wait_for("input.value === 'Take this stopped message back'")
    assert stopped.eval("!view.state.busy && !view.state.stopping && $('notice').hidden")
    assert stopped.eval("!log.querySelector('.you')")


@pytest.mark.parametrize("destination", ["new", "other"])
def test_rewind_error_notice_is_cleared_on_navigation(stopped, client, destination):
    hold_requests(stopped, "path.endsWith('/rewind')")
    begin_rewind(stopped)
    stopped.eval("held[0].reject(new Error('This waits until the model is done.'))")
    stopped.wait_for("!$('notice').hidden")
    if destination == "new":
        click(stopped, "#new")
    else:
        stopped.eval(f"openSession({json.dumps(wb.create(client))})")
    assert stopped.eval("$('notice').hidden && !$('notice').textContent")


@pytest.mark.parametrize("outcome", ["error", "success"])
def test_late_rewind_response_cannot_change_another_conversation(stopped, client, outcome):
    hold_requests(stopped, "path.endsWith('/rewind')")
    begin_rewind(stopped)
    sid = wb.create(client)
    stopped.eval(f"openSession({json.dumps(sid)})")
    stopped.eval("setInput('New conversation draft')")
    if outcome == "error":
        stopped.eval("held[0].reject(new Error('This waits until the model is done.'))")
    else:
        stopped.eval("held[0].resume()")
    stopped.eval("new Promise(resolve => setTimeout(resolve, 150))")
    assert stopped.eval("$('notice').hidden && input.value === 'New conversation draft'")
    assert stopped.eval("view.session === view.state.id")
    assert stopped.eval("view.session") == sid


def test_switch_while_confirming_rewind_never_targets_the_new_session(stopped, client):
    hold_requests(stopped, "path.endsWith('/rewind')")
    click(stopped, ".you .back")
    stopped.wait_for("dialog.open")
    stopped.eval(f"openSession({json.dumps(wb.create(client))})")
    assert stopped.eval("!dialog.open && held.length === 0 && $('notice').hidden")


def test_late_stop_failure_cannot_unstop_the_new_session(stopped, client):
    hold_requests(stopped, "path.endsWith('/interrupt')")
    stopped.eval("setState({...view.state, busy:true, stopping:false}); stop()")
    stopped.eval(f"openSession({json.dumps(wb.create(client))})")
    stopped.eval("setState({...view.state, busy:true, stopping:true}); "
                 "held[0].reject(new Error('Failed to stop old conversation'))")
    assert stopped.eval("view.state.stopping && $('notice').hidden")


@pytest.mark.parametrize("leaving", [False, True])
def test_chinese_draft_larger_than_keepalive_byte_limit_saves(client, chrome_page, leaving):
    sid = wb.create(client)
    start(chrome_page, client, sid)
    chrome_page.eval("setInput('草'.repeat(30000)); keepDraft(); saveDrafts()")
    assert chrome_page.eval(f"freehandStorage.flush({json.dumps(leaving)})")
    assert chrome_page.eval("!freehandStorage.error && document.querySelector('.draft-storage-status').hidden")
    data = wb.get(client, "state")[1]
    assert json.loads(data["noic.drafts"])[sid] == "草" * 30000
    assert not chrome_page.exceptions


@pytest.mark.parametrize("retry", ["online", "click"])
def test_failed_draft_sync_retries_and_clears_the_warning(client, chrome_page, retry):
    sid = wb.create(client)
    start(chrome_page, client, sid)
    chrome_page.eval("freehandStorage.flush()")
    chrome_page.eval("window.realFetch = fetch; window.failSave = true; fetch = (path, opts) => "
                     "path === '/api/workbench/state' && failSave ? Promise.reject(new TypeError('Failed to fetch')) "
                     ": realFetch(path, opts); setInput('Draft stays safe'); keepDraft(); saveDrafts()")
    assert not chrome_page.eval("freehandStorage.flush()")
    chrome_page.wait_for("!document.querySelector('.draft-storage-status').hidden")
    assert chrome_page.eval("input.value") == "Draft stays safe"
    chrome_page.eval("failSave = false")
    if retry == "online":
        chrome_page.eval("dispatchEvent(new Event('online'))")
    else:
        click(chrome_page, ".draft-storage-status")
    chrome_page.wait_for("document.querySelector('.draft-storage-status').hidden")
    assert not chrome_page.eval("freehandStorage.error")
    assert json.loads(wb.get(client, "state")[1]["noic.drafts"])[sid] == "Draft stays safe"
    assert not chrome_page.exceptions


@pytest.mark.parametrize("outcome", ["error", "success"])
def test_late_connection_probe_cannot_revive_old_session_or_notice(stopped, client, outcome):
    hold_requests(stopped, "path === '/api/ping'")
    stopped.eval("watchServer(view.session, view.stream)")
    stopped.wait_for("held.length === 1")
    sid = wb.create(client)
    stopped.eval(f"openSession({json.dumps(sid)})")
    if outcome == "error":
        stopped.eval("held[0].reject(Object.assign(new Error('Old connection is gone'), {code:'gone'}))")
    else:
        stopped.eval("held[0].resolve({ok:true})")
    stopped.eval("new Promise(resolve => setTimeout(resolve, 150))")
    assert stopped.eval("view.session") == sid
    assert stopped.eval("$('notice').hidden")


def test_failed_connection_probe_does_not_pretend_running_turn_is_idle(stopped):
    hold_requests(stopped, "path === '/api/ping'")
    stopped.eval("view.stream.close(); setState({...view.state, busy:true, stopping:true}); "
                 "watchServer(view.session, view.stream)")
    stopped.wait_for("held.length === 1")
    stopped.eval("held[0].reject(Object.assign(new Error('Connection interrupted'), {code:'gone'}))")
    stopped.wait_for("!$('notice').hidden")
    assert stopped.eval("view.state.busy && view.state.stopping")


def test_manual_save_reports_the_failure_and_only_confirms_a_successful_retry(client, chrome_page):
    page = chrome_page
    sid = wb.create(client)
    start(page, client, sid)
    assert page.eval("freehandStorage.flush()")
    page.eval("""setInput('Still writing'); keepDraft();
      window.realFetch = fetch; window.failSave = true;
      fetch = (path, opts) => path === '/api/workbench/state' && failSave
        ? Promise.reject(new TypeError('Failed to fetch')) : realFetch(path, opts);
      void freehandWorkbench.open('health')""")
    page.wait_for("Boolean(dialog.open && dialog.textContent.includes('Flush drafts'))")
    page.eval("""window.flushButton = Array.from(dialog.querySelectorAll('button'))
      .find(b => b.textContent === 'Flush drafts'); flushButton.click()""")
    page.wait_for("!flushButton.disabled && !!freehandStorage.error")
    assert not page.eval("toastHost.textContent.includes('Drafts saved')")
    assert page.eval("toastHost.textContent.includes('Drafts not saved')")
    assert page.eval("input.value") == "Still writing"
    assert page.eval("dialog.querySelector('.draft-warning').checkVisibility()")
    page.eval("failSave = false; flushButton.click()")
    page.wait_for("!flushButton.disabled && !freehandStorage.error && toastHost.textContent.includes('Drafts saved')")
    assert not page.eval("toastHost.textContent.includes('Drafts not saved')")
    assert page.eval("dialog.querySelector('.draft-warning').hidden")
    assert json.loads(wb.get(client, "state")[1]["noic.drafts"])[sid] == "Still writing"
    assert not page.exceptions


@pytest.mark.parametrize("action", ["rewind", "tryAgain"])
def test_old_button_refreshes_new_questions_before_rewind_or_retry(stopped, client, action):
    page = stopped
    c = client.hub.controller(page.eval("view.session"))
    c.agent.journal("user", text="An edit on the other computer")
    c.mine()
    hold_requests(page, "path.endsWith('/message') || path.endsWith('/rewind')")
    page.eval("input.value = 'My unsent note'")
    page.eval(f"void {action}(0, view.sent[0])")
    page.wait_for("dialog.open || held.length || view.sent.length === 2")
    assert page.eval("!dialog.open && !held.length && input.value === 'My unsent note'")
    assert page.eval("view.sent[1]") == "An edit on the other computer"
    page.wait_for("$('notice').textContent.includes('new messages')")
