"""Run one terminal task without installing a keyboard or an interactive event loop."""
from __future__ import annotations

import json
import sys
from pathlib import Path
from typing import TYPE_CHECKING, Any

from freehand import __version__, hooks, session, usercommands
from freehand.runtime.agent import Agent
from freehand.terminal_commands import COMMANDS

if TYPE_CHECKING:
    from rich.console import Console


class JsonEvents:
    """`noic -p --json`: one JSON object per line on stdout for what the agent does."""

    STREAM = {"response.output_text.delta": "text", "response.reasoning_summary_text.delta": "reasoning"}

    def __init__(self, out: Any) -> None:
        self.out = out

    def emit(self, obj: dict[str, Any]) -> None:
        self.out.write(json.dumps(obj, ensure_ascii=False) + "\n")
        self.out.flush()

    def __call__(self, kind: str, data: dict[str, Any]) -> None:
        if kind == "stream":
            name = self.STREAM.get(data["event"])
            if name:
                self.emit({"type": name, "delta": data["data"].get("delta", "")})
        elif kind == "model_call":
            self.emit({"type": "model_call", "turn": data.get("turn")})
        elif kind == "tool_start":
            self.emit({"type": "tool_start", "name": data["name"], "args": data["args"]})
        elif kind == "tool_end":
            self.emit({"type": "tool_end", "name": data["name"], "result": str(data["result"])})
        elif kind == "transcript_edit":
            self.emit({"type": "context_edit", **{k: v for k, v in data.items()}})
        elif kind in ("retry", "transport_fallback", "compaction_start", "compaction", "compaction_failed"):
            self.emit({"type": kind, **data})

    def close_line(self) -> None:
        pass

    def settle(self, finished: bool = True) -> None:
        pass


JSON_SCHEMA = 1          # of the events `-p --json` prints; raised when an event changes its meaning or loses a field


def run_headless(session_dir: Path, *, console: Console | None = None, json_out: Any = None,
                 message: str | None = None, overrides: dict[str, Any] | None = None) -> tuple[int, str]:
    """Run a session without the interface. A new one works on its task.md; with *message* an earlier one gets that
    as its next message (*overrides*: the model and effort for this run) and ends when the model replies."""
    agent = Agent(session_dir)
    agent.log_to_stderr = False
    # Agent.__init__ keeps DEFAULT_CONFIG["workdir"] ("/app") until start()/run() reads config.json.
    try:
        saved_cfg = json.loads((session_dir / "config.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        saved_cfg = {}
    workdir = Path((saved_cfg.get("workdir") if isinstance(saved_cfg, dict) else None) or Path.cwd())
    hooks.attach(agent, session_dir, workdir)
    renderer: Any
    if json_out is not None:
        renderer = JsonEvents(json_out)
    else:
        from rich.console import Console
        from freehand.terminal_render import Renderer

        if console is None:
            console = Console(stderr=True, highlight=False)
        renderer = Renderer(console, workdir=workdir, theme=session.load_settings().get("theme"))
    agent.observer = renderer
    if json_out is not None:
        renderer.emit({"type": "session", "schema": JSON_SCHEMA, "id": session_dir.name, "path": str(session_dir),
                       "version": __version__, "resumed": message is not None})
    tidied: list[bool] = []

    def stopped() -> None:
        # For a message, submit() runs this while it holds the session lock, so the save cannot land in a turn
        # another process started on this session after the lock was let go.
        tidied.append(True)
        renderer.settle(finished=False)
        renderer.close_line()
        agent.interrupted()
        agent.finish("interrupted", "interrupted by the user")

    try:
        if message is None:
            rc = agent.run()
            status, summary = str(agent.meta["status"]), agent.meta.get("finish_summary")
        else:
            agent.start()
            agent.cfg.update(overrides or {})
            problem = session.credentials_problem(agent.cfg)
            if problem:
                if json_out is not None:
                    print(problem, file=sys.stderr)
                    renderer.emit({"type": "result", "status": "error", "summary": problem,
                                   "session": str(session_dir)})
                else:
                    from rich.text import Text
                    console.print(Text(problem))
                return 2, ""
            # a slash command that is a message is sent as the text it stands for, as the terminal sends it
            trusted = agent.cfg.get("project_instructions", True) is not False
            message = usercommands.expand(workdir, message, project=trusted, taken=COMMANDS) or message
            # leaves the session idle, for the next message
            status, summary = agent.submit(message, on_cancel=stopped)
            rc = 1 if status in ("error", "stopped_usage_limit") else 0
    except KeyboardInterrupt:
        if not tidied:
            stopped()
        return 130, ""
    renderer.settle()
    renderer.close_line()
    meta = agent.meta
    if json_out is not None:
        renderer.emit({"type": "result", "status": status, "summary": summary,
                       "session": str(session_dir), "model": agent.cfg.get("model"),
                       "usage": {k: meta.get(k) for k in ("model_calls", "tool_calls", "input_tokens", "cached_tokens",
                                                          "cache_write_tokens", "output_tokens", "cost_usd")}})
        return rc, ""
    from rich.text import Text
    from freehand.terminal_render import status_text

    renderer.gap("done")
    # one line, which the terminal wraps if it must: rich broke it before "session", leaving a " ·" at the end
    console.print(Text(f"{status_text(agent)} · {status} · session {session_dir}", style="dim"), soft_wrap=True)
    return rc, str(summary or "")
