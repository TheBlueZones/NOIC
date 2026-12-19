"""Read markers survive short turns, background windows and long scrollback, without model calls."""
from __future__ import annotations

import test_web_timeline as timeline

page = timeline.page


def populate(page):
    page.call("Emulation.setFocusEmulationEnabled", {"enabled": True})
    page.eval("""(() => {
      loadOverview = async () => view.overview;
      const row = (id, busy = false) => ({id, title: id, busy, updated: 100.25, asked: 100});
      const group = (path, sessions) => ({path, name: path, sessions, count:sessions.length});
      const [first, active, folded] = [row("a"), row("b", true), row("c", true)];
      view.overview.projects = [group("/one", [first, active]), group("/two", [folded])];
      view.overview.no_project = group(null, [row("solo")]);
      view.overview.pinned = [active];
      view.folded.add("/two");
      const write = Storage.prototype.setItem;
      window.writes = 0;
      Storage.prototype.setItem = function(key, value) {
        if (key === "noic.seen") writes++;
        return write.call(this, key, value);
      };
      window.rows = {first, active, folded};
      drawSessions();
    })()""")


def test_first_poll_is_one_write_even_with_pinned_duplicates_and_folded_sessions(page):
    populate(page)
    assert page.eval("writes") == 1
    # A running session can finish with the very same timestamp on a coarse filesystem.
    assert page.eval("seen") == {"a": 100.25, "b": 0, "c": 0, "solo": 100.25}
    page.eval("rows.active.busy = rows.folded.busy = false; rows.first.updated = 100.35; drawSessions()")
    assert page.eval("document.title.startsWith('✓')")
    assert page.eval("document.querySelector('#inbox .badge').textContent") == "3"
    assert page.eval("document.querySelectorAll('#sessions .dot.unread').length") == 4
    page.eval("view.session = 'a'; drawSessions(); drawSessions()")
    assert page.eval("seen.a") == 100.35
    assert page.eval("document.querySelector('#inbox .badge').textContent") == "2"
    assert page.eval("writes") == 2


def test_visible_session_waits_for_the_latest_lines_before_clearing_a_badge(page):
    populate(page)
    page.eval("view.session = 'a'")
    timeline.draw(page, timeline.history(16))
    page.eval("log.scrollTop = 20; followScroll(); rows.first.updated = 105; drawSessions()")
    assert not page.eval("nearBottom()")
    assert page.eval("document.querySelector('.row.current').classList.contains('unread')")
    assert page.eval("seen.a") == 100.25
    page.eval("$('latest').click()")
    page.wait_for("seen.a === 105", timeout=3)
    assert not page.eval("document.querySelector('.row.current').classList.contains('unread')")
    page.eval("view.state = {busy: true}; rows.first.updated = 106; drawSessions()")
    assert page.eval("seen.a") == 105
    page.eval("view.state = null; view.reconnecting = true; drawSessions()")
    assert page.eval("seen.a") == 105
    # The overview can arrive ahead of the reply. Only acknowledge a version rendered by the live session.
    page.eval("view.reconnecting = false; view.state = {id:'a', updated:105}; drawSessions()")
    assert page.eval("seen.a") == 105
    page.eval("view.state.updated = 106; drawSessions()")
    assert page.eval("seen.a") == 106
    page.eval("delete seen.a; rows.first.updated = 107; drawSessions()")
    assert page.eval("seen.a") == 106
    assert page.eval("document.querySelector('.row.current').classList.contains('unread')")


