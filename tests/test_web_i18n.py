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
