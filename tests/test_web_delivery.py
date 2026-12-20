"""Late responses during session, project and draft changes in a real browser."""
from __future__ import annotations

import json

import pytest

from fakes import FakeResponses
from freehand import session
import test_web_daily as journeys
import test_web_e2e as e2e
import test_workbench as wb
from test_web_workbench import start

chrome_page = e2e.chrome_page
client = wb.client
daily = journeys.daily
hold_requests = journeys.hold_requests


@pytest.mark.parametrize("navigate", [False, True])
def test_a_late_rejection_keeps_later_work_and_returns_content_to_its_own_draft(daily, client, navigate):
    page = daily
    first = page.eval("view.session")
    second = wb.create(client, True)
    hold_requests(page, "path.endsWith('/message')")
    # Whitespace can matter for the next edit even when the submitted message is trimmed.
    page.eval("""input.value = "  held\\n"; view.files.push({name:"earlier.txt", text:"first"});
                 drawThumbs(); grow(); void send()""")
    page.wait_for("held.length === 1 && !input.value && !view.files.length")
    if navigate:
        page.eval(f"openSession({json.dumps(second)})")
    e2e._type(page, "draft after sending")
    page.eval("""view.files.push({name:"later.txt", text:"second"}); drawThumbs();
                 held[0].reject(new Error("Request rejected"))""")
    page.wait_for("!view.sending")
    if navigate:
        assert page.eval("view.session") == second
        assert page.eval("input.value") == "draft after sending"
        assert page.eval("view.files.map(f => f.name)") == ["later.txt"]
        page.eval(f"openSession({json.dumps(first)})")
        assert page.eval("input.value") == "  held\n"
        assert page.eval("view.files.map(f => f.name)") == ["earlier.txt"]
    else:
        assert page.eval("input.value") == "  held\n\n\ndraft after sending"
        assert page.eval("view.files.map(f => f.name)") == ["earlier.txt", "later.txt"]
    assert page.eval("held.length") == 1


def test_first_send_finished_after_navigation_cannot_take_over_the_other_conversation(daily, client):
    page = daily
    first = page.eval("view.session")
    srv = FakeResponses([])
    try:
        session.save_setting("api_base", srv.url)
        page.eval("newConversation()")
        page.wait_for("!view.session && view.overview.ready")
        e2e._type(page, "message for a new session")
        hold_requests(page, "(path === '/api/sessions' && body) || path.endsWith('/message')")
        page.eval("void send()")
        page.wait_for("held.length === 1 && !input.value")
        page.eval(f"openSession({json.dumps(first)})")
        assert page.eval("input.value") == "Unsent daily draft"
        page.eval("void held[0].resume()")
        page.wait_for("held.length > 1 || !view.sending")
        assert page.eval("view.session") == first
        assert page.eval("input.value") == "Unsent daily draft"
        assert page.eval("held.length") == 1
        page.eval("newConversation()")
        assert page.eval("input.value") == "message for a new session"
        assert not srv.requests
    finally:
        srv.close()


def test_an_inflight_first_setting_cannot_redirect_content_after_a_session_switch(daily):
    page = daily
    first = page.eval("view.session")
    srv = FakeResponses([])
    try:
        session.save_setting("api_base", srv.url)
        session.save_setting("reasoning_effort", "high")
        page.eval("newConversation()")
        page.wait_for("!view.session && view.overview.ready")
        e2e._type(page, "private to the new session")
        page.eval("chooseNext('reasoning_effort','low')")
        hold_requests(page, "path.endsWith('/config') || path.endsWith('/message')")
        page.eval("void send()")
        page.wait_for("held.length === 1 && view.session")
        created = page.eval("view.session")
        assert created != first and page.eval("held[0].path.endsWith('/config')")
        page.eval(f"openSession({json.dumps(first)})")
        page.eval("void held[0].resume()")
        page.wait_for("held.length > 1 || !view.sending")
        assert page.eval("held.length") == 1
        assert page.eval("view.session") == first == page.eval("view.state.id")
        assert page.eval("input.value") == "Unsent daily draft"
        page.eval(f"openSession({json.dumps(created)})")
        assert page.eval("input.value") == "private to the new session"
        assert not srv.requests
    finally:
        srv.close()


def test_worktree_setup_waits_for_its_session_and_never_runs_the_next_command_in_another(client, chrome_page):
    page = chrome_page
    first, second = wb.create(client), wb.create(client, True)
    scripts = [{"name": label, "command": "echo " + label, "setup": True} for label in ("one", "two")]
    assert wb.post(client, "scripts", first, items=scripts)[0] == 200
    start(page, client, first)
    page.eval("freehandPanels.refresh({pr:false})")
    page.eval("""window.launched = [];
        freehandPanels.terminal.start = async (command) => {
            launched.push([view.session, command]);
            if (launched.length === 1) await new Promise(resolve => window.releaseCommand = resolve);
        };
        window.opened = new Promise(resolve => window.releaseOpening = resolve);
        dispatchEvent(new CustomEvent('freehand-session-created', {detail: {
            id:view.session, worktree:{branch:"sample"}, opened
        }}))""")
    page.eval("releaseOpening(true)")
    page.wait_for("launched.length === 1")
    page.eval(f"openSession({json.dumps(second)})")
    page.eval("releaseCommand(); new Promise(resolve => requestAnimationFrame(() => resolve(true)))")
    assert page.eval("launched") == [[first, "echo one"]]
    assert not page.exceptions