def test_overlays_and_background_windows_leave_the_last_answer_unread(page):
    populate(page)
    page.set_viewport(390, 760)
    page.eval("view.session = 'a'; toggleSide(); rows.first.updated = 111; drawSessions()")
    assert page.eval("seen.a") == 100.25
    page.eval("toggleSide()")
    page.wait_for("seen.a === 111", timeout=3)
    page.eval("openDrawer('files', 'Files', [], []); rows.first.updated = 112; drawSessions()")
    assert page.eval("seen.a") == 111
    page.eval("closeDrawer()")
    page.wait_for("seen.a === 112", timeout=3)
    page.eval("dialog.showModal(); rows.first.updated = 113; drawSessions()")
    assert page.eval("seen.a") == 112
    page.eval("dialog.close()")
    page.wait_for("seen.a === 113", timeout=3)
    page.eval("document.hasFocus = () => false; rows.first.updated = 114; drawSessions()")
    assert page.eval("seen.a") == 113
    page.eval("delete document.hasFocus; dispatchEvent(new Event('focus'))")
    page.wait_for("seen.a === 114", timeout=3)


def test_another_window_reviewing_clears_badges_without_forgetting_other_sessions(page):
    populate(page)
    page.eval("rows.active.busy = rows.folded.busy = false; rows.active.updated = 103; drawSessions()")
    assert page.eval("document.querySelector('#inbox .badge').textContent") == "2"
    page.eval("""dispatchEvent(new StorageEvent("storage", {key:"noic.seen",
      oldValue: JSON.stringify({b: 0}), newValue: JSON.stringify({b: 103, other: 80})}))""")
    assert page.eval("document.querySelector('#inbox .badge').textContent") == "1"
    page.eval("view.session = 'c'; drawSessions()")
    assert page.eval("JSON.parse(localStorage.getItem('noic.seen'))") == {
        "a": 100.25, "b": 103, "c": 100.25, "solo": 100.25, "other": 80,
    }
    assert not page.eval("document.title.startsWith('✓')")


def test_activity_reviews_only_the_displayed_versions_and_undo_preserves_newer_reads(page):
    populate(page)
    page.eval("""(() => {
      const get = api;
      api = (path, ...rest) => path.startsWith("/api/workbench/tasks?")
        ? Promise.resolve({items: structuredClone(Object.values(rows))}) : get(path, ...rest);
      rows.active.busy = rows.folded.busy = false;
      rows.first.updated = 100.5;
      rows.folded.status = "error";
      drawSessions();
      return freehandWorkbench.open("tasks");
    })()""")
    assert page.eval("document.querySelectorAll('.act-card:not(.leaving)').length") == 3
    page.eval("writes = 0; document.querySelector('.act-all').click()")
    assert page.eval("writes") == 1
    assert page.eval("seen") == {"a": 100.5, "b": 100.25, "c": 100.25, "solo": 100.25}
    page.eval("""rows.first.updated = 100.55; drawSessions()""")
    assert page.eval("document.querySelector('#inbox .badge').textContent") == "1"
    page.eval("""markSeen("a", 100.55); drawSessions(); writes = 0;
      [...document.querySelectorAll('#toasts button')].find(b => b.textContent === 'Undo').click()""")
    assert page.eval("writes") == 1
    assert page.eval("seen") == {"a": 100.55, "b": 0, "c": 0, "solo": 100.25}
    page.wait_for("document.querySelectorAll('.act-card:not(.leaving)').length === 2")


def test_two_tabs_review_sessions_before_the_other_window_receives_the_storage_event(page):
    populate(page)
    page.eval("rows.active.busy = rows.folded.busy = false; drawSessions()")
    assert page.eval("freehandStorage.flush()")
    page.call("Runtime.evaluate", {"expression": "window.peer = window.open(location.href)", "userGesture": True})
    try:
        page.wait_for("!!peer && !!peer.drawSessions && !!peer.document.querySelector('.welcome')")
        # Both writes take place in one event-loop turn, so neither tab has processed the other's notification.
        page.eval("""markSeen('c', 101); drawSessions(); peer.markSeen('b', 102); peer.drawSessions()""")
        page.wait_for("seen.b === 102", timeout=4)
        expected = {"a": 100.25, "b": 102, "c": 101, "solo": 100.25}
        assert page.eval("seen") == expected
        assert page.eval("JSON.parse(localStorage.getItem('noic.seen'))") == expected
        assert page.eval("JSON.parse(peer.localStorage.getItem('noic.seen'))") == expected
        assert page.eval("document.querySelector('#inbox .badge').hidden")
        # A slower tab with an older version must not move this session backwards either.
        page.eval("markSeen('c', 104); drawSessions(); peer.markSeen('c', 103); peer.drawSessions()")
        page.wait_for("JSON.parse(peer.localStorage.getItem('noic.seen')).c === 104", timeout=4)
        assert page.eval("Promise.all([freehandStorage.flush(), peer.freehandStorage.flush()])") == [True, True]
        expected["c"] = 104
        assert page.eval("api('/api/workbench/state').then(s => JSON.parse(s['noic.seen']))") == expected
    finally:
        page.eval("peer?.close()")


