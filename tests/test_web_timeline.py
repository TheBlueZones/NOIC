"""Conversation navigation and nested scrolling in a real browser, without model calls."""
from __future__ import annotations

import json
import threading

import pytest

import test_web_e2e as e2e
from freehand import server


@pytest.fixture()
def page(tmp_path, isolated_home, chrome_binary):
    page = e2e.CDPPage(chrome_binary)
    httpd, hub = server.make_server(tmp_path, 0)
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    try:
        page.navigate(server.address(httpd, hub))
        page.wait_for("Boolean(view.overview) && document.querySelector('#log .welcome') !== null")
        page.call("Emulation.setEmulatedMedia", {"features": [{"name": "prefers-reduced-motion", "value": "reduce"}]})
        yield page
        assert not page.exceptions
    finally:
        page.close()
        httpd.shutdown()
        httpd.server_close()


def history(count):
    events = []
    for i in range(count):
        at = 1732500000 + i * 120
        events.extend([
            {"type": "user", "n": i, "at": at, "text": f"问题 {i + 1} <img src=x onerror=alert(1)>"},
            {"type": "assistant", "at": at + 1, "text": "\n\n".join([f"Answer {i + 1}"] * 8)},
            {"type": "turn_end", "at": at + 2, "status": "done"},
        ])
    return events


def draw(page, events):
    page.eval(f"drawHistory({json.dumps(events)})")
    turns = sum(1 for event in events if event.get("type") == "user" and not event.get("queued"))
    # a single turn has no rail beside it (nothing to navigate between); the rail of several is drawn a frame on
    page.wait_for("!document.querySelector('.timeline').hidden" if turns > 1
                  else f"document.querySelectorAll('#log > .you').length === {turns}")
    if turns < 2:                                         # the same frame the rail would have been drawn in
        page.eval("new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))")


def hover(page, selector):
    x, y = page.eval("(() => { const r = document.querySelector(" + json.dumps(selector)
                     + ").getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()")
    page.call("Input.dispatchMouseEvent", {"type": "mouseMoved", "x": x, "y": y})


def test_turn_previews_jump_follow_scroll_and_clear(page):
    draw(page, history(4))
    page.wait_for("document.querySelectorAll('.timeline-mark').length === 4")
    assert page.eval("document.querySelector('.timeline-mark[aria-current]').dataset.start") == "3"
    hover(page, '.timeline-mark[data-start="1"]')
    page.wait_for("!document.querySelector('.timeline-preview').hidden")
    assert "2 of 4" in page.eval("document.querySelector('.timeline-meta').textContent")
    assert "问题 2 <img" in page.eval("document.querySelector('.timeline-title').textContent")
    assert "2024" in page.eval("document.querySelector('.timeline-meta').textContent")
    assert not page.eval("document.querySelector('.timeline-preview img')")
    page.eval("document.querySelector('.timeline-mark[data-start=\"1\"]').click()")
    page.wait_for("document.querySelector('.timeline-mark[aria-current]').dataset.start === '1'")
    assert page.eval("!view.stuck && document.querySelector('.timeline-preview').hidden")
    assert page.eval("Math.abs(log.children[2].getBoundingClientRect().top - log.getBoundingClientRect().top) < 70")
    top = page.eval("log.scrollTop")
    page.eval("show({type:'text', delta:'Text arriving while reading an older turn'}); scheduleRender()")
    page.wait_for("!view.pendingRender")
    assert page.eval("log.scrollTop") == top
    page.eval("toBottom()")
    page.wait_for("document.querySelector('.timeline-mark[aria-current]').dataset.start === '3'")
    # A replayed echo is not another navigation point; another message with the same text is.
    page.eval("show({type:'user', n:3, text:'duplicate'}); show({type:'user', n:4, text:'duplicate'})")
    page.wait_for("document.querySelectorAll('.timeline-mark').length === 5")
    draw(page, history(2))  # rewinding or switching sessions replaces, rather than appends to, the rail
    page.wait_for("document.querySelectorAll('.timeline-mark').length === 2")
    hover(page, '.timeline-mark[data-start="0"]')
    page.eval("clearSession()")
    page.wait_for("document.querySelector('.timeline').hidden && document.querySelector('.timeline-preview').hidden")


