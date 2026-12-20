"""How the page answers the hand: what opens moves in, what is done can be undone, and nothing is left half-said."""
from __future__ import annotations

import json

import browser_ui as ui
import test_web_timeline as timeline
from freehand import session as sessions

page = timeline.page

MOTION = {"features": [{"name": "prefers-reduced-motion", "value": "no-preference"}]}
STILL = {"features": [{"name": "prefers-reduced-motion", "value": "reduce"}]}
RUNNING = "(node) => node.getAnimations().filter(a => a.playState === 'running').map(a => a.animationName "
RUNNING += "|| a.transitionProperty)"


def moving(page, selector):
    return page.eval(f"({RUNNING})(document.querySelector({json.dumps(selector)}))")


def session(page, folder):
    """A session of this page's own, made without a model call."""
    sessions.set_trust(folder, True)
    page.eval("api('/api/sessions', {}).then((made) => openSession(made.id)).then(() => true)")
    page.wait_for("Boolean(view.session && view.state)")
    return page.eval("view.session")


def test_a_menu_grows_from_its_control_and_a_dialog_comes_forward(page, tmp_path):
    page.call("Emulation.setEmulatedMedia", MOTION)
    session(page, tmp_path)
    ui.click(page, "#more")
    page.wait_for("Boolean(document.querySelector('.pop'))")
    assert "pop-in" in moving(page, ".pop")
    # from the side it opened on, at the middle of the button: below the header, so from its top edge
    assert page.eval("document.querySelector('.pop').style.transformOrigin").endswith(" top")
    page.eval("closeMenus()")
    ui.click(page, "#model")
    page.wait_for("Boolean(document.querySelector('.pop.models'))")
    assert page.eval("document.querySelector('.pop.models').style.transformOrigin").endswith(" bottom")
    page.eval("closeMenus()")

    ui.click(page, "#settings")
    page.wait_for("dialog.open")
    assert "opacity" in moving(page, "#dialog")
    page.wait_for("getComputedStyle(dialog).opacity === '1'")
    page.eval("dialog.close()")
    # closed, it fades for a moment but is out of the pointer's way at once: the page under it takes the click
    assert page.eval("!dialog.open && getComputedStyle(dialog).pointerEvents === 'none'")
    ui.click(page, "#input")
    assert page.eval("document.activeElement.id") == "input"

    page.eval("toast('saved')")
    assert "toast-in" in moving(page, ".toast")
    page.wait_for("document.querySelector('.toast.out') !== null", timeout=5)
    page.wait_for("document.querySelector('.toast') === null", timeout=5)


def test_reduced_motion_leaves_everything_still(page, tmp_path):
    page.call("Emulation.setEmulatedMedia", STILL)
    session(page, tmp_path)
    ui.click(page, "#more")
    page.wait_for("Boolean(document.querySelector('.pop'))")
    assert moving(page, ".pop") == []
    page.eval("closeMenus()")
    ui.click(page, "#settings")
    page.wait_for("dialog.open")
    assert moving(page, "#dialog") == [] and page.eval("getComputedStyle(dialog).opacity") == "1"
    page.eval("dialog.close(); toast('saved')")
    assert moving(page, ".toast") == []


def test_buttons_give_under_the_pointer(page):
    page.call("Emulation.setEmulatedMedia", MOTION)
    at = page.eval("(() => { const r = $('settings').getBoundingClientRect(); "
                   "return [r.x + r.width / 2, r.y + r.height / 2]; })()")
    page.call("Input.dispatchMouseEvent", {"type": "mouseMoved", "x": at[0], "y": at[1]})
    page.call("Input.dispatchMouseEvent", {"type": "mousePressed", "x": at[0], "y": at[1], "button": "left",
                                           "clickCount": 1})
    try:
        page.wait_for("getComputedStyle($('settings')).backgroundColor !== 'rgba(0, 0, 0, 0)'", timeout=3)
        assert page.eval("$('settings').matches(':active')")
    finally:
        page.call("Input.dispatchMouseEvent", {"type": "mouseReleased", "x": at[0], "y": at[1], "button": "left",
                                               "clickCount": 1})
    page.wait_for("dialog.open")


def test_new_session_is_marked_only_while_no_session_is_open(page, tmp_path):
    assert page.eval("$('new').getAttribute('aria-current')") == "page"
    session(page, tmp_path)
    assert page.eval("$('new').getAttribute('aria-current')") is None
    # one place is marked in the sidebar, not two
    assert page.eval("getComputedStyle($('new')).backgroundColor") == "rgba(0, 0, 0, 0)"
    page.eval("clearSession()")
    assert page.eval("$('new').getAttribute('aria-current')") == "page"


