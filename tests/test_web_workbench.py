"""Real browser workbench and cross-port draft recovery; no model APIs."""
from __future__ import annotations

import json
from pathlib import Path

from freehand import server, session, workbench
from test_server import Client
import test_web_e2e as e2e
import test_workbench as wb
from test_workbench import create, git
from repl_driver import wait_until

chrome_page = e2e.chrome_page
client = wb.client


def start(page, client, sid):
    page.navigate(server.address(client.httpd, client.hub) + "#" + sid)
    page.wait_for(f"view.session === {json.dumps(sid)} && Boolean(view.state) && Boolean(window.freehandWorkbench)")


def test_workbench_panels_file_csv_git_and_safe_review(client, chrome_page):
    sid = create(client)
    cwd = client.hub.cwd
    git(cwd, "init", "-b", "main")
    (cwd / "data.csv").write_text('name,value\n"A,B","<img src=x onerror=alert(1)>"\n')
    git(cwd, "add", ".")
    git(cwd, "commit", "-m", "initial")
    (cwd / "data.csv").write_text('name,value\n"A,B","new"\n')
    start(chrome_page, client, sid)
    chrome_page.eval("freehandWorkbench.open('files')")
    chrome_page.wait_for("Boolean(document.querySelector('.file-row'))")
    assert "data.csv" in chrome_page.eval("document.querySelector('.file-tree').textContent")
    chrome_page.eval("document.querySelector('.file-name').click()")
    chrome_page.wait_for("Boolean(document.querySelector('.data-table'))")
    assert "A,B" in chrome_page.eval("document.querySelector('.data-table').textContent")
    for key in ("git", "tasks", "workspaces", "usage", "trash", "skills", "appearance", "health",
      "preview"):
        chrome_page.eval(f"freehandWorkbench.open({json.dumps(key)})")
        chrome_page.wait_for("[...document.querySelectorAll('.workbench')].some((w) => w.isConnected "
                             f"&& w.dataset.section === {json.dumps(key)})")
        assert not chrome_page.eval("Boolean(document.querySelector('.wb-error'))"), key
    chrome_page.eval("document.querySelector('#dialog').close()")                    # the settings window
    chrome_page.eval("freehandWorkbench.open('git')")
    chrome_page.eval("[...document.querySelectorAll('.git-files button')][0].click()")
    chrome_page.wait_for("document.querySelector('.git-patch')?.textContent.includes('+')")
    chrome_page.eval("void freehandWorkbench.feedback('data.csv', '2')")
    chrome_page.wait_for("document.querySelector('#dialog').open")
    chrome_page.eval("document.querySelector('#dialog input').value = 'Please keep the original header'; "
                     "document.querySelector('#dialog form').requestSubmit()")
    chrome_page.wait_for("input.value.includes('Please keep the original header')")
    assert "data.csv:2" in chrome_page.eval("input.value")
    assert client.hub.controller(sid).agent.meta["model_calls"] == 0
    assert not chrome_page.exceptions


def test_port_change_restores_text_attachments_preferences_and_session(client, chrome_page, tmp_path):
    sid = create(client, True)
    start(chrome_page, client, sid)
    chrome_page.eval("setInput('draft across a new port'); keepDraft(); "
                     "attach([new File(['attachment contents'], 'notes.txt', {type:'text/plain'})]); "
                     "keep('noic.sideWidth', 333)")
    chrome_page.wait_for("view.files.length === 1")
    chrome_page.eval("saveDrafts(); freehandStorage.flush()")
    assert not chrome_page.eval("freehandStorage.error")
    second = Client(tmp_path / "second-server")
    try:
        chrome_page.navigate(server.address(second.httpd, second.hub))
        chrome_page.wait_for(f"view.session === {json.dumps(sid)} && input.value === 'draft across a new port'")
        assert chrome_page.eval("view.files[0].text") == "attachment contents"
        assert chrome_page.eval("recall('noic.sideWidth', 0)") == 333
        assert not chrome_page.exceptions
    finally:
        second.close()


