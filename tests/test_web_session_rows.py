"""Sidebar updates keep the row under a pointer or keyboard focus, including duplicate pins."""
from __future__ import annotations

import test_web_e2e as e2e
import test_web_timeline as timeline

page = timeline.page


def sessions(page):
    page.call("Emulation.setFocusEmulationEnabled", {"enabled": True})
    page.eval("""(() => {
      loadOverview = async () => view.overview;
      const row = (id, name) => ({id, title:name, asked:100, updated:100});
      const both = {...row("same", "Pinned"), pinned:true, project:"one"};
      const others = Array.from({length:59}, (_,i) => row("s"+i, "会话 "+i));
      const group = (path, sessions) => ({path, name:path || "Loose", sessions, count:sessions.length});
      view.overview.projects = [group("/one", [both,...others]), group("/two", [row("two", "Second")])];
      view.overview.no_project = group(null, [row("loose", "Loose")]);
      view.overview.pinned = [both];
      view.unfolded.add("/one");
      view.folded.clear();
      view.session = "s40";
      drawSessions();
      window.lookup = (id, list="project-list") =>
        $(list).querySelector('[data-menu="session:'+id+'"]').closest(".row");
    })()""")


def test_polling_reuses_rows_and_the_focused_copy_of_a_pin(page):
    sessions(page)
    page.eval("""window.focusedRow = lookup('same'); focusedRow.focus();
      window.other = lookup("s3"); window.head = document.querySelector(".proj-head");
      window.folder = head.parentElement;
      view.overview = structuredClone(view.overview);
      drawSessions()""")
    assert page.eval("document.activeElement === focusedRow && lookup('same') === focusedRow")
    assert page.eval("lookup('s3') === other && folder.isConnected && head.isConnected")
    assert page.eval("""(() => {
      const observer = new MutationObserver(() => {});
      observer.observe($("project-list"), {childList:true, subtree:true});
      drawSessions();
      const records = observer.takeRecords();
      observer.disconnect();
      return records.length;
    })()""") == 0
    page.eval("""view.overview.projects[0].sessions[35].busy = true; drawSessions()""")
    assert page.eval("document.activeElement === focusedRow && other.isConnected && head.isConnected")
    assert page.eval("document.querySelector('.proj .row') === lookup('s34')")
    assert page.eval("!!lookup('s34').querySelector('.working')")
    page.eval("view.overview.projects[0].sessions[0].title = 'Renamed'; drawSessions()")
    assert page.eval("document.activeElement === lookup('same')")
    assert page.eval("lookup('same').title") == "Renamed"
    assert page.eval("lookup('same','pinned-list').title") == "Renamed"


