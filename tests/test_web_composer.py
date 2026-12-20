"""Composer intent is explicit: steer now or wait for a separate turn, with the keys beside the input."""
from __future__ import annotations

import base64
import json

import pytest

import browser_ui as ui
import test_web_timeline as timeline
from freehand import session

page = timeline.page


def test_enter_steers_and_modified_enter_queues_without_breaking_ime_or_newlines(page):
    page.eval("window.intents = []; window.originalSend = send; send = mode => intents.push(mode)")
    page.eval("$('input').focus()")
    ui.key(page, "Enter")
    ui.key(page, "Enter", modifiers=4)
    ui.key(page, "Enter", modifiers=2)
    assert page.eval("intents") == ["steer", "queue", "queue"]
    page.eval("$('input').dispatchEvent(new KeyboardEvent('keydown', "
              "{key:'Enter',isComposing:true,bubbles:true,cancelable:true}))")
    ui.key(page, "Enter", modifiers=8)
    assert page.eval("intents.length") == 3
    assert "\n" in page.eval("$('input').value")
    page.eval("send = originalSend")


def test_busy_composer_explains_both_intents_and_the_transport_fallback(page):
    page.eval("setState({busy:true,steer:true,project:null}); hint()")
    assert "Enter steers" in page.eval("$('hint').textContent")
    assert "Enter queues" in page.eval("$('hint').textContent")
    page.eval("setState({busy:true,steer:false,project:null}); hint()")
    assert "next step" in page.eval("$('hint').textContent")
    assert "Enter queues" in page.eval("$('hint').textContent")
    page.eval("setState(null)")


def test_new_conversation_uses_the_sidebar_wordmark_in_both_themes(page):
    assert page.eval("document.documentElement.dataset.theme") == "dark"
    page.eval("view.overview.ready = true; log.replaceChildren(welcome())")
    for theme in ("dark", "light"):
        page.eval(f"applyTheme('{theme}')")
        logo = f"log.querySelector('.welcome-brand img.on-{theme}')"
        page.wait_for(f"{logo}.naturalWidth > 0")
        assert page.eval(f"{logo}.getBoundingClientRect().width") >= 250
        assert page.eval(f"{logo}.alt") == "NOIC"
        assert page.eval(f"{logo}.src === document.querySelector('#side .logo img.on-{theme}').src")
        assert page.eval("[...log.querySelectorAll('.welcome-brand img')].filter(i => i.offsetWidth).length") == 1
    assert not page.eval("Boolean(log.querySelector('.welcome-tagline'))")
    page.eval("applyTheme('dark')")
    ui.review_screenshots(page, "welcome-composer")


def test_a_new_session_continues_the_ripple_on_redraw_and_leaves_the_still_logo(page):
    page.call("Emulation.setEmulatedMedia",
              {"features": [{"name": "prefers-reduced-motion", "value": "no-preference"}]})
    page.eval("Object.defineProperty(navigator, 'webdriver', {get: () => false}); window.clock_ = 0;"
              "performance.now = () => clock_; view.overview.ready = true; log.replaceChildren(welcome())")
    brand = "log.querySelector('.welcome-brand')"
    assert page.eval(f"{brand}.getAnimations().length") == 1
    page.eval(f"window.wave = {brand}.getAnimations()[0]; wave.pause(); "
              "clock_ = wave.currentTime = wave.effect.getTiming().duration / 2")
    assert page.eval(f"getComputedStyle({brand}).clipPath").startswith("ellipse(")
    # Loading the chosen project redraws the page without starting over at an empty mark.
    assert page.eval(f"log.replaceChildren(welcome()); const next = {brand}.getAnimations()[0]; "
                     "next.pause(); next.currentTime === clock_")
    page.eval(f"{brand}.getAnimations()[0].finish()")
    page.wait_for(f"{brand}.getAnimations().length === 0")
    assert page.eval(f"getComputedStyle({brand}).clipPath") == "none"
    assert page.eval(f"{brand}.querySelector('.on-dark').offsetWidth") > 0
    # Settings refreshes, startup and reduced motion should all use the still images.
    page.eval("log.replaceChildren(welcome(true)); document.documentElement.classList.add('splashing'); "
              "log.append(welcome())")
    assert page.eval("[...log.querySelectorAll('.welcome-brand')].every(b => "
                     "getComputedStyle(b).visibility === 'hidden')")
    page.eval("document.documentElement.classList.remove('splashing')")
    assert page.eval(f"getComputedStyle({brand}).visibility") == "visible"
    page.call("Emulation.setEmulatedMedia", {"features": [{"name": "prefers-reduced-motion", "value": "reduce"}]})
    page.eval("log.append(welcome())")
    assert page.eval("[...log.querySelectorAll('.welcome-brand')].every(b => !b.getAnimations().length)")
    assert not page.exceptions