def test_terminal_does_not_send_model_messages_and_appearance_survives_reload(client, chrome_page):
    sid = create(client)
    start(chrome_page, client, sid)
    # the terminal drawer under the conversation opens with a shell running in it
    chrome_page.eval("freehandWorkbench.open('terminal')")
    chrome_page.wait_for("Boolean(document.querySelector('.term-tab')) && !document.querySelector('.termdock').hidden")
    chrome_page.eval("document.querySelector('.term-input').dispatchEvent(new ClipboardEvent('paste', "
                     "{clipboardData: new DataTransfer(), bubbles:true}))")
    # Exercise the actual terminal input API and the browser's output renderer.
    wait_until(lambda: client.hub.workbench.terminals, what="a terminal")
    term = next(iter(client.hub.workbench.terminals.values()))
    term.write("printf 'browser-%s\\n' terminal\n")
    chrome_page.wait_for("document.querySelector('.terminal-screen').textContent.includes('browser-terminal')")
    # appearance is a page of the one settings window
    chrome_page.eval("freehandWorkbench.open('appearance')")
    chrome_page.wait_for("Boolean(document.querySelector('dialog.settings select[aria-label=Language]'))")
    chrome_page.eval("(() => { const s = document.querySelector('dialog.settings select[aria-label=Language]'); "
                     "s.value='zh'; "
                     "s.dispatchEvent(new Event('change')); })()")
    assert chrome_page.eval("document.documentElement.lang") == "zh-CN"
    chrome_page.wait_for("$('settings').textContent === '设置'")
    chrome_page.eval("freehandStorage.flush()")
    chrome_page.navigate(server.address(client.httpd, client.hub))
    chrome_page.wait_for("document.documentElement.lang === 'zh-CN'")
    assert client.hub.controller(sid).agent.meta["model_calls"] == 0
    assert not chrome_page.exceptions


def test_preview_uses_different_cookie_host_and_blocks_service_origin(client, chrome_page):
    sid = create(client)
    start(chrome_page, client, sid)
    chrome_page.eval("freehandWorkbench.open('preview')")
    # nothing opened yet: the panel says how to get a page, instead of an empty frame
    chrome_page.wait_for("Boolean(document.querySelector('.preview-stage .panel-empty'))")
    chrome_page.eval("document.querySelector('.preview-address').value='http://127.0.0.1:49199'; "
                     "document.querySelector('.preview-bar').requestSubmit()")
    assert chrome_page.eval("new URL(document.querySelector('.dev-preview').src).hostname") == "localhost"
    chrome_page.eval("document.querySelector('.preview-address').value=location.origin; "
                     "document.querySelector('.preview-bar [aria-label=\"Load again\"]').click()")
    chrome_page.wait_for("document.querySelector('.preview-problem').textContent.includes('different local')")
    assert "49199" in chrome_page.eval("document.querySelector('.dev-preview').src")
    sandbox = chrome_page.eval("document.querySelector('.dev-preview').getAttribute('sandbox')")
    assert "allow-top-navigation" not in sandbox


def test_native_and_page_search_use_the_same_switcher():
    source = (Path(server.__file__).parent / "web" / "app.js").read_text()
    native = source[source.index('desktop.onCommand((name, value)'):]
    assert 'else if (name === "find") commandPalette();' in native


def test_remapped_shortcut_replaces_default_and_handles_document_events(client, chrome_page):
    sid = create(client)
    start(chrome_page, client, sid)
    chrome_page.eval("keep('noic.keybindings',{switcher:'Alt+9'}); "
                     "document.dispatchEvent(new KeyboardEvent('keydown',"
                     "{key:'k',code:'KeyK',metaKey:true,bubbles:true}))")
    assert not chrome_page.eval("dialog.open")
    chrome_page.eval("document.dispatchEvent(new KeyboardEvent('keydown',"
                     "{key:'9',code:'Digit9',altKey:true,bubbles:true}))")
    chrome_page.wait_for("dialog.open && Boolean(dialog.querySelector('.palette-search'))")
    assert not chrome_page.exceptions


def test_sidebar_refresh_keeps_keyboard_focus(client, chrome_page):
    from test_no_project import record
    sid = create(client)
    record(client.hub.controller(sid).dir, "Keyboard navigation", 1)
    start(chrome_page, client, sid)
    chrome_page.eval("document.querySelector('#sessions .row').focus(); drawSessions()")
    assert chrome_page.eval("document.activeElement.matches('#sessions .row')")