def test_poll_while_a_row_is_pressed_keeps_the_click_and_later_opens_the_correct_menu(page):
    sessions(page)
    page.eval("window.opened = null; openSession = async id => { opened = id; }")
    x, y = page.eval("""(() => {
      const rect = lookup("s1").getBoundingClientRect();
      return [rect.x+55, rect.y+rect.height/2];
    })()""")
    for kind in ("mousePressed", "mouseReleased"):
        if kind == "mouseReleased":
            page.eval("view.overview = structuredClone(view.overview); drawSessions()")
        page.call("Input.dispatchMouseEvent", {"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1})
    assert page.eval("opened") == "s1"
    page.eval("""view.overview.projects[0].sessions[2].pinned = true; drawSessions();
      lookup('s1').querySelector('button').click()""")
    assert "Unpin" in page.eval("document.querySelector('.pop').textContent")


def test_project_fold_keeps_its_keyboard_target_and_arrows_skip_collapsed_sections(page):
    sessions(page)
    page.eval("document.querySelector('.proj-head').focus()")
    enter(page)
    assert page.eval("document.activeElement === document.querySelector('.proj-head')")
    assert page.eval("document.activeElement.getAttribute('aria-expanded')") == "false"
    e2e._press(page, " ", 32)
    assert page.eval("document.activeElement.getAttribute('aria-expanded')") == "true"
    assert page.eval("Boolean(lookup('same'))")
    page.eval("$('conversations').classList.add('folded'); lookup('same','pinned-list').focus()")
    e2e._press(page, "ArrowDown", 40)
    assert page.eval("document.activeElement === lookup('same')")
    e2e._press(page, "ArrowUp", 38)
    assert page.eval("document.activeElement === lookup('same', 'pinned-list')")


def enter(page):
    # Native buttons activate on the Enter keypress, including the carriage return.
    params = {"key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13}
    page.call("Input.dispatchKeyEvent", {**params, "type": "keyDown", "text": "\r"})
    page.call("Input.dispatchKeyEvent", {**params, "type": "keyUp"})


def test_retry_expanding_a_group_and_restore_focus_to_the_revealed_row(page):
    sessions(page)
    page.eval("""(() => {
      view.session = null;
      view.unfolded.clear();
      const first = view.overview.projects[0];
      const every = first.sessions;
      first.sessions = every.slice(0, 6);
      window.tries = 0;
      loadOverview = async () => {
        if (!tries++) throw new Error("Temporary failure");
        first.sessions = every;
        drawSessions();
      };
      drawSessions();
      document.querySelector(".proj .all").focus();
    })()""")
    enter(page)
    page.wait_for("tries === 1 && !document.querySelector('.proj .all').disabled", timeout=3)
    assert page.eval("!view.unfolded.has('/one')")
    assert page.eval("document.activeElement === document.querySelector('.proj .all')")
    enter(page)
    page.wait_for("tries === 2 && document.querySelectorAll('.proj:first-child .row').length === 60")
    assert page.eval("document.activeElement === lookup('s5')")
    page.eval("document.querySelector('.proj .all').focus()")
    enter(page)
    assert page.eval("document.activeElement === document.querySelector('.proj .all')")


def test_keyboard_navigation_stays_clear_of_stacked_headings_in_a_short_sidebar(page):
    page.set_viewport(1240, 540)
    sessions(page)
    page.eval("lookup('s1').focus()")
    for _ in range(12):
        e2e._press(page, "ArrowDown", 40)
    assert page.eval("document.activeElement === lookup('s13')")
    assert page.eval("""(() => {
      const rect = document.activeElement.getBoundingClientRect();
      const box = $("sessions").getBoundingClientRect();
      return rect.bottom <= box.bottom + 1 && rect.top >= box.top
        && document.activeElement.contains(document.elementFromPoint(rect.x+45, rect.y+rect.height/2));
    })()""")
    for _ in range(5):
        e2e._press(page, "ArrowUp", 38)
    assert page.eval("document.activeElement === lookup('s8')")
    assert page.eval("""(() => {
      const row = document.activeElement.getBoundingClientRect();
      return row.top >= document.querySelector("#projects .side-head").getBoundingClientRect().bottom - 1;
    })()""")


def test_phone_sidebar_reaches_the_last_session_and_back_without_unfolding_the_page(page):
    page.call("Emulation.setTouchEmulationEnabled", {"enabled": True})
    page.set_viewport(360, 554)
    sessions(page)
    page.eval("""toggleSide(); lookup("s0").focus();
      window.rowExposed = () => {
        const target = document.activeElement;
        const rect = target.getBoundingClientRect();
        return target.contains(document.elementFromPoint(rect.x+44, rect.y+rect.height/2))
          && target.contains(document.elementFromPoint(rect.x+42, rect.bottom-5))
          && document.documentElement.scrollWidth === innerWidth;
      }""")
    page.wait_for("rowExposed()")
    page.eval("""for (let n = 0; n < 59; n++) document.activeElement.dispatchEvent(
      new KeyboardEvent("keydown", {key: "ArrowDown", bubbles:true}));""")
    page.wait_for("document.activeElement === lookup('two') && rowExposed()")
    page.eval("""for (let n = 0; n < 61; n++) document.activeElement.dispatchEvent(
      new KeyboardEvent("keydown", {key: "ArrowUp", bubbles:true}));""")
    page.wait_for("document.activeElement === lookup('loose','conversation-list') && rowExposed()")
    e2e._press(page, "ArrowUp", 38)
    assert page.eval("document.activeElement === lookup('same','pinned-list') && rowExposed()")


def test_loading_projects_moves_focus_once_and_ignores_repeated_key_presses(page):
    sessions(page)
    page.eval("""view.overview.projects_total = 4;
      window.tried = 0;
      loadOverview = async () => {
        tried++;
        await new Promise(resolve => { window.finish = resolve; });
        for (const path of ["three", "four"]) {
          view.overview.projects.push({path, name:path, sessions:[], count:0});
        }
        drawSessions();
      };
      drawSessions();
      document.querySelector(".all.projects").focus()""")
    enter(page)
    enter(page)
    assert page.eval("tried === 1 && document.activeElement === document.querySelector('.all.projects')")
    page.eval("finish()")
    page.wait_for("!document.querySelector('.all.projects')")
    assert page.eval("document.activeElement === document.querySelectorAll('.proj-head')[2]")


def test_landscape_sidebar_leaves_space_for_the_list_with_all_three_sections(page):
    page.call("Emulation.setTouchEmulationEnabled", {"enabled": True})
    page.set_viewport(812, 375)
    sessions(page)
    page.eval("toggleSide()")
    page.wait_for("$('side').getBoundingClientRect().x === 0")
    assert page.eval("""(() => {
      const box = $("sessions").getBoundingClientRect();
      const heads = [...$("sessions").querySelectorAll(".side-head")];
      const sticky = heads.filter(head => getComputedStyle(head).position === "sticky");
      return heads.length === 3 && box.height - sticky.reduce((n, h) => n + h.offsetHeight, 0) >= 100;
    })()""")
    page.eval("lookup('same','pinned-list').focus()")
    for _ in range(5):
        e2e._press(page, "ArrowDown", 40)
    assert page.eval("document.activeElement === lookup('s2')")
    assert page.eval("""(() => {
      const rect = document.activeElement.getBoundingClientRect();
      return [rect.top+3, rect.bottom-3].every(y =>
        document.activeElement.contains(document.elementFromPoint(rect.x+44, y)));
    })()""")