def test_a_steer_receipt_does_not_remove_an_earlier_queued_followup(page):
    page.eval("view.waiting = ['later', 'now'].map(text => {"
              "const n=el('div','note queued',text); n.dataset.text=text; log.append(n); return n;})")
    page.eval("showEvent({type:'user',text:'now',queued:true})")
    assert page.eval("view.waiting.map(n => n.dataset.text)") == ["later"]
    assert page.eval("view.waiting[0].isConnected")


def test_a_queued_note_survives_the_current_turn_and_is_removed_when_its_own_turn_starts(page):
    page.eval("const n=el('div','note queued','later'); n.dataset.text='later'; n.dataset.mode='queue';"
              "log.append(n); view.waiting=[n]")
    page.eval("showEvent({type:'turn_end',status:'replied'})")
    assert page.eval("view.waiting.length === 1 && view.waiting[0].isConnected")
    page.eval("showEvent({type:'user',text:'later',n:1})")
    assert page.eval("view.waiting.length") == 0


def test_failed_turn_returns_queued_text_and_images_to_the_composer(page):
    page.eval("showEvent({type:'returned',texts:['later'],images:[{name:'shot.png',data:'aGVsbG8='}]})")
    assert page.eval("$('input').value") == "later"
    assert page.eval("view.images[0].data") == "aGVsbG8="
    assert page.eval("document.querySelector('#thumbs img').src.startsWith('data:image/')")
    assert "back in the input" in page.eval("$('notice').textContent")


@pytest.mark.parametrize("busy", [False, True])
def test_old_backend_cannot_silently_turn_queue_into_steer(page, busy, tmp_path):
    session.set_trust(tmp_path, True)
    page.eval("api('/api/sessions', {}).then(made => openSession(made.id)).then(() => true)")
    page.eval("delete view.overview.message_modes; "
              f"setState({{...view.state,busy:{str(busy).lower()}}}); "
              "input.value='wait until the turn ends'; "
              "view.images=[{name:'shot.png',data:'aGVsbG8=',url:'data:image/png;base64,aGVsbG8='}]; "
              "view.files=[{name:'notes.txt',path:'/tmp/notes.txt'}]; drawThumbs(); "
              "window.sentRequests=[]; window.composerApi=api; "
              "api=async (path, body) => { if (!path.endsWith('/message')) return composerApi(path, body); "
              "sentRequests.push({path,body}); return {result:'queued'}; }")
    try:
        page.eval("send('queue').then(() => true)")
        assert page.eval("sentRequests") == []
        assert page.eval("sentElsewhere()") == []
        assert page.eval("input.value") == "wait until the turn ends"
        assert page.eval("view.images.length === 1 && view.files.length === 1 && !view.sending")
        assert "message has not been sent" in page.eval("$('notice').textContent")
        assert "restart the local service" in page.eval("$('notice').textContent")
    finally:
        page.eval("api=composerApi")


