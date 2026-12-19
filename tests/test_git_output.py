"""A truncated preview must retain decoded text, timeout and error semantics."""
from __future__ import annotations

import os
import subprocess
import sys

import pytest

from freehand import git_output


def test_bounded_capture_drains_both_pipes_even_after_the_preview_and_reports_failure(tmp_path):
    command = ("import sys; "
               "sys.stdout.buffer.write(b'a'*32767 + b'\\r\\n' + '🗂'.encode() + b'\\xff' + b'b'*1_000_000); "
               "sys.stderr.buffer.write(b'late failure' + b'!'*1_000_000); sys.exit(7)")
    result = git_output.capture([sys.executable, "-c", command], cwd=tmp_path, env=os.environ.copy(),
                                timeout=10, limit=32771)
    assert result.returncode == 7
    assert result.stdout == "a" * 32767 + "\n🗂�b"
    assert result.stderr.startswith("late failure") and len(result.stderr) == 4000


def test_bounded_capture_times_out_even_after_receiving_the_requested_text(tmp_path):
    command = "import time; print('x'*100000,flush=True); time.sleep(20)"
    with pytest.raises(subprocess.TimeoutExpired):
        git_output.capture([sys.executable, "-c", command], cwd=tmp_path, env=os.environ.copy(),
                           timeout=0.5, limit=50)