def test_delayed_stream_greeting_does_not_steal_workbench_focus(client, chrome_page):
    first, second = create(client), create(client)
    start(chrome_page, client, first)
    chrome_page.eval("window.originalEvents = EventSource; window.delayedStreams = []; "
                     "window.EventSource = class {constructor() {delayedStreams.push(this)} close() {}}; "
                     f"window.opening = openSession({json.dumps(second)}); void 0")
    chrome_page.wait_for("delayedStreams.length === 1")
    chrome_page.eval("document.querySelector('#inbox').focus(); "
                     "delayedStreams[0].onmessage({data:JSON.stringify({type:'hello',state:view.state})})")
    chrome_page.eval("opening")
    assert chrome_page.eval("document.activeElement.matches('#inbox')")
    chrome_page.eval("window.EventSource = originalEvents")


def test_overview_commits_shows_the_branch_and_settings_is_one_window(client, chrome_page):
    sid = create(client)
    cwd = client.hub.cwd
    git(cwd, "init", "-b", "main")
    for key, value in (("user.name", "Test"), ("user.email", "test@example.invalid"), ("commit.gpgsign", "false")):
        git(cwd, "config", key, value)
    (cwd / "a.txt").write_text("1\n")
    git(cwd, "add", ".")
    git(cwd, "commit", "-m", "initial")
    (cwd / "a.txt").write_text("2\n")
    start(chrome_page, client, sid)
    # No remote: overview offers a commit with a message started from the files it touches.
    chrome_page.eval("freehandPanels.refresh({pr:false});")
    chrome_page.eval("document.querySelector('.workspace-menu').click()")
    chrome_page.wait_for("document.querySelector('.git-action')?.textContent.trim() === 'Commit'")
    assert "main" in chrome_page.eval("document.querySelector('#composer .chip.branch').textContent")
    chrome_page.eval("void document.querySelector('.git-action').click()")
    chrome_page.wait_for("document.querySelector('#dialog').open "
                         "&& document.querySelector('#dialog input')?.value === 'Update a.txt'")
    chrome_page.eval("document.querySelector('#dialog form').requestSubmit()")
    # Polling the assertion must not refresh/lock the index while the app is committing.
    wait_until(lambda: git(cwd, "--no-optional-locks", "status", "--porcelain") == "", what="the commit")
    assert git(cwd, "log", "-1", "--format=%s").strip() == "Update a.txt"
    # the side panel's tabs
    chrome_page.eval("freehandPanels.openPanel('git')")
    chrome_page.wait_for("[...document.querySelectorAll('.drawer-tabs button')].map((b) => b.textContent).join() "
                         "=== 'Changes,Files,Git,Preview'")
    # the workbench's pages are in the settings window, and a question it asks opens over it
    chrome_page.eval("void openSettings('trash')")
    chrome_page.wait_for("Boolean(document.querySelector('dialog.settings .workbench[data-section=trash]'))")
    tabs = chrome_page.eval("[...document.querySelectorAll('dialog.settings nav button')].map((b) => b.textContent)")
    assert {"Appearance", "Shortcuts", "Usage", "Workspaces", "Trash", "About"} <= set(tabs)
    assert "Advanced" not in tabs                     # each connection has its own Advanced settings instead
    chrome_page.eval("void confirmDialog('Sure?', 'Nothing happens.', 'Yes')")
    chrome_page.wait_for("Boolean(document.querySelector('dialog.stacked[open]')) && $('dialog').open")
    assert client.hub.controller(sid).agent.meta["model_calls"] == 0
    assert not chrome_page.exceptions


def test_context_settings_are_opt_in_and_save_current_or_new_defaults(client, chrome_page):
    sid = create(client)
    start(chrome_page, client, sid)
    chrome_page.eval("void openSettings('context')")
    chrome_page.wait_for("Boolean(document.querySelector('.workbench[data-section=compaction] input'))")
    # a switch, off until the person turns it on; the thresholds show with it
    enabled = "document.querySelector('.workbench[data-section=compaction] .switch')"
    assert chrome_page.eval(enabled + ".getAttribute('aria-checked')") == "false"
    assert not chrome_page.eval("document.querySelector('[aria-label=\"Start at (tokens)\"]').checkVisibility()")
    chrome_page.eval(enabled + ".click(); "
                     "document.querySelector('[aria-label=\"Start at (tokens)\"]').value = '100000'; "
                     "[...document.querySelectorAll('.workbench button')].find(b => "
                     "b.textContent === 'Save').click()")
    chrome_page.wait_for("view.state.compaction?.enabled === true")
    assert client.hub.controller(sid).agent.cfg["compaction"]["threshold_tokens"] == 100000
    chrome_page.eval("const target = document.querySelector('.workbench[data-section=compaction] select'); "
                     "target.value = 'defaults'; target.dispatchEvent(new Event('change'))")
    # the new conversations' defaults are still off: saved as they are
    chrome_page.wait_for(enabled + ".getAttribute('aria-checked') === 'false'")
    chrome_page.eval("[...document.querySelectorAll('.workbench button')].find(b => "
                     "b.textContent === 'Save').click()")
    wait_until(lambda: session.read_settings().get("compaction", {}).get("enabled") is False,
               what="compaction defaults saved")
    assert client.hub.controller(sid).agent.cfg["compaction"]["enabled"]
    assert client.hub.controller(sid).agent.meta["model_calls"] == 0
    assert not chrome_page.exceptions


