"""Interactive terminal session with a fixed input area and scrollable activity log."""
from __future__ import annotations

import contextlib
import difflib
import json
import math
import os
import re
import shlex
import subprocess
import sys
import threading
import time
from pathlib import Path
from typing import Any

from rich.console import Console, Group
from rich.padding import Padding
from rich.table import Table
from rich.text import Text

from freehand import (DISPLAY_NAME, __version__, attachments, brand, cli, connections, export, hooks, inputs, meter,
                      model_lists, presentation, session, shell_commands, style, tui, usercommands)
from freehand.presentation import (context_share, cost_text, edit_note, effort_label, efforts_text, kfmt, plan_text,
                                   said_item, urlparse_host, user_item_text)
from freehand.runtime import auth, providers
from freehand.terminal_commands import ALIASES, COMMAND_GROUPS, COMMANDS
from freehand.terminal_text import clean
from freehand.runtime.agent import Agent, Cancelled, SessionBusy, image_part, plan_signs
from freehand.snapshots import SnapshotConflict, SnapshotError, Snapshots
from freehand.terminal_theme import TerminalTheme
from freehand.terminal_render import DOT, Deferred, PIPE, Renderer, TAIL_LINES, plain_line, shimmer, size_text

EFFORTS = presentation.EFFORTS
PLAN_SERVICES = presentation.PLAN_SERVICES
service_text = presentation.service_text
models_scope = presentation.models_scope
models_key = presentation.models_key

NEEDS_ARG = {"/rename"}
SCROLLBACK_LINES = 5000                   # of the conversation, written to the terminal on leaving the full screen
GATEWAY_DOC = f"https://github.com/TheBlueZones/NOIC/blob/noic-v{__version__}/docs/gateway.md"
MCP_TIMEOUT_S = 30.0                                   # for a server to list its tools when /mcp asks
PERMISSION_KEYS = ("project_instructions",)
DIFF_LINES = 400                                       # of /diff before it says how to narrow it
REPLAY_STEPS = 40                                      # of a resumed session drawn at first (ctrl+o: all of them)


def footer_parts(agent: Agent) -> tuple[str, str]:
    """The footer around its context bar: model and effort before it, cost after."""
    m, cfg = agent.meta, agent.cfg
    after = []
    if cost_text(agent, long=False) and m.get("cost_usd", 0) >= 0.01:
        after.append(cost_text(agent, long=False))
    return f"{cfg.get('model')} · {cfg.get('reasoning_effort')}", " · ".join(after)


def short_path(p: Path) -> str:
    home = str(Path.home())
    s = str(p)
    return "~" + s[len(home):] if s == home or s.startswith(home + os.sep) else s


def paste_lines(data: str) -> int:
    """Lines in pasted text as an editor counts them: a newline at the end starts no line of its own."""
    return data.rstrip("\n").count("\n") + 1


