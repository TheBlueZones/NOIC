"""Exported files should still work without the service, on a narrow screen and without fetching remote assets."""
from __future__ import annotations

import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from html.parser import HTMLParser

import test_web_e2e as e2e
from freehand import export, session

chrome_page = e2e.chrome_page


class Contents(HTMLParser):
    def __init__(self, page):
        super().__init__()
        self.elements = []
        self.feed(page)

    def handle_starttag(self, tag, attrs):
        self.elements.append((tag, dict(attrs)))

    def tags(self, name):
        return [attrs for tag, attrs in self.elements if tag == name]


def recorded(tmp_path):
    d = session.create(tmp_path, interactive=True)
    session.set_title(d, "航次 & 到港提醒 <复核>")
    events = [
        {"kind": "user", "text": "有哪些需要关注的延误？"},
        {"kind": "assistant", "text": "## 复核记录\n\n> 先确认时间。\n\n" + "| 站点 | 日期 | 详情 |\n"
         "|---|---|---|\n| 西港 | 2026-12-19 | " + "x" * 300 + " |\n\n~~~text\n" + "long=" * 100 + "\n~~~"},
        {"kind": "user", "text": "列出明细 " + "例" * 210},
        {"kind": "tool_call", "tool": "bash", "args": json.dumps({"command": "cat sample/" + "a" * 220})},
        {"kind": "interrupt"},
        {"kind": "assistant", "text": "已取消。"},
        {"kind": "user", "text": "仅保留小结"},
        {"kind": "assistant", "text": "本次复核完成。"},
    ]
    (d / "log").mkdir(exist_ok=True)
    (d / "log" / "journal.jsonl").write_text("".join(json.dumps(e) + "\n" for e in events))
    return d


def test_opening_a_saved_file_does_not_request_remote_or_relative_images(tmp_path):
    d = recorded(tmp_path)
    example = ("![天气图](https://example.org/today.png) ![local](../local.png) "
               "[More](https://example.org/read) <script>doNotRun()</script>")
    with (d / "log" / "journal.jsonl").open("a") as stream:
        stream.write(json.dumps({"kind": "assistant", "text": example}) + "\n")
    html = export.export_html(d)
    page = Contents(html)
    assert all(el.get("src", "").startswith("data:") for el in page.tags("img"))
    assert not page.tags("script") and not page.tags("iframe")
    assert any(meta.get("http-equiv") == "Content-Security-Policy" and "default-src 'none'" in meta["content"]
               for meta in page.tags("meta"))
    assert any(meta.get("name") == "referrer" and meta["content"] == "no-referrer" for meta in page.tags("meta"))
    assert "天气图" in html and "local" in html
    assert {el["href"] for el in page.tags("a")} >= {"https://example.org/read", "https://example.org/today.png"}
    assert str(tmp_path) not in html and " · NOIC</title>" in html


def open_export(page, source):
    # Serve only the saved document. Navigation and tool disclosures must still work after shutdown.
    class Document(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path != "/conversation.html":
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.end_headers()
            self.wfile.write(source)

        def log_message(self, *args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Document) as server:
        thread = threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True)
        thread.start()
        try:
            page.call("Page.navigate", {"url": f"http://127.0.0.1:{server.server_port}/conversation.html"})
            page.wait_for("document.readyState === 'complete' && !!document.querySelector('main .you')")
        finally:
            server.shutdown()
            thread.join(5)


def test_offline_conversation_can_navigate_and_open_tools_without_page_overflow(tmp_path, chrome_page):
    page = chrome_page
    open_export(page, export.export_html(recorded(tmp_path)).encode("utf-8"))
    assert page.eval("document.querySelector('h1').textContent") == "航次 & 到港提醒 <复核>"
    page.eval("document.querySelector('details.tool summary').click()")
    assert page.eval("!!document.querySelector('details.tool[open]')")
    for width in [1260, 390, 320]:
        page.set_viewport(width, 650)
        assert page.eval("document.documentElement.scrollWidth === document.documentElement.clientWidth")
        assert page.eval("document.documentElement.clientWidth") <= width
        bounds = page.eval("""(() => {
            const box = s => document.querySelector(s).getBoundingClientRect();
            return [box('.you').left - box('.reply').left, box('.you').right - box('.reply').right];
        })()""")
        assert bounds[0] >= 20 and abs(bounds[1]) < 1
    assert page.eval("document.querySelectorAll('nav a[href^=\"#\"]').length") == 3
    page.eval("document.querySelector('nav summary').click()")
    page.eval("document.querySelectorAll('nav a')[1].click()")
    page.wait_for("location.hash && !!document.querySelector(':target')")
    assert "列出明细" in page.eval("document.querySelector(':target').textContent")
    assert not page.exceptions


def test_export_keeps_the_conversation_if_some_usage_counters_are_unreadable(tmp_path):
    d = recorded(tmp_path)
    (d / ".state").mkdir(exist_ok=True)
    (d / ".state" / "meta.json").write_text(json.dumps({"model_calls": 7, "input_tokens": "?", "output_tokens": [],
                                                       "cost_usd": "not recorded", "cached_tokens": None}))
    html = export.export_html(d)
    md = session.export_markdown(d)
    for text in (html, md):
        assert "本次复核完成。" in text and "unknown" in text and "$0.00" not in text
    assert "7 model calls" in md


def test_chinese_export_uses_localized_details_and_keeps_command_results(tmp_path):
    d = recorded(tmp_path)
    with (d / "log" / "journal.jsonl").open("a") as stream:
        stream.write(json.dumps({"kind": "compaction", "tokens_before": 3250, "estimated_tokens_after": 861}) + "\n")
        stream.write(json.dumps({"kind": "transcript_edit", "viewed": [{"w": 240, "h": 160}]}) + "\n")
    for text in (session.export_markdown(d, zh=True), export.export_html(d, zh=True)):
        assert "已中断" in text and "上下文已压缩" in text and "3,250" in text
        assert "1 张图片" in text and "240×160" in text and "cat sample/" in text