def test_a_commit_message_being_written_survives_staging_and_goes_once_committed(client, chrome_page):
    sid = create(client)
    cwd = client.hub.cwd
    git(cwd, "init", "-b", "main")
    git(cwd, "config", "user.email", "a@b.c")
    git(cwd, "config", "user.name", "A")
    (cwd / "notes.md").write_text("one\n")
    git(cwd, "add", ".")
    git(cwd, "commit", "-m", "initial")
    (cwd / "notes.md").write_text("two\n")
    start(chrome_page, client, sid)
    chrome_page.eval("freehandWorkbench.open('git')")
    chrome_page.wait_for("Boolean(document.querySelector('.git-files input[type=checkbox]'))")
    field = "[...document.querySelectorAll('.wb-field')].find(f => f.textContent.includes('Commit message'))"
    chrome_page.eval(f"(() => {{ const i = {field}.querySelector('input, textarea'); i.value = 'Say two'; "
                     "i.dispatchEvent(new Event('input')); })()")
    chrome_page.eval("document.querySelector('.git-files input[type=checkbox]').click()")
    chrome_page.eval("[...document.querySelectorAll('.workbench button')].find(b => b.textContent === 'Stage selected')"
                     ".click()")
    wait_until(lambda: git(cwd, "diff", "--cached", "--name-only").strip() == "notes.md", what="staged")
    # the panel is drawn again around the staged file, and what was written is still there
    chrome_page.wait_for("[...document.querySelectorAll('.git-files button')].some(b => b.textContent === 'Staged')")
    assert chrome_page.eval(f"{field}.querySelector('input, textarea').value") == "Say two"
    chrome_page.eval("[...document.querySelectorAll('.workbench button')].find(b => b.textContent === 'Commit staged')"
                     ".click()")
    chrome_page.wait_for("dialog.open")
    chrome_page.eval("[...document.querySelectorAll('#dialog button')].find(b => b.textContent === 'Commit').click()")
    wait_until(lambda: git(cwd, "log", "-1", "--format=%s").strip() == "Say two", what="the commit")
    chrome_page.eval("freehandWorkbench.open('git')")
    chrome_page.wait_for("document.querySelector('.git-content')?.textContent.includes('Working tree clean')")
    (cwd / "notes.md").write_text("three\n")
    chrome_page.eval("freehandWorkbench.open('git')")
    chrome_page.wait_for(f"Boolean({field})")
    assert chrome_page.eval(f"{field}.querySelector('input, textarea').value") == ""      # committed: let go
    assert not chrome_page.exceptions


