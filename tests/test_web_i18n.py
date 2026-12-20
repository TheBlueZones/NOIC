"""UI translations don't rewrite user data or rescan unrelated panes on each streamed token."""
from __future__ import annotations

import test_web_timeline as timeline

page = timeline.page


def frames(page):
    page.eval("new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))")


def test_names_matching_commands_stay_literal_in_sidebar_search_and_activity(page):
    page.eval("""(() => {
      const row = {id:"copy", title:"Delete", project:"Settings", updated:100, asked:100, busy:false};
      view.overview.projects = [{path:"/Settings", name:"Settings", count:1, sessions:[row]}];
      view.overview.pinned = [row];
      drawSessions();
      const get = api;
      api = (path, ...args) => path.startsWith("/api/workbench/tasks?")
        ? Promise.resolve({items:[{...row, busy:true}]}) : get(path, ...args);
      return freehandWorkbench.open("tasks");
    })()""")
    page.eval("freehandLanguage('zh')")
    frames(page)
    assert page.eval("document.querySelector('#project-list .proj-head .name').textContent") == "Settings"
    assert page.eval("document.querySelector('#pinned-list .meta').textContent") == "Settings"
    assert page.eval("document.querySelector('#project-list .row .name').textContent") == "Delete"
    assert page.eval("document.querySelector('#project-list .row').title") == "Delete"
    assert page.eval("document.querySelector('.act-title').textContent") == "Delete"
    assert page.eval("document.querySelector('.act-stop').title") == "停止"
    page.eval("""view.filter = 'del'; view.found = {q:'del', projects:[],
      hits:[{...view.overview.pinned[0], line:'Delete'}]}; drawSessions()""")
    frames(page)
    assert page.eval("document.querySelector('#session-search .row .line').textContent") == "Delete"
    assert page.eval("document.querySelector('#session-search .row .meta').textContent") == "Settings"
    assert page.eval("document.querySelector('#session-search .row .name').textContent") == "Delete"


def test_late_tooltips_and_replaced_text_translate_in_both_directions(page):
    page.eval("""(() => {
      const root = el("div", "pop");
      root.id = "i18n-menu";
      root.title = "Delete";
      const label = el("button", "", "Copy");
      label.setAttribute("aria-label", "Stop");
      root.append(label, el("code", "", "Delete"), el("span", "file-name", "Files"),
                  el("span", "literal", "constructor"));
      document.body.append(root);
      freehandLanguage("zh");
    })()""")
    assert page.eval("$('i18n-menu').title") == "删除"
    assert page.eval("Array.from($('i18n-menu').children, e => e.textContent)") == [
        "复制", "Delete", "Files", "constructor",
    ]
    page.eval("$('i18n-menu').firstChild.setAttribute('aria-label', 'Copy')")
    frames(page)
    assert page.eval("$('i18n-menu').firstChild.getAttribute('aria-label')") == "复制"
    page.eval("$('i18n-menu').firstChild.firstChild.nodeValue = 'Open'; $('i18n-menu').removeAttribute('title')")
    frames(page)
    assert page.eval("$('i18n-menu').firstChild.textContent") == "打开"
    page.eval("freehandLanguage('en')")
    assert page.eval("$('i18n-menu').firstChild.textContent") == "Open"
    assert page.eval("$('i18n-menu').firstChild.getAttribute('aria-label')") == "Copy"
    assert not page.eval("$('i18n-menu').hasAttribute('title')")


def test_new_message_text_does_not_revisit_the_sidebar_or_translate_model_output(page):
    timeline.draw(page, timeline.history(8))
    page.eval("freehandLanguage('zh')")
    frames(page)
    page.eval("""(() => {
      window.scans = 0;
      const walk = document.createTreeWalker;
      document.createTreeWalker = function(root,...args) {
        if ($("side").contains(root) || root.contains($("side"))) scans++;
        return walk.call(this, root,...args);
      };
      document.querySelector("#log .say").append(el("span", "stream-test", "Delete"));
      $("toasts").append(el("button", "control-test", "Copy"));
    })()""")
    frames(page)
    assert page.eval("document.querySelector('.control-test').textContent") == "复制"
    assert page.eval("document.querySelector('.stream-test').textContent") == "Delete"
    assert page.eval("scans") == 0


def test_new_localized_controls_leave_literal_models_branches_and_files_intact(page):
    page.eval("""freehandLanguage("zh"); (() => {
      const bar = el("div", "test-bar");
      bar.append(modelName("Files", "Files"), el("b", "model-checklist-name", "Copy"));
      const branch = el("button", "chip branch");
      branch.append(el("span", "", "Settings"));
      const control = el("button", "toggle", "Open");
      control.title = "Copy";
      bar.append(branch, control);
      $("dock").append(bar);
      control.firstChild.nodeValue = "Delete";
    })()""")
    frames(page)
    labels = "Array.from(document.querySelector('.test-bar').children, e => e.textContent)"
    assert page.eval(labels) == ["Files", "Copy", "Settings", "删除"]
    assert page.eval("document.querySelector('.test-bar .toggle').title") == "复制"
    page.eval("freehandLanguage('en'); freehandLanguage('zh'); freehandLanguage('en')")
    assert page.eval(labels) == ["Files", "Copy", "Settings", "Delete"]
    assert page.eval("document.querySelector('.test-bar .toggle').title") == "Copy"


