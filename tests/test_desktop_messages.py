"""Search and offline reading use the same desktop question as the native window."""
from __future__ import annotations

import html
import re
from pathlib import Path

import pytest
from markdown_it import MarkdownIt

import test_offline_export as offline
from freehand import export, server, session
from test_conversation_search import recorded

chrome_page = offline.chrome_page


def instructions():
    # Use the actual text written by desktop builds, not a second approximation of the file format.
    src = Path(__file__).resolve().parents[1] / "native" / "src"
    app = (src / "app.rs").read_text(encoding="utf-8")
    diagrams = (src / "diagram.rs").read_text(encoding="utf-8")
    restate = re.search(r'const RESTATE: &str = "([^"]+)"', app)[1]
    guide = "".join(re.findall(r'"([^"]+)"', diagrams.split("concat!(", 1)[1].split(");", 1)[0]))
    assert restate and "PlantUML" in guide
    return restate, guide


def document(name, body):
    return f"【附件 · {name} · {len(body.encode('utf-8'))} 字节】\n{body}"


def sample(tmp_path):
    body = "你好 🌙\n" + document("嵌套.md", "✈️") + "\n`````\n</details><b>note</b>\n  "
    first = "\n\n".join(["帮我看看哪班船晚了", document("日报 · <港口>.txt", body),
                          document("notes.txt", "x" * 400), *instructions()])
    second = "\n\n".join([document("交接.csv", "🍐,梨\n"), instructions()[0]])
    saved, _ = recorded(tmp_path, [{"kind": "user", "text": first}, {"kind": "assistant", "text": "No delay."},
                                  {"kind": "user", "text": second}])
    return saved, body, first


def test_search_skips_only_automatic_trailing_desktop_help_and_keeps_real_diagram_content(tmp_path):
    saved, _, raw = sample(tmp_path)
    another, _ = recorded(tmp_path, [{"kind": "user", "text": "用 PlantUML 作图\n\n" + instructions()[0]}])
    hub = server.Hub(tmp_path)
    assert [(h["id"], h["line"]) for h in hub.search("PlantUML")] == [(another.name, "用 PlantUML 作图")]
    assert not hub.search("请先用一两句")
    assert [hit["id"] for hit in hub.search("嵌套.md")] == [saved.name]
    assert next(export.timeline(saved))["text"] == raw


@pytest.mark.parametrize("zh", [True, False])
def test_exports_keep_documents_and_guide_as_inert_disclosures_outside_the_question(tmp_path, zh):
    saved, body, raw = sample(tmp_path)
    page = export.export_html(saved, zh=zh)
    md = session.export_markdown(saved, zh=zh)
    label = "桌面端附加说明" if zh else "Desktop instructions"
    assert '<div class="you" dir="auto">帮我看看哪班船晚了</div>' in page
    assert 'href="#question-2">交接.csv<' in page
    assert "<title>Monthly review · NOIC</title>" in page
    assert page.count(label) == md.count(label) == 2
    assert "日报 · &lt;港口&gt;.txt" in page and "日报 · &lt;港口&gt;.txt" in md
    assert html.escape(body) in page and "<b>note</b>" not in page
    blocks = [t.content for t in MarkdownIt().parse(md) if t.type == "fence"]
    assert blocks == [body + "\n", "x" * 400 + "\n", "\n\n".join(instructions()) + "\n",
                      "🍐,梨\n", instructions()[0] + "\n"]
    assert next(export.timeline(saved))["text"] == raw


@pytest.mark.parametrize("text", [
    "【附件 · payload · 2 字节】\n梨",
    "【附件 · weird · 999999999999999999999999999999999 字节】\nhere",
    "look 【附件 · photos.txt · 1 字节】\nx",
    "【附件 · x.txt · 1 字节】\na\n\nmy own conclusion",
    "pasted example\n\n" + instructions()[0] + "\n\nthat is my question",
])
def test_ordinary_text_including_an_inexact_attachment_is_left_intact(tmp_path, text):
    d, _ = recorded(tmp_path, [{"kind": "user", "text": text}])
    assert f'<div class="you" dir="auto">{html.escape(text)}</div>' in export.export_html(d)
    assert text in session.export_markdown(d)


def test_offline_reader_opens_desktop_attachments_in_place_at_phone_width(tmp_path, chrome_page):
    saved, body, _ = sample(tmp_path)
    page = chrome_page
    page.set_viewport(320, 700)
    offline.open_export(page, export.export_html(saved, zh=True).encode())
    assert page.eval("document.querySelector('.question').innerText.includes('帮我看看')")
    assert not page.eval("document.querySelector('.question').innerText.includes('PlantUML')")
    assert page.eval("document.querySelectorAll('.question details').length") == 5
    page.eval("document.querySelector('.question details summary').click()")
    assert page.eval("document.querySelector('.question details[open] pre').textContent") == body
    assert page.eval("document.documentElement.scrollWidth === document.documentElement.clientWidth")
    assert not page.exceptions