def test_large_folders_can_be_paged_filtered_and_reopened_without_losing_the_filter(client, chrome_page, monkeypatch):
    monkeypatch.setattr(workbench, "FOLDER_LIMIT", 3)
    sid = create(client, True)
    root = client.hub.controller(sid).cwd
    for i in range(8):
        (root / f"Note {i}.txt").write_text(f"Note {i}")
    page = chrome_page
    start(page, client, sid)
    page.eval("freehandPanels.openPanel('files')")
    rows = "[...document.querySelectorAll('#drawer .file-name')].map(b => b.textContent.trim())"
    page.wait_for(f"{rows}.includes('Note 0.txt')")
    assert page.eval(rows) == ["Note 0.txt", "Note 1.txt", "Note 2.txt"]
    page.eval("document.querySelector('#drawer .files-next').click()")
    page.wait_for(f"{rows}.includes('Note 5.txt')")
    page.eval("document.querySelector('#drawer .files-prev').click()")
    page.wait_for(f"{rows}.includes('Note 1.txt')")
    page.eval("""const q = document.querySelector('#drawer .wb-filter');
                 q.value = 'Note 6'; q.dispatchEvent(new Event('input'));
                 q.value = 'nOte 7'; q.dispatchEvent(new Event('input'));""")
    page.wait_for(f"{rows}.includes('Note 7.txt')")
    assert page.eval(rows) == ["Note 7.txt"]
    page.eval("document.querySelector('#drawer .file-name').click()")
    page.wait_for("view.drawer === 'files' && !document.querySelector('.drawer-back').hidden")
    page.eval("document.querySelector('.drawer-back').click()")
    page.wait_for(f"{rows}.includes('Note 7.txt')")
    assert page.eval("document.querySelector('#drawer .wb-filter').value") == "nOte 7"
    page.eval("""const field = document.querySelector('#drawer .wb-filter');
                 field.value = ''; field.dispatchEvent(new Event('input'));""")
    page.wait_for(f"{rows}.includes('Note 0.txt')")
    assert page.eval(rows) == ["Note 0.txt", "Note 1.txt", "Note 2.txt"]


def test_folder_search_failure_stays_retryable_and_does_not_show_unrelated_results(client, chrome_page, monkeypatch):
    sid = create(client, True)
    root = client.hub.controller(sid).cwd
    for name in ("a", "b", "结果"):
        (root / name).write_text(name)
    monkeypatch.setattr(workbench, "FOLDER_LIMIT", 2)
    real = workbench.folder_view
    requests = []

    def unstable(base, data, changed=None):
        if data.get("q"):
            requests.append(data["q"])
            if len(requests) == 1:
                raise workbench.WorkbenchError("Offline", 409)
        return real(base, data, changed)

    monkeypatch.setattr(workbench, "folder_view", unstable)
    page = chrome_page
    start(page, client, sid)
    page.eval("freehandPanels.openPanel('files')")
    page.wait_for("Boolean(document.querySelector('#drawer .file-name'))")
    page.eval("""const field = document.querySelector('#drawer .wb-filter');
                 field.value = '结'; field.dispatchEvent(new InputEvent('input', {isComposing: true}));
                 field.value = '结果'; field.dispatchEvent(new CompositionEvent('compositionend'));""")
    page.wait_for("Boolean(document.querySelector('#drawer .files-retry'))")
    assert not page.eval("Boolean(document.querySelector('#drawer .file-row'))")
    page.eval("document.querySelector('#drawer .files-retry').click()")
    page.wait_for("document.querySelector('#drawer .file-name')?.textContent.trim() === '结果'")
    assert requests == ["结果", "结果"]


def test_files_shows_its_folder_as_steps_and_keeps_it_when_a_file_is_opened_and_closed(client, chrome_page):
    sid = create(client)
    cwd = client.hub.cwd
    (cwd / "src").mkdir()
    (cwd / "src" / "app.js").write_text("export const one = 1;\n")
    start(chrome_page, client, sid)
    chrome_page.eval("freehandPanels.openPanel('files')")
    chrome_page.wait_for("Boolean(document.querySelector('#drawer .file-row'))")
    folder = "[...document.querySelectorAll('#drawer .file-row .file-name')].find(b => b.textContent.trim() === %s)"
    chrome_page.eval(f"{folder % json.dumps('src')}.click()")
    crumbs = "[...document.querySelectorAll('#drawer .crumb')].map(c => c.textContent).join('/')"
    chrome_page.wait_for(f"{crumbs}.endsWith('/src')")
    # the list's options are in its menu, not three pop-up menus above it
    assert chrome_page.eval("document.querySelectorAll('#drawer .workbench select').length") == 0
    chrome_page.eval(f"{folder % json.dumps('app.js')}.click()")
    chrome_page.wait_for("view.drawer === 'files' && !document.querySelector('.drawer-back').hidden")
    assert chrome_page.eval("document.querySelector('.drawer-tabs').hidden")
    chrome_page.eval("document.querySelector('.drawer-back').click()")
    # back in the folder the file was opened from
    chrome_page.wait_for(f"view.drawer === 'workbench' && {crumbs}.endsWith('/src')")
    chrome_page.eval("document.querySelector('#drawer .crumb').click()")
    chrome_page.wait_for("document.querySelectorAll('#drawer .crumb').length === 1")
    assert client.hub.controller(sid).agent.meta["model_calls"] == 0
    assert not chrome_page.exceptions