@pytest.mark.parametrize("mode,supported", [("steer", True), ("queue", True), ("steer", False)])
def test_composer_sends_explicit_intent_and_keeps_old_backend_steering(page, mode, supported, tmp_path):
    session.set_trust(tmp_path, True)
    page.eval("api('/api/sessions', {}).then(made => openSession(made.id)).then(() => true)")
    page.eval("setState({...view.state,busy:true}); "
              "input.value='follow up'; window.sentRequests=[]; window.composerApi=api; "
              "api=async (path, body) => { if (!path.endsWith('/message')) return composerApi(path, body); "
              "sentRequests.push({path,body}); showEvent({type:'queue_changed',state:{...view.state,"
              "queued_messages:[{id:'q1',text:body.text,mode:body.mode,images:[]}]}}); return {result:'queued'}; }")
    if not supported:
        page.eval("delete view.overview.message_modes")
    try:
        page.eval(f"send('{mode}').then(() => true)")
        assert page.eval("sentRequests.length") == 1
        assert page.eval("sentRequests[0].body.mode") == mode
        assert page.eval("input.value") == ""
        assert page.eval("view.waiting[0].dataset.mode") == mode
        assert page.eval("sentElsewhere()") == ["follow up"]
    finally:
        page.eval("api=composerApi")


@pytest.fixture()
def queued_session(page, tmp_path, monkeypatch):
    from freehand.control import Controller

    session.set_trust(tmp_path, True)
    controllers = []
    original = Controller.__init__

    def capture(self, *args, **kwargs):
        original(self, *args, **kwargs)
        controllers.append(self)

    monkeypatch.setattr(Controller, "__init__", capture)
    sid = page.eval("api('/api/sessions', {}).then(made => made.id)")
    controller = controllers[-1]
    controller.agent.journal("user", text="Initial request")
    controller.agent.journal("assistant", text="Working on the initial request.")
    controller.mine()  # Fixture setup is not an external edit that should redraw the page during a click.
    controller.busy = True
    page.eval(f"openSession({json.dumps(sid)}).then(() => true)")
    try:
        yield controller
    finally:
        controller.busy = False


def queue_text(page, text):
    page.eval(f"input.value={json.dumps(text)}; send('queue').then(() => true)")
    page.wait_for("view.waiting.length > 0")


def test_pending_message_stays_below_streaming_work_and_expands_full_text(page, queued_session):
    text = "A further question:\n\nSecond paragraph, including <script>literal text</script>.\nLast line."
    queue_text(page, text)
    page.eval("window.originalWaiting=view.waiting[0]; "
              "show({type:'assistant',text:'Another progress message'}); "
              "show({type:'tool_start',name:'bash',args:{command:'echo hi'}}); "
              "show({type:'tool_end',name:'bash',output:'hi',ok:true}); "
              "show({type:'assistant',text:'More progress'}); "
              "show({type:'turn_end',status:'replied',summary:''})")
    assert page.eval("view.waiting[0] === originalWaiting && !log.contains(originalWaiting)")
    assert page.eval("$('outbox').contains(originalWaiting) && !$('outbox').hidden")
    assert page.eval("$('outbox').getBoundingClientRect().bottom <= $('composer').getBoundingClientRect().top")
    assert page.eval("!originalWaiting.querySelector('details').open")
    assert page.eval("getComputedStyle($('outbox')).borderTopWidth") == "0px"
    assert page.eval("getComputedStyle($('outbox')).backgroundColor") == "rgba(0, 0, 0, 0)"
    assert page.eval("!originalWaiting.querySelector('.queue-label')")
    assert page.eval("originalWaiting.querySelector('.queue-preview').checkVisibility()")
    # The larger chevron once set the row's baseline, pushing "take back" below the preview text.
    middles = page.eval("[originalWaiting.querySelector('.queue-preview'), originalWaiting.querySelector('.link'),"
                        " originalWaiting.querySelector('summary')]"
                        ".map(n => { const r = n.getBoundingClientRect(); return r.top + r.height / 2; })")
    assert max(middles) - min(middles) <= 1
    ui.click(page, "#outbox summary")
    assert page.eval("!originalWaiting.querySelector('.queue-preview').checkVisibility()")
    assert page.eval("originalWaiting.querySelector('details').open")
    assert page.eval("originalWaiting.querySelector('.queue-body').textContent") == text
    assert page.eval("!originalWaiting.querySelector('script')")
    page.eval("originalWaiting.querySelector('summary').focus(); setState({...view.state})")
    assert page.eval("document.activeElement === originalWaiting.querySelector('summary')")
    assert page.eval("originalWaiting.querySelector('details').open")
    ui.review_screenshots(page, "queue-expanded")
    page.set_viewport(390, 844)
    assert page.eval("$('outbox').scrollWidth <= $('outbox').clientWidth")
    assert page.eval("originalWaiting.querySelector('.queue-body').getBoundingClientRect().height > 0")
    ui.review_screenshots(page, "queue-mobile")
    ui.click(page, "#outbox summary")
    assert page.eval("!originalWaiting.querySelector('details').open")
    assert page.eval("originalWaiting.querySelector('.queue-preview').checkVisibility()")
    assert page.eval("!originalWaiting.querySelector('.queue-body').checkVisibility()")


