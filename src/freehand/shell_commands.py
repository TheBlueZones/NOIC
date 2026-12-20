"""The user's own ! commands, shared between the terminal and the local session service."""
from __future__ import annotations

import os
import subprocess
from pathlib import Path
from typing import Any

from freehand.runtime.agent import truncate_middle


def run(command: str, cwd: Path, max_chars: int = 40000,
        started: Any = None, output: list[bytes] | None = None) -> tuple[int, str]:
    """Run the person's own `!command` in their shell environment. Returns (exit code, output, middle-truncated).
    *started* is given the process, so that it can be stopped (the page's Esc); it runs in a group of its own, so
    stopping it stops what it started too. *output* gets the output as it comes, for the screen to show it live."""
    proc = subprocess.Popen(["bash", "-lc", command], cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            stdin=subprocess.DEVNULL, start_new_session=True)
    if started:
        started(proc)
    chunks = output if output is not None else []
    try:
        assert proc.stdout is not None
        while True:
            chunk = proc.stdout.read1(65536)
            if not chunk:
                break
            chunks.append(chunk)
        proc.wait()
    except BaseException:                         # Ctrl-C in the terminal: the command goes with it
        stop(proc)
        raise
    return proc.returncode, truncate_middle(b"".join(chunks).decode("utf-8", "replace"), max_chars, None)


def shown_so_far(chunks: list[bytes], limit: int = 200_000) -> str:
    """The end of what a running command has written, as text, for its live tail: a line a progress bar redraws
    with carriage returns as it now stands."""
    text = b"".join(chunks[-200:])[-limit:].decode("utf-8", "replace").replace("\r\n", "\n")
    return "\n".join(line.rstrip("\r").rsplit("\r", 1)[-1] for line in text.split("\n"))


def stop(proc: Any) -> None:
    import signal
    try:
        os.killpg(proc.pid, signal.SIGTERM)
        proc.wait(2)
    except (OSError, subprocess.TimeoutExpired):
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except OSError:
            pass
    proc.wait()