def test_activity_reports_another_session_running_in_the_same_directory(client, chrome_page):
    from test_no_project import record
    first, second = create(client), create(client)
    for sid in (first, second):
        c = client.hub.controller(sid)
        record(c.dir, sid)
        c.busy = True
    try:
        start(chrome_page, client, first)
        chrome_page.eval("freehandWorkbench.open('tasks')")
        chrome_page.wait_for("document.querySelectorAll('.act-card').length === 2")
        assert chrome_page.eval("[...document.querySelectorAll('.act-card .act-sub')].every("
                                "s => s.textContent.includes('1 other session running here'))")
    finally:
        for sid in (first, second):
            client.hub.controller(sid).busy = False


def test_activity_shows_what_runs_and_reviewing_folds_cards_away_with_undo(client, chrome_page):
    import time
    from test_no_project import record

    run, bad, done = (create(client, True) for _ in range(3))
    for sid, title in ((run, "Builds the site"), (bad, "Hit a limit"), (done, "Wrote the notes")):
        record(client.hub.controller(sid).dir, title, 1)
    client.hub.controller(bad).emit({"type": "turn_end", "status": "error", "summary": "Rate limit reached"})
    client.hub.controller(done).emit({"type": "turn_end", "status": "replied", "summary": ""})
    c = client.hub.controller(run)
    c.busy, c.asked_at = True, time.time() - 75
    c.emit({"type": "tool_start", "name": "bash", "args": {"command": "\nnpm test -- --watch=false\necho done"}})
    page = chrome_page
    start(page, client, run)                           # the open one counts as seen: not one of those
    page.eval(f"unmarkSeen({bad!r}, 0); unmarkSeen({done!r}, 0); drawSessions()")
    assert page.eval("$('inbox').querySelector('.badge').textContent") == "3"
    try:
        page.eval("freehandWorkbench.open('tasks')")
        page.wait_for("Boolean(document.querySelector('.act-card'))")
        # running: what it is doing now, and for how long
        assert page.eval("[...document.querySelectorAll('.act-card')].map(c => c.dataset.id)") == [run]
        assert page.eval("document.querySelector('.act-now.cmd code').textContent") == "npm test -- --watch=false"
        assert page.eval("/^1:1\\d$/.test(document.querySelector('.act-clock').textContent)")
        assert page.eval("document.querySelector('.act-dot').classList.contains('working')")
        # stopping is a small square button named for a screen reader, there while the row is pointed at
        assert page.eval("document.querySelector('.act-stop').getAttribute('aria-label')") == "Stop"
        page.call("Input.dispatchMouseEvent", {"type": "mouseMoved", "x": 1, "y": 1})
        page.wait_for("getComputedStyle(document.querySelector('.act-stop')).opacity === '0'")
        # a described step says what the conversation says, and keeps saying it while the model thinks after it
        c.emit({"type": "tool_start", "name": "bash", "args": {"command": "ls", "description": "List the brand icons"}})
        c.emit({"type": "tool_end", "name": "bash", "ok": True})
        c.emit({"type": "model_call"})
        page.wait_for("document.querySelector('.act-now').textContent === 'List the brand icons'")
        assert not page.eval("document.querySelector('.act-now').classList.contains('cmd')")
        counts = "Object.fromEntries([...document.querySelectorAll('.act-tabs button')].map(b => " \
                 "[b.dataset.filter, b.querySelector('.count').textContent]))"
        assert page.eval(counts) == {"running": "1", "failed": "1", "unread": "2", "all": ""}
        # failed: reviewed, the card folds away; Undo brings it back
        page.eval("document.querySelector('.act-tabs [data-filter=failed]').click()")
        page.wait_for(f"document.querySelector('.act-card')?.dataset.id === {bad!r}")
        assert page.eval("document.querySelector('.act-now.bad').textContent") == "Failed: Rate limit reached"
        page.eval("document.querySelector('.act-review').click()")
        assert page.eval("document.querySelector('.act-card').classList.contains('leaving')")
        page.wait_for("!document.querySelector('.act-card') && Boolean(document.querySelector('.act-empty'))")
        assert page.eval(counts)["failed"] == ""
        assert "Marked as reviewed" in page.eval("$('toasts').textContent")
        page.eval("[...document.querySelectorAll('#toasts button')].find(b => b.textContent === 'Undo').click()")
        page.wait_for(f"document.querySelector('.act-card:not(.leaving)')?.dataset.id === {bad!r}")
        # needs review: all at once
        page.eval("document.querySelector('.act-tabs [data-filter=unread]').click()")
        page.wait_for("document.querySelectorAll('.act-card').length === 2 && !document.querySelector('.act-all').hidden")
        page.eval("document.querySelector('.act-all').click()")
        page.wait_for("!document.querySelector('.act-card') && "
                      "document.querySelector('.act-empty h3')?.textContent === 'All caught up'")
        assert page.eval("$('inbox').querySelector('.badge').textContent") == "1"
        assert not page.exceptions
    finally:
        c.busy = False