def test_one_turn_has_no_rail_of_marks_beside_it(page):
    page.eval(f"drawHistory({json.dumps(timeline.history(1))})")
    page.wait_for("document.querySelectorAll('#log > .you').length === 1")
    page.eval("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))")
    assert page.eval("document.querySelector('.timeline').hidden")
    assert page.eval("document.querySelectorAll('.timeline-mark').length") == 0
    page.eval(f"drawHistory({json.dumps(timeline.history(2))})")
    page.wait_for("!document.querySelector('.timeline').hidden")
    assert page.eval("document.querySelectorAll('.timeline-mark').length") == 2


def test_the_model_in_use_is_listed_where_the_service_lists_none(page):
    page.eval("view.models = []; prefetchModels = async () => {}; view.next = {model: 'local-model'}; "
              "pickModelAndEffort()")
    assert page.eval("[...document.querySelectorAll('.model-list button')].map(b => b.title)") == ["local-model"]
    assert page.eval("document.querySelector('.model-list button .name').textContent") == "Local Model"
    assert "does not list its models" in page.eval("document.querySelector('.model-list .empty').textContent")
    assert page.eval("document.querySelectorAll('.model-list .star').length") == 1
    # nothing to list at all: nothing to star either
    page.eval("closeMenus(); view.next = {model: ''}; view.overview.model = ''; pickModelAndEffort()")
    assert page.eval("document.querySelectorAll('.model-list button').length") == 0
    assert page.eval("document.querySelectorAll('.model-list .star').length") == 0
    page.eval("closeMenus()")


def test_archiving_and_deleting_can_be_undone_from_the_toast(page, tmp_path):
    sid = session(page, tmp_path)
    page.eval(f"void flagSession({json.dumps(sid)}, 'archived', true)")
    page.wait_for("view.state.archived && Boolean(document.querySelector('.toast button'))")
    ui.click(page, ".toast button")
    page.wait_for("!view.state.archived")
    # the undo itself offers none: one step back, not a loop
    page.wait_for("[...document.querySelectorAll('.toast')].some(t => /back in the list/i.test(t.textContent))")
    assert page.eval("document.querySelector('.toast button')") is None

    page.eval(f"void deleteSession({json.dumps(sid)})")
    page.wait_for("dialog.open && Boolean(dialog.querySelector('.btn.danger'))")
    ui.click(page, "#dialog .btn.danger")
    page.wait_for("view.session === null && Boolean(document.querySelector('.toast button'))")
    ui.click(page, ".toast button")
    page.wait_for(f"view.session === {json.dumps(sid)}")
    assert page.eval("api('/api/workbench/trash').then(d => d.items.length)") == 0


def test_back_to_latest_travels_and_keeps_following(page, tmp_path):
    page.call("Emulation.setEmulatedMedia", MOTION)
    session(page, tmp_path)                               # the button belongs to an open session
    page.eval(f"drawHistory({json.dumps(timeline.history(40))})")
    page.wait_for("log.scrollHeight > log.clientHeight * 2")
    page.eval("log.scrollTop = 0")
    page.wait_for("!$('latest').hidden && view.stuck === false")
    ui.click(page, "#latest")
    assert page.eval("view.stuck") is True                # what streams in during the trip stays followed
    page.wait_for("fromBottom() < 2 && $('latest').hidden")


def test_a_short_conversation_keeps_following_after_finding_a_visible_reply(page, tmp_path):
    session(page, tmp_path)
    history = timeline.history(2)
    history[1]["text"] = "first reply"
    history[4]["text"] = "visible reply"
    timeline.draw(page, history)
    assert page.eval("log.scrollHeight === log.clientHeight")
    page.eval("openFind(); $('findtext').value = 'visible reply'; findMatches()")
    assert page.eval("$('findcount').textContent === '1 of 1' && $('latest').hidden")
    page.eval("closeFind()")
    assert page.eval("nearBottom() && $('latest').hidden && document.activeElement === input")
    page.eval("document.querySelector('.timeline-mark').click()")
    assert page.eval("nearBottom() && $('latest').hidden")
    page.eval("add(el('div', 'say', 'more '.repeat(12000)))")
    assert page.eval("log.scrollHeight > log.clientHeight * 2 && fromBottom() < 2 && $('latest').hidden")