def test_switching_conversations_and_reloading_restores_authoritative_queue(page, queued_session):
    controller = queued_session
    text = "Keep waiting\nThis full message must survive navigation."
    queue_text(page, text)
    queue_id = page.eval("view.waiting[0].dataset.id")
    sid = controller.dir.name
    page.eval("api('/api/sessions', {}).then(made => openSession(made.id)).then(() => true)")
    assert page.eval("$('outbox').hidden && view.waiting.length === 0")
    page.eval(f"openSession({json.dumps(sid)}).then(() => true)")
    assert page.eval("view.waiting.map(n => n.dataset.id)") == [queue_id]
    assert page.eval("view.waiting[0].dataset.text") == text
    assert controller.state()["queued_messages"][0]["id"] == queue_id
    page.navigate(page.eval("location.href"))
    page.wait_for("view.waiting.length === 1")
    assert page.eval("view.waiting[0].dataset.id") == queue_id
    ui.click(page, "#outbox summary")
    assert page.eval("document.querySelector('#outbox .queue-body').textContent") == text


def test_restored_queue_can_take_back_exact_duplicate_with_files_and_images(page, queued_session, tmp_path):
    controller = queued_session
    png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII="
    file = tmp_path / "notes.txt"
    file.write_text("Notes")
    page.eval(f"view.files=[{{name:'notes.txt',path:{json.dumps(str(file))}}}]; "
              f"view.images=[{{name:'shot.png',data:'{png}',url:'data:image/png;base64,{png}'}}]")
    queue_text(page, "identical")
    first = controller.state()["queued_messages"][0]
    controller.send(first["text"], mode="queue")
    page.wait_for("view.waiting.length === 2")
    second_id = controller.state()["queued_messages"][1]["id"]
    page.eval("clearSession()")
    page.eval(f"openSession({json.dumps(controller.dir.name)}).then(() => true)")
    assert page.eval("view.waiting.length") == 2
    page.eval("input.value='Draft already here'")
    ui.click(page, "#outbox .queued:first-child .link")
    page.wait_for("view.waiting.length === 1 && view.images.length === 1")
    assert page.eval("view.waiting[0].dataset.id") == second_id
    assert page.eval("input.value") == "identical\n\nDraft already here"
    assert page.eval("view.files.map(f => f.path)") == [str(file)]
    assert page.eval("view.images[0].name") == "shot.png"
    assert page.eval("view.images[0].data") == png
    assert not (controller.dir / "images").exists()
    assert controller.state()["queued_messages"][0]["id"] == second_id
    assert len(controller.deferred) == 1


def test_middle_steer_can_be_edited_without_taking_an_identical_neighbor(page, queued_session):
    controller = queued_session
    png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII="
    for name in ("first.png", "middle.png", "last.png"):
        controller.send("same question", [(name, base64.b64decode(png))])
    page.wait_for("view.waiting.length === 3")
    first, _, third = controller.state()["queued_messages"]
    ui.click(page, "#outbox .queued:nth-child(2) .link")
    page.wait_for("view.waiting.length === 2 && view.images.length === 1")
    assert page.eval("view.waiting.map(n => n.dataset.id)") == [first["id"], third["id"]]
    assert page.eval("input.value") == "same question"
    assert page.eval("view.images[0].name") == "middle.png"
    assert page.eval("view.images[0].data") == png
    assert controller.state()["queued_messages"] == [first, third]