def test_a_turn_says_what_it_is_doing():
    from freehand.control import doing

    now = doing({"type": "model_call"}, None)
    assert now == {"kind": "thinking"}
    now = doing({"type": "tool_start", "name": "bash", "args": {"command": "\n  make all\nmake test"}}, now)
    assert now == {"kind": "command", "text": "make all"}
    assert doing({"type": "tool_output"}, now) is now
    now = doing({"type": "text", "delta": "Done"}, doing({"type": "tool_end"}, now))
    assert doing({"type": "text", "delta": "."}, now) is now and now["kind"] == "writing"
    assert doing({"type": "tool_start", "name": "read_image", "args": {}}, now) == {"kind": "tool", "text": "read_image"}
    assert doing({"type": "turn_end", "status": "replied"}, now) is None
    # a described step: its description is what Activity says, and it stays while the model thinks after it,
    # as the conversation's own live line does
    step = {"type": "tool_start", "name": "bash", "args": {"command": "make", "description": "Build the site"}}
    now = doing(step, None)
    assert now == {"kind": "command", "text": "Build the site", "label": "Build the site"}
    now = doing({"type": "model_call"}, doing({"type": "tool_end"}, now))
    assert now == {"kind": "thinking", "label": "Build the site"}
    assert doing({"type": "turn_end"}, now) is None


def test_trash_view_refreshes_after_another_window_replaced_the_entry(client, chrome_page):
    current, old = create(client), create(client)
    path = f"/api/sessions/{old}"
    assert client.request(path + "/title", {"title": "old note"})[0] == 200
    assert client.request(path + "/delete", {})[0] == 200
    start(chrome_page, client, current)
    chrome_page.eval("void openSettings('trash')")
    body = "document.querySelector('.workbench[data-section=trash]')"
    chrome_page.wait_for(f"{body}?.textContent.includes('old note')")
    assert wb.post(client, "restore", id=old)[0] == 200
    assert client.request(path + "/title", {"title": "second note"})[0] == 200
    assert client.request(path + "/delete", {})[0] == 200
    chrome_page.eval(f"{body}.querySelector('.btn:not(.danger)').click()")
    chrome_page.wait_for(f"{body}?.textContent.includes('second note')")
    assert chrome_page.eval("view.session") == current
    assert wb.get(client, "trash")[1]["items"][0]["title"] == "second note"
    chrome_page.eval(f"{body}.querySelector('.btn:not(.danger)').click()")
    chrome_page.wait_for(f"view.session === {old!r} && !dialog.open")
    assert not wb.get(client, "trash")[1]["items"]
    assert not chrome_page.exceptions


def test_delayed_trash_restore_cannot_take_over_a_different_conversation(client, chrome_page):
    current, other, deleted = create(client), create(client), create(client)
    assert client.request(f"/api/sessions/{deleted}/delete", {})[0] == 200
    page = chrome_page
    start(page, client, current)
    page.eval("void openSettings('trash')")
    button = "document.querySelector('.workbench[data-section=trash] .btn:not(.danger)')"
    page.wait_for(f"Boolean({button})")
    page.eval("""window.originalFetch = window.fetch;
      window.fetch = async (path, init) => {
        const response = await window.originalFetch(path, init);
        if (String(path).endsWith('/workbench/restore')) await new Promise(r => { window.releaseRestore = r; });
        return response;
      }""")
    page.eval(f"window.restoreButton = {button}; restoreButton.click()")
    page.wait_for("Boolean(window.releaseRestore)")
    page.eval(f"document.querySelector('.settings-close').click(); void openSession({other!r})")
    page.wait_for(f"view.session === {other!r}")
    page.eval("input.value = 'keep this draft'; input.dispatchEvent(new Event('input')); releaseRestore()")
    page.wait_for("!restoreButton.disabled")
    assert page.eval("[view.session, input.value, dialog.open]") == [other, "keep this draft", False]
    assert not wb.get(client, "trash")[1]["items"]
    assert not page.exceptions


