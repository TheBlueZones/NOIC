"""Format display text for both the terminal UI and lightweight listing commands."""
from __future__ import annotations

import re
from typing import Any

ESCAPES = re.compile(r"\x1b\[[0-9;?<>=]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[()][A-Z0-9]"
                     r"|[\x00-\x08\x0b-\x1f\x7f]")


def clean(text: Any) -> str:
    """Text from the model or a command with terminal control sequences removed: written raw, they act on the
    terminal (clear the screen, move the cursor, set the clipboard) instead of being read. Newlines and tabs stay."""
    return ESCAPES.sub("", str(text))


def one_line(text: Any) -> str:
    """A title, path or excerpt cannot insert a second row into a list or confirmation."""
    return re.sub(r"[\n\t\x80-\x9f\u2028\u2029\ud800-\udfff]", " ", clean(text))