def test_closing_search_at_an_older_match_preserves_reading_position(page, tmp_path):
    session(page, tmp_path)
    timeline.draw(page, timeline.history(40))
    page.eval("openFind(); $('findtext').value = 'Answer 12'; findMatches()")
    page.wait_for("fromBottom() > 500 && !$('latest').hidden")
    start = page.eval("log.scrollTop")
    page.eval("closeFind(); add(el('div', 'say', 'more '.repeat(400)))")
    assert page.eval("!nearBottom() && !$('latest').hidden")
    assert abs(page.eval("log.scrollTop") - start) <= 1


def test_making_a_connection_the_default_moves_its_badge_and_says_so(page, monkeypatch):
    monkeypatch.setattr("freehand.model_lists._fetch_models", lambda cfg: [])
    from freehand import connections
    from freehand.runtime import auth, providers
    for env in ("OPENROUTER_API_KEY", "DEEPSEEK_API_KEY"):
        auth.Store().set_api_key(env, "sk-x")
    chat = {"provider": providers.CHAT}
    connections.mutate({"operation": "save", "name": "OpenRouter", "default": True, "config": {**chat,
        "api_base": "https://openrouter.ai/api/v1", "api_key_env": "OPENROUTER_API_KEY", "model": "a/b"}})
    connections.mutate({"operation": "save", "name": "DeepSeek", "config": {**chat,
        "api_base": "https://api.deepseek.com/v1", "api_key_env": "DEEPSEEK_API_KEY", "model": "deepseek-v4-pro"}})
    page.eval("void openSettings('account')")
    page.wait_for("Boolean(document.querySelector('#dialog .model-conn .svc-default'))")
    row = "[...document.querySelectorAll('#dialog .model-conn')].find(c => c.querySelector('b').textContent === NAME)"
    deepseek, openrouter = row.replace("NAME", "'DeepSeek'"), row.replace("NAME", "'OpenRouter'")
    hero = "document.querySelector('#dialog .models-hero .status').textContent"
    assert page.eval(hero).startswith("OpenRouter")
    assert page.eval(f"Boolean({openrouter}.querySelector('.svc-default'))")
    assert page.eval(f"{deepseek}.querySelector('button').textContent") == "Make default"
    page.eval(f"{deepseek}.querySelector('button').click()")
    page.wait_for(f"{hero}.startsWith('DeepSeek')")
    page.wait_for("[...document.querySelectorAll('.toast')].some(t => t.textContent.includes('will use DeepSeek'))")
    assert page.eval(f"Boolean({deepseek}.querySelector('.svc-default'))")
    assert page.eval(f"{openrouter}.querySelector('button').textContent") == "Make default"
    assert "deepseek" in sessions.read_settings()["api_base"]


def test_chinese_covers_the_settings_pages_and_the_pickers(page):
    page.eval("freehandLanguage('zh')")
    assert page.eval("document.documentElement.lang") == "zh-CN"
    ui.click(page, "#settings")
    page.wait_for("Boolean(document.querySelector('#dialog .page-head'))")
    page.eval("document.querySelector('#dialog nav button[data-tab=\"account\"]').click()")
    page.wait_for("document.querySelector('#dialog .pane').textContent.includes('选择你有账户的服务')")
    text = page.eval("document.querySelector('#dialog .page-head').textContent + "
                     "document.querySelector('#dialog .pane').textContent")
    for english in ("auth.json in", "Continue with ChatGPT", "Add a key", "API key", "The services", "Service",
                    "Make default", "New conversations", "Advanced"):
        assert english not in text, english
    page.eval("document.querySelector('#dialog nav button[data-tab=\"defaults\"]').click()")
    page.wait_for("document.querySelector('#dialog .pane').textContent.includes('进度汇报')")
    text = page.eval("document.querySelector('#dialog .pane').textContent")
    for english in ("thinking", "colours", "notification", "quiet", "hidden"):
        assert english not in text, english
    page.eval("dialog.close(); view.models = ['alpha']; prefetchModels = async () => {}; pickModelAndEffort()")
    page.wait_for("document.querySelector('.pop.models input').placeholder === '搜索模型、连接或来源'")
    page.wait_for("document.querySelector('.model-list .star').title.startsWith('加入收藏')")
    page.eval("closeMenus(); toast('archived: out of the list, and found by search', ['Undo', () => {}])")
    page.wait_for("document.querySelector('.toast').textContent.includes('已归档')")
    assert page.eval("document.querySelector('.toast button').textContent") == "撤销"
    assert page.eval("document.getElementById('hide-side').title").startswith("隐藏侧栏")
    # the first page a new person sees, before any model is connected
    page.eval("view.overview.ready = false; drawHistory([])")
    page.wait_for("document.querySelector('#log .welcome').textContent.includes('更多服务')")
    text = page.eval("document.querySelector('#log .welcome').textContent")
    for english in ("Pick the service", "More services", "Use your", "talks to the service"):
        assert english not in text, english


