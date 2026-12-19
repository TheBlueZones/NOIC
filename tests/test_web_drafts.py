"""Two open conversations must not erase one another's text, files, or unsent images."""
from __future__ import annotations

import base64
import json

from test_web_e2e_more import PNG
import test_web_timeline as timeline

page = timeline.page


def peer(page):
    page.call("Runtime.evaluate", {"expression": "window.peer = window.open(location.href)", "userGesture": True})
    page.wait_for("!!peer && !!peer.bringDraft && !!peer.document.querySelector('.welcome')")


def test_typing_elsewhere_does_not_delete_an_attachment_and_switching_brings_it_back(page):
    peer(page)
    try:
        page.eval("""view.session = 'first'; bringDraft();
          attach([new File(['notes'], 'readme.txt', {type:'text/plain'})])""")
        page.wait_for("view.files.length === 1 && !pendingAttachments().length")
        assert page.eval("saveDrafts(); freehandStorage.flush()")
        page.wait_for("!!JSON.parse(peer.localStorage.getItem('noic.draftFiles') || '{}').first")
        page.eval("""peer.setInput("separate text", 0); peer.grow(); peer.saveDrafts()""")
        assert page.eval("peer.freehandStorage.flush()")
        assert page.eval("""api('/api/workbench/state').then(saved =>
          JSON.parse(saved['noic.draftFiles']).first?.[0].text || '')""") == "notes"
        assert page.eval("peer.hasDraft('first')")
        assert page.eval("peer.document.querySelector('#thumbs').hidden")
        assert page.eval("view.files[0].text") == "notes"
        page.eval("view.files.splice(0); drawThumbs(); saveDrafts()")
        page.wait_for("!peer.hasDraft('first')", timeout=3)
    finally:
        page.eval("peer?.close()")


def test_typing_does_not_rewrite_images_or_duplicate_their_previews_in_storage(page):
    data = base64.b64encode(PNG).decode()
    page.eval(f"""view.session = 'first'; bringDraft();
      view.images.push({{name:"sample.png", data:'{data}', url:'data:image/png;base64,{data}'}});
      drawThumbs(); saveDrafts()""")
    assert page.eval("freehandStorage.flush()")
    record = page.eval("api('/api/workbench/state').then(saved => JSON.parse(saved['noic.draftImages']).first[0])")
    assert record["data"] == data
    assert "url" not in record
    calls = page.eval("""(() => {
      const stringify = JSON.stringify;
      let images = 0;
      JSON.stringify = function(value, ...args) {
        if (value === draftImages || value === view.images || value === view.images[0]) images++;
        return stringify.call(this, value, ...args);
      };
      try {
        for (const word of ["one", "two", "three"]) { setInput(word, word.length); grow(); saveDrafts(); }
      } finally { JSON.stringify = stringify; }
      return images;
    })()""")
    assert calls == 0
    page.eval("view.images.length = 0; drawThumbs(); saveDrafts()")
    assert page.eval("freehandStorage.flush()")
    assert page.eval("api('/api/workbench/state').then(saved => JSON.parse(saved['noic.draftImages']))") == {}


def test_a_damaged_attachment_entry_does_not_block_another_sessions_draft(page):
    data = base64.b64encode(PNG).decode()
    page.eval("""api('/api/workbench/state', {changes:{
      'noic.drafts': {first:'My notes', other:42}, 'noic.draftFiles':{first:[null, {name:'keep', text:'A'}]},
      'noic.draftImages': {other:42,first:[{name:'img.png',data:DATA},null]}}})""".replace("DATA", json.dumps(data)))
    page.eval("window.previousPage = true")
    page.call("Page.reload")
    page.wait_for("!window.previousPage && !!document.querySelector('#log .welcome')")
    page.eval("view.session = 'first'; bringDraft()")
    assert page.eval("input.value") == "My notes"
    assert page.eval("view.images.map(v => v.url)") == ["data:image/png;base64," + data]
    assert page.eval("view.files.map(v => v.text)") == ["A"]
    assert page.eval("hasDraft('other')") is False


def test_new_drafts_do_not_silently_evict_the_first_forty(page):
    assert page.eval("""(() => {
      for (let i=0; i<44; i++) drafts["key"+i] = "unsent "+i;
      saveDrafts();
      return freehandStorage.flush();
    })()""")
    expected = {f"key{i}": f"unsent {i}" for i in range(44)}
    assert page.eval("api('/api/workbench/state').then(saved => JSON.parse(saved['noic.drafts']))") == expected
    page.eval("delete drafts.key1; saveDrafts()")
    assert page.eval("freehandStorage.flush()")
    del expected["key1"]
    assert page.eval("api('/api/workbench/state').then(saved => JSON.parse(saved['noic.drafts']))") == expected


def test_attachment_from_another_window_never_joins_the_active_composer_silently(page):
    peer(page)
    try:
        page.eval("""input.value='typing here'; grow(); saveDrafts();
          peer.attach([new File(['unrelated'], 'other.md', {type:'text/plain'})])""")
        page.wait_for("!!JSON.parse(localStorage.getItem('noic.draftFiles') || '{}')[draftKey()]")
        page.eval("window.here = draftKey(); input.value += ' too'; grow(); saveDrafts()")
        assert page.eval("input.value") == "typing here too"
        assert page.eval("view.files.length") == 0
        assert page.eval("JSON.parse(localStorage.getItem('noic.draftFiles'))[here][0].text") == "unrelated"
        page.eval("view.session='different'; bringDraft(); view.session=null; bringDraft()")
        assert page.eval("view.files.map(file => file.name)") == ["other.md"]
        assert page.eval("input.value") == "typing here too"
    finally:
        page.eval("peer?.close()")


def test_manual_export_can_recover_the_current_draft_with_no_browser_only_links(page):
    data = base64.b64encode(PNG).decode()
    page.eval(f"""input.value = "recover this";
      view.images = [{{name:"image.png",data:"{data}",url:"data:image/png;base64,{data}"}}];
      view.files = [{{name:"notes.txt",text:"context"}}]; drawThumbs(); void freehandWorkbench.open("health")""")
    page.wait_for("dialog.open && dialog.textContent.includes('Export current draft')")
    exported = page.eval("""(async () => {
      const original = HTMLAnchorElement.prototype.click;
      const create = URL.createObjectURL;
      let name, file;
      URL.createObjectURL = (blob) => { file = blob; return create.call(URL, blob); };
      HTMLAnchorElement.prototype.click = function() { name = this.download; };
      try {
        Array.from(dialog.querySelectorAll("button")).find(n => n.textContent === "Export current draft").click();
        return [name, JSON.parse(await file.text())];
      } finally { HTMLAnchorElement.prototype.click = original; URL.createObjectURL = create; }
    })()""")
    assert exported == ["noic-draft.json", {
        "text": "recover this", "files": [{"name": "notes.txt", "text": "context"}],
        "images": [{"name": "image.png", "data": data}],
    }]