class Interactive:
    """The input stays at the bottom while the model works in a background thread. Enter while it works sends a
    message for its next step; Esc or Ctrl-C stops the turn; Ctrl-D quits when idle."""

    BUSY_OK = {"/help", "/status", "/usage", "/thinking", "/theme", "/skills", "/diff", "/copy", "/quit", "/vim",
               "/mouse"}

    def __init__(self, session_dir: Path, cwd: Path, *, console: Console | None = None,
                 pt_input: Any = None, pt_output: Any = None, first: str | None = None,
                 overrides: dict[str, Any] | None = None) -> None:
        self.cwd = cwd
        # --model, --effort and the rest as given to this process: /new and /fork keep them, as the first one had
        self.overrides = dict(overrides or {})
        self.hidden_steps = 0                            # of a resumed session, not drawn (ctrl+o draws them)
        # in a terminal the session runs on one fixed full screen: what it prints goes to a log
        # shown above the input, which stays at the bottom; scrolling moves through the log, never the terminal
        self.log: tui.ScreenLog | None = None
        self.logc: tui.LogConsole | None = None
        if console is None and sys.stdout.isatty() and sys.stdin.isatty():
            self.log = tui.ScreenLog(on_change=lambda: self.refresh())
            probe = Console()
            console = Console(file=self.log, force_terminal=True, color_system=probe.color_system,  # type: ignore[arg-type]
                              width=probe.width, highlight=False)
            self.logc = tui.LogConsole(console, self.log)   # keeps every print, to draw the log again
        self.c = console or Console(highlight=False)
        settings = session.load_settings()
        self.renderer = Renderer(self.c, thinking=str(settings.get("show_thinking", "titles")), draw_spinner=False,
                                 live=True, workdir=cwd, theme=settings.get("theme"))
        self.theme_setting = str(settings.get("theme") or "auto")
        self.terminal_theme: TerminalTheme | None = None
        tui.mouse_capture[0] = settings.get("mouse", True) is not False
        self.renderer.live_blocks = self.logc is not None
        self.renderer.logc = self.logc
        self.pt_input, self.pt_output = pt_input, pt_output
        self.prompt: tui.InputArea | None = None
        self.worker: threading.Thread | None = None
        self.busy = False
        self.stopping = False
        self.quit_requested = False
        self.turns_started = 0
        self.turn_t0 = 0.0
        self.queued: list[str] = []
        self.queue_lock = threading.RLock()
        self.sent_as: dict[str, str] = {}       # a queued message as typed -> as the model gets it (@ expanded)
        self.images: dict[int, tuple[str, bytes]] = {}
        self.image_paths: dict[int, str] = {}          # an image pasted as a file: its path, for the history
        self.pastes: dict[int, str] = {}
        self.prefill = ""
        self.model_cache: dict[tuple[Any, Any], list[str]] = {}
        self.resumed = False
        self.context_estimate: tuple[float, Any] | None = None
        self.hold_lock = threading.RLock()
        self.held: list[tuple[str, dict[str, Any]]] | None = None   # events printed after the stage's line
        self.stage_closed = threading.Event()
        self.snap_lock = threading.Lock()                 # one git at a time in the snapshot repository
        self._last_snap: threading.Event | None = None    # latest background snapshot, awaited by undo/rewind/diff
        self.asking: str | None = None                    # the question on screen in place of the input, by its title
        self.open(session_dir)
        self.setup_due = session.credentials_problem(self.agent.cfg) is not None   # the sign-in is offered once
        # `noic "task"`: sent at once, or waiting in the input while the person signs in first
        self.first = None if self.setup_due else first
        if first and self.setup_due:
            self.prefill = first

    def open(self, session_dir: Path) -> None:
        self.dir = session_dir
        self.agent = Agent(session_dir)
        self.agent.log_to_stderr = False
        self.agent.login_hint = "/login"           # a failed sign-in is fixed from here, without leaving
        self.agent.observer = self.observe
        self.agent.store_pictures = export.store_parts
        self.agent.steerable = True                # someone types here: a message can steer a running response
        hooks.attach(self.agent, session_dir, self.cwd)
        self.resumed = bool(self.agent.start())
        self.fresh = not self.resumed or not self.agent.items
        self.renderer.workdir = Path(self.agent.cfg.get("workdir") or self.cwd)
        self.renderer.server = urlparse_host(self.agent.cfg.get("api_base"))
        self.snaps = Snapshots(session_dir, Path(self.agent.cfg.get("workdir") or self.cwd))
        self.snap_warned = False
        self._said, self._said_at = "", -1                # the reply being streamed, and the items before it

    def observe(self, kind: str, data: dict[str, Any]) -> None:
        if kind == "delivered":
            with self.queue_lock:
                if self.queued:
                    self.queued.pop(0)
        if kind == "model_call":
            self._said, self._said_at = "", len(self.agent.items)
        elif kind == "stream" and data.get("event") == "response.output_text.delta":
            self._said += (data.get("data") or {}).get("delta", "")
        elif kind in ("retry", "transport_fallback", "compaction_start", "compaction", "compaction_failed"):
            self._said = ""                               # the call streams the whole reply again
        with self.hold_lock:
            if kind == "transcript_edit" and self.held is None and self.context_edited(data):
                return
            if kind == "transcript_edit":                 # one stage at a time: a second edit just moves the bar
                self.context_edited(data, play=False)
            if self.held is not None:                     # the stage is up: the scrollback waits for its line
                self.held.append((kind, data))
                return
        self.renderer(kind, data)

    def context_edited(self, data: dict[str, Any], play: bool = True) -> bool:
        """Until the next request reports real usage, the bar shows the runtime's token estimate of the edited
        context (not its byte size: an image is hundreds of KB of base64 but only a couple thousand tokens). When the
        move is big enough to see it plays on the stage, and the stage's last line goes to the scrollback when it
        closes, with whatever the model printed meanwhile after it (True)."""
        before, window, t1 = self.context_level(), self.agent.cfg.get("context_window"), data.get("tokens_after_est")
        if before is None or not window or t1 is None:
            return False
        after = min(1.0, t1 / window)
        self.context_estimate = (after, self.agent.meta.get("last_context_tokens"))
        if not play or not self.prompt or data.get("viewed") or abs(after - before) <= 0.005:
            return False
        self.held = []
        self.stage_closed.clear()
        self.prompt.play_slam(before, after, edit_note(data), by_model=data.get("when") != "between turns",
                              on_done=lambda: self.release(("transcript_edit", data)))
        return True

    def release(self, first: tuple[str, dict[str, Any]] | None = None) -> None:
        """The stage has closed: print its line, then what was held back behind it, in order."""
        with self.hold_lock:
            held, self.held = self.held or [], None
            for kind, data in ([first] if first else []) + held:
                self.renderer(kind, data)
            self.stage_closed.set()

    def wait_stage(self, cut: bool = False) -> None:
        """Before a turn's last lines: let the context-edit stage close (or cut it short) so its line comes first."""
        if self.held is None:
            return
        if cut and self.prompt:
            self.prompt.slam = None                       # its ticker stops and releases what it held
        self.stage_closed.wait(meter.TOTAL / meter.FPS + 1)

    @property
    def style(self) -> Any:
        return style.pt_style(self.renderer.p)

    def apply_theme(self, name: str) -> None:
        if name == self.renderer.theme:
            return
        with self.logc.lock if self.logc else contextlib.nullcontext():
            self.renderer.set_theme(name)
            if self.logc:
                self.logc.redraw_from(0, preserve_view=True)
        if self.prompt:
            self.prompt.app.style = self.style
        for question in list(tui._questions):
            if question.input is self.pt_input:
                question.style = self.style
        self.refresh()

    def terminal_appearance(self, name: str) -> None:
        if self.theme_setting not in style.PALETTES:
            style._asked[:] = [name]
            self.apply_theme(name)

    # ---- what the input area shows ---------------------------------------------------------------------------------- #
    def activity(self) -> tui.Fragments:
        """While the model works: a dot that breathes in the accent; what the model is doing (the reasoning
        step by its title, writing, running a command) with a band of light running along it; how long the turn
        has taken, how much has streamed and the key that stops it (here, since a narrow footer has no room for
        it). Under it the command that is running, with its own clock, and the messages waiting for the model's
        next step."""
        r, p, now, width = self.renderer, self.renderer.p, time.time(), self.c.width
        pulse = 0.5 + 0.5 * math.sin(now * 2 * math.pi / meter.BREATH)
        out: tui.Fragments = [(f"fg:{meter.tint(p['dim'], p['accent'], 0.35 + 0.65 * pulse)}", " " + DOT + " ")]
        parts = [tui.duration(now - self.turn_t0)]
        tokens = round(r.stream_chars / 4)
        if tokens:
            parts.append(f"↓ {kfmt(tokens).lower()} tokens")
        if not self.stopping:
            parts.append("esc to interrupt")
        doing = "Stopping" if self.stopping else r.doing()
        while len(parts) > 1 and tui.get_cwidth(doing) + len("  " + " · ".join(parts)) + 5 > width:
            parts.pop()                                   # what is being done comes before the key and the count
        tail = "  " + " · ".join(parts)
        doing = tui.fit(doing, max(width - len(tail) - 6, 12))
        out += shimmer(doing if doing.endswith("…") else doing + "…", now, p, r.theme)
        out.append(("class:dim", tail))
        tool, started = r.tool, r.phase_t0
        if tool and tool[0] == "bash":
            clock = " · " + tui.duration(now - started)
            first = (str(tool[1].get("command", "")).strip().splitlines() or [""])[0]
            out += [("class:rule", "\n" + PIPE + "  "), ("class:shell", "$ "),
                    ("", tui.fit(first, max(width - 8 - len(clock), 12))), ("class:dim", clock)]
            # the tail of what it has written so far (ctrl+o shows all of it, above)
            for line in [] if r.expanded and self.logc is not None else r.live_tail(TAIL_LINES):
                out += [("class:rule", "\n" + PIPE + "    "),
                        ("class:dim", tui.fit(plain_line(line), max(width - 8, 12)))]
        for n, text in enumerate(self.queued):
            first = text.splitlines()[0] if text else ""
            note = " · at the next step"
            if n == len(self.queued) - 1 and tui.get_cwidth(first) + len(note) + 26 <= width:   # only where it fits
                note += " · ↑ takes it back"
            out += [("class:rule", "\n" + PIPE + "  "), ("class:accent", "↳ "),
                    ("class:dim", tui.fit(first, max(width - 8 - len(note), 12)) + note)]
        return out

    @property
    def palette(self) -> dict[str, str]:
        return self.renderer.p

    def context_level(self) -> float | None:
        if self.context_estimate and self.context_estimate[1] == self.agent.meta.get("last_context_tokens"):
            return self.context_estimate[0]
        return context_share(self.agent)

    def footer_parts(self) -> tuple[str, float | None, str]:
        head, tail = footer_parts(self.agent)
        return head, self.context_level(), tail

    def interrupt(self) -> None:
        if self.busy:
            self.stopping = True
            self.refresh()
            self.agent.cancel()

    def _wait_snapshot(self) -> None:
        snap = self._last_snap
        if snap is not None:
            snap.wait()

    def add_image(self, data: bytes, label: str) -> str:
        try:
            data = attachments.prepare(data, attachments.budget(self.agent.cfg))
        except ValueError as exc:
            self.flash(f"{label} was not attached ({exc})")
            return ""
        n = len(self.images) + 1
        self.images[n] = (label, data)
        return f"[Image #{n}]"

    def expand_pastes(self, text: str) -> str:
        for n, body in self.pastes.items():
            text = text.replace(f"[Pasted text #{n} +{paste_lines(body)} lines]", body)
        return text

    def for_history(self, text: str) -> str:
        """What ↑ brings back of a sent message: pasted text whole, an image file by its path (it attaches again);
        a clipboard image, which nothing can bring back, is left out."""
        text = self.expand_pastes(text)
        for n, path in self.image_paths.items():
            text = text.replace(f"[Image #{n}]", shlex.quote(path))
        return re.sub(r"\[Image #\d+\] ?", "", text)

    def paste_image(self) -> str | None:
        data = inputs.clipboard_image()
        if not data:
            self.flash("No image on the clipboard (Cmd+V pastes text)")
            return None
        token = self.add_image(data, "clipboard")
        return token + " " if token else None

    def on_paste(self, data: str) -> str:
        path = inputs.image_path(data, self.cwd)
        if path:
            token = self.add_image(attachments.read(path), path.name)
            if token:
                self.image_paths[len(self.images)] = str(path)
                return token + " "
        lines = paste_lines(data)
        if len(data) > 1500 or lines > 20:
            n = len(self.pastes) + 1
            self.pastes[n] = data
            return f"[Pasted text #{n} +{lines} lines] "
        return data

    def expand_last(self) -> None:
        """ctrl+o: on the full screen, every run of commands opens up to each command and its whole output (again to
        fold them back); inline, the last command's whole output is printed."""
        if self.logc is None:
            self.renderer.expand_last()
            return
        self.renderer.expanded = not self.renderer.expanded
        if self.renderer.expanded and self.hidden_steps and not self.busy:
            self.redraw_conversation(every=True)          # the earlier steps of a resumed session too
            self.flash("Showing every step and command · ctrl+o to fold the commands")
            return
        self.logc.reflow(self.c.width, force=True)
        self.flash("Showing every command and its output · ctrl+o to fold" if self.renderer.expanded
                   else "Commands folded · ctrl+o to show them")

    def flash(self, text: str) -> None:
        if self.prompt:
            self.prompt.flash(text)

    # ---- loop ------------------------------------------------------------------------------------------------------- #
    def make_prompt(self) -> tui.InputArea:
        auth.home().mkdir(parents=True, exist_ok=True)
        settings = session.load_settings()
        area = tui.InputArea(self, commands=COMMANDS, files=inputs.FileIndex(self.cwd),
                             history=inputs.ProjectHistory(str(auth.home() / "history"), self.cwd), style=self.style,
                             needs_arg=NEEDS_ARG, input=self.pt_input, output=self.pt_output, log=self.log,
                             vim=settings.get("editor_mode") == "vim")
        kind = settings.get("context_bar")
        area.bar_kind = kind if kind in meter.KINDS else "wide"
        return area

    def banner(self) -> None:
        """The welcome at the top of a clean page, then the resumed conversation if there is one."""
        if self.log is not None:
            pass                                   # the full screen starts empty
        elif self.c.is_terminal:
            # start on a clean page: clear the screen and the scrollback, so the shell
            # commands that came before are gone and the welcome sits at the top
            self.c.file.write("\x1b[2J\x1b[3J\x1b[H")
            self.c.file.flush()
        else:
            self.c.print()
        self.print_banner(self.c)
        self.renderer.printed, self.renderer.last_kind = True, "banner"
        if self.resumed and self.agent.items:
            self.replay()

    def print_banner(self, c: Console) -> None:
        """Keep the model visible on narrow screens by dropping sign-in and then provider details.
        A long folder keeps its end, which is what tells it apart."""
        cfg, plan = self.agent.cfg, plan_text(self.agent).split(" · Manage")[0].removeprefix("Using ")
        provider = str(cfg.get("provider") or "openai-responses")
        drawn = not c.options.ascii_only and c.width >= brand.WIDTH + 24
        room = c.width - (brand.WIDTH + 5 if drawn else 2) - 1
        parts = [str(cfg.get("model")), str(cfg.get("reasoning_effort"))]
        extra = ([provider] if provider != "openai-responses" else []) + [plan]
        while extra and tui.get_cwidth(" · ".join(parts + extra)) > room:
            extra.pop()
        about = Text(" · ".join(parts + extra), style="dim")
        where = short_path(self.cwd)
        if tui.get_cwidth(where) > room:
            where = "…" + tui.cells(where, tui.get_cwidth(where) - room + 1, tui.get_cwidth(where))
        lines = [about, Text(where, style="dim")]
        c.print(Deferred(lambda: Group(*brand.banner(self.renderer.p, __version__, lines, drawn=drawn))),
                overflow="ellipsis", no_wrap=True)

    def replay(self, resumed: bool = True, every: bool = False) -> None:
        """The conversation so far, drawn as it looked live: each turn closed by its receipt ("Worked for …", as
        long as it took from your message to its last step), or by how it ended. The last REPLAY_STEPS steps, unless
        *every* (ctrl+o draws them all)."""
        entries = [e for e in export.timeline(self.dir) if e["kind"] not in ("step", "shared", "refusal")]
        r = self.renderer
        self.hidden_steps = 0 if every else max(len(entries) - REPLAY_STEPS, 0)
        if self.hidden_steps:
            r.notice(f"… {self.hidden_steps} earlier steps · ctrl+o shows them (/export the whole session)")
            entries = entries[-REPLAY_STEPS:]
            while entries and entries[0]["kind"] != "user":     # from the start of a turn, not halfway into one
                self.hidden_steps += 1
                entries.pop(0)
        started = last = None

        def close() -> None:
            if r.in_turn:
                took = f"Worked for {tui.duration(last - started)}" if started and last and last >= started else "Done"
                r.close_turn(Text.assemble(("✓ ", "ok"), (took, "dim")))

        for e in entries:
            if e["kind"] == "user" and not e.get("queued"):
                close()
                started = e.get("ts")
            r.replay(e)
            last = e.get("ts") or (e.get("result") or {}).get("ts") or last
        r.end_group()
        close()
        if not resumed:
            return
        head, tail = footer_parts(self.agent)
        share = context_share(self.agent)
        self.renderer.notice(f"Resumed · {self.agent.meta['turn']} model calls so far · {head}"
                             + (f" · {share:.0%} context" if share else "") + (f" · {tail}" if tail else ""))

    def refresh_models_later(self) -> None:
        def work() -> None:
            try:
                if session.models_stale() and auth.Store().has_login():
                    session.refresh_models(auth.Store().access_token(), self.agent.cfg["api_base"])
                    window = session.context_window(str(self.agent.cfg["model"]))
                    if window and window != self.agent.cfg.get("context_window"):
                        self.set_session_config("context_window", window)
                        self.refresh()
            except Exception:  # noqa: BLE001  (offline or signed out: the built-in table stays in use)
                pass
        threading.Thread(target=work, name="freehand-models", daemon=True).start()

    def run(self) -> int:
        from prompt_toolkit.patch_stdout import patch_stdout
        if self.log is not None:
            sys.stdout.write("\x1b[?1049h")    # the alternate screen, left once at the end
            sys.stdout.flush()
        self.banner()
        self.refresh_models_later()
        if connections.saved_models(self.agent.cfg) is None:
            model_lists.warm_models(self.agent.cfg)              # /model and Alt-P then open at once
        self.prompt = self.make_prompt()
        self.pt_input, self.pt_output = self.prompt.app.input, self.prompt.app.output
        self.terminal_theme = TerminalTheme(self.pt_input, self.pt_output, self.terminal_appearance)
        closed = threading.Event()
        follower = threading.Thread(target=self.follow_output, args=(closed,), name="freehand-follow", daemon=True)
        follower.start()
        try:
            # Replies can arrive between prompts too; cooked mode would echo them into the conversation.
            with self.pt_input.raw_mode():
                try:
                    self.terminal_theme.set_auto(self.theme_setting not in style.PALETTES)
                    return self.loop(patch_stdout)
                finally:
                    self.terminal_theme.close()
        finally:
            closed.set()
            follower.join(timeout=1)
            if self.log is not None:
                # prompt_toolkit turns line wrapping off while it draws and back on only in a "done" frame, which
                # hold_screen skips; left off, every long line in the shell afterwards is cut at the edge.
                sys.stdout.write("\x1b[?1049l\x1b[?7h\x1b[?25h")
                # the conversation stays in the terminal's scrollback, as other coding agents leave it: on the
                # alternate screen it went with it, and nothing of the session was left to scroll back to or find
                for line in self.log.lines[-SCROLLBACK_LINES:]:
                    sys.stdout.write(tui.MARKS.sub("", line.rsplit("\r", 1)[-1]) + "\x1b[0m\n")
                sys.stdout.flush()
                Console(highlight=False).print(Text(self.goodbye(), style="dim"), soft_wrap=True)

    def goodbye(self) -> str:
        """The line left in the terminal: what the session used, and how to come back to it."""
        m = self.agent.meta
        used = [f"{kfmt(m['input_tokens'])} in · {kfmt(m['output_tokens'])} out"] if m.get("input_tokens") else []
        cost = cost_text(self.agent, long=False)
        return " · ".join(["Session saved", *used, *([cost] if cost else []),
                           f"noic -c resumes it here (or --resume {self.dir.name})"])

    def follow_output(self, closed: threading.Event) -> None:
        """With ctrl+o open, the running command's whole output grows in the log as it comes."""
        while not closed.wait(0.5):
            r = self.renderer
            g = r.group
            if r.expanded and g is not None and g.block is not None and g.printed and r.tool_file \
                    and g.calls and g.calls[-1]["result"] is None:
                g.block.changed()

    def loop(self, patch_stdout: Any) -> int:
        assert self.prompt is not None
        # inline, output from the working thread appears above the input; on the full screen it goes to the log
        with patch_stdout(raw=True) if self.log is None else contextlib.nullcontext():
            while True:
                if self.setup_due:                      # nothing to sign a request with: offer the ways to get it
                    self.setup_due = False
                    self.login()
                    continue
                prefill, self.prefill = self.prefill, ""
                try:
                    self.prompt.commands = self.menu_commands()
                except Exception:  # noqa: BLE001  (a command file that cannot be read: the built-ins stay)
                    self.prompt.commands = COMMANDS
                try:
                    text, self.first = (self.first, None) if self.first else (self.prompt.read(prefill), None)
                except KeyboardInterrupt:
                    continue
                except EOFError:                        # (while the model works the input asked first, in a flash)
                    break
                if text == tui.REWIND:
                    self.rewind()
                    continue
                if text == tui.HISTORY:
                    self.search_history()
                    continue
                if text == tui.MODEL:                   # Alt-P
                    self.prefill = self.prompt.left
                    self.handle("/model")
                    continue
                if not text.strip():
                    continue
                try:
                    if self.handle(text) == "quit":
                        break
                except KeyboardInterrupt:
                    continue
            if self.busy:
                self.interrupt()
                if self.worker:
                    self.worker.join(30)
            self.wait_stage(cut=True)
            self.release()
        if self.log is None:
            self.renderer.notice("Session saved · noic -c resumes it here")
        return 0

    def compose(self, text: str) -> tuple[str, list[tuple[str, bytes]], list[str], list[str]]:
        """What the model receives: pasted text expanded, `[Image #n]` and named image files attached. Returns
        (text, images as (label, bytes), attachment labels to show, problems)."""
        text = self.expand_pastes(text)
        images: list[tuple[str, bytes]] = []
        labels: list[str] = []
        budget = attachments.budget(self.agent.cfg)
        problems: list[str] = []
        for n in dict.fromkeys(int(x) for x in re.findall(r"\[Image #(\d+)\]", text)):
            if n in self.images:
                if len(images) >= attachments.IMAGES_MAX:
                    problems.append(f"Only {attachments.IMAGES_MAX} images can be attached per message.")
                    return text, images, labels, problems
                label, data = self.images[n]
                try:
                    data = attachments.prepare(data, budget)  # the model may have changed since paste
                except ValueError as exc:
                    problems.append(f"{label} was not attached ({exc})")
                    continue
                images.append((label, data))
                labels.append(f"[Image #{n}] {label} · {size_text(len(data))}")
        found, notes = inputs.find_images(text, self.cwd, budget, remaining=attachments.IMAGES_MAX - len(images))
        problems.extend(notes)
        for path, data in found:
            images.append((path.name, data))
            labels.append(f"{short_path(path)} · {size_text(len(data))}")
        return text, images, labels, problems

    def handle(self, text: str) -> str | None:
        stripped = text.strip()
        literal = bool(text[:1].isspace())
        if not literal and stripped.startswith("!"):
            self.shell(stripped)
            return None
        cmd = stripped.split()[0] if stripped and not literal else ""
        if cmd in ALIASES:
            stripped = ALIASES[cmd] + stripped[len(cmd):]
            cmd = ALIASES[cmd]
        if stripped.startswith("/") and cmd in COMMANDS:
            self.renderer.command(stripped)
            if self.busy and cmd not in self.BUSY_OK:
                # it cannot run mid-turn; back in the input, Enter runs it once the model is done
                self.prefill = stripped
                self.renderer.info(Text(f"{cmd} runs once the model is done; it is back in the input (esc stops "
                                        "the model)", style="dim"))
                return None
            try:
                return self.command(stripped)
            except session.SettingsError as exc:      # config.json broke while the session was open
                self.say(f"Not saved as a default: {exc}", "err")
                return None
            except OSError as exc:                    # a path that is not there, an editor that is not: said, not fatal
                where = f": {exc.filename}" if exc.filename else ""
                self.say(f"{cmd} failed, {exc.strerror or exc}{where}", "err")
                return None
        model_text: str | None = None
        if re.fullmatch(r"/[a-z0-9][a-z0-9_-]*", cmd):
            # a command of your own, a skill by name, /init or /review: its text is the message
            model_text = usercommands.expand(self.cwd, stripped, project=self.trusted(), taken=COMMANDS)
        if model_text is None and re.fullmatch(r"/[a-z0-9_-]+", cmd):
            near = difflib.get_close_matches(cmd, list(self.menu_commands()), n=1)
            self.renderer.command(stripped)
            meant = f" Did you mean {near[0]}?" if near else ""
            self.say(f"No command {cmd}.{meant} /help lists them; a space first sends it to the model.", "warn")
            self.prefill = stripped                   # to correct: a guess put there, Enter would run it (/quit)
            return None
        if not self.busy and session.credentials_problem(self.agent.cfg):
            self.prefill = text                       # the message waits in the input while the person signs in
            if self.login():
                self.say("Your message is back in the input: Enter sends it.", "dim")
            return None
        model_text, images, labels, problems = self.compose(model_text or text)
        with self.queue_lock:
            if self.busy:
                if images:
                    self.renderer.notice("Images go with a new message once the model is done (esc stops it); your "
                                         "message is back in the input.", "warn")
                    self.prefill = text
                    return None
                self.queued.append(text)
                self.sent_as[text] = model_text
                self.agent.queue_message(model_text)
                return None
        self.renderer.user(stripped, labels)
        for note in problems:
            self.renderer.info(Text(note, style="warn"))
        self.start_turn(model_text, images)
        return None

    def shell(self, text: str) -> None:
        """`!command` runs in your shell and the model gets the output with your next message; `!!command` only runs."""
        share = not text.startswith("!!")
        command = text[1:].strip() if share else text[2:].strip()
        if not command:
            return
        limit = int(self.agent.cfg.get("tool_output_max_chars") or 40000)
        procs: list[Any] = []
        try:
            if self.prompt is None:                       # no screen to keep alive (a test, a pipe)
                rc, output = shell_commands.run(command, self.cwd, limit)
            else:
                # in a thread, with a line saying it runs: the screen froze, and Esc could not stop it
                # (it has no keyboard: an editor or a password prompt waits until Esc)
                chunks: list[bytes] = []
                done, got = self.wait(f"Running {command.splitlines()[0][:48]}",
                                      lambda: shell_commands.run(command, self.cwd, limit, started=procs.append,
                                                               output=chunks),
                                      tail=lambda: shell_commands.shown_so_far(chunks))
                if not done:
                    if procs:
                        shell_commands.stop(procs[0])
                    self.renderer.notice(f"stopped: {command.splitlines()[0][:60]}", "warn")
                    return
                rc, output = got
        except KeyboardInterrupt:
            self.renderer.notice("stopped", "warn")
            return
        self.renderer.shell(command, rc, output)
        if not share:
            return
        shared = f"I ran this command myself:\n$ {command}\n{output.rstrip()}\n[exit {rc}]"
        if self.busy:
            self.agent.queue_message(shared)
        else:
            try:
                self.agent.add_user_context(shared)
            except SessionBusy:
                self.renderer.notice("The model is working on this session in another Freehand window or terminal; "
                                     "this output was not shared.", "warn")
                return
        later = "at its next step" if self.busy else "with your next message"
        self.renderer.info(Text(f"The model will see this output {later} (!! runs without sharing).", style="dim"))

    def trusted(self) -> bool:
        """Whether this folder's own instructions, skills and commands are used (decided when the session began)."""
        return self.agent.cfg.get("project_instructions", True) is not False

    def menu_commands(self) -> dict[str, str]:
        """The `/` menu: Freehand's commands, then the ones that are messages (yours, the project's when it is
        trusted, the skills by name, /init and /review)."""
        mine = {"/" + c["name"]: c["description"] + (" (skill)" if c["kind"] == "skill" else "")
                for c in usercommands.available(self.cwd, project=self.trusted(), taken=COMMANDS)}
        return {**COMMANDS, **mine}

    def start_turn(self, text: str, images: list[tuple[str, bytes]] | None = None) -> None:
        self.agent.reset_cancel()
        self.busy, self.stopping, self.quit_requested = True, False, False
        self.turns_started += 1
        self.turn_t0 = time.time()
        self.renderer.stream_chars = 0

        def work() -> None:
            try:
                message: str | None = text
                attached = images or []
                while message:
                    if not self.send(message, attached):
                        break
                    attached = []
                    with self.queue_lock:
                        leftovers = self.agent.take_inbox()   # sent after the model's last step: the next message
                        if leftovers:
                            self.queued.clear()
                    message = "\n\n".join(leftovers) if leftovers else None
                    if message:
                        self.renderer.user(message)
            finally:
                with self.queue_lock:
                    self.return_pending()
                    self.stopping = False
                    self.renderer.close_line()
                    self.busy = False
                self.refresh()

        self.worker = threading.Thread(target=work, name="freehand-turn", daemon=True)
        self.worker.start()

    def return_pending(self, first: str | None = None) -> None:
        """A failed or stopped turn must leave no invisible messages for the next request."""
        with self.queue_lock:
            pending = self.agent.take_inbox()
            queued = list(self.queued)
            self.queued.clear()
            restored = [first] if first else []
            for message in pending:
                index = next((i for i, text in enumerate(queued) if self.sent_as.get(text, text) == message), None)
                restored.append(queued.pop(index) if index is not None else message)
            self.sent_as.clear()
            if restored:
                self.renderer.info(Text("Not sent: " + " / ".join(t.splitlines()[0][:60] for t in restored)
                                        + " · back in the input", style="dim"))
                if self.prompt is not None and self.prompt.app.is_running:
                    self.prompt.give_back("\n\n".join(restored))
                else:
                    # A picker has closed read(); its next read resets the buffer from prefill.
                    self.prefill = "\n\n".join([*restored, *([self.prefill] if self.prefill else [])])

    def search_history(self) -> None:
        """Ctrl-R: what was sent, newest first, filtered by typing; the pick goes in the input, else what was there."""
        assert self.prompt is not None
        left = self.prompt.left
        sent = list(dict.fromkeys(reversed(list(self.prompt.buffer.history.get_strings()))))
        if not sent:
            self.prompt.flash("Nothing sent yet", 1.5)
            self.prefill = left
            return
        rows = [(t.splitlines()[0][:200], f"+{len(t.splitlines()) - 1} lines" if "\n" in t else "") for t in sent]
        pick = self.select("Search what you sent", rows, subtitle="Type to filter · Enter puts it in the input")
        if pick is not None and left.strip() and left != sent[pick]:
            self.prompt.buffer.history.append_string(left)        # replaced, not lost: ↑ brings it back
        self.prefill = sent[pick] if pick is not None else left

    def take_back(self) -> str | None:
        """↑ while the model works: the last queued message back into the input, if the model has not read it."""
        with self.queue_lock:
            if not self.queued or not self.agent.unqueue(self.sent_as.get(self.queued[-1], self.queued[-1])):
                return None
            self.refresh()
            return self.queued.pop()

    def notify(self, elapsed: float, status: str) -> None:
        """After a turn longer than 30 s: the terminal bell, or a macOS notification with "notify": "system"."""
        mode = str(session.load_settings().get("notify", "bell"))
        if elapsed < 30 or mode == "off":
            return
        if mode == "system" and sys.platform == "darwin":
            message = "Turn finished" if status in ("replied", "done") else f"Turn ended: {status}"
            subprocess.run(["osascript", "-e", f'display notification "{message}" with title "{DISPLAY_NAME}"'],
                           capture_output=True, timeout=5)
        else:
            sys.stdout.write("\a")
            sys.stdout.flush()

    def refresh(self) -> None:
        app = getattr(self.prompt, "app", None)
        if app is not None:
            tui.request_redraw(app)
        tui.redraw_questions()                    # a picker open over the log draws it too, as it grows

    def send(self, text: str, images: list[tuple[str, bytes]] | None = None) -> bool:
        """Run one turn (in the working thread). Returns False when the turn was interrupted or failed."""
        self.agent.sync()                    # turns run meanwhile by another Freehand on this session come first
        asked, at, sent = text, len(self.agent.items), time.time()

        def record(commit: str | None) -> None:
            with self.snap_lock:
                self.save_messages(self.messages()
                                   + [{"items": at, "commit": commit, "text": asked[:4000], "time": sent}])
        ready = threading.Event()
        ready.set()
        accepted = False

        def submitted() -> None:
            # Let the first call overlap the checkpoint, but do not record a rejected turn.
            nonlocal ready, accepted
            accepted = True
            self.fresh = False
            label = tui.fit((asked.strip().splitlines() or [""])[0], 80)
            ready = self.snaps.checkpoint_async(label, record, lock=self.snap_lock)
            self._last_snap = self.agent.tools_gate = ready

        parts = [part for _, data in images or [] if (part := image_part(data))]
        if self.fresh:
            text = session.context_block(self.cwd, project=self.trusted()) + text
        t0 = time.time()

        def stopped() -> None:
            # Run by submit() while it still holds the session lock: saved after that, this could replace the turn
            # another window had started meanwhile.
            # what the person read of a stopped reply is what the model goes on from, as in the browser
            cut = self._said.strip() if len(self.agent.items) == self._said_at else ""
            kept = said_item(self.agent.provider.name, cut) if cut else None
            if kept:
                self.agent.journal("assistant", text=cut)
            self.agent.interrupted()
            if kept:
                self.agent.items.append(kept)
                self.agent.save_transcript()
                self.agent.save_meta()

        try:
            status, summary = self.agent.submit(text, parts, clear_cancel=False, on_cancel=stopped, on_submit=submitted)
        except (Cancelled, KeyboardInterrupt):
            self.agent.tools_gate = None
            self._said = ""
            self.wait_stage(cut=True)
            self.renderer.interrupted()
            self.return_pending(None if accepted else asked)
            return False
        except Exception as exc:  # noqa: BLE001
            ready.wait()
            self.agent.tools_gate = None
            self.wait_stage(cut=True)
            self.renderer.settle(finished=False)
            detail = str(exc) if isinstance(exc, SessionBusy) else f"error: {exc!r}"
            self.renderer.close_turn(Text(detail, style="err"))
            if not accepted:
                self.return_pending(asked)
            return False
        ready.wait()
        self.agent.tools_gate = None
        self.finish_snapshot()
        if self.snaps.disabled and not self.snap_warned:
            self.renderer.notice(self.snaps.disabled, "warn")
            self.snap_warned = True
        self.wait_stage()                                 # a context edit just before the end plays out first
        self.renderer.settle()
        self.renderer.close_line()
        elapsed = time.time() - t0
        hooks.run_event("post_turn", {"session": self.dir.name, "cwd": str(self.cwd), "status": status,
                                      "elapsed_s": round(elapsed, 1)}, cwd=self.cwd, blocking=False)
        if status == "context_full":
            self.renderer.close_turn(Text(f"The conversation no longer fits: {summary}. /context opens the transcript so "
                                          "you can cut it down (the model's own edits work the same way), /new starts a "
                                          "fresh session, /model can switch to a model with a larger window.", style="err"))
        elif status not in ("replied", "done"):
            self.renderer.close_turn(Text(f"{status}: {summary}", style="err"))
        else:
            self.renderer.close_turn(Text.assemble(("✓ ", "ok"), (f"Worked for {tui.duration(elapsed)}", "dim")))
            if not getattr(self, "titling", False) and session.auto_titles():
                self.titling = True                       # one try per session opened: a failed one is not repeated
                threading.Thread(target=session.auto_title, args=(self.dir,), name="freehand-title", daemon=True).start()
        self.notify(elapsed, status)
        window = self.agent.cfg.get("context_window")
        if window and self.agent.meta["last_context_tokens"] >= 0.85 * window and status != "context_full":
            self.renderer.notice(f"The context is {100 * self.agent.meta['last_context_tokens'] / window:.0f}% full. "
                                 "The model sees this too and can trim its transcript; /context lets you do it.", "warn")
        return status in ("replied", "done")

    # ---- commands --------------------------------------------------------------------------------------------------- #
    def set_session_config(self, key: str, value: Any) -> None:
        self.agent.cfg[key] = value
        path = self.dir / "config.json"
        cfg = json.loads(path.read_text(encoding="utf-8"))
        cfg[key] = value
        session._atomic_write_json(path, cfg)

    def set_config(self, key: str, value: Any) -> None:
        self.set_session_config(key, value)
        session.save_session_setting(self.agent.cfg, key, value)
        if key in self.overrides:                       # picked since --model/--effort: /new keeps the pick
            self.overrides[key] = value

    def select(self, title: str, rows: list[tuple[str, str]], initial: int = 0, subtitle: str = "",
               filterable: bool = True, **more: Any) -> Any:
        self.asking = title
        try:
            return tui.select(title, rows, style=self.style, subtitle=subtitle, initial=initial, filterable=filterable,
                              input=self.pt_input, output=self.pt_output, log=self.log, **more)
        finally:
            self.asking = None

    def secret(self, title: str, subtitle: str = "") -> str | None:
        """Something typed without being shown (an API key). It is returned to the caller and kept nowhere here."""
        self.asking = title
        try:
            return tui.secret(title, style=self.style, subtitle=subtitle, input=self.pt_input, output=self.pt_output,
                              log=self.log)
        finally:
            self.asking = None

    def wait(self, label: str, work: Any, tail: Any = None) -> tuple[bool, Any]:
        """Run *work* (the network, a browser, a server starting) while the screen says what is being waited for;
        *tail* gives what a command has written so far, shown under it."""
        self.asking = label
        try:
            return tui.wait(label, work, style=self.style, input=self.pt_input, output=self.pt_output, log=self.log,
                            tail=tail)
        finally:
            self.asking = None

    def ask(self, title: str, subtitle: str = "", default: str = "") -> str | None:
        self.asking = title
        try:
            return tui.ask(title, style=self.style, subtitle=subtitle, default=default, input=self.pt_input,
                           output=self.pt_output, log=self.log)
        finally:
            self.asking = None

    def say(self, text: str, style_: str = "") -> None:
        self.renderer.info(Text(clean(text), style=style_))

    # ---- rewind (Esc Esc) ------------------------------------------------------------------------------------------ #
    def messages(self) -> list[dict[str, Any]]:
        """Each message that started a turn: where the transcript stood before it, and the files' checkpoint."""
        try:
            return json.loads((self.dir / "messages.json").read_text(encoding="utf-8"))
        except (FileNotFoundError, ValueError):
            return []

    def save_messages(self, records: list[dict[str, Any]]) -> None:
        session._atomic_write_json(self.dir / "messages.json", records)

    def cut_point(self, record: dict[str, Any] | None, text: str, nth: int) -> int | None:
        """Where the transcript goes back to: before the message's item (and any notes sent with it). None when the
        message is no longer in the transcript (a context edit took it out)."""
        items, snippet = self.agent.items, text.strip()[:200]
        found = [i for i, item in enumerate(items) if snippet and snippet in user_item_text(item)]
        if record is not None:
            at = int(record.get("items") or 0)
            if any(at <= i <= at + 2 for i in found):
                return at
        return found[min(nth, len(found) - 1)] if found else None

    def rewind(self) -> None:
        """Esc Esc: rewind to before one of your messages, with the conversation, the files or
        both; the message goes back into the input."""
        self._wait_snapshot()
        shown = [e for e in export.timeline(self.dir) if e["kind"] == "user" and not e.get("queued")]
        if not shown:
            self.say("Nothing to rewind yet.", "dim")
            return
        records = self.messages()
        offset = len(shown) - len(records)                 # records line up with the newest messages
        firsts = [(e["text"].strip().splitlines() or [""])[0] for e in shown]
        rows = [(first, tui.ago(records[i - offset]["time"]) if 0 <= i - offset < len(records) else "")
                for i, first in enumerate(firsts)]
        pick = self.select("Rewind", rows, initial=len(rows) - 1,
                           subtitle="Go back to before one of your messages: the conversation, the files, or both")
        if pick is None:
            return
        record = records[pick - offset] if 0 <= pick - offset < len(records) else None
        text = shown[pick]["text"]
        cut = self.cut_point(record, text, sum(1 for f in firsts[:pick] if f == firsts[pick]))
        changes: list[tuple[str, str]] = []
        review = None
        if record and record.get("commit") and not self.snaps.disabled:
            try:
                latest = self.snaps.entries(strict=True)
                now, changes = self.snaps.review_changes(record["commit"])
                if latest:
                    review = (latest[-1]["commit"], now)
            except SnapshotError:
                changes = []
        files = f"{len(changes)} file{'s' * (len(changes) != 1)}"
        options = ([("Restore code and conversation", f"{files} and everything from this message on")]
                   if changes and cut is not None else [])
        options += [("Restore conversation", "keep the files as they are")] if cut is not None else []
        options += [("Restore code", f"{files}; keep the conversation")] if changes else []
        if not options:
            self.say("Nothing to restore: the files have not changed since, and a context edit took this message "
                     "out of the transcript.", "dim")
            return
        options.append(("Never mind", ""))
        choice = self.select(f"Rewind to before “{tui.fit(firsts[pick], 50)}”", options, filterable=False)
        if choice is None or options[choice][0] == "Never mind":
            return
        what = options[choice][0]
        listing = ", ".join(p for _, p in changes[:20]) + (f" and {len(changes) - 20} more" if len(changes) > 20 else "")
        if "code" in what and record:
            try:
                try:
                    self.snaps.restore_to(record["commit"], review=review)
                except SnapshotConflict as exc:
                    if not self.overwrite_ok(exc):
                        return
                    self.snaps.restore_to(record["commit"], force=True, review=review)
            except SnapshotError as exc:
                self.say(f"The files could not be restored: {exc}", "err")
                return
        if "conversation" in what and cut is not None:
            self.agent.items = self.agent.items[:cut]
            self.agent.save_transcript()
            self.agent.journal("rewind", users=pick)
            self.agent.save_meta()
            self.save_messages(records[:max(pick - offset, 0)])
            self.fresh = self.fresh or cut == 0
            self.context_estimate = None
            if "code" not in what and changes:
                self.agent.notes.append("[harness] the user rewound the conversation to before one of their messages; "
                                        f"the files kept the changes made after it: {listing}.")
            self.prefill = text
            self.redraw_conversation()
        elif "code" in what:
            self.agent.notes.append(f"[harness] the user put the files back as they were before their message "
                                    f"“{firsts[pick][:80]}”: {listing}.")
        self.say(f"Rewound to before “{tui.fit(firsts[pick], 60)}”: " + {
            "Restore code and conversation": f"the conversation and {files}",
            "Restore conversation": "the conversation; the files stay as they are",
            "Restore code": f"{files}; the conversation stays"}[what] + ".", "ok")

    def redraw_conversation(self, every: bool = False) -> None:
        """After a rewind, the full screen shows the conversation as it now is (*every*: all of its steps)."""
        if self.logc is None:
            return
        self.logc.clear()
        r = self.renderer
        r.printed, r.in_turn, r.in_reply, r.group, r.last_kind = False, False, False, None, None
        self.c.print()
        self.print_banner(self.c)
        r.printed, r.last_kind = True, "banner"
        if self.agent.items:
            self.replay(resumed=False, every=every)

    def finish_snapshot(self) -> None:
        """The turn's end, as the browser records it: undo and rewind then take back only the turn's own edits."""
        entries = [] if self.snaps.disabled else self.snaps.entries()
        if entries and not entries[-1].get("end"):
            try:
                self.snaps.finish(entries[-1]["commit"], self.snaps.diff(entries[-1]["commit"], max_chars=0)["to"])
            except SnapshotError:
                pass

    def overwrite_ok(self, exc: SnapshotConflict) -> bool:
        self.say(str(exc), "warn")
        # No first: Enter by habit must not overwrite the person's own work
        return self.select("Overwrite those changes too?", [("No, keep my changes", "nothing is restored"),
                                                           ("Yes, overwrite them", "/undo right after puts them back")],
                           filterable=False) == 1

    def put_back(self) -> bool:
        """After a forced rewind: offer the person's overwritten changes back. True when that was the undo."""
        before, paths = self.snaps.overwritten or ("", [])
        self.snaps.overwritten = None
        listing = ", ".join(paths[:20]) + (f" and {len(paths) - 20} more" if len(paths) > 20 else "")
        if not paths or self.select(f"Put back your changes to {tui.fit(listing, 60)} that the rewind replaced?",
                                    [("No, undo the last turn instead", ""), ("Yes, put them back", "")],
                                    filterable=False) != 1:
            return False
        try:
            done = self.snaps.restore_paths(before, paths)
        except SnapshotError as exc:
            self.say(f"The files could not be restored: {exc}", "err")
            return True
        if done:
            files = ", ".join(p for _, p in done[:20]) + (f" and {len(done) - 20} more" if len(done) > 20 else "")
            self.agent.notes.append(f"[harness] the user put back their own changes to these files: {files}.")
        self.say(f"Put back {len(done)} file{'s' * (len(done) != 1)}.", "dim")
        return True

    def undo(self) -> None:
        self._wait_snapshot()
        if self.snaps.disabled:
            self.say(self.snaps.disabled, "warn")
            return
        if self.snaps.overwritten and self.put_back():
            return
        entries = self.snaps.entries()
        if not entries:
            self.say("Nothing to undo in this session.", "dim")
            return
        last = entries[-1]
        try:
            now, changes = self.snaps.review_changes(last["commit"])
        except SnapshotError as exc:
            self.say(f"The files could not be reviewed: {exc}", "err")
            return
        review = (last["commit"], now)
        if not changes:
            self.snaps._save(entries[:-1])
            self.say(f"No file changes since before “{label_text(last)}”. /undo again to go further back.", "dim")
            return
        names = {"A": "remove (added)", "M": "restore", "D": "restore (deleted)"}
        listing = Text(f"Restore the files to how they were before “{label_text(last)}”:")
        for status, path in changes[:30]:
            listing.append(f"\n  {names.get(status, status):<18}", style="dim")
            listing.append(path)
        if len(changes) > 30:
            listing.append(f"\n  … {len(changes) - 30} more", style="dim")
        self.renderer.info(listing)
        # No first: Enter by habit must not put files back
        if self.select("Undo these changes?", [("No, keep them", ""), ("Yes, restore these files", "")],
                       filterable=False) != 1:
            self.say("Kept.", "dim")
            return
        try:
            try:
                _, done = self.snaps.undo(review=review) or (None, [])
            except SnapshotConflict as exc:
                if not self.overwrite_ok(exc):
                    return
                _, done = self.snaps.undo(force=True, review=review) or (None, [])
        except SnapshotError as exc:
            self.say(f"The files could not be restored: {exc}", "err")
            return
        files = ", ".join(p for _, p in done[:20]) + (f" and {len(done) - 20} more" if len(done) > 20 else "")
        self.agent.notes.append(f"[harness] the user undid the file changes made since their message "
                                f"“{last['label']}”; these files are back to their earlier state: {files}.")
        files = f"{len(done)} file{'s' * (len(done) != 1)}"
        self.say(f"Undone: {files} restored. The model will be told with your next message.", "ok")

    def help(self) -> None:
        """The commands by what they are for, then the keys in as many columns as the width takes."""
        def build() -> Any:
            room = self.c.width - 4                      # beside the margin and the keys' own indent
            table = Table.grid(padding=(0, 2))
            table.add_column(no_wrap=True)
            table.add_column(style="dim")
            for n, (title, group) in enumerate(COMMAND_GROUPS):
                if n:
                    table.add_row("", "")
                table.add_row(Text(title, style="title"), "")
                for name, about in group.items():
                    table.add_row(Text("  " + name, style="accent"), about)
            keys = tui.SHORTCUTS + [("\\ enter", "new line"), ("?", "these keys")]
            key_w, what_w = max(len(k) for k, _ in keys), max(len(w) for _, w in keys)
            cols = max(1, min(3, (room + 2) // (key_w + what_w + 4)))
            rows = -(-len(keys) // cols)
            grid = Table.grid(padding=(0, 2))
            for _ in range(cols):
                grid.add_column(style="accent", no_wrap=True, min_width=key_w)
                grid.add_column(style="dim", no_wrap=True, min_width=what_w)
            for r in range(rows):                        # down the columns, as the footer's `?` lists them
                cells: list[str] = []
                for c in range(cols):
                    i = c * rows + r
                    cells += list(keys[i]) if i < len(keys) else ["", ""]
                grid.add_row(*cells)
            return Group(table, Text(""), Text("Keys", style="title"), Padding(grid, (0, 0, 0, 2)))
        self.renderer.info(Deferred(build))

    def credentials(self) -> list[str]:
        """Every credential Freehand could use, by name only: the sign-in, and keys saved or in the environment;
        the one this session signs with is marked."""
        store = auth.Store()
        acct = store.active()
        found = []
        chatgpt = self.agent.meta.get("auth") == "chatgpt" or plan_signs(self.agent.cfg)
        env = str(self.agent.cfg.get("api_key_env") or "")
        if acct and acct.get("refresh_token"):
            found.append(f"ChatGPT sign-in ({acct.get('email') or acct.get('subject')})"
                         + ("" if acct.get("plan_usage") else ", plan usage not enabled") + (" (in use)" * chatgpt))
        from freehand.runtime import copilot
        if copilot.ready():
            found.append("GitHub Copilot (official runtime)")
        saved = store.api_keys()
        for name in sorted({v[2] for v in cli.KEY_SERVICES.values()} | set(saved)):
            used = " (in use)" if name == env and not chatgpt else ""
            if os.environ.get(name):
                found.append(f"{name} in the environment{used}")
            elif name in saved:
                found.append(f"{name} saved{used}")
        return found

    def status(self) -> None:
        from freehand import mcp
        m, cfg = self.agent.meta, self.agent.cfg
        grid = Table.grid(padding=(0, 3))
        grid.add_column(style="dim", no_wrap=True)
        grid.add_column()
        window = cfg.get("context_window")
        used = m["last_context_tokens"]
        cached = f" ({100 * m['cached_tokens'] / m['input_tokens']:.0f}% cached)" if m["input_tokens"] else ""
        grid.add_row("Model", f"{cfg['model']} · {cfg.get('reasoning_effort')} · {cfg.get('provider') or 'openai-responses'}")
        grid.add_row("Account", plan_text(self.agent))
        grid.add_row("Credentials", " · ".join(self.credentials()) or Text("none: /login", style="warn"))
        grid.add_row("Context", f"{used:,} tokens" + (f" of {window:,} ({100 * used / window:.0f}%)" if window else ""))
        grid.add_row("This session", f"model calls {m['model_calls']} · tool calls {m['tool_calls']} · context edits "
                                     f"{m['transcript_edits']}")
        grid.add_row("Tokens", f"in {m['input_tokens']:,}{cached} · out {m['output_tokens']:,}" +
                     (f" · {cost_text(self.agent)}" if cost_text(self.agent) else ""))
        servers = len(mcp.servers(session.load_settings()))
        skills = len(session.skills(self.cwd, cfg.get("project_instructions", True) is not False))
        grid.add_row("Extras", f"{servers} MCP server{'s' * (servers != 1)} (/mcp) · "
                               f"{skills} skill{'s' * (skills != 1)} (/skills)")
        grid.add_row("Session", short_path(self.dir))
        self.renderer.info(grid)

    def command(self, text: str) -> str | None:
        cmd, _, arg = text.partition(" ")
        arg = arg.strip()
        if cmd == "/quit":
            return "quit"
        if cmd == "/undo":
            self.undo()
        elif cmd == "/help":
            self.help()
        elif cmd == "/model":
            if not arg:
                models = self.models()
                current = str(self.agent.cfg["model"])
                if models:
                    rows = [(m, "current" if m == current else "") for m in models]
                    pick = self.select("Model", rows, initial=models.index(current) if current in models else 0,
                                       subtitle="Used for this session and new ones · type a name the list "
                                                "does not have to use it",
                                       typed=("Use “{}”", "a name the service did not list"))
                    # a typed name was asked for as it is: not asked about again
                    arg = pick if isinstance(pick, str) else models[pick] if pick is not None else ""
                    if isinstance(pick, str):
                        self.model_cache.setdefault(
                            (self.agent.cfg.get("provider"), self.agent.cfg.get("api_base")), []).append(pick)
                else:
                    self.say("/model NAME switches to another model.", "dim")
            elif arg != self.agent.cfg.get("model"):
                # a typo was taken as is, saved as the default for new sessions, and the next call failed
                known = self.models()
                if known and arg not in known:
                    close = difflib.get_close_matches(arg, known, n=3, cutoff=0.4)
                    rows = [(m, "") for m in close] + [(f"Use {arg} anyway", "the service did not list it"),
                                                       ("Keep " + str(self.agent.cfg["model"]), "")]
                    pick = self.select(f"{arg} is not a model this service lists", rows,
                                       subtitle="Did you mean one of these?" if close else "")
                    arg = (close[pick] if pick is not None and pick < len(close)
                           else arg if pick == len(close) else "")
            gw = self.agent.cfg.get("gateway")
            route = session.gateway_route(arg, gw) if arg and gw else None
            if route and route["provider"] != self.agent.provider.name:
                had_items = bool(self.agent.items)
                try:                                     # e.g. GPT -> Claude: the transcript changes format
                    self.agent.switch_api(arg, **route)
                except ValueError as exc:
                    self.say(str(exc), "err")
                    arg = ""
                else:
                    for k, v in route.items():
                        self.set_session_config(k, v)
                    if had_items:
                        self.say(f"Switched to the {providers.FORMAT_NAMES[route['provider']]} API; the transcript "
                                 "was converted and earlier reasoning left out.", "dim")
            if arg:
                effort = self.agent.cfg.get("reasoning_effort")
                self.set_config("model", arg)
                for key, value in session.model_changes(self.agent.cfg, arg).items():
                    self.set_session_config(key, value)
                self.renderer.server = urlparse_host(self.agent.cfg.get("api_base"))
                self.set_session_config("context_window", self.agent.cfg["context_window"])
                offered = session.model_efforts(self.agent.cfg)
                if self.agent.cfg.get("reasoning_effort") != effort and offered:
                    self.say(f"Reasoning effort: {effort_label(effort, offered)} → "
                             f"{effort_label(self.agent.cfg.get('reasoning_effort'), offered)} "
                             f"({arg} takes {efforts_text(offered)})", "dim")
            self.say(f"Model: {self.agent.cfg['model']}")
        elif cmd == "/effort":
            offered = session.model_efforts(self.agent.cfg)
            model = self.agent.cfg.get("model")
            if not offered:
                self.say(f"The reasoning effort of {model} cannot be set.", "dim")
                return None
            if arg == "off" or (arg == "on" and offered == ["none", "high"]):    # the names the picker shows
                arg = "none" if arg == "off" else "high"
            if not arg:
                current = str(self.agent.cfg.get("reasoning_effort"))
                pick = self.select("Reasoning effort", [(effort_label(e, offered), "current" if e == current else "")
                                                        for e in offered],
                                   initial=offered.index(current) if current in offered else 0, filterable=False)
                arg = offered[pick] if pick is not None else ""
            if arg in offered:
                self.set_config("reasoning_effort", arg)
            elif arg:
                self.say(f"{model} takes the effort {efforts_text(offered)}", "err")
            self.say(f"Reasoning effort: {effort_label(self.agent.cfg.get('reasoning_effort'), offered)}")
        elif cmd == "/thinking":
            modes = Renderer.THINKING
            if not arg:
                about = {"titles": "not in the conversation (the default; -p prints one line per step)",
                         "full": "each step's whole summary in the conversation", "off": "nothing anywhere"}
                pick = self.select("Reasoning summaries", [(m, about[m]) for m in modes],
                                   initial=modes.index(self.renderer.thinking), filterable=False)
                arg = modes[pick] if pick is not None else self.renderer.thinking
            if arg not in modes:
                self.say(f"use one of: {', '.join(modes)}", "err")
                arg = self.renderer.thinking
            self.renderer.thinking = arg
            session.save_setting("show_thinking", arg)
            self.say(f"Reasoning summaries: {arg} (the full text is always kept in the transcript)")
        elif cmd == "/theme":
            names = list(style.THEMES)
            about = {"auto": "follow terminal appearance; /theme auto refreshes the background"}
            current = self.theme_setting if self.theme_setting in names else "auto"
            if not arg:
                pick = self.select("Theme", [(n, " · ".join(t for t in ("current" if n == current else "",
                                                                         about.get(n, "")) if t))
                                             for n in names], initial=names.index(current), filterable=False)
                arg = names[pick] if pick is not None else ""
            if arg in names:
                self.theme_setting = arg
                if arg in style.PALETTES:
                    self.apply_theme(arg)
                session.save_setting("theme", arg)
                if self.terminal_theme:
                    self.terminal_theme.set_auto(arg == "auto")
                    if arg == "auto":
                        self.terminal_theme.refresh()
            elif arg:
                self.say(f"/theme takes one of: {', '.join(names)}", "err")
            shown = self.theme_setting if self.theme_setting in names else "auto"
            self.say(f"Theme: {shown}")
        elif cmd == "/vim":
            on = (arg == "on") if arg in ("on", "off") else not (self.prompt is not None and self.prompt.vim)
            if self.prompt is not None:
                self.prompt.set_vim(on)
            session.save_setting("editor_mode", "vim" if on else "emacs")
            self.say("Vim keys in the input: Esc for normal mode (Esc there stops the model), i to type again. "
                     "/vim turns them off." if on else "The usual keys in the input again.", "dim")
        elif cmd == "/mouse":
            on = (arg == "on") if arg in ("on", "off") else not tui.mouse_capture[0]
            tui.mouse_capture[0] = on
            session.save_setting("mouse", on)
            self.refresh()
            self.say("Mouse on: the wheel scrolls the conversation and a drag copies (Option-drag selects as the "
                     "terminal does). /mouse turns it off." if on else
                     "Mouse off: select and copy as the terminal does; PgUp and PgDn scroll. /mouse turns it on.",
                     "dim")
        elif cmd == "/fork":
            self.fork()
        elif cmd == "/status":
            self.status()
        elif cmd == "/context":
            editor = os.environ.get("VISUAL") or os.environ.get("EDITOR") or "vi"
            path = self.dir / "transcript.json"
            before = path.read_bytes() if path.exists() else b""
            subprocess.call(shlex.split(editor) + [str(path)])
            if self.log is not None:              # the editor may have left the alternate screen
                sys.stdout.write("\x1b[?1049h")
                sys.stdout.flush()
            if (path.read_bytes() if path.exists() else b"") == before:
                self.say("The context is unchanged.", "dim")
            else:
                self.say("Your edits are sent with the next message (an invalid edit is reported and ignored).", "dim")
        elif cmd == "/skills":
            found = session.skills(self.cwd, self.agent.cfg.get("project_instructions", True) is not False)
            grid = Table.grid(padding=(0, 2))
            grid.add_column(style="accent", no_wrap=True)
            grid.add_column(style="dim")
            for s in found:
                grid.add_row(s["name"], s["description"])
            self.renderer.info(grid if found else Text("No skills: `noic skills` says where they go.", style="dim"))
        elif cmd == "/new":
            self.open(session.create(self.cwd, interactive=True, overrides={**self.overrides, **self.permissions()}))
            self.forget_inputs()
            self.start_over()
            self.say(f"New session {self.dir.name}", "dim")
        elif cmd == "/resume":
            self.resume()
        elif cmd == "/rename":
            if arg:
                session.set_title(self.dir, arg)
                self.say(f"Renamed: {arg}", "dim")
            else:
                self.say("Usage: /rename <title>", "dim")
        elif cmd == "/export":
            target = Path(arg).expanduser() if arg else self.cwd / f"noic-{self.dir.name}.html"
            text = session.export_markdown(self.dir) if target.suffix.lower() in (".md", ".markdown") else export.export_html(self.dir)
            target.write_text(text, encoding="utf-8")
            link = Text("Saved ")
            link.append(short_path(target), style=f"accent link file://{target.resolve()}")
            self.renderer.info(link)
        elif cmd == "/usage":
            m = self.agent.meta
            cached = f" ({100 * m['cached_tokens'] / m['input_tokens']:.0f}% cached)" if m["input_tokens"] else ""
            cost = f" · {cost_text(self.agent)}" if cost_text(self.agent) else ""
            calls = m["model_calls"]
            self.say(f"This session: {calls} model call{'s' * (calls != 1)} · in {m['input_tokens']:,}{cached} · "
                     f"out {m['output_tokens']:,}{cost}")
            if m.get("auth") == "chatgpt":           # the plan's limits are ChatGPT's to show
                self.say(f"Your ChatGPT plan's usage: {auth.USAGE_URL}", "dim")
        elif cmd == "/login":
            self.login()
        elif cmd == "/logout":
            self.logout()
        elif cmd == "/mcp":
            self.mcp(arg)
        elif cmd == "/diff":
            self.diff(arg)
        elif cmd == "/copy":
            self.copy(arg)
        return None

    def permissions(self) -> dict[str, Any]:
        """The boundary this session runs in, for a session that takes its place (/new, a new sign-in)."""
        return {k: self.agent.cfg.get(k) for k in PERMISSION_KEYS if k in self.agent.cfg}

    # ---- signing in and out ---------------------------------------------------------------------------------------- #
    def login(self) -> bool:
        """The ways to give Freehand something to sign its requests with, as a list to pick from. Returns whether
        this session has it afterwards."""
        missing = session.credentials_problem(self.agent.cfg) is not None
        rows = [("Continue with ChatGPT", "your Plus or Pro plan; opens the browser"),
                ("Paste an OpenAI API key", "kept in auth.json, never shown"),
                ("Paste an Anthropic API key", "for Claude models; kept the same way"),
                ("Another service: OpenRouter, DeepSeek, Gemini…", "paste its API key; or a gateway or local server"),
                ("Continue with GitHub Copilot", "your Copilot subscription; requires the optional official SDK")]
        pick = self.select(f"Set up {DISPLAY_NAME}" if missing else "Sign in", rows, filterable=False,
                           subtitle=("Nothing to sign requests with yet. " if missing else "")
                           + "Pick how the model is reached; /login brings this list back.")
        if pick == 3:
            other = [k for k in (*cli.KEY_SERVICES, *cli.GOOGLE_SERVICES) if k not in ("openai", "anthropic")]
            rows = [((cli.KEY_SERVICES.get(k) or cli.GOOGLE_SERVICES[k])[0],
                     str(session.SERVICES.get(k, {}).get("model") or "")) for k in other]
            rows.append(("A gateway or a local server", "LiteLLM, Ollama, vLLM: how to set one up"))
            got = self.select("Which service?", rows, subtitle="Its API key (for Vertex AI, the project) is asked for "
                                                               "next; a key is kept in auth.json.")
            if got is None:
                return not missing
            if got < len(other):
                if other[got] in cli.GOOGLE_SERVICES:
                    self.login_google(other[got])
                else:
                    self.login_key(other[got], default=True)
                return self.adopt_credentials()
            self.say("A gateway (LiteLLM, OpenRouter) or a local server (Ollama, vLLM) is named in "
                     f"{short_path(session.settings_path())}: \"api_base\" and \"provider\", or \"gateway\" for one "
                     "that serves several model families. `noic login --key-env NAME` saves its key.\n"
                     f"How to: docs/gateway.md · {GATEWAY_DOC}")
            return not missing
        if pick == 4:
            import argparse
            from freehand.runtime import copilot
            # The question `noic login copilot` asks, put before any device code is shown.
            if self.select("Keep the GitHub sign-in in a file?", [("Continue", "shows a GitHub device code next"),
                                                                 ("Cancel", "nothing is saved")],
                           filterable=False, subtitle=copilot.storage_notice()) == 0:
                cli.login_copilot(argparse.Namespace(no_browser=False, default=True, allow_plaintext=True))
            else:
                self.say("Copilot sign-in cancelled; nothing was saved.", "dim")
        elif pick == 0:
            self.login_chatgpt()
        elif pick in (1, 2):
            self.login_key(("openai", "anthropic")[pick - 1])
        ready = self.adopt_credentials() if pick is not None else not missing
        if missing and not ready:
            self.say("Nothing to sign requests with yet: /login brings the choices back.", "warn")
        return ready

    def login_chatgpt(self) -> None:
        store = auth.Store()
        hint = cli.remote_sign_in()

        def notify(text: str) -> None:
            words, _, url = text.partition("\n")
            self.say(words)
            # The link as one line of its own with nothing before it: copied from the screen, it still opens.
            self.c.print(Text(url, style="accent"), overflow="fold", crop=False)
            if url and self.prompt is not None:
                tui.copy_to_clipboard(url, self.prompt.app.output)
                self.say("The link is on the clipboard too.", "dim")
            if hint:
                self.say(hint, "warn")

        try:
            done, got = self.wait("Waiting for the sign-in in your browser",
                                  lambda: auth.login(store, notify=notify,
                                                     open_browser=(lambda url: None) if hint else None))
        except auth.AuthError as exc:
            self.say(f"Sign-in failed: {exc}", "err")
            return
        if not done:
            self.say("Stopped waiting for the browser; nothing was changed.", "dim")
            return
        acct, first = got
        if not acct.get("plan_usage"):
            self.say("Plan usage was not granted, so NOIC cannot use your ChatGPT plan with this sign-in. "
                     "/login again and allow it, or save an API key.", "warn")
            return
        self.say(f"Signed in with ChatGPT as {acct.get('email') or acct.get('subject')}.", "ok")
        if first:
            self.say("You're using your ChatGPT plan — NOIC's requests count toward your ChatGPT plan "
                     f"usage. Manage usage: {auth.USAGE_URL}", "bold")

    def ask_places(self, service: str, label: str) -> dict[str, str] | None:
        """What the service's address leaves open (a region, a resource, a project); None when the person stops or
        gives one that cannot be, and then nothing is saved."""
        hints = {"region": "Where its models are called, like us-east-1 or eu-west-1.",
                 "resource": "Your resource's name, as it appears in its endpoint address.",
                 "project": "Your Google Cloud project's ID, as `gcloud config get project` shows it."}
        places: dict[str, str] = {}
        for place, offered in session.service_places(service).items():
            answer = self.ask(f"{label} {place}", hints.get(place, ""), default=offered)
            if answer is None:                                       # Esc: nothing asked for is saved
                return None
            places[place] = answer.strip()
            problem = session.place_problem(place, places[place])
            if problem:
                self.say(f"{problem} Nothing was saved.", "dim")
                return None
        return places

    def login_google(self, service: str) -> None:
        """Point new sessions at a Vertex AI service: only its project is asked for, as requests are signed with the
        person's Google Cloud sign-in."""
        label, provider = cli.GOOGLE_SERVICES[service]
        problem = auth.google_problem()
        if problem == auth.GOOGLE_INSTALL:
            self.say(problem, "dim")
            return
        places = self.ask_places(service, label)
        if places is None:
            return
        dropped = session.set_default_provider(provider, session.service_settings(service, places))
        gone = f" (removed the previous provider's {', '.join(dropped)})" if dropped else ""
        self.say(f"New sessions use {label} in the project {places['project']}{gone}.", "ok")
        if problem:
            self.say(problem, "dim")

    def login_key(self, service: str, default: bool = False) -> None:
        """Ask for an API key without showing it and save it in auth.json: it goes from the masked field to the
        store and is never printed, logged or put in the input's history. *default*: the service was picked by
        name, so new sessions use it without a second question."""
        label, provider, name = cli.KEY_SERVICES[service]
        places = self.ask_places(service, label)
        if places is None:
            return
        preset = session.SERVICES.get(service) or {}
        model = None
        if preset.get("deployment"):
            model = self.ask(f"{label} deployment name", "The name the model was given when it was deployed.",
                             default=str(preset.get("model") or ""))
            if not (model or "").strip():
                return
            model = model.strip()
        where = short_path(auth.Store().path)
        key = self.secret(f"{label} API key", f"Paste or type it; it is not shown. It is saved in {where}, which "
                                              "only your account can read.")
        if not key:
            self.say("No key given; nothing was saved.", "dim")
            return
        said, other_default = cli.save_key(label, provider, name, key, default=default, service=service,
                                           places=places, model=model)
        del key
        self.say(f"{label} API key saved in {where}.", "ok")
        for line in said[1:]:
            self.say(line, "dim")
        if os.environ.get(name):
            self.say(f"{name} is set in the environment and comes first; the saved key is used when it is not.", "dim")
        if other_default and self.select(f"Use {label} for new sessions?", [
                ("Yes", f"new sessions use {label} and its models"),
                ("No", f"keep the provider you have; `noic --provider {provider}` uses this key")],
                filterable=False) == 0:
            dropped = session.set_default_provider(str(provider), session.service_settings(service, places, model))
            where = short_path(session.settings_path())
            gone = f" (removed the previous provider's {', '.join(dropped)} from {where})" if dropped else ""
            self.say(f"New sessions use {label}{gone}.", "dim")

    def adopt_credentials(self) -> bool:
        """After a sign-in: can this session use it? One that has not said anything yet and was made for another
        provider gives way to a session for the provider new sessions now use, in the same folder."""
        if session.credentials_problem(self.agent.cfg) is None:
            return True
        if self.agent.items or self.busy:
            return False
        before = self.dir
        d = session.create(self.cwd, interactive=True, overrides=self.permissions())
        cfg = json.loads((d / "config.json").read_text(encoding="utf-8"))
        usable = session.credentials_problem(cfg) is None
        discard(before if usable else d)
        if usable:
            self.open(d)
            self.say(f"This session now uses {cfg.get('model')} ({cfg.get('provider')}).", "dim")
        return usable

    def logout(self) -> None:
        """Remove a credential: the one there is, or the one picked when there are several."""
        store = auth.Store()
        acct = store.active()
        found: list[tuple[str, str, str]] = []            # (what to remove, label, detail)
        if acct and acct.get("refresh_token"):
            found.append(("chatgpt", "ChatGPT sign-in", str(acct.get("email") or "")))
        for name in sorted(store.api_keys()):
            service = next((v[0] for v in cli.KEY_SERVICES.values() if v[2] == name), None)
            found.append((name, f"{service} API key" if service else f"API key {name}", f"saved as {name}"))
        if not found:
            self.say("Nothing to remove: no ChatGPT sign-in and no saved API key."
                     + (" A key in the environment is not Freehand's to remove." if self.credentials() else ""), "dim")
            return
        chosen = found
        if len(found) > 1:
            rows = [(label, detail) for _, label, detail in found]
            rows.append(("All of them", "the sign-in and every saved key"))
            pick = self.select("Remove which credential?", rows, filterable=False,
                               subtitle="It is removed from auth.json; a key in the environment is not touched.")
            if pick is None:
                return
            chosen = found if pick == len(found) else [found[pick]]
        for what, label, _ in chosen:
            if what == "chatgpt":
                done, revoked = self.wait("Revoking the ChatGPT sign-in", lambda: auth.logout(store))
                self.say("Signed out of ChatGPT." if done and revoked else
                         "Signed out of ChatGPT here; revocation was not confirmed." if done else
                         "Still revoking the ChatGPT sign-in in the background.")
            else:
                store.set_api_key(what, None)
                self.say(f"Removed the saved {label}." + (f" {what} is still set in the environment and stays in use."
                                                           if os.environ.get(what) else ""))
        if session.credentials_problem(self.agent.cfg):
            self.say("This session has nothing to sign requests with now: /login.", "warn")

    # ---- /mcp, /diff, /copy ---------------------------------------------------------------------------------------- #
    def mcp(self, arg: str = "") -> None:
        """The person's MCP servers; one of them, asked for its tools. Looking only: the model reaches a server from
        bash, and servers are added and removed with `noic mcp`."""
        from freehand import mcp
        known = mcp.servers(session.load_settings())
        if not known:
            self.say("No MCP servers. Add one from a shell: `noic mcp add NAME -- COMMAND [ARGS...]` or "
                     "`noic mcp add NAME --url URL`.", "dim")
            return
        names = list(known)
        if arg and arg not in known:
            self.say(f"No MCP server is called {arg!r}; there are: {', '.join(names)}.", "err")
            return
        if not arg:
            pick = self.select("MCP servers", [(n, mcp.describe(known[n])) for n in names],
                               subtitle="Enter asks a server for its tools. The model reaches them from bash "
                                        "(noic mcp tools, noic mcp call).")
            if pick is None:
                return
            arg = names[pick]
        spec = known[arg]

        def ask() -> list[dict[str, Any]]:
            with mcp.open_client(arg, spec, timeout=MCP_TIMEOUT_S) as client:
                return client.tools()
        try:
            done, tools = self.wait(f"Asking {arg} for its tools", ask)
        except mcp.McpError as exc:
            self.say(f"{arg}: {exc}", "err")
            return
        if not done:
            return
        head = Text(arg, style="title")
        head.append(f" · {len(tools)} tool{'s' * (len(tools) != 1)} · {mcp.describe(spec)}", style="dim")
        grid = Table.grid(padding=(0, 2))
        grid.add_column(style="accent", no_wrap=True)
        grid.add_column(style="dim", no_wrap=True, overflow="ellipsis")
        for tool in tools:
            grid.add_row(str(tool["name"]), (str(tool.get("description") or "").strip().splitlines() or [""])[0])
        self.renderer.info(Group(head, grid) if tools else head)

    def diff(self, arg: str = "") -> None:
        """What the files changed since the last message (/diff all: since the first one this session still has a
        checkpoint for): which files, by how much, and the diff itself; the first line says which range it is. It
        reads the checkpoints /undo goes back to and changes nothing."""
        self._wait_snapshot()
        if self.snaps.disabled:
            self.say(self.snaps.disabled.replace("undo is off", "there are no file checkpoints"), "warn")
            return
        entries = self.snaps.entries()
        if not entries:
            self.say("Nothing to compare with yet: the files are recorded when you send a message.", "dim")
            return
        every = arg == "all" or arg.startswith("all ")
        path = arg[3:].strip() if every else arg
        base = entries[0] if every else entries[-1]
        try:
            with self.snap_lock:
                files, text = file_changes(self.snaps, base["commit"], path)
        except SnapshotError as exc:
            self.say(f"Could not compare the files: {exc}", "err")
            return
        which = "your first message" if every and len(entries) > 1 else "your last message"
        since = f"since {which}, “{tui.fit(label_text(base), 50)}”"
        if not every and len(entries) > 1:
            since += " (/diff all: the whole session)"
        if not files:
            self.say(f"No file changes {since}" + (f" in {path}." if path else "."), "dim")
            return
        self.renderer.info(Deferred(lambda: diff_view(files, text, since, self.c.width - 4)))

    def replies(self) -> list[str]:
        """What the model said, a reply each, oldest first."""
        out = []
        for e in export.timeline(self.dir):
            said = e.get("text") if e["kind"] == "assistant" else e.get("summary") if e["kind"] == "finish" else ""
            if said and str(said).strip():
                out.append(str(said))
        return out

    def copy(self, arg: str = "") -> None:
        """/copy: the model's last reply; /copy N: the Nth from the end; /copy code: a code block of the last reply
        (asked which, when it has several)."""
        replies = self.replies()
        what, _, rest = arg.partition(" ")
        code = what == "code"
        nth = rest if code else what
        if nth and not nth.isdigit():
            self.say("Use /copy, /copy N (the Nth reply from the end) or /copy code.", "err")
            return
        n = int(nth or 1)
        if not replies:
            self.say("No reply to copy yet.", "dim")
            return
        if not 1 <= n <= len(replies):
            self.say(f"There {'is' if len(replies) == 1 else 'are'} {len(replies)} "
                     f"repl{'y' if len(replies) == 1 else 'ies'} to copy from.", "dim")
            return
        text, which = replies[-n], "last reply" if n == 1 else f"reply {n} from the end"
        if code:
            blocks = code_blocks(text)
            if not blocks:
                self.say(f"No code block in the model's {which}.", "dim")
                return
            pick = 0
            if len(blocks) > 1:
                rows = [(tui.fit((b.strip().splitlines() or [""])[0], 70),
                         f"{lang or 'text'} · {b.count(chr(10)) + 1} lines") for lang, b in blocks]
                pick = self.select("Copy which code block?", rows, subtitle=f"From the model's {which}")
                if pick is None:
                    return
            text, which = blocks[pick][1], f"code block from the {which}"
        tui.copy_to_clipboard(text, self.prompt.app.output if self.prompt else self.pt_output)
        self.say(f"Copied the model's {which} ({len(text):,} characters).", "ok")

    def forget_inputs(self) -> None:
        self.images.clear()
        self.image_paths.clear()
        self.pastes.clear()

    def start_over(self) -> None:
        """Another session on the screen (/new, /resume, /fork): the last one's conversation goes; this one's welcome
        and, when it has one, its conversation. Inline (no full screen) the terminal keeps what it printed, so a
        rule sets the new one apart."""
        r = self.renderer
        r.close_line()
        r.end_group()
        r.in_turn = r.in_reply = False
        r.last_output = None
        self.context_estimate = None
        if self.logc is not None:
            self.logc.clear()
            r.printed, r.last_kind = False, None
            self.c.print()
        else:
            self.c.print()
            self.c.print(Text("─" * max(self.c.width - 1, 10), style="rule"))
        self.print_banner(self.c)
        r.printed, r.last_kind = True, "banner"
        if self.resumed and self.agent.items:
            self.replay()

    def fork(self) -> None:
        """/fork (/branch): this conversation, up to now, copied into a new session that goes on from here; this
        one stays as it is, to come back to with /resume. The files are not copied: both work on the folder."""
        self._wait_snapshot()
        if not self.agent.items:
            self.say("Nothing to fork yet: send a message first.", "dim")
            return
        before = self.dir.name
        d = session.fork(self.dir, items=list(self.agent.items), messages=self.messages())
        self.open(d)
        self.forget_inputs()
        self.start_over()
        self.say(f"Forked into {d.name}; the conversation goes on here. {before} is kept as it was: "
                 f"/resume or noic --resume {before}.", "dim")

    def resume(self) -> None:
        """This folder's sessions to switch to; ctrl+a every folder's. ctrl+r renames the one marked, ctrl+d moves
        it to the trash (asked first)."""
        everywhere = False
        while True:
            found = [s for s in (session.all_sessions() if everywhere else session.for_cwd(self.cwd))
                     if s["path"] != self.dir]
            if not found and not everywhere and not [s for s in session.all_sessions() if s["path"] != self.dir]:
                self.say("No earlier sessions.", "dim")
                return
            keys = ("ctrl+a this folder" if everywhere else "ctrl+a every folder") + " · ctrl+r rename · ctrl+d delete"
            pick = self.select("Resume a session" + (" · every folder" if everywhere else ""),
                               session_rows(found, folders=everywhere),
                               subtitle="" if found else "None in this folder: ctrl+a shows every folder's.",
                               actions={"c-a": "all", "c-r": "rename", "c-d": "delete"}, keys=keys)
            if pick is None:
                return
            if isinstance(pick, tuple):
                what, at = pick
                if what == "all":
                    everywhere = not everywhere
                elif at is not None and what == "rename":
                    title = self.ask("Rename the session", default=str(found[at].get("title") or ""))
                    if title:
                        session.set_title(found[at]["path"], title)
                elif at is not None and what == "delete":
                    title = tui.fit(str(found[at].get("title") or found[at]["path"].name), 50)
                    trash = short_path(auth.home() / "trash")
                    sure = self.select(f"Delete “{title}”?", [("No, keep it", ""), (
                        "Yes, delete it", f"moved to {trash}, from where it can come back")], filterable=False)
                    if sure == 1:
                        try:
                            session.trash(found[at]["path"])
                        except (OSError, RuntimeError) as exc:
                            self.say(f"Not deleted: {exc}", "err")
                continue
            chosen = found[pick]
            self.open(chosen["path"])
            self.forget_inputs()
            where = Path(str(chosen.get("cwd") or self.cwd))
            moved = where != self.cwd and where.is_dir()
            if moved:                                        # its folder: commands and @ files are there
                self.cwd = where
                if self.prompt is not None:
                    self.prompt.files = inputs.FileIndex(where)
                    history = self.prompt.buffer.history
                    if isinstance(history, inputs.ProjectHistory):
                        history.cwd = str(where)
            self.start_over()
            if moved:
                self.say(f"This session works in {short_path(where)}: commands and @ files are from there now.",
                         "dim")
            return

    def models(self) -> list[str]:
        """The models to pick from. A saved list is served as it is (Settings edits show at once, before the
        per-process cache); otherwise a gateway's list can take seconds: the screen says it is being fetched (and
        what is typed meanwhile does not end up in the picker's filter); it is fetched once per API."""
        saved = connections.saved_models(self.agent.cfg)
        if saved is not None:
            return list(saved)
        key = (self.agent.cfg.get("provider"), self.agent.cfg.get("api_base"))
        if self.model_cache.get(key):
            return self.model_cache[key]
        if model_lists.cached(self.agent.cfg):                 # fetched at the start, in the background
            self.model_cache[key] = model_lists.models_now(self.agent.cfg)
            return list(self.model_cache[key])
        try:
            done, got = self.wait("Listing the models", lambda: model_lists.list_models(self.agent.cfg))
        except Exception as exc:  # noqa: BLE001
            _, message = connections.discovery_error(exc)
            self.say(message, "err")
            return []
        if not done:
            return []
        self.model_cache[key] = list(got)
        return list(got)


def label_text(entry: dict[str, Any]) -> str:
    """A checkpoint's label (the start of the message it was taken for), with … where it was cut: labels written
    before they were cut that way stopped at 80 characters, mid-word."""
    label = str(entry.get("label") or "")
    return label + "…" if len(label) >= 80 and not label.endswith("…") else label


def discard(d: Path) -> None:
    """Remove a session that was never used, with its call trace."""
    import shutil

    from freehand.runtime import calltrace
    shutil.rmtree(d, ignore_errors=True)
    shutil.rmtree(calltrace.trace_dir(d), ignore_errors=True)


def file_changes(snaps: Snapshots, commit: str, path: str = "") -> tuple[list[tuple[str, str, str, str]], str]:
    """The files that differ between the checkpoint *commit* and now, as (status, path, lines added, lines removed;
    "-" for a binary file), and the unified diff. *path* narrows both to a file or a folder."""
    found = snaps.diff(commit, max_chars=10_000_000, path=path)
    count = lambda f, key: "-" if f["binary"] else str(f[key])
    return [(f["status"], f["path"], count(f, "added"), count(f, "deleted")) for f in found["files"]], found["patch"]


def diff_view(files: list[tuple[str, str, str, str]], text: str, since: str, width: int) -> Any:
    """The answer to /diff: a line of totals, a row per file, then the diff with added and removed lines shaded."""
    count = lambda xs: sum(int(x) for x in xs if x.isdigit())                # noqa: E731
    head = Text(f"{len(files)} file{'s' * (len(files) != 1)} changed {since} · ", style="dim")
    head.append(f"+{count(f[2] for f in files)}", style="ok")
    head.append(" ")
    head.append(f"−{count(f[3] for f in files)}", style="err")
    grid = Table.grid(padding=(0, 2))
    grid.add_column(no_wrap=True)
    grid.add_column(no_wrap=True, overflow="ellipsis", max_width=max(width - 22, 20))
    grid.add_column(justify="right", style="ok", no_wrap=True)
    grid.add_column(justify="right", style="err", no_wrap=True)
    marks = {"A": ("A", "ok"), "D": ("D", "err")}
    for status, name, added, removed in files:
        mark, colour = marks.get(status, (status, "warn"))
        binary = not added.isdigit()
        grid.add_row(Text(mark, style=colour), name, "binary" if binary else f"+{added}" if added != "0" else "",
                     "" if binary or removed == "0" else f"−{removed}")
    body = Text()
    shown = 0
    lines = text.splitlines()
    for line in lines:
        if line.startswith("diff --git "):
            body.append("\n" + line.split(" b/", 1)[-1] + "\n", style="diff.file")
            continue
        if line.startswith(("index ", "--- ", "+++ ", "new file mode", "deleted file mode", "old mode", "new mode",
                            "similarity index")):
            continue
        shown += 1
        if shown > DIFF_LINES:
            left = sum(1 for rest in lines if rest[:1] in "+- @") - DIFF_LINES
            body.append(f"… about {max(left, 1)} more lines · /diff PATH shows one file or folder\n", style="dim")
            break
        cut = tui.fit(line.expandtabs(4), max(width, 20))
        if line.startswith("@@"):
            body.append(cut + "\n", style="diff.hunk")
        elif line.startswith(("+", "-")):
            kind = "diff.add" if line[0] == "+" else "diff.del"
            row = Text(cut[0], style=kind + ".sign")
            row.append(cut[1:], style=kind)
            row.pad_right(max(width - row.cell_len, 0))          # the shading runs to the edge, as one block
            row.stylize(kind, len(cut))
            body.append_text(row)
            body.append("\n")
        else:
            body.append(cut + "\n", style="dim" if line.startswith("\\") or line.startswith("Binary") else "")
    body.right_crop(1)                                           # the last line's break, not its shading
    return Group(head, grid, body)


def code_blocks(text: str) -> list[tuple[str, str]]:
    """The fenced code blocks of a reply, as (language, code)."""
    return [(m.group(2).strip(), m.group(3).rstrip("\n"))
            for m in re.finditer(r"^ {0,3}(```|~~~)[ \t]*([^\n`]*)\n(.*?)^ {0,3}\1[ \t]*$", text, re.M | re.S)]


def session_rows(found: list[dict[str, Any]], folders: bool = False) -> list[tuple[str, str]]:
    rows = []
    for s in found:
        m = s.get("meta") or {}
        cost = ""
        if m.get("cost_known", True) and float(m.get("cost_usd") or 0) >= 0.01:
            cost = f" · {'≈' if m.get('auth') == 'chatgpt' else ''}${float(m.get('cost_usd') or 0):.2f}"
        calls = f"{s['turns']} call{'s' * (s['turns'] != 1)}"
        title = s["title"] or "(no title)"
        if folders:                                  # the folder first, and a title short enough to leave it room
            where = short_path(Path(str(s.get("cwd") or "?")))
            where = where if len(where) <= 40 else "…" + where[-39:]          # its end tells folders apart
            rows.append((tui.fit(title, 44), f"{where} · {tui.ago(s['updated'])} · {calls}{cost}"))
        else:
            rows.append((title, f"{tui.ago(s['updated'])} · {calls}{cost}"))
    return rows