def test_long_chat_groups_preview_list_keyboard_and_mobile(page):
    draw(page, history(143))
    page.wait_for("document.querySelector('.timeline-mark[aria-current]')?.dataset.start === '142'")
    # A compact column: earlier turns fold into equal bars from the start, the latest keep their own dots.
    marks = page.eval("[...document.querySelectorAll('.timeline-mark')].map(m => "
                      "[m.classList.contains('group'), +m.dataset.start, +m.dataset.end])")
    bars = [m for m in marks if m[0]]
    size = bars[0][2] - bars[0][1] + 1
    assert size > 1 and all(m[2] - m[1] + 1 == size for m in bars)
    assert marks[:len(bars)] == bars and bars[0][1] == 0
    assert [m[1] for m in marks[len(bars):]] == list(range(len(bars) * size, 143))
    assert len(marks) - len(bars) >= 2
    assert page.eval("document.querySelector('.timeline-marks').getBoundingClientRect().height") <= 180
    hover(page, '.timeline-mark[data-start="0"]')
    page.wait_for(f"document.querySelectorAll('.timeline-row').length === {size}")
    assert f"{size} turns" in page.eval("document.querySelector('.timeline-meta').textContent")
    # The preview stays open across the gap, and its own list can scroll.
    hover(page, '.timeline-list')
    page.eval("document.querySelector('.timeline-list').scrollTop = 90")
    assert page.eval("!document.querySelector('.timeline-preview').hidden")
    page.eval(f"document.querySelectorAll('.timeline-row')[{size - 2}].click()")
    hover(page, '#input')
    # Reading inside a folded run lights its bar; the rail does not reshuffle under the reader.
    page.wait_for("document.querySelector('.timeline-mark[aria-current]')?.dataset.start === '0'")
    assert page.eval("document.querySelector('.timeline-mark[aria-current]').classList.contains('group')")
    assert page.eval("document.querySelectorAll('.timeline-mark').length") == len(marks)
    page.eval("document.querySelector('.timeline-mark[aria-current]').focus()")
    e2e._press(page, "End", 35)
    assert page.eval("document.activeElement.dataset.start") == "142"
    e2e._press(page, "Home", 36)
    assert page.eval("document.activeElement.classList.contains('group')")
    e2e._press(page, "ArrowRight", 39)
    assert page.eval("document.activeElement.classList.contains('timeline-row')")
    page.eval("document.dispatchEvent(new KeyboardEvent('keydown', {key:'Escape', isComposing:true}))")
    assert page.eval("!document.querySelector('.timeline-preview').hidden")
    e2e._press(page, "Escape", 27)
    assert page.eval("document.querySelector('.timeline-preview').hidden && "
                     "document.activeElement.classList.contains('timeline-mark')")
    for width, height in [(390, 600), (740, 460)]:
        page.set_viewport(width, height)
        page.eval("document.activeElement.blur()")
        page.wait_for("document.querySelector('.timeline').getBoundingClientRect().bottom <= "
                      "log.getBoundingClientRect().bottom")
        hover(page, '.timeline-mark[aria-current]')
        page.wait_for("!document.querySelector('.timeline-preview').hidden")
        assert page.eval("(() => { const r = document.querySelector('.timeline-preview').getBoundingClientRect();"
                         "return r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight; })()")
        assert page.eval("document.documentElement.scrollWidth <= innerWidth")


