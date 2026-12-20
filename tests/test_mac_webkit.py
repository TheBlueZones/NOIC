"""Exercise the same fresh-profile release check in Chromium before running it in WebKit on macOS."""
from pathlib import Path
import threading

from freehand import server
import test_web_e2e as e2e

chrome_page = e2e.chrome_page


def test_release_webview_checks_only_the_empty_landing_page(tmp_path, chrome_page):
    script = (Path(__file__).parents[1] / "native/macos/landing.js").read_text(encoding="utf-8")
    httpd, hub = server.make_server(tmp_path, 0)
    thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    thread.start()
    try:
        chrome_page.navigate(server.address(httpd, hub))
        chrome_page.wait_for("document.querySelector('.setup-tile[data-service=chatgpt]') !== null")
        chrome_page.wait_for(script)
        assert chrome_page.eval("document.querySelector('#input').value") == ""
        assert chrome_page.eval("view.session") is None
    finally:
        httpd.shutdown()
        httpd.server_close()
        thread.join(5)