def test_delivery_does_not_remove_identical_deferred_followup_or_resurrect_it(page, queued_session):
    controller = queued_session
    queue_text(page, "same")
    deferred_id = controller.state()["queued_messages"][0]["id"]
    controller.send("same", mode="steer")
    page.wait_for("view.waiting.length === 2")
    controller.agent.take_pending()
    controller.observe("delivered", {"text": "same"})
    page.wait_for("view.waiting.length === 1")
    assert page.eval("view.waiting[0].dataset.id") == deferred_id
    with controller.lock:
        controller.deferred.pop(0)
        controller.forget_waiting("same", "queue")
        controller.emit({"type": "user", "text": "same", "queue_id": deferred_id, "n": 1})
    page.wait_for("view.waiting.length === 0")
    page.eval("setState({...view.state,busy:true})")
    assert page.eval("$('outbox').hidden && view.waiting.length === 0")


def test_late_send_acknowledgement_cannot_recreate_delivered_queue_card(page, queued_session):
    controller = queued_session
    page.eval("window.originalQueueApi=api; api=async (path, body) => { "
              "const result=await originalQueueApi(path, body); "
              "if (path.endsWith('/message')) await new Promise(resolve => window.releaseQueueAck=resolve); "
              "return result; }; input.value='quick follow-up'; void send('queue')")
    try:
        page.wait_for("view.waiting.length === 1 && typeof releaseQueueAck === 'function'")
        entry = controller.state()["queued_messages"][0]
        with controller.lock:
            controller.deferred.pop(0)
            controller.forget_waiting(entry["text"], "queue")
            controller.emit({"type": "user", "text": entry["text"], "queue_id": entry["id"], "n": 1})
        page.wait_for("view.waiting.length === 0")
        page.eval("releaseQueueAck()")
        page.wait_for("!view.sending")
        assert page.eval("$('outbox').hidden && view.waiting.length === 0")
    finally:
        page.eval("api=originalQueueApi")


def test_withdrawal_during_navigation_restores_the_original_conversation_draft(page, queued_session):
    controller = queued_session
    queue_text(page, "Return to the right conversation")
    page.eval("window.originalWithdrawalApi=api; api=async (path, body) => { "
              "const result=await originalWithdrawalApi(path, body); "
              "if (path.endsWith('/unqueue')) await new Promise(resolve => window.releaseWithdrawal=resolve); "
              "return result; }")
    try:
        ui.click(page, "#outbox .link")
        page.wait_for("typeof releaseWithdrawal === 'function'")
        page.eval("api('/api/sessions', {}).then(made => openSession(made.id)).then(() => true)")
        page.eval("input.value='Other conversation draft'; releaseWithdrawal()")
        page.wait_for(f"drafts[{json.dumps(controller.dir.name)}] === 'Return to the right conversation'")
        assert page.eval("input.value") == "Other conversation draft"
        page.eval(f"openSession({json.dumps(controller.dir.name)}).then(() => true)")
        assert page.eval("input.value") == "Return to the right conversation"
        assert page.eval("$('outbox').hidden")
        assert not controller.deferred
    finally:
        page.eval("api=originalWithdrawalApi")


def test_connecting_does_not_commit_an_unsent_draft_to_history_or_force_the_wrong_provider(page):
    page.eval("localStorage.removeItem(SENT_KEY); view.overview.ready=false; window.chosen=[];"
              "window.oldConnect=connect; connect=tab=>chosen.push(tab)")
    try:
        for method, tab in (("chatgpt", "chatgpt"), ("anthropic", "anthropic"), ("openai", "openai"),
                            ("connection", "more")):
            page.eval(f"view.overview.login_method='{method}'; input.value='private first draft'; grow(); hint()")
            assert "Connect a model" in page.eval("$('hint').textContent")
            assert page.eval("$('send').getAttribute('aria-label')") == "Connect a model"
            page.eval("send().then(()=>true)")
            assert page.eval("chosen.pop()") == tab
            assert page.eval("input.value") == "private first draft"
            assert page.eval("sentElsewhere()") == []
        page.eval("view.overview.ready=true; drawSendButton(); hint()")
        assert "Enter sends" in page.eval("$('hint').textContent")
        assert page.eval("$('send').getAttribute('aria-label')") == "Send"
    finally:
        page.eval("connect=oldConnect")


