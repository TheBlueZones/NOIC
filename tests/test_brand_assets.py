"""Keep the shipped icon, theme lockups and generated desktop artwork in sync, without image dependencies."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import re
import struct
import xml.etree.ElementTree as ET

from freehand import server

ROOT = Path(__file__).resolve().parents[1]
NS = "{http://www.w3.org/2000/svg}"
PALETTE = ("#FFC42E", "#FF8A2A", "#22C3F3", "#3A78FF", "#FF8A2A",
           "#FF4A4A", "#FF4D8D", "#7A4DFF", "#3A78FF")


def svg(name):
    return ET.parse(ROOT / name).getroot()


def colors(root):
    return tuple(g.find(NS + "stop").get("stop-color") for g in root.iter(NS + "radialGradient"))


def test_readme_headers_keep_the_original_signature_and_spectrum():
    paths = []
    for theme in ("light", "dark"):
        header = svg(f"docs/assets/readme-header-{theme}.svg")
        assert colors(header) == PALETTE
        shapes = list(header.iter(NS + "path"))
        assert len(shapes) == 12
        mark = shapes[0].get("d")
        assert all(p.get("d") == mark for p in shapes[:10])
        wordmark = shapes[10]
        assert wordmark.get("stroke") == wordmark.get("fill")
        assert wordmark.get("stroke-width") == "4"
        assert wordmark.get("stroke-linejoin") == "round"
        paths.append((mark, wordmark.get("d")))
    assert paths[0] == paths[1]


def test_noic_ripple_uses_one_gradient_across_the_wordmark_and_the_same_n_on_the_icon():
    paths = []
    for theme, palette in [("light", ["#459F99", "#459EAF", "#498ABE", "#737FBA"]),
                           ("dark", ["#97E2CF", "#7ED4DE", "#8CBFEA", "#B6B7EA"])]:
        logo = svg(f"src/freehand/web/logo-on-{theme}.svg")
        assert logo.get("aria-label") == "NOIC"
        gradient = logo.find(f".//{NS}linearGradient[@id='ink']")
        assert gradient.get("gradientUnits") == "userSpaceOnUse"
        assert [stop.get("stop-color") for stop in gradient] == palette
        letters = logo.findall(f"{NS}g/{NS}path")
        assert len(letters) == 5  # N, O, the water inside the O, I and C
        assert all("url(#ink)" in (p.get("stroke"), p.get("fill")) for p in letters)
        paths.append((logo.get("viewBox"), [p.get("d") for p in letters]))
    assert paths[0] == paths[1]
    icon = svg("src/freehand/web/favicon.svg")
    assert icon.get("aria-label") == "NOIC" and icon.get("viewBox") == "0 0 100 100"
    assert icon.find(f"{NS}g/{NS}path").get("d") == paths[0][1][0]


def test_desktop_rasters_are_current_and_have_the_expected_canvas():
    manifest = json.loads((ROOT / "desktop/build/icons.json").read_text())
    outputs = {"desktop/build/icon.png", "desktop/build/icon-mac.png"}
    assert set(manifest["sha256"]) == outputs | {"src/freehand/web/favicon.svg"}
    assert manifest["size"] == 1024 and manifest["mac_tile"] == 824
    for name, digest in manifest["sha256"].items():
        data = (ROOT / name).read_bytes()
        assert hashlib.sha256(data).hexdigest() == digest, f"Regenerate desktop icons: {name} has changed"
        if name in outputs:
            assert data[:8] == b"\x89PNG\r\n\x1a\n"
            assert data[12:16] == b"IHDR"
            assert struct.unpack(">IIBB", data[16:26]) == (1024, 1024, 8, 6)


def test_desktop_packages_use_the_current_icons():
    build = json.loads((ROOT / "desktop/package.json").read_text())["build"]
    assert build["mac"]["icon"] == "build/icon-mac.png"
    assert build["linux"]["icon"] == "build/icon.png"
    assert {"build/icon.png", "build/icon-mac.png"} <= set(build["files"])


def test_web_serves_the_same_brand_assets_that_ship_on_disk():
    for name in ("favicon.svg", "logo-on-light.svg", "logo-on-dark.svg"):
        data, content_type = server.STATIC["/" + name]
        assert content_type == "image/svg+xml"
        assert data == (ROOT / "src/freehand/web" / name).read_bytes()


def test_readmes_reference_both_noic_logos_with_a_shared_cache_version():
    versions = set()
    for name in ("README.md", "README.zh-CN.md"):
        readme = (ROOT / name).read_text()
        urls = re.findall(r'(?:srcset|src)="(src/freehand/web/logo-on-(?:light|dark)\.svg\?v=[^"]+)"', readme)
        assert len(urls) == 2
        assert {url.split("?")[0] for url in urls} == {
            "src/freehand/web/logo-on-light.svg", "src/freehand/web/logo-on-dark.svg",
        }
        assert 'alt="NOIC"' in readme
        versions.update(url.split("?v=")[1] for url in urls)
        assert all((ROOT / url.split("?")[0]).is_file() for url in urls)
    assert len(versions) == 1


def test_readmes_show_the_test_comparison_before_installation():
    for suffix in ("", ".zh-CN"):
        readme = (ROOT / f"README{suffix}.md").read_text()
        chart = f"docs/assets/test-review{suffix}.svg"
        assert readme.index('alt="NOIC"') < readme.index(chart) < readme.index("git clone")
        root = svg(chart)
        assert root.find(NS + "title").text and root.find(NS + "desc").text
        labels = list(root.itertext())
        for text in ("- if subtotal > 100:", "+ if subtotal >= 100:", "- return 8", "+ return 6"):
            assert text in labels
