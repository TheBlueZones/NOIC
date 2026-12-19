"""The desktop notice's own page (desktop/notice.html) in Chrome, with its bridge to the app stubbed."""
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import threading

import pytest

import test_web_e2e as e2e

DESKTOP = Path(__file__).resolve().parents[1] / "desktop"
BRIDGE = """window.__calls = [];
window.freehandNotice = {
  onNotice: (fn) => { window.__notice = fn; }, onClear: (fn) => { window.__clear = fn; },
  resize: (h) => __calls.push(["resize", h]), pointer: (over) => __calls.push(["pointer", over]),
  open: (id) => __calls.push(["open", id]) };"""
LONG = "把这些论文都下载下来，然后翻译成中文，保持它们原有的 PDF 排版，再把图表里的文字也一起翻译好"


@pytest.fixture(scope="module")
def notice_url():
    # Managed Chrome may not allow file URLs. Serve just the two shipped files, without exposing the checkout.
    class Notice(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            content_type = {"/notice.html": "text/html", "/notice-sound.js": "text/javascript"}.get(self.path)
            if not content_type:
                self.send_error(404)
                return
            data = (DESKTOP / self.path[1:]).read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", content_type + "; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    with ThreadingHTTPServer(("127.0.0.1", 0), Notice) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/notice.html"
        finally:
            server.shutdown()
            thread.join()


@pytest.fixture()
def notice(chrome_binary, notice_url):
    page = e2e.CDPPage(chrome_binary)
    try:
        page.call("Page.addScriptToEvaluateOnNewDocument", {"source": BRIDGE})
        page.call("Emulation.setDeviceMetricsOverride", {   # the notice window's size (desktop/notice.js)
            "width": 384, "height": 320, "deviceScaleFactor": 1, "mobile": False})
        result = page.call("Page.navigate", {"url": notice_url})
        assert not result.get("errorText"), result
        page.wait_for("document.readyState === 'complete' && Boolean(window.__notice)")
        yield page
    finally:
        page.close()


def show(page, **note):
    note = {"title": "Fix the build", "body": "The model is done.", "id": "s1", "ok": True, "dark": False,
            "lang": "zh-CN", "sound": False, **note}
    page.eval(f"__notice({json.dumps(note)})")
    page.wait_for("document.querySelector('.card') "
                  "&& getComputedStyle(document.querySelector('.card')).opacity === '1'")


def test_a_long_title_is_cut_short_and_the_card_stays_inside_the_window(notice):
    show(notice, title=LONG)
    card = notice.eval("(() => { const r = document.querySelector('.card').getBoundingClientRect(); "
                       "return [r.left, r.right, r.bottom, innerWidth, innerHeight]; })()")
    left, right, bottom, width, height = card
    assert 0 <= left and right <= width - 8, card                # its shadow fits too
    assert bottom <= height
    assert notice.eval("(() => { const t = document.querySelector('.title'); "
                       "return t.scrollWidth > t.clientWidth; })()"), "the title ends in …"
    assert notice.eval("document.querySelector('.when').getBoundingClientRect().right") <= right
    assert notice.eval("document.querySelector('.status').textContent") == "回复已完成"


def test_the_window_hears_whether_cards_are_there_and_where_the_pointer_is(notice):
    show(notice)
    assert notice.eval("__calls.filter(c => c[0] === 'resize').at(-1)") == ["resize", 1]
    notice.eval("document.querySelector('.title').dispatchEvent(new MouseEvent('mousemove', {bubbles: true}))")
    assert notice.eval("__calls.at(-1)") == ["pointer", True], "over a card, the pointer is the notice's"
    notice.eval("document.getElementById('stack').dispatchEvent(new MouseEvent('mousemove', {bubbles: true}))")
    assert notice.eval("__calls.at(-1)") == ["pointer", False], "elsewhere it passes through"
    notice.eval("document.querySelector('.card').click()")
    assert ["open", "s1"] in notice.eval("__calls")
    notice.wait_for("!document.querySelector('.slot')")
    notice.wait_for("__calls.at(-1)[0] === 'resize' && __calls.at(-1)[1] === 0")   # once painted empty


def test_three_cards_at_most_and_clearing_removes_them(notice):
    for i in range(4):
        show(notice, id=f"s{i}", title=f"Session {i}")
    notice.wait_for("document.querySelectorAll('.slot:not(.gone)').length === 3")
    assert notice.eval("document.querySelector('.slot:not(.gone) .title').textContent") == "Session 3"
    stack_bottom = notice.eval("document.querySelector('.slot:last-child').getBoundingClientRect().bottom")
    assert stack_bottom <= 320, "three cards fit the window"
    notice.eval("__clear()")
    notice.wait_for("!document.querySelector('.slot')")


def test_the_cards_never_scroll_sideways(notice):
    show(notice, title=LONG)
    notice.eval("document.querySelector('.card').style.width = '900px'")   # whatever might widen it one day
    notice.eval("document.querySelector('.close').focus(); document.querySelector('.close').scrollIntoView()")
    assert notice.eval("[document.scrollingElement.scrollLeft, document.body.scrollLeft, scrollX]") == [0, 0, 0]
    assert notice.eval("document.querySelector('.icon').getBoundingClientRect().left") > 0, "the icon stays in sight"