@pytest.mark.parametrize("message", ["unsent draft", "!echo local"])
def test_only_an_accepted_message_or_local_command_enters_the_shared_input_history(page, message, tmp_path):
    session.set_trust(tmp_path, True)
    page.eval("api('/api/sessions', {}).then(made => openSession(made.id)).then(() => true)")
    page.eval("localStorage.removeItem(SENT_KEY);"
              "window.realEnsure=ensureSession; window.realAPI=api;"
              "window.permit=false; window.accept=false; window.dispatches=0;"
              "ensureSession=async()=>permit;"
              "api=async(path,body)=>{if(!/\\/(message|shell)$/.test(path)) return realAPI(path,body);"
              "dispatches++; if(!accept)throw Error('not submitted');return {result:'started'}}")
    try:
        page.eval(f"input.value={json.dumps(message)}; grow(); send().then(()=>true)")
        assert page.eval("dispatches===0 && sentElsewhere().length===0")
        assert page.eval("input.value") == message
        page.eval("permit=true; send().then(()=>true)")
        assert page.eval("dispatches===1 && sentElsewhere().length===0")
        assert page.eval("input.value") == message
        page.eval("accept=true; send().then(()=>true)")
        assert page.eval("$('notice').textContent") == ""
        assert page.eval("[dispatches,input.value]") == [2, ""]
        assert page.eval("sentElsewhere()") == [message]
    finally:
        page.eval("api=realAPI;ensureSession=realEnsure")


def test_connection_help_cannot_turn_into_send_between_press_and_release(page):
    page.eval("view.overview.ready=false; input.value='not submitted'; grow(); hint(); "
              "window.sends=0; window.origSend=send; send=()=>sends++")
    try:
        x, y = page.eval("(()=>{const r=$('send').getBoundingClientRect(); return [r.x+r.width/2,r.y+r.height/2]})()")
        mouse = {"x": x, "y": y, "button": "left", "clickCount": 1}
        page.call("Input.dispatchMouseEvent", {**mouse, "type": "mousePressed"})
        page.eval("view.overview.ready=true; drawSendButton(); hint()")
        page.call("Input.dispatchMouseEvent", {**mouse, "type": "mouseReleased"})
        assert page.eval("sends") == 0
        ui.click(page, "#send")
        assert page.eval("sends") == 1
    finally:
        page.eval("send=origSend")


def test_holding_space_on_stop_cannot_submit_a_draft_that_appears_before_key_up(page):
    page.eval("window.sends=0; window.origSend=send; send=()=>sends++; view.overview.ready=true;"
              "setState({busy:true,project:null}); $('send').focus()")
    try:
        start = {"key": " ", "code": "Space", "windowsVirtualKeyCode": 32}
        assert page.eval("document.activeElement===$('send') && $('send').classList.contains('stop')")
        page.call("Input.dispatchKeyEvent", {**start, "type": "keyDown", "text": " "})
        page.eval("setState(null); input.value='still working'; grow()")
        page.call("Input.dispatchKeyEvent", {**start, "type": "keyUp"})
        assert page.eval("sends") == 0
        assert page.eval("input.value") == "still working"
        page.eval("$('send').focus()")
        ui.key(page, " ")
        assert page.eval("sends") == 1
    finally:
        page.eval("send=origSend")


def test_translated_composer_updates_when_a_connection_becomes_ready_in_another_window(page):
    page.eval("window.oldApi=api; window.newReady=false; freehandLanguage('zh');"
              "api=async (path,body)=>path.startsWith('/api/state')?{...view.overview,ready:newReady}:"
              "oldApi(path,body); input.value='保持草稿'; grow()")
    try:
        page.eval("loadOverview().then(()=>true)")
        page.wait_for("$('hint').textContent.includes('连接模型后可发送') && $('send').getAttribute('aria-label')==='连接模型'")
        page.eval("newReady=true; loadOverview().then(()=>true)")
        page.wait_for("$('hint').textContent.includes('Enter 发送') && $('send').getAttribute('aria-label')==='发送'")
        assert page.eval("input.value") == "保持草稿"
    finally:
        page.eval("api=oldApi; freehandLanguage('en')")