def test_a_reply_flows_in_at_a_pace_a_person_can_read(page, tmp_path):
    # A burst from the model is not shown in one go: it flows in over a second or so, keeps flowing after its block
    # has ended, and is only then finished off (its copy button). Stopped, what it had is there at once.
    page.call("Emulation.setEmulatedMedia", MOTION)
    session(page, tmp_path)
    burst = "word " * 240 + "THE END"
    page.eval(f"""showEvent({{type: "model_call"}}); showEvent({{type: "reasoning", delta: {json.dumps(burst)}}});
                 showEvent({{type: "text", delta: {json.dumps(burst)}}}); true""")
    page.eval("new Promise((done) => setTimeout(done, 300))")
    shown = page.eval("view.text.shown")
    assert 0 < shown < len(burst) / 2
    assert page.eval("log.querySelector('.say.think')") is None
    page.eval('showEvent({type: "block_end"}); true')
    reply = "[...log.querySelectorAll('.say:not(.think)')].pop()"
    assert page.eval(f"{reply}.dataset.raw") == burst        # copied in full even while it still flows
    assert page.eval(f"!{reply}.textContent.includes('THE END') && !{reply}.querySelector('.copy-all')")
    page.wait_for(f"!view.paced.size && {reply}.textContent.includes('THE END') && "
                  f"Boolean({reply}.querySelector('.copy-all'))", timeout=6)
    assert page.eval("log.querySelector('.say.think')") is None

    page.eval(f"""showEvent({{type: "model_call"}}); showEvent({{type: "text", delta: {json.dumps(burst)}}});
                 showEvent({{type: "turn_end", status: "interrupted"}}); true""")
    assert page.eval(f"{reply}.textContent.includes('THE END') && !view.paced.size")

    page.call("Emulation.setEmulatedMedia", STILL)              # with reduced motion it is simply there
    page.eval(f"""showEvent({{type: "model_call"}}); showEvent({{type: "text", delta: {json.dumps(burst)}}});
                 showEvent({{type: "block_end"}}); true""")
    assert page.eval(f"{reply}.textContent.includes('THE END') && !view.paced.size")


DRAG = """((type) => {
  const transfer = new DataTransfer();
  transfer.items.add(new File(['bytes'], 'notes.txt', {type: 'text/plain'}));
  document.body.dispatchEvent(new DragEvent(type, {dataTransfer: transfer, bubbles: true, cancelable: true}));
  return true;
})"""
RING = "getComputedStyle($('composer'), '::before')"
TURNING = "document.getAnimations().filter(a => a.effect?.target === $('composer') " \
          "&& a.effect.pseudoElement === '::before').map(a => a.animationName)"


def test_files_held_over_the_window_ring_the_input_in_the_logos_colours(page, tmp_path):
    page.call("Emulation.setEmulatedMedia", MOTION)
    session(page, tmp_path)
    assert page.eval(f"{RING}.content") == "none"
    page.eval(f"{DRAG}('dragenter')")
    assert page.eval("$('composer').classList.contains('drop')")
    assert page.eval("getComputedStyle($('composer')).outlineStyle") == "none"
    assert "conic-gradient" in page.eval(f"{RING}.backgroundImage")
    assert "drop-turn" in page.eval(TURNING)
    ui.review_screenshots(page, "composer-drop")
    page.call("Emulation.setEmulatedMedia", STILL)
    assert "conic-gradient" in page.eval(f"{RING}.backgroundImage") and page.eval(TURNING) == []
    page.eval(f"{DRAG}('dragleave')")
    assert not page.eval("$('composer').classList.contains('drop')")
    assert page.eval(f"{RING}.content") == "none"


def delete_current(page):
    page.eval("void deleteSession(view.session)")
    page.wait_for("dialog.open && Boolean(dialog.querySelector('.btn.danger'))")
    ui.click(page, "#dialog .btn.danger")
    page.wait_for("view.session === null && Boolean(document.querySelector('.toast button'))")