def work_history():
    events = [{"type": "user", "n": 0, "at": 1732500000, "text": "Run commands"}]
    for i in range(24):
        events.append({"type": "tool", "name": "bash", "args": {"command": f"echo {i}"}, "ok": True,
                       "at": 1732500001 + i, "output": "\n".join(f"output line {k}" for k in range(150))})
    events.extend([{"type": "assistant", "text": "All done", "at": 1732500030},
                   {"type": "turn_end", "at": 1732500031, "status": "done"}])
    return events


def test_work_and_output_have_independent_bounded_scroll_areas(page):
    draw(page, work_history())
    page.eval("document.querySelector('.turn').open = true; document.querySelector('.work').open = true; "
              "document.querySelector('.step').open = true; view.stuck = false; log.scrollTop = 0")
    page.wait_for("document.querySelector('.turn > .body').clientHeight > 0")
    page.eval("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))")
    page.eval("view.stuck = false; log.scrollTop = 0")
    assert "Worked for" in page.eval("document.querySelector('.turn > summary').textContent")
    assert page.eval("document.querySelector('.turn > .body').clientHeight") <= 320
    assert page.eval("document.querySelector('.step pre').getBoundingClientRect().height") <= 200
    assert page.eval("document.querySelector('.turn > .body').scrollHeight") > 400
    assert page.eval("document.querySelector('.step pre').scrollHeight") > 2000
    outer_top = page.eval("log.scrollTop")
    x, y = page.eval("(() => { const r = document.querySelector('.step pre').getBoundingClientRect(); "
                     "return [r.left + 50, r.top + 50]; })()")
    wheel = {"type": "mouseWheel", "x": x, "y": y, "deltaX": 0, "deltaY": 180}
    page.call("Input.dispatchMouseEvent", wheel)
    page.wait_for("document.querySelector('.step pre').scrollTop > 0")
    assert page.eval("document.querySelector('.turn > .body').scrollTop") == 0
    assert page.eval("log.scrollTop") == outer_top
    page.eval("document.querySelector('.step pre').scrollTop = 1e6")
    page.call("Input.dispatchMouseEvent", wheel)
    assert page.eval("log.scrollTop") == outer_top
    assert page.eval("document.querySelector('.turn > .body').scrollTop") == 0
    page.eval("document.querySelector('.turn > .body').scrollTop = 1e6")
    assert page.eval("document.querySelector('.turn > .body').scrollTop") > 0
    # The summary remains outside the scrollport, available to collapse it at any inner scroll offset.
    page.eval("document.querySelector('.turn > summary').click()")
    assert not page.eval("document.querySelector('.turn').open")
    page.set_viewport(390, 460)
    page.eval("document.querySelector('.turn').open = true")
    assert page.eval("document.querySelector('.turn > .body').clientHeight") <= 230
    assert page.eval("document.querySelector('.step pre').getBoundingClientRect().height") <= 161


def test_live_output_does_not_drag_reader_back_to_bottom(page):
    page.eval("drawHistory([{type:'user', n:0, text:'Working'}], true); "
              "show({type:'tool_start', name:'bash', args:{command:'long-running command'}}); foldLive(); "
              "for (const d of log.querySelectorAll('details')) d.open = true; "
              "show({type:'tool_output', delta:'line\\n'.repeat(160)})")
    page.wait_for("view.tool.output.clientHeight > 0 && view.tool.output.scrollTop > 0")
    page.eval("view.tool.output.scrollTop = 30; show({type:'tool_output', delta:'more\\n'})")
    assert page.eval("view.tool.output.scrollTop") == 30
    page.eval("view.tool.output.scrollTop = view.tool.output.scrollHeight; "
              "show({type:'tool_output', delta:'tail\\n'})")
    assert page.eval("view.tool.output.scrollHeight - view.tool.output.clientHeight - view.tool.output.scrollTop") < 2
    assert page.eval("document.querySelector('.turn > .body').clientHeight") <= 320