def test_message_controls_translate_without_touching_the_draft_code_or_model_text(page):
    page.eval("input.value = 'Delete'; freehandLanguage('zh')")
    assert page.eval("input.getAttribute('aria-label')") == "发给模型的消息"
    assert page.eval("input.placeholder") == "问个问题，或描述你想完成的任务"
    events = timeline.history(1)
    events[0]["text"] = "Copy"
    events[1]["text"] = "Delete\n\n```text\nWrap lines\n```"
    timeline.draw(page, events)
    frames(page)
    assert page.eval("input.value") == "Delete"
    assert page.eval("document.querySelector('#log .say p').textContent") == "Delete"
    assert page.eval("document.querySelector('#log .you').textContent") == "Copy"
    assert page.eval("document.querySelector('#log pre code').textContent.trim()") == "Wrap lines"
    assert page.eval("document.querySelector('.you .acts .back').title") == "回到这条消息之前"
    assert page.eval("document.querySelector('.say .copy-all').title") == "复制回复"
    assert page.eval("document.querySelector('.foot .act:last-of-type').title") == "在新会话中分支"
    assert page.eval("document.querySelector('[data-copy]').getAttribute('aria-label')") == "复制代码"
    assert page.eval("document.querySelector('[data-wrap]').getAttribute('aria-label')") == "自动换行"
    page.eval("document.querySelector('[data-wrap]').click()")
    frames(page)
    assert page.eval("document.querySelector('[data-wrap]').title") == "取消自动换行"
    page.eval("freehandLanguage('en')")
    frames(page)
    assert page.eval("document.querySelector('[data-wrap]').title") == "Unwrap lines"
    assert page.eval("document.querySelector('.foot .act:last-of-type').title") == "Branch in new chat"
    assert page.eval("input.placeholder") == "Ask anything, or describe a task"
    assert page.eval("input.value") == "Delete"


def test_elapsed_sidebar_labels_change_language_without_translating_a_matching_project_name(page):
    page.eval("""(() => {
      const group = {name:"now", path:"/now", sessions:[], count:3};
      const now = Date.now()/1000;
      for (const [id, delay] of [["one", 20], ["two", 45*60], ["three", 3*86400]]) {
        group.sessions.push({id,title:"working", asked:now-delay,updated:now-delay,project:"now"});
      }
      view.overview.projects = [group];
      view.overview.pinned = [group.sessions[0]];
      drawSessions();
      window.labels = () => Array.from(document.querySelectorAll(".proj .row .meta"), e => e.textContent);
    })()""")
    assert page.eval("labels()") == ["now", "45m", "3d"]
    page.eval("freehandLanguage('zh')")
    assert page.eval("labels()") == ["刚刚", "45 分钟", "3 天"]
    assert page.eval("document.querySelector('#pinned-list .row .meta').textContent") == "now"
    assert page.eval("document.querySelector('#project-list .row .name').textContent") == "working"
    page.eval("freehandLanguage('en')")
    assert page.eval("labels()") == ["now", "45m", "3d"]


def test_calendar_labels_follow_language_without_replacing_answers_drafts_or_dates(page):
    timeline.draw(page, timeline.history(10))
    page.call("Emulation.setFocusEmulationEnabled", {"enabled": True})
    page.eval("""(() => {
      window.originalTime = log.querySelector('.foot time');
      window.originalDate = originalTime.dateTime;
      window.previousText = originalTime.textContent;
      window.stamp = new Date(originalDate);
      const row = {id:"earlier", title:"Nov 25, 02:16 AM", updated:stamp.getTime()/1000, asked:1};
      view.overview.projects = [{name:"2025", path:"/2025", sessions:[row], count:1}];
      drawSessions();
      input.value = 'Nov 25, 02:16 AM';
      document.querySelector('.timeline-mark').focus();
      log.scrollTop = 100;
      freehandLanguage("zh");
    })()""")
    frames(page)
    assert page.eval("""originalTime.isConnected && originalTime.dateTime === originalDate &&
        originalTime.textContent === stamp.toLocaleString("zh-CN",
            {month:"short",day:"numeric",hour:"2-digit",minute:"2-digit"}) &&
        originalTime.title === stamp.toLocaleString("zh-CN")""")
    assert page.eval("""document.querySelector(".proj .row .meta").textContent ===
        stamp.toLocaleDateString("zh-CN",{month:"short",day:"numeric"})""")
    assert page.eval("document.querySelector('.timeline-meta').textContent.includes("
                     "new Date(1732500000000).toLocaleString('zh-CN'))")
    assert page.eval("document.activeElement.matches('.timeline-mark') && log.scrollTop === 100")
    page.eval("freehandLanguage('en')")
    assert page.eval("originalTime.isConnected && originalTime.textContent === previousText")
    assert page.eval("input.value") == page.eval("document.querySelector('.proj .row .name').textContent") == (
        "Nov 25, 02:16 AM")
