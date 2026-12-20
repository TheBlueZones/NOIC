"""Cell layout shared by the interactive screen and printed output."""
from __future__ import annotations

from wcwidth import wcwidth

SPIN = "◜◠◝◞◡◟"                                       # a pen going round, for something being waited for
# Marks the full screen's log carries for a copy and never shows (no cell wide): where what is drawn beside the text
# ends (the thread, the › of your message), and the end of a line wrapped to the width, whose text goes on in the
# next one after a space or inside a word. A copy then takes the text as it was written, not as it was laid out.
TEXT_START, WRAP_SPACE, WRAP_JOIN = "\u2064", "\u2063", "\u2062"


class CopyableLog:
    """Render copy markers only to an in-memory log that understands them."""


def fit(text: str, width: int) -> str:
    """Cut to terminal cells, counting each character as prompt_toolkit does."""
    used = keep = 0
    for index, char in enumerate(text):
        used += max(0, wcwidth(char))
        if used > width:
            # Tool results can be very long. Stop as soon as the first omitted cell is known.
            return text[:keep] + "…"
        if used < width:
            keep = index + 1
    return text


def duration(seconds: float) -> str:
    s = int(seconds)
    return f"{s}s" if s < 60 else f"{s // 60}m {s % 60:02d}s" if s < 3600 else f"{s // 3600}h {s % 3600 // 60:02d}m"