def test_find_reveals_matches_inside_both_scroll_areas(page):
    draw(page, work_history())
    page.eval("openFind(); $('findtext').value = 'output line 149'; findMatches()")
    page.wait_for("finder.ranges.length === 24")
    assert page.eval("""(() => {
      const range = finder.ranges[finder.at], r = range.getBoundingClientRect();
      const output = range.startContainer.parentElement.getBoundingClientRect();
      const work = document.querySelector('.turn > .body').getBoundingClientRect();
      const outer = log.getBoundingClientRect();
      return [output, work, outer].every(b => r.top >= b.top && r.bottom <= b.bottom);
    })()""")


def test_replaying_many_turns_measures_the_finished_log_instead_of_every_paragraph(page):
    tools = work_history()
    tools[0]["n"] = 48
    events = history(48) + tools
    page.eval(f"window.savedTurns = {json.dumps(events)}")
    page.call("Performance.enable")

    def layouts():
        return next(m["value"] for m in page.call("Performance.getMetrics")["metrics"] if m["name"] == "LayoutCount")

    before = layouts()
    reads = page.eval("""(() => {
      const height = Object.getOwnPropertyDescriptor(Element.prototype, "scrollHeight").get;
      let reads = 0;
      Object.defineProperty(log, "scrollHeight", {
        configurable: true, get() { reads++; return height.call(this); }
      });
      try { drawHistory(savedTurns); return reads; } finally { delete log.scrollHeight; }
    })()""")
    assert reads <= 8
    # Reading a selection in a fresh, still detached reply also used to force layout once per turn.
    assert layouts() - before < 20
    assert page.eval("fromBottom()") < 2
    assert page.eval("document.querySelectorAll('#log > .you').length") >= 48
    assert page.eval("Boolean(document.querySelector('#log .step'))")


def test_live_messages_commands_and_external_refreshes_leave_an_older_turn_in_sight(page, tmp_path):
    from test_web_feel import session
    session(page, tmp_path)
    draw(page, history(16))
    page.eval("log.scrollTop = 110; followScroll()")
    assert not page.eval("nearBottom()")
    page.eval("show({type:'user', n:17, text:'Sent elsewhere'})")
    assert page.eval("log.scrollTop") == 110
    assert page.eval("view.unseenContent && !$('latest').hidden")
    page.eval("show({type:'shell', command:'echo ok', rc:0, output:'ok'})")
    assert page.eval("log.scrollTop") == 110
    page.eval("show({type:'external', state:{...view.state, busy:false}, history:" + json.dumps(history(18)) + "})")
    page.eval("new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))")
    assert page.eval("log.scrollTop") == 110
    assert page.eval("!nearBottom() && view.unseenContent && !$('latest').hidden")
    page.eval("$('latest').click()")
    page.wait_for("nearBottom() && fromBottom() < 2 && !view.unseenContent")


def test_broken_timestamps_do_not_hide_later_replies_or_break_following(page):
    events = history(3)
    events[2]["at"] = 1e30
    draw(page, events)
    assert page.eval("document.querySelectorAll('#log .say.final').length") == 3
    assert page.eval("document.querySelectorAll('#log .say.final .foot time').length") == 2
    assert page.eval("!view.replaying && nearBottom() && fromBottom() < 2")
    # Timestamps remain in the local calendar and format, including at the day boundary.
    assert page.eval("""(() => {
      const date = new Date(Date.now() - 14 * 86400000);
      return when(date.valueOf()/1000) === date.toLocaleDateString(undefined, {month:"short", day:"numeric"})
        && when(1e30) === "";
    })()""")


