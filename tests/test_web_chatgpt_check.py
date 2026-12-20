"""Settings can check the default ChatGPT connection without creating a turn. The service is a local stub."""
import json
import threading

import pytest

from freehand import model_lists, session
import test_chatgpt_check as check
import test_web_e2e as e2e
from test_web_workbench import start
import test_workbench as wb

client = wb.client
chrome_page = e2e.chrome_page
account = check.account


@pytest.fixture(autouse=True)
def offline_discovery(monkeypatch):
    monkeypatch.setattr(model_lists, "_fetch_models", lambda cfg: [])


def models(page):
    page.eval("void openSettings('account')")
    page.wait_for("Boolean(document.querySelector('.models-hero'))")


def click(page, name):
    page.eval(f"""[...document.querySelectorAll('.models-hero button')]
      .find(b => b.textContent === {json.dumps(name)}).click()""")


def contents(page):
    return page.eval("document.querySelector('.models-hero').innerText")


@pytest.mark.parametrize("small", [False, True])
def test_browser_check_asks_once_and_keeps_private_content_out(client, chrome_page, account, small):
    page = chrome_page
    sid = wb.create(client)
    start(page, client, sid)
    page.eval("document.getElementById('input').value = 'private draft'")
    if small:
        page.set_viewport(375, 667)
        page.eval("document.documentElement.lang = 'zh-CN'")
    models(page)
    verify = "验证 ChatGPT 回复…" if small else "Verify ChatGPT reply…"
    cancel, send = ("取消", "发送一次") if small else ("Cancel", "Send once")
    assert verify in contents(page) and not account.calls
    click(page, verify)
    assert check.QUESTION in contents(page) and "gpt-sample" in contents(page)
    assert page.eval("document.activeElement.textContent") == cancel
    assert page.eval("document.querySelector('.models-hero').scrollWidth <= "
                     "document.querySelector('.models-hero').clientWidth")
    click(page, cancel)
    assert send not in contents(page) and page.eval("document.activeElement.textContent") == verify
    click(page, verify)
    assert not account.calls
    released = threading.Event()

    def reply():
        assert released.wait(8)
        return check.answered()

    account.response = reply
    try:
        click(page, send)
        page.wait_for("Boolean(document.querySelector('.models-hero [role=status]'))")
        assert verify not in contents(page) and send not in contents(page)
    finally:
        released.set()
    page.wait_for("document.querySelector('.models-hero [role=status]')?.textContent.includes('OK')")
    assert len(account.calls) == 1 and json.loads(account.calls[0][0].data)["input"] == check.QUESTION
    assert not client.hub.controller(sid).agent.meta["model_calls"]
    assert page.eval("document.getElementById('input').value") == "private draft"


def test_browser_check_account_changed_before_submit(client, chrome_page, account):
    page = chrome_page
    start(page, client, wb.create(client))
    models(page)
    click(page, "Verify ChatGPT reply…")
    account.active = "changed"
    click(page, "Send once")
    page.wait_for("document.querySelector('.models-hero [role=status]')?.textContent.includes('changed')")
    assert not account.calls and "received" not in contents(page).lower()


def test_no_check_for_non_plan_connections(client, chrome_page, account):
    session.save_setting("auth", "none")
    start(chrome_page, client, wb.create(client))
    models(chrome_page)
    assert "Verify ChatGPT reply" not in contents(chrome_page) and not account.calls


def test_refresh_after_switch_invalidates_visible_confirmation_without_sending(client, chrome_page, account):
    page = chrome_page
    start(page, client, wb.create(client))
    models(page)
    click(page, "Verify ChatGPT reply…")
    assert "Send once" in contents(page)
    account.active = "changed"
    page.eval("loadOverview().then(() => true)")
    page.wait_for("document.querySelector('.models-hero [role=status]')?.textContent.includes('changed')")
    assert "Send once" not in contents(page) and not account.calls
    assert not page.exceptions
