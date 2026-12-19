"""Long reviews retain the file, line numbers and search across view changes without a DOM node for every line."""
from __future__ import annotations

import json

import test_web_git_review as review

client = review.client
chrome_page = review.chrome_page


def find(page, value):
    page.eval(f"""(() => {{
        const query = document.querySelector('.d-pager input[type=search]');
        query.value={json.dumps(value)};
        query.dispatchEvent(new Event('input'));
    }})()""")


def test_reach_and_comment_on_the_last_lines_of_a_big_patch(client, chrome_page):
    page = chrome_page
    root = review.changed(client, page)
    (root / "alpha.txt").write_text("".join(f"样本 {i:05}    06:42 水位\n" for i in range(1, 12001)))
    page.set_viewport(390, 720)
    page.eval("freehandWorkbench.open('git')")
    page.wait_for("!!document.querySelector('.git-patch .d-num')")
    count = page.eval("document.querySelectorAll('.git-patch .d-num').length")
    assert 60 < count <= 480
    assert page.eval("!!document.querySelector('.d-pager input[type=search]')")
    page.eval("document.querySelector('.d-pager button:last-child').click()")
    assert int(page.eval("document.querySelector('.d-add .d-num').dataset.line")) > 60
    page.eval("document.querySelector('.d-pager button').click()")
    assert page.eval("document.querySelector('.d-add .d-num').dataset.line") == "1"
    find(page, "1199")
    page.wait_for("!!document.querySelector('.git-patch .d-match')")
    assert page.eval("document.querySelector('.d-match .d-num').dataset.line") == "1199"
    page.eval("document.querySelector('.d-pager input').dispatchEvent("
              "new KeyboardEvent('keydown', {key:'Enter', bubbles:true}))")
    assert page.eval("document.querySelector('.d-match .d-num').dataset.line") == "11199"
    page.eval("document.querySelector('.d-pager button:last-child').click()")
    assert page.eval("document.querySelector('.d-match .d-num').dataset.line") == "11990"
    page.eval("document.querySelector('.d-pager input').dispatchEvent("
              "new KeyboardEvent('keydown', {key:'Enter', shiftKey:true, bubbles:true}))")
    assert page.eval("document.querySelector('.d-match .d-num').dataset.line") == "11199"
    find(page, "样本 12000")
    page.wait_for("document.querySelector('.d-match .d-num')?.dataset.line === '12000'")
    assert page.eval("document.querySelector('.d-pager').scrollWidth <= document.querySelector('.d-pager').clientWidth")
    page.eval("document.querySelector('.d-match .d-num').click()")
    page.wait_for("dialog.open")
    page.eval("dialog.querySelector('input').value='核对末尾';dialog.querySelector('form').requestSubmit()")
    page.wait_for("input.value.includes('核对末尾')")
    assert "alpha.txt:12000" in page.eval("input.value")
    assert "样本 12000" in page.eval("input.value")
    assert not page.exceptions


def test_paged_changes_retain_the_selected_source_across_split_wrap_and_refresh(client, chrome_page):
    page = chrome_page
    review.changed(client, page)
    page.eval("""window.originalApi = api;
        const data = {
          files:[{path:'notes.py',status:'M',added:4000,deleted:4000}],
          patch:'diff --git a/notes.py b/notes.py\\n@@ -1,4000 +1,4000 @@\\n' +
            Array.from({length:4000},(_,i)=>'-old '+(i+1)+'\\n').join('') +
            Array.from({length:4000},(_,i)=>'+new '+(i+1)+'\\n').join(''),
          label:'test review'
        };
        api=async (path, body)=>path.endsWith('/changes') ? data : originalApi(path, body);
        showChanges()""")
    page.wait_for("!!document.querySelector('.d-file')")
    assert page.eval("document.querySelectorAll('.d-num').length") <= 480
    find(page, "new 3999")
    page.wait_for("!!document.querySelector('.d-match')")
    page.eval("document.querySelector('.d-match').scrollIntoView({block:'center'})")
    before = page.eval("document.querySelector('.d-match').getBoundingClientRect().top")
    assert 50 < before < page.eval("innerHeight")
    page.eval("document.querySelector('[aria-label=\"Side-by-side diff\"]').click()")
    page.wait_for("!!document.querySelector('.d-pair .d-match')")
    page.eval("document.querySelector('[aria-label=\"Wrap diff lines\"]').click()")
    page.eval("document.querySelector('.d-pager input').focus({preventScroll:true}); "
              "document.activeElement.setSelectionRange(4,8); showChanges(null,null,true)")
    assert page.eval("document.querySelector('.d-pager input').value") == "new 3999"
    assert page.eval("document.querySelector('.d-match .d-num').dataset.line") == "3999"
    assert page.eval("document.querySelector('.d-match').parentElement.textContent.includes('old 3999')")
    assert abs(page.eval("document.querySelector('.d-match').getBoundingClientRect().top") - before) < 5
    assert page.eval("document.activeElement.matches('.d-pager input') && document.activeElement.selectionStart===4")
    find(page, "no hit")
    assert not page.eval("!!document.querySelector('.d-match')")
    assert page.eval("!!document.querySelector('.d-num')"), "a missed search must not blank the review"
    assert not page.exceptions