def test_failed_shell_input_is_never_put_into_another_sessions_empty_composer(daily, client):
    page = daily
    first = page.eval("view.session")
    second = wb.create(client, True)
    hold_requests(page, "path.endsWith('/shell')")
    page.eval("input.value = '!! echo test'; grow(); void send()")
    page.wait_for("held.length === 1 && !input.value")
    page.eval(f"openSession({json.dumps(second)})")
    page.eval("held[0].reject(new Error('not run')); new Promise(r => requestAnimationFrame(() => r(true)))")
    assert page.eval("input.value") == ""
    page.eval(f"openSession({json.dumps(first)})")
    assert page.eval("input.value") == "!! echo test"
    assert page.eval("held.length") == 1


def test_an_old_pending_send_does_not_hide_the_draft_of_a_newly_opened_folder(daily):
    page = daily
    first = page.eval("view.session")
    page.eval("newConversation()")
    e2e._type(page, "private to the standalone workspace")
    page.eval(f"openSession({json.dumps(first)})")
    assert page.eval("view.cwd !== null && input.value === 'Unsent daily draft'")
    hold_requests(page, "path.endsWith('/message')")
    page.eval("void send()")
    page.wait_for("held.length === 1 && !input.value")
    page.eval("newConversation()")
    assert page.eval("input.value") == "private to the standalone workspace"
    page.eval("held[0].reject(new Error('late rejection'))")
    page.wait_for("!view.sending")
    assert page.eval("input.value") == "private to the standalone workspace"
    page.eval(f"openSession({json.dumps(first)})")
    assert page.eval("input.value") == "Unsent daily draft"


def test_the_previous_folders_draft_is_never_shown_while_another_folder_is_opening(daily):
    page = daily
    page.eval("clearSession()")
    folder = page.eval("view.cwd")
    e2e._type(page, "only for the first folder")
    hold_requests(page, "path.startsWith('/api/state?') && path.includes('no_project')")
    page.eval("void newConversation()")
    page.wait_for("held.length === 1")
    assert page.eval("input.value") == ""
    e2e._type(page, "typed while loading")
    page.eval("void held[0].resume()")
    page.wait_for("view.cwd === null && !view.opening")
    assert page.eval("input.value") == "typed while loading"
    page.eval(f"openFolder({json.dumps(folder)})")
    assert page.eval("input.value") == "only for the first folder"


def test_a_failed_folder_lookup_cannot_send_to_the_previous_project(daily):
    page = daily
    srv = FakeResponses([])
    try:
        session.save_setting("api_base", srv.url)
        page.eval("loadOverview()")
        hold_requests(page, "(path.startsWith('/api/state?') && path.includes('no_project')) "
                            "|| path === '/api/sessions' || path.endsWith('/message')")
        page.eval("void newConversation()")
        page.wait_for("held.length === 1")
        e2e._type(page, "meant for standalone only")
        page.eval("void send()")
        page.wait_for("Boolean(view.sending)")
        page.eval("held[0].reject(new Error('failed to load workspace'))")
        page.wait_for("!view.sending || held.length > 1")
        assert page.eval("held.length") == 1
        page.eval("api = dailyApi; newConversation()")
        assert page.eval("input.value") == "meant for standalone only"
        assert not srv.requests
    finally:
        srv.close()


def test_next_attachment_follows_the_draft_as_the_first_message_creates_its_session(daily):
    page = daily
    srv = FakeResponses([])
    try:
        session.save_setting("api_base", srv.url)
        page.eval("newConversation()")
        page.wait_for("!view.session && view.overview.ready")
        e2e._type(page, "first message")
        hold_requests(page, "(path === '/api/sessions' && body) || path.endsWith('/message')")
        page.eval("void send()")
        page.wait_for("held.length === 1 && !input.value")
        page.eval("""const slow = new File(["abc"], "next.txt", {type:"text/plain"});
            slow.text = () => new Promise(r => window.readNext = r);
            attach([slow]); setInput("next draft"); void held[0].resume()""")
        page.wait_for("held.length === 2 && Boolean(view.session)")
        created = page.eval("view.session")
        page.eval("held[1].reject(new Error('failed'))")
        page.wait_for("!view.sending")
        assert page.eval("pendingAttachments().length") == 1
        assert page.eval("input.value") == "first message\n\nnext draft"
        assert page.eval("$('send').disabled")
        page.eval("readNext('abc')")
        page.wait_for("!pendingAttachments().length && view.files[0]?.name === 'next.txt'")
        page.eval("newConversation()")
        assert page.eval("!input.value && !view.files.length && !pendingAttachments().length")
        page.eval(f"openSession({json.dumps(created)})")
        assert page.eval("view.files.map(f => f.name)") == ["next.txt"]
        assert not srv.requests
    finally:
        srv.close()


def test_a_render_failure_after_acceptance_does_not_offer_to_send_the_same_message_again(daily):
    page = daily
    hold_requests(page, "path.endsWith('/message')")
    page.eval("localStorage.removeItem(SENT_KEY); view.files.push({name:'report.txt',text:'example'});"
              "drawThumbs(); grow(); void send()")
    page.wait_for("held.length===1 && !input.value")
    page.eval("input.value='next question'; grow(); window.originalState=setState;"
              "setState=()=>{throw Error('test display error')}; held[0].resolve({result:'started'})")
    try:
        page.wait_for("!view.sending")
        assert page.eval("input.value") == "next question"
        assert page.eval("view.files.length") == 0
        assert page.eval("sentElsewhere()") == ["Unsent daily draft"]
        assert "Message accepted" in page.eval("$('notice').textContent")
        assert page.eval("held.length") == 1
    finally:
        page.eval("setState=originalState")
