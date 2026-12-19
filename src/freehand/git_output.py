"""Capture Git previews without buffering an entire patch or treating a short read as success."""
from __future__ import annotations

import subprocess
import threading
import time
from pathlib import Path
from typing import TextIO

PATCH_CHARS = 400_000


def capture(args: list[str], *, cwd: Path, env: dict[str, str], timeout: float,
            limit: int | None = None) -> subprocess.CompletedProcess[str]:
    if limit is None:
        return subprocess.run(args, cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                              encoding="utf-8", errors="replace", timeout=timeout)

    # A preview still needs Git's final exit status. Drain both pipes concurrently (also on Windows), retaining
    # only the requested number of decoded characters and a short error. Never spill private changes to disk.
    process = subprocess.Popen(args, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, encoding="utf-8", errors="replace")
    deadline = time.monotonic() + timeout
    stdout: list[str] = []
    stderr: list[str] = []
    failed: list[OSError] = []

    def drain(stream: TextIO, parts: list[str], remaining: int) -> None:
        try:
            with stream:
                while chunk := stream.read(32_768):
                    if remaining > 0:
                        parts.append(chunk[:remaining])
                        remaining -= len(parts[-1])
        except OSError as exc:
            failed.append(exc)

    readers = [threading.Thread(target=drain, args=(pipe, parts, budget), daemon=True)
               for pipe, parts, budget in ((process.stdout, stdout, limit), (process.stderr, stderr, 4000))]
    try:
        for reader in readers:
            reader.start()
        code = process.wait(timeout=timeout)
        for reader in readers:
            reader.join(max(0, deadline - time.monotonic()))
            if reader.is_alive():  # A child may still hold the pipe open after Git exits.
                raise subprocess.TimeoutExpired(args, timeout)
    except BaseException:
        process.kill()
        process.wait()
        raise
    if failed:
        raise failed[0]
    return subprocess.CompletedProcess(args, code, "".join(stdout), "".join(stderr))