def test_trash_uses_the_chosen_calendar_while_preserving_the_original_title(client, chrome_page):
    current, deleted = create(client), create(client)
    path = f"/api/sessions/{deleted}"
    title = "Archive · Nov 25, 02:16 AM"
    assert client.request(path + "/title", {"title": title})[0] == 200
    assert client.request(path + "/delete", {})[0] == 200
    stamp = wb.get(client, "trash")[1]["items"][0]["deleted_at"]
    start(chrome_page, client, current)
    chrome_page.eval("freehandLanguage('zh'); void openSettings('trash')")
    body = "document.querySelector('.workbench[data-section=trash]')"
    chrome_page.wait_for(f"{body}?.textContent.includes('{title}')")
    assert chrome_page.eval(f"{body}.textContent.includes(new Date({stamp}*1000).toLocaleString('zh-CN'))")
    assert not chrome_page.exceptions


def test_storage_check_is_manual_anonymous_retryable_and_fits_a_narrow_dialog(client, chrome_page, monkeypatch):
    from freehand import storage_report
    calls = []

    def sample():
        calls.append(1)
        if len(calls) == 1:
            raise OSError("private-error")
        return {
            "history": {"stores": 5, "nested": 2, "found": 1, "busy": 1, "unknown": 1},
            "sizes": {"sessions": 349, "snapshots": 1234, "workspaces": 879, "private-name": 3000},
            "drafts": {"text": 6, "complete": 3}, "partial": True, "path": "private-location",
        }

    monkeypatch.setattr(storage_report, "collect", sample)
    sid = create(client)
    start(chrome_page, client, sid)
    p = chrome_page
    p.set_viewport(390, 760)
    p.eval("input.value='keep my draft'; freehandLanguage('zh'); freehandWorkbench.open('health')")
    p.wait_for("document.querySelector('button.storage-check')?.offsetWidth > 0", timeout=4)
    assert not calls
    p.eval("document.querySelector('button.storage-check').click()")
    p.wait_for("document.querySelector('.storage-report').textContent.includes('暂时无法')", timeout=4)
    assert "private" not in p.eval("document.querySelector('.storage-report').textContent")
    p.eval("document.querySelector('button.storage-check').click()")
    p.wait_for("document.querySelector('.storage-report').textContent.includes('1 个快照库')", timeout=4)
    result = p.eval("document.querySelector('.storage-report').textContent")
    for expected in ["部分", "正在使用", "未能核对", "3 份完整副本", "NOIC_HOME", "会话记录"]:
        assert expected in result
    assert "private" not in result
    assert p.eval("document.querySelector('.storage-report').getAttribute('aria-live')") == "polite"
    assert p.eval("""[...document.querySelectorAll('.storage-report, button.storage-check')].every(
        n => n.getBoundingClientRect().right <= innerWidth && n.scrollWidth <= n.clientWidth + 1)""")
    assert p.eval("""(() => {
        const report=document.querySelector('.storage-report'), box=n=>n.getBoundingClientRect();
        const warn=report.querySelector('.warn'), muted=report.querySelector('.lede:not(.warn)');
        return getComputedStyle(warn).color!==getComputedStyle(muted).color &&
            box(report.firstChild).top - box(report.previousElementSibling).bottom >= 8 &&
            box(report.nextElementSibling).top - box(report.lastChild).bottom >= 8;
    })()""")
    p.set_viewport(320, 640)
    assert p.eval("""(() => {
        const page=document.querySelector('.settings-page');
        return page.scrollWidth <= page.clientWidth + 1 && [...page.querySelectorAll('button')].every(
            n => n.getBoundingClientRect().right <= innerWidth);
    })()""")
    assert len(calls) == 2 and p.eval("input.value") == "keep my draft"
    assert client.hub.controller(sid).agent.meta["model_calls"] == 0
