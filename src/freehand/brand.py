"""NOIC's Ripple mark and wordmark in a terminal."""
from __future__ import annotations

from rich.style import Style
from rich.text import Text

from freehand import DISPLAY_NAME, meter

# The N from favicon.svg sampled onto a 24 by 20 dot grid. Braille keeps the curves at normal text size.
MARK = (" ⢀⣴⣶⣦⡀    ⣴⡆",
        " ⣼⡿ ⢻⣿⡀  ⢠⣿⡇",
        "⢀⣿⡇  ⢿⣧  ⢸⣿",
        "⢸⣿   ⠘⣿⣆⢀⣿⡏",
        "⠸⠟    ⠘⠿⠿⠟")
WIDTH = max(len(row) for row in MARK)


def _ripple(text: str, p: dict[str, str]) -> Text:
    stops = meter.spectrum(p)
    row = Text(text)
    last = max(1, len(text) - 1)
    for i, ch in enumerate(text):
        if ch != " ":
            row.stylize(Style(color=meter.ramp(stops, i / last)), i, i + 1)
    return row


def mark(p: dict[str, str]) -> list[Text]:
    """Pad before shading so the gradient stays aligned across all rows."""
    return [_ripple(row.ljust(WIDTH), p) for row in MARK]


def banner(p: dict[str, str], version: str, lines: list[Text], drawn: bool = True) -> list[Text]:
    """The wordmark remains readable even when there is no room for the N or no braille support."""
    head = _ripple(DISPLAY_NAME, p)
    head.stylize("bold")
    head.append(f"  v{version}", style="dim")
    beside = [head, Text(), *lines]
    if not drawn:
        return [Text("  ") + row for row in beside]
    beside.insert(0, Text())
    drawing = mark(p) + [Text(" " * WIDTH)] * max(0, len(beside) - len(MARK))
    rows = []
    for i, row in enumerate(drawing):
        text = beside[i] if i < len(beside) else Text()
        rows.append((Text("  ") + row + Text("   ") + text) if text.plain else Text("  ") + row)
    return rows
