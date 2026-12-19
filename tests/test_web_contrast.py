"""Small labels, action states and syntax colours must stay readable on each of their surfaces."""
from __future__ import annotations

from test_terminal import contrast
import test_web_timeline as timeline

page = timeline.page


def test_day_night_and_system_text_contrast_including_selection_and_statuses(page):
    explicit = {}
    for theme, system in (("light", "dark"), ("dark", "light"), ("auto", "dark"), ("auto", "light")):
        feature = {"name": "prefers-color-scheme", "value": system}
        page.call("Emulation.setEmulatedMedia", {"features": [feature]})
        page.eval(f"applyTheme('{theme}')")
        colors = page.eval("""(() => {
          const root = getComputedStyle(document.documentElement);
          const css = name => root.getPropertyValue("--" + name).trim();
          const ctx = document.createElement("canvas").getContext("2d");
          const mix = (...colors) => {
            for (const color of colors) {
              ctx.fillStyle = color;
              ctx.fillRect(0, 0, 1, 1);
            }
            const rgb = ctx.getImageData(0, 0, 1, 1).data.slice(0, 3);
            return "#" + [...rgb].map(value => value.toString(16).padStart(2, "0")).join("");
          };
          const swatches = names => Object.fromEntries(names.split(" ").map(k => [k, mix(css(k))]));
          const surfaces = swatches("bg side raised codebg add del");
          surfaces.selected = mix(css("side"), css("press"));
          surfaces.hover = mix(css("raised"), css("hover"));
          const text = swatches("ink soft muted faint ok amber red pink link violet accent");
          text.placeholder = mix(css("raised"), getComputedStyle($("input"), "::placeholder").color);
          const code = swatches("syntax-keyword syntax-string syntax-number syntax-function syntax-type");
          return {surfaces, text, code, buttons: swatches("action-fill danger-fill")};
        })()""")
        if theme == "auto":
            assert colors == explicit[system]
        else:
            explicit[theme] = colors
        for background in colors["buttons"].values():
            assert contrast("#ffffff", background) >= 4.5
        for surface, background in colors["surfaces"].items():
            foregrounds = dict(colors["text"])
            if surface in ("codebg", "add", "del"):
                foregrounds.update(colors["code"])
            for name, foreground in foregrounds.items():
                ratio = contrast(foreground, background)
                assert ratio >= 4.5, f"{theme} {name} on {surface}: {ratio:.2f}:1"