def test_undo_uses_the_actual_trash_entry_and_carries_the_draft_on_name_collision(page, tmp_path):
    import shutil
    sid = session(page, tmp_path)
    root = sessions.sessions_dir()
    older = root.parent / "trash" / sid
    shutil.copytree(root / sid, older)
    sessions.set_title(older, "older record")
    sessions.set_title(root / sid, "my record")
    page.eval("input.value = '未发送'; input.dispatchEvent(new Event('input'))")
    delete_current(page)
    ui.click(page, ".toast button")
    page.wait_for("Boolean(view.session)")
    restored = page.eval("view.session")
    assert restored != sid and sessions.info(root / restored)["title"] == "my record"
    assert sessions.info(older)["title"] == "older record"
    assert page.eval("input.value") == "未发送"
    assert not page.eval("drafts[" + json.dumps(sid) + "] || view.deleting || null")
    assert not page.exceptions


def test_a_stale_undo_does_not_restore_the_next_deletion(page, tmp_path):
    sid = session(page, tmp_path)
    delete_current(page)
    page.eval(f"api('/api/workbench/restore', {{id: {sid!r}}})")
    page.eval(f"api('/api/sessions/{sid}/delete', {{}})")
    ui.click(page, ".toast button")
    page.wait_for("Boolean(view.session || $('notice').textContent)")
    assert page.eval("view.session") is None
    assert page.eval("api('/api/workbench/trash').then(data => data.items[0].id)") == sid


def test_undo_does_not_take_over_a_new_draft(page, tmp_path):
    sid = session(page, tmp_path)
    delete_current(page)
    page.eval("input.value = 'another task'; input.dispatchEvent(new Event('input'))")
    ui.click(page, ".toast button")
    page.wait_for("[...document.querySelectorAll('.toast')].some(t => /restored/i.test(t.textContent))")
    assert page.eval("[view.session, input.value]") == [None, "another task"]
    assert (sessions.sessions_dir() / sid).is_dir()


def test_a_late_confirmation_keeps_the_newer_record_and_allows_later_deletions(page, tmp_path):
    sid = session(page, tmp_path)
    path = f"/api/sessions/{sid}"
    page.eval(f"api('{path}/title', {{title: 'review me'}})")
    page.eval("void deleteSession(view.session)")
    page.wait_for("dialog.open && Boolean(dialog.querySelector('.btn.danger'))")
    assert "review me" in page.eval("dialog.textContent")
    page.eval(f"api('{path}/title', {{title: 'keep me'}})")
    ui.click(page, "#dialog .btn.danger")
    page.wait_for("$('notice').textContent.includes('changed')")
    assert not page.eval("view.deleting")
    assert page.eval("view.session") == sid
    assert page.eval("api('/api/workbench/trash').then(data => data.items.length)") == 0
    page.eval(f"api('{path}/delete', {{}})")
    page.wait_for("view.session === null")
    assert not page.exceptions


def test_trash_menu_is_translated_and_names_the_conversation_it_will_move(page, tmp_path):
    sid = session(page, tmp_path)
    page.eval(f"api('/api/sessions/{sid}/title', {{title: 'Move to Trash'}})")
    page.eval("freehandLanguage('zh')")
    ui.click(page, "#more")
    page.wait_for("document.querySelector('.pop .danger')?.textContent.includes('移到废纸篓')")
    ui.click(page, ".pop .danger")
    page.wait_for("dialog.open && dialog.textContent.includes('项目文件保持原样')")
    assert "“Move to Trash”" in page.eval("dialog.textContent")
    ui.click(page, "#dialog .btn:not(.danger)")
    page.wait_for("!dialog.open")
    assert page.eval("view.session") == sid


def test_late_trash_preview_does_not_close_another_window(page, tmp_path):
    session(page, tmp_path)
    page.eval("""const saved = window.fetch;
      window.fetch = async (path, init) => {
        const response = await saved(path, init);
        if (String(path).endsWith('/removal')) await new Promise(next => { window.givePreview = next; });
        return response;
      };
      void (window.preparing = deleteSession(view.session))""")
    page.wait_for("Boolean(window.givePreview)")
    ui.click(page, "#settings")
    page.wait_for("dialog.open && Boolean(dialog.querySelector('.page-head'))")
    page.eval("givePreview(); window.preparing.then(() => true)")
    assert page.eval("dialog.open && Boolean(dialog.querySelector('.page-head'))")
    assert not page.exceptions