def test_own_send_follows_only_if_the_reader_has_not_moved_before_acknowledgment(page, tmp_path):
    from test_web_feel import session
    session(page, tmp_path)
    draw(page, history(16))
    page.eval("""(() => {
      const get = api;
      api = (url, ...args) => {
        if (url === at("message") || url === at("shell")) {
          return new Promise(done => { window.ack = () => done({result:"started"}); });
        }
        return get(url, ...args);
      };
      log.scrollTop = 200;
      followScroll();
      input.value = "Continue";
      window.sent = send();
    })()""")
    page.wait_for("!!window.ack")
    page.eval("ack(); window.sent")
    page.wait_for("nearBottom() && fromBottom() < 2")
    page.eval("""(() => {
      window.ack = null;
      log.scrollTop = 200;
      followScroll();
      input.value = "!echo example";
      window.sent = send();
    })()""")
    page.wait_for("!!window.ack")
    page.eval("log.scrollTop = 80; followScroll(); ack(); window.sent")
    assert page.eval("!nearBottom() && log.scrollTop === 80")


def test_streaming_inside_a_reply_does_not_rewrite_the_timeline_controls(page):
    draw(page, history(32))
    page.wait_for("document.querySelector('.timeline-mark[aria-current]')?.dataset.start === '31'")
    count = page.eval("""(async () => {
      const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
      await frame();
      const rail = document.querySelector(".timeline");
      const writes = [];
      const observer = new MutationObserver(changes => writes.push(...changes));
      observer.observe(rail, {attributes:true, subtree:true, attributeFilter:["aria-current","tabindex"]});
      const text = document.querySelector("#log .say.final p").firstChild;
      for (let i=0; i<4; i++) {
        text.nodeValue += ".";
        await frame();
      }
      await frame(); await frame();
      observer.disconnect();
      return writes.length;
    })()""")
    assert count == 0


def test_timeline_accessibility_and_return_button_follow_language_without_translating_the_question(page):
    events = history(4)
    events[0]["text"] = "Delete"
    page.call("Emulation.setFocusEmulationEnabled", {"enabled": True})
    draw(page, events)
    page.eval("view.session = 'title'; freehandLanguage('zh')")
    assert page.eval("document.querySelector('.timeline').getAttribute('aria-label')") == "会话轮次"
    assert page.eval("document.querySelector('.timeline-mark').getAttribute('aria-label')") == "第 1 轮，Delete"
    page.eval("document.querySelector('.timeline-mark').focus()")
    page.wait_for("document.querySelector('.timeline-meta')?.textContent.includes('第 1 轮，共 4 轮')")
    assert page.eval("document.querySelector('.timeline-title').textContent") == "Delete"
    page.eval("log.scrollTop=0; followScroll(); show({type:'text', delta:'Later reply'})")
    page.wait_for("$('latest').textContent.includes('有新内容')")
    page.eval("freehandLanguage('en')")
    assert page.eval("document.querySelector('.timeline-mark').getAttribute('aria-label')") == "Turn 1: Delete"
    assert page.eval("$('latest').textContent") == "New content · Back to latest ↓"


def test_new_turn_keeps_keyboard_focus_on_an_earlier_group_and_catches_up_after_leaving(page):
    page.call("Emulation.setFocusEmulationEnabled", {"enabled": True})
    draw(page, history(48))
    page.eval("document.querySelector('.timeline-mark.group').focus()")
    e2e._press(page, "ArrowRight", 39)
    page.wait_for("document.activeElement.classList.contains('timeline-row')")
    page.eval("""window.earlier = document.activeElement;
      show({type:"user", n:48, text:"new prompt", at:1732600000})""")
    page.wait_for("Boolean(document.querySelector('.timeline-mark[data-start=\"48\"]'))")
    assert page.eval("document.activeElement === earlier && !earlier.closest('.timeline-preview').hidden")
    assert "of 49" in page.eval("document.querySelector('.timeline-meta').textContent")
    page.eval("document.querySelector('#input').focus()")
    page.wait_for("document.querySelector('.timeline-preview').hidden")
    assert page.eval("document.activeElement.id") == "input"
    assert page.eval("document.querySelector('.timeline-marks').getBoundingClientRect().height") <= 180