def test_activity_uses_a_first_poll_baseline_for_sessions_beyond_the_sidebar_limit(page):
    populate(page)
    page.eval("""(() => {
      const get = api;
      api = (path, ...rest) => path.startsWith("/api/workbench/tasks?")
        ? Promise.resolve({items: [
          {id:"older", updated:5, title:"Older session", seen:0},
          {id:"changed", updated:7.5, title:"Updated session", seen:7},
        ]}) : get(path, ...rest);
      return freehandWorkbench.open("tasks");
    })()""")
    assert page.eval("[...document.querySelectorAll('.act-card')].map(card => card.dataset.id)") == ["changed"]
    assert page.eval("[seen.older, seen.changed]") == [5, 7]


def test_smooth_return_follows_incoming_text_but_does_not_acknowledge_before_arrival(page):
    populate(page)
    page.call("Emulation.setEmulatedMedia",
              {"features": [{"name": "prefers-reduced-motion", "value": "no-preference"}]})
    page.eval("view.session = 'a'")
    timeline.draw(page, timeline.history(24))
    assert page.eval("""(() => {
      log.scrollTop = 0;
      followScroll();
      rows.first.updated = 120;
      $("latest").click();
      drawSessions();
      return view.stuck && fromBottom() > 150 && seen.a === 100.25;
    })()""")
    page.wait_for("fromBottom() < 2 && seen.a === 120", timeout=5)


def test_a_delayed_save_cannot_reopen_a_newer_review_and_undo_is_conditional(page):
    populate(page)
    assert page.eval("freehandStorage.flush()")
    page.call("Runtime.evaluate", {"expression": "window.peer = window.open(location.href)", "userGesture": True})
    try:
        page.wait_for("!!peer && !!peer.drawSessions && !!peer.document.querySelector('.welcome')")
        page.eval("""window.realFetch = fetch;
          window.savedMarker = () => api('/api/workbench/state').then(s => JSON.parse(s['noic.seen']).a);
          window.delay = (version, undo) => {
            fetch = (path, options) => {
              if (path !== '/api/workbench/state' || !options?.body) return realFetch(path, options);
              return new Promise(resolve => {
                window.resume = () => { fetch = realFetch; resolve(realFetch(path, options)); };
              });
            };
            if (undo) unmarkSeen("a", version); else markSeen("a", version);
            drawSessions();
            window.saving = freehandStorage.flush();
          }""")
        page.eval("delay(106,false)")
        page.wait_for("typeof resume === 'function'")
        assert page.eval("peer.markSeen('a',107); peer.drawSessions(); peer.freehandStorage.flush()")
        assert page.eval("savedMarker()") == 107
        assert page.eval("resume(); saving")
        assert page.eval("savedMarker()") == 107
        page.wait_for("seen.a === 107")
        page.eval("resume = null; delay(101,true)")
        page.wait_for("typeof resume === 'function'")
        assert page.eval("peer.markSeen('a',110); peer.drawSessions(); peer.freehandStorage.flush()")
        assert page.eval("resume(); saving")
        assert page.eval("savedMarker()") == 110
        page.wait_for("seen.a === 110")
        assert page.eval("unmarkSeen('a',102); drawSessions(); freehandStorage.flush()")
        assert page.eval("savedMarker()") == 102
    finally:
        page.eval("peer?.close()")
