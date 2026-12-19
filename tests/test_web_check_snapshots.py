"""A real test run, a later edit and a read-only comparison in the web client."""
import json

from browser_ui import click
from test_check_snapshots import CHECK, SUITE, run
from test_server import project as project_fixture
from test_web_e2e import chrome_page as browser_page
from test_web_workbench import start

project = project_fixture
chrome_page = browser_page


def test_a_web_test_comparison_is_read_only_scoped_and_refreshable(project, chrome_page):
    page = chrome_page
    cwd = project.hub.cwd
    (cwd / "test_example.py").write_text(SUITE)
    (cwd / "amount").write_text("7")
    c, _, records = run(project, CHECK, "printf 8 > amount", CHECK)
    (cwd / "amount").write_text("6")
    start(page, project, c.dir.name)
    page.wait_for("view.state && !view.state.busy && document.querySelector('#log .say') !== null")
    assert page.eval("document.querySelectorAll('#log .test-comparison').length") == 2
    page.eval("window.freehandLanguage('zh')")
    page.wait_for("document.querySelector('.test-comparison').textContent.includes('测试后又有修改')")
    assert not page.eval("document.querySelectorAll('.test-comparison')[1].textContent.includes('测试后又有修改')")
    click(page, "#log .test-comparison")
    page.wait_for("document.querySelector('#drawer-body .d-file') && "
                  "document.querySelector('#drawer-body').textContent.includes('建议复测')")
    assert page.eval(f"diffData.testId === {json.dumps(records[0]['id'])}")
    assert page.eval("diffData.data.patch.includes('-7') && diffData.data.patch.includes('+6')")
    assert not page.eval("document.querySelector('#drawer .danger,#drawer .undo-these')")
    click(page, '#drawer-tools .toggle')
    assert not page.eval("document.querySelector('#drawer .danger,#drawer .undo-these')")
    (cwd / "amount").write_text("7")
    click(page, "#drawer-tools .refresh-test")
    page.wait_for("!document.querySelector('#drawer-body .d-file') && "
                  "document.querySelector('#drawer-body').textContent.includes('未发现文件差异')")
    assert (cwd / "amount").read_text() == "7" and len(c.snaps.entries()) == 1
    assert not page.exceptions
