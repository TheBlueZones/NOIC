"""A session's history from its journal, for the resume replay and the HTML export.

The journal records everything that happened, including what the model later cut from its own context. Attached
images live in the session's images/ directory. New entries identify their files; older ones record only a count.
"""
from __future__ import annotations

import base64
import html
import json
import math
import re
import time
from pathlib import Path
from typing import Any, Callable, Iterator, TextIO

from freehand import __version__, desktop_message, session
from freehand.runtime.agent import image_mime

MAX_OUTPUT_LINES = 400
MAX_OUTPUT_CHARS = 256_000  # A single minified line can be larger than the rest of the export.
MAX_EMBEDDED_IMAGE = 8_000_000
LOG_CHUNK = 64 * 1024
PICTURE = re.compile(r"(?!0000\.)(?:[0-9]{4}|[1-9][0-9]{4,11})\.(?:png|jpg|gif|webp)")


# Large tool results are common. Only skip a record with an unambiguous, canonical non-message
# prefix from the writer. Older, reordered and escaped formats still take the full decoder path.
_NON_MESSAGE = re.compile(
    rb'^\{(?:"ts": [\d.]+, "turn": \d+, )?"kind": "(?:tool_call|tool_result|reasoning|model_call|turn_end)"'
)


def journal(d: Path, *, messages_only: bool = False) -> Iterator[dict[str, Any]]:
    # JSONL records end with LF. Unicode paragraph separators can appear inside a message.
    try:
        stream = (d / "log" / "journal.jsonl").open("rb")
    except FileNotFoundError:
        return
    with stream:
        for raw in stream:
            if messages_only and _NON_MESSAGE.match(raw):
                continue
            try:
                event = json.loads(raw)
            except (ValueError, RecursionError):
                continue
            if isinstance(event, dict):
                yield event


def _args(raw: str, known: dict[str, Any] | None = None) -> dict[str, Any]:
    """A tool call's arguments from the journal. Before 0.1 the journal kept only the first 3000 characters of their
    JSON (with non-ASCII escaped, so a few hundred characters of Chinese); such a call is found whole in transcript.json
    when it is still there (`known`), otherwise its first string value is read as far as it goes ("_partial")."""
    try:
        args = json.loads(raw or "{}")
        return args if isinstance(args, dict) else {}
    except ValueError:
        pass
    if known and raw in known:
        return known[raw]
    m = re.match(r'\{"(\w+)": "', raw)
    if m:
        body = raw[m.end():]
        for cut in range(0, 8):                       # back off past a half-written escape at the cut
            try:
                return {m.group(1): json.loads('"' + body[:len(body) - cut] + '"'), "_partial": True}
            except ValueError:
                continue
    return {"_truncated": raw}


def user_text(text: str) -> str:
    """A message as the person wrote it: without the project context Freehand put before the first one (only there;
    a "</context>" inside a pasted text stays)."""
    if text.startswith("<context>"):
        text = text.split("</context>", 1)[1] if "</context>" in text else ""
    return text.strip()


OLD_ARGS_CUT = 3000
OLD_TEXT_CUT = 4000                                    # before 0.1 the journal kept this many characters of a reply


def _known_calls(d: Path) -> dict[str, Any]:
    """Tool calls and replies still in transcript.json, keyed the way the old journal cut them, to restore them."""
    try:
        data = json.loads((d / "transcript.json").read_text(encoding="utf-8"))
    except (OSError, ValueError, RecursionError):
        return {}
    out: dict[str, Any] = {}
    items = data.get("items") if isinstance(data, dict) else data
    if not isinstance(items, list):
        return out
    for it in items:
        if isinstance(it, dict) and it.get("role") == "assistant" and isinstance(it.get("content"), list):
            text = "".join(str(c.get("text") or "") for c in it["content"] if isinstance(c, dict))
            if len(text) > OLD_TEXT_CUT:
                out["text:" + text[:OLD_TEXT_CUT]] = text
        if isinstance(it, dict) and isinstance(it.get("arguments"), str):
            try:
                args = json.loads(it["arguments"])
            except ValueError:
                continue
            if isinstance(args, dict):
                out[json.dumps(args)[:OLD_ARGS_CUT]] = args
    return out


def _count(value: Any) -> int | None:
    if isinstance(value, str) and value.isdecimal() and len(value) <= 12:
        return int(value)
    return value if type(value) is int and value >= 0 else None


def _picture_span(slot: int, event: dict[str, Any]) -> tuple[int, set[str] | None]:
    """An explicit list can skip an orphaned file from an interrupted save. Only legacy rows infer by position."""
    count = _count(event.get("images")) or 0
    end = slot + count
    if "pictures" not in event:
        return end, None
    names = event["pictures"]
    if not isinstance(names, list) or len(names) != count:
        return end, set()
    selected = set()
    for name in names:
        if isinstance(name, str) and PICTURE.fullmatch(name):
            number = int(name.split(".")[0])
            if number > slot:
                selected.add(name)
                end = max(end, number)
    return end, selected


def timeline(d: Path, *, messages_only: bool = False, with_pictures: bool = False) -> Iterator[dict[str, Any]]:
    """Entries: user, shared, assistant, reasoning, bash, apply_patch, view_image, finish, edit, interrupt, refusal,
    changes, checks, step, turn_end. A rewind (Esc Esc) takes back everything from the message it went back before."""
    out: list[dict[str, Any]] = []
    starts: list[int] = []
    pictures = iter(stored_images(d) if with_pictures else [])
    photo = next(pictures, None)
    slot = 0
    for e in _timeline(d, messages_only):
        if e["kind"] == "rewind":
            n = _count(e.get("users"))
            if n is not None and n < len(starts):
                del out[starts[n]:]
                del starts[n:]
            continue
        if e["kind"] == "user":
            if not e.get("queued"):
                starts.append(len(out))
            if with_pictures:
                # Rewinding removes messages but keeps their files. Assign slots before applying any rewind.
                # Timestamps can coincide, and missing files must leave gaps instead of shifting later photos.
                slot, names = _picture_span(slot, e)
                e["pictures"] = []
                while photo is not None and int(photo.stem) <= slot:
                    if names is None or photo.name in names:
                        e["pictures"].append(photo.name)
                    photo = next(pictures, None)
            else:
                e.pop("pictures", None)
        out.append(e)
    yield from out


def _timeline(d: Path, messages_only: bool = False) -> Iterator[dict[str, Any]]:
    pending: dict[str, Any] | None = None
    known = None  # Only older journals with truncated records need the (potentially image-heavy) transcript.
    for ev in journal(d, messages_only=messages_only):
        kind = ev.get("kind")
        if messages_only and kind not in ("user", "assistant", "rewind"):
            continue
        if kind in ("user", "interrupt", "assistant", "rewind") and pending:   # a tool call that never got a result
            pending["stopped"] = kind == "interrupt"
            yield pending
            pending = None
        if kind == "user":
            text = str(ev.get("text", ""))
            if ev.get("context_only"):
                yield {"kind": "shared", "text": text}
            else:
                user = {"kind": "user", "text": user_text(text), "queued": bool(ev.get("queued")),
                        "images": _count(ev.get("images")) or 0, "ts": ev.get("ts")}
                if "pictures" in ev:
                    user["pictures"] = ev["pictures"]
                yield user
        elif kind == "assistant":
            text = str(ev.get("text", ""))
            if len(text) == OLD_TEXT_CUT and known is None:
                known = _known_calls(d)
            whole = known.get("text:" + text) if known and len(text) == OLD_TEXT_CUT else None
            yield {"kind": "assistant", "text": whole or text, "partial": len(text) == OLD_TEXT_CUT and not whole,
                   "ts": ev.get("ts")}
        elif kind == "tool_call":
            if pending:
                yield pending
            raw = str(ev.get("args") or "")
            if len(raw) == OLD_ARGS_CUT and known is None:
                known = _known_calls(d)
            args = _args(raw, known)
            if ev.get("tool") == "finish":          # sessions recorded while the model ended a task with finish
                pending = None
                yield {"kind": "finish", "summary": str(args.get("summary", "")), "partial": bool(args.get("_partial")),
                       "ts": ev.get("ts")}
            else:
                tool = str(ev.get("tool"))
                pending = {"kind": tool, "args": args, "result": None}
                # A tool name is not a journal event. Even a tool named "rewind" must stay a tool.
                if tool not in ("bash", "apply_patch", "view_image"):
                    pending.update(kind="other_tool", tool=tool)
        elif kind == "tool_result":
            if pending and pending.get("tool", pending["kind"]) == ev.get("tool"):
                pending["result"] = ev
                yield pending
                pending = None
        elif kind == "transcript_edit":
            yield {"kind": "edit", "you": ev.get("when") == "between turns", "before": ev.get("items_before"),
                   "after": ev.get("items_after"), "tokens_before": ev.get("tokens_before"),
                   "tokens_after_est": ev.get("tokens_after_est"), "images_before": ev.get("images_before"),
                   "images_after": ev.get("images_after"), "viewed": ev.get("viewed")}
        elif kind in ("compaction", "compaction_failed"):
            yield {"kind": kind, **{k: ev.get(k) for k in ("tokens_before", "estimated_tokens_after", "error", "archive")}}
        elif kind == "interrupt":
            yield {"kind": "interrupt", "ts": ev.get("ts")}
        elif kind == "reasoning":
            yield {"kind": "reasoning", "text": str(ev.get("text", "")), "ts": ev.get("ts")}
        elif kind == "changes":                      # the files a turn changed, as the web interface recorded them
            yield {"kind": "changes", "files": ev.get("files") or [], "commit": ev.get("commit"), "to": ev.get("to")}
        elif kind == "checks":
            yield {"kind": "checks", "items": ev.get("items") or []}
        elif kind == "rewind":
            yield {"kind": "rewind", "users": ev.get("users")}
        elif kind == "refusal":
            yield {"kind": "refusal", "details": ev.get("details")}
        elif kind == "turn_end":
            yield {"kind": "turn_end", "status": ev.get("status"), "summary": ev.get("summary", ""),
                   "ts": ev.get("ts")}
        elif kind == "model_call":
            yield {"kind": "step", **{k: ev.get(k) for k in ("model", "input_tokens", "cached_tokens", "output_tokens")}}
    if pending:
        yield pending


def _skip_command(stream: TextIO, command: Any) -> None:
    """A multiline command occupies the entire header. Legacy logs may have a different or missing header."""
    if isinstance(command, str):
        prefix = f"$ {command}\n"
        for start in range(0, len(prefix), LOG_CHUNK):
            part = prefix[start:start + LOG_CHUNK]
            if stream.read(len(part)) != part:
                stream.seek(0)
                break
        else:
            return
    while line := stream.readline(LOG_CHUNK):
        if line.endswith("\n"):
            return
    stream.seek(0)  # No line break in the file. Keep the whole thing.


def _bash_chunks(entry: dict[str, Any]) -> Iterator[str]:
    output = (entry.get("result") or {}).get("output")
    if not output:
        return
    try:
        path = Path(str(output))
        if not path.is_file():
            return
        with path.open(encoding="utf-8", errors="replace") as stream:
            _skip_command(stream, entry["args"].get("command"))
            while chunk := stream.read(LOG_CHUNK):
                yield chunk
    except (OSError, ValueError):
        return


def bash_output(entry: dict[str, Any]) -> str:
    """The full output for an interface that can expand all the lines."""
    return "".join(_bash_chunks(entry))


def bash_preview(entry: dict[str, Any], limit: int, *, lines: int | None = None, zh: bool = False) -> str:
    """The start and end of a command without retaining the whole log, even for a single giant line."""
    head = tail = ""
    size = pending = 0
    half = limit // 2
    end = limit - half
    for chunk in _bash_chunks(entry):
        # Do not commit line breaks until there is more text. A run of them can span several reads.
        text = chunk.rstrip("\n")
        if not text:
            pending += len(chunk)
            continue
        size += pending + len(text)
        piece = "\n" * min(pending, limit) + text if pending else text
        pending = len(chunk) - len(text)
        if len(head) < limit:
            head += piece[:limit - len(head)]
        tail = (tail + piece[-end:])[-end:]
    if size <= limit:
        if lines:
            rows = head.splitlines()
            if len(rows) > lines:
                count = len(rows) - lines
                mark = f"… 省略 {count} 行 …" if zh else f"… {count} lines …"
                rows = rows[:lines // 2] + [mark] + rows[-lines // 2:]
            return "\n".join(rows)
        return head
    head = head[:half]
    if lines:
        head = "".join(head.splitlines(keepends=True)[:lines // 2]).rstrip("\n")
        tail = "".join(tail.splitlines(keepends=True)[-lines // 2:]).lstrip("\n")
    count = size - len(head) - len(tail)
    marker = f"… 省略 {count:,} 个字符 …" if zh else f"… {count:,} characters …"
    return head + "\n" + marker + "\n" + tail


def stored_image(d: Path, name: str) -> Path | None:
    if not PICTURE.fullmatch(name):
        return None
    folder = d / "images"
    path = folder / name
    return path if not folder.is_symlink() and not path.is_symlink() and path.is_file() else None


def stored_images(d: Path) -> list[Path]:
    folder = d / "images"
    if folder.is_symlink() or not folder.is_dir():
        return []
    slots: dict[int, Path | None] = {}
    for path in folder.iterdir():
        if PICTURE.fullmatch(path.name) and not path.is_symlink() and path.is_file():
            number = int(path.stem)
            # A damaged session with two files for the same slot cannot identify the original.
            slots[number] = None if number in slots else path
    return [p for _, p in sorted(slots.items()) if p is not None]


def _last_picture(d: Path) -> int:
    # The last file might have been deleted. Slots used in the journal are still reserved after a rewind.
    slot = 0
    for event in journal(d, messages_only=True):
        if event.get("kind") == "user" and event.get("images"):
            slot, _ = _picture_span(slot, event)
    folder = d / "images"
    if folder.is_symlink():
        raise OSError("Cannot save attachments through a linked directory.")
    folder.mkdir(parents=True, exist_ok=True)
    return max(slot, max((int(p.stem) for p in folder.iterdir() if PICTURE.fullmatch(p.name)), default=0))


def store_parts(d: Path, parts: list[dict[str, Any]]) -> list[str]:
    """Called under the session lock, before writing the user entry, once for the whole batch."""
    slot = _last_picture(d)
    names = []
    for part in parts:
        data = base64.b64decode(part["image_url"].split(",", 1)[1], validate=True)
        path = store_image(d, data, after=slot)
        names.append(path.name)
        slot = int(path.stem)
    return names


def image_suffix(data: bytes) -> str:
    suffixes = {"image/png": ".png", "image/jpeg": ".jpg", "image/gif": ".gif", "image/webp": ".webp"}
    return suffixes.get(image_mime(data), ".bin")


def store_image(d: Path, data: bytes, *, after: int | None = None) -> Path:
    folder = d / "images"
    ext = image_suffix(data)
    number = (_last_picture(d) if after is None else after) + 1
    while True:
        path = folder / f"{number:04d}{ext}"
        try:
            with path.open("xb") as stream:
                stream.write(data)
            return path
        except FileExistsError:                         # another writer may have chosen this number meanwhile
            number += 1


# ---- HTML -------------------------------------------------------------------------------------------------------- #
WEB = Path(__file__).with_name("web")


def _markdown(zh: bool) -> Callable[[str], str]:
    from markdown_it import MarkdownIt

    def image(renderer, tokens, index, options, env):
        # Reading an offline conversation must not contact image hosts or load arbitrary local files.
        token = tokens[index]
        alt = renderer.renderInlineAsText(token.children or [], options, env)
        label = html.escape(alt or ("图片" if zh else "Image"))
        url = token.attrGet("src") or ""
        if url.lower().startswith(("https://", "http://")):
            return f'<a href="{html.escape(url)}" rel="noreferrer">{label}</a>'
        return label

    md = MarkdownIt("commonmark", {"html": False, "linkify": False}).enable("table").enable("strikethrough")
    md.add_render_rule("image", image)
    return md.render


def _brand() -> str:
    def logo(theme: str) -> str:
        data = (WEB / f"logo-on-{theme}.svg").read_bytes()
        return "data:image/svg+xml;base64," + base64.b64encode(data).decode("ascii")

    return ('<picture>'
            f'<source media="screen and (prefers-color-scheme:dark)" srcset="{logo("dark")}">'
            f'<img class="brand" src="{logo("light")}" alt="NOIC" width="72" height="21"></picture>')


def _img(path: Path) -> str:
    try:
        size = path.stat().st_size
        if size > MAX_EMBEDDED_IMAGE or not path.is_file():
            return ""
        with path.open("rb") as stream:
            data = stream.read(size + 1)
    except (OSError, ValueError):
        return ""
    mime = image_mime(data)
    if not mime or len(data) != size:
        return ""
    return f'<img class="att" alt="{html.escape(path.name)}" src="data:{mime};base64,{base64.b64encode(data).decode()}">'


def _tool(cls: str, name: str, arg: str, side: str, body: str, open_: bool = False) -> str:
    return (f'<details class="tool {cls}"{" open" if open_ else ""}><summary><span class="dot">●</span>'
            f'<span class="name">{html.escape(name)}</span><span class="arg">{html.escape(arg)}</span>'
            f'<span class="side">{html.escape(side)}</span></summary><div class="body">{body}</div></details>')


def _diff(patch: str) -> str:
    rows = []
    for line in patch.splitlines():
        if line in ("*** Begin Patch", "*** End Patch"):
            continue
        cls = "f" if line.startswith("***") or line.startswith("@@") else "a" if line.startswith("+") else \
            "d" if line.startswith("-") else ""
        rows.append(f'<div class="{cls}">{html.escape(line) or " "}</div>')
    return f'<div class="diff">{"".join(rows)}</div>'


def settings(d: Path) -> dict[str, Any]:
    try:
        cfg = json.loads((d / "config.json").read_text(encoding="utf-8"))
        return cfg if isinstance(cfg, dict) else {}
    except (OSError, ValueError, RecursionError):
        return {}


def project_name(s: dict[str, Any]) -> str:
    """Keep the project recognizable without putting the full path in the header of a shared file."""
    return Path(session.project_path(s) or "").name


def command_status(result: dict[str, Any], zh: bool) -> str:
    if not result:
        return "已中断" if zh else "interrupted"
    if result.get("killed"):
        return "超时终止" if zh else "killed (timeout)"
    return ("退出码 " if zh else "exit ") + str(result.get("exit_code"))


def usage(meta: dict[str, Any], zh: bool) -> list[tuple[str, str]]:
    """Render what is known, even when a saved session has incomplete usage data."""
    if not meta:
        return []

    def count(key: str) -> str:
        number = _count(meta.get(key))
        return f"{number:,}" if number is not None else "–"

    inp = _count(meta.get("input_tokens"))
    hits = _count(meta.get("cached_tokens"))
    cached = f"{100 * hits / inp:.0f}%" if inp and hits is not None and hits <= inp else "–"
    price = meta.get("cost_usd")
    cost = "未知" if zh else "unknown"
    estimated = meta.get("auth") == "chatgpt"
    if meta.get("cost_known", True) and type(price) in (int, float) and 0 <= price < math.inf:
        cost = ("≈" if estimated else "") + f"${price:.2f}"
    fee = "费用" if zh else "Cost"
    if estimated:
        fee = "按 API 价格估算" if zh else "Cost at API prices"
    return [("模型调用" if zh else "Model calls", count("model_calls")),
            ("工具调用" if zh else "Tool calls", count("tool_calls")),
            ("输入词元" if zh else "Input tokens", count("input_tokens")),
            ("缓存命中" if zh else "Cached", cached),
            ("输出词元" if zh else "Output tokens", count("output_tokens")),
            (fee, cost), ("上下文编辑" if zh else "Context edits", count("transcript_edits"))]


def context_note(entry: dict[str, Any], zh: bool) -> str:
    from freehand.presentation import compaction_note, edit_note, viewed_note

    if entry["kind"] != "edit":
        if not zh:
            return compaction_note(entry)
        if entry.get("error"):
            return "已跳过上下文压缩 · " + str(entry["error"])
        before = _count(entry.get("tokens_before")) or 0
        after = _count(entry.get("estimated_tokens_after")) or 0
        return f"上下文已压缩 · {before:,} → 约 {after:,} 词元，原记录已归档"
    if viewed := entry.get("viewed"):
        return viewed_note(viewed, zh=zh)
    who = "You edited the context" if entry["you"] else "The model edited its context"
    if zh:
        who = "你编辑了上下文" if entry["you"] else "模型编辑了上下文"
    return f"{who} · {edit_note(entry, zh=zh)}"


def export_html(d: Path, *, zh: bool = False) -> str:
    s = session.info(d)
    meta = s.get("meta") or {}
    cfg = settings(d)
    title = session.display_title(s, zh) or d.name
    cwd = Path(str(s.get("cwd") or "/"))

    def rel(path: str) -> str:
        p = Path(path)
        return str(p.relative_to(cwd)) if p.is_absolute() and p.is_relative_to(cwd) else path

    render = _markdown(zh)
    back = "返回顶部" if zh else "Back to top"
    you = "你" if zh else "You"
    queued = " · 等待时发送" if zh else " · sent while the model worked"
    questions: list[str] = []
    out: list[str] = []
    for e in timeline(d, with_pictures=True):
        k = e["kind"]
        if k == "user":
            pics = "".join(_img(d / "images" / name) for name in e["pictures"])
            label = you + (queued if e.get("queued") else "")
            index = len(questions) + 1
            text, extra = desktop_message.split(e["text"], zh)
            heading = text or (extra[0][0] if extra else "")
            caption = session.clip_title(" ".join(heading[:120].split())) or ("附件" if zh else "Attachment")
            questions.append(f'<li><a href="#question-{index}">{html.escape(caption)}</a></li>')
            out.append(f'<div class="entry question" id="question-{index}">'
                       f'<div class="label"><a href="#top" title="{back}">{label}</a></div>')
            if text:
                out.append(f'<div class="you" dir="auto">{html.escape(text)}</div>')
            for name, body in extra:
                out.append(f'<details class="attachment"><summary dir="auto">{html.escape(name)}</summary>'
                           f'<pre class="out" dir="auto"><code>{html.escape(body)}</code></pre></details>')
            out.append(pics + '</div>')
        elif k == "shared":
            label = "你 · 共享输出" if zh else "You · shared output"
            out.append(f'<div class="entry"><div class="label">{label}</div><pre class="out">'
                       f'{html.escape(e["text"])}</pre></div>')
        elif k == "assistant":
            out.append(f'<div class="entry reply">{render(e["text"])}</div>')
        elif k == "bash":
            r = e.get("result") or {}
            command = str(e["args"].get("command") or e["args"].get("_truncated") or "")    # _truncated: unreadable
            ok = r.get("exit_code") == 0 and not r.get("killed")
            side = command_status(r, zh)
            if r.get("duration_s") is not None:
                side += f" · {r['duration_s']}s"
            output = bash_preview(e, MAX_OUTPUT_CHARS, lines=MAX_OUTPUT_LINES, zh=zh)
            body = (f'<pre class="out"><code>$ {html.escape(command)}</code></pre>'
                    + (f'<pre class="out">{html.escape(output)}</pre>' if output else ""))
            out.append('<div class="entry">' + _tool("" if ok else "bad", "Bash", command.splitlines()[0] if command else "",
                                                     side, body) + "</div>")
        elif k == "apply_patch":
            r = e.get("result") or {}
            patch = str(e["args"].get("patch") or e["args"].get("_truncated") or "")
            files = r.get("files") or [ln.split(":", 1)[1].strip() for ln in patch.splitlines()
                                        if ln.startswith(("*** Update File:", "*** Add File:", "*** Delete File:"))]
            adds = sum(1 for ln in patch.splitlines() if ln.startswith("+"))
            dels = sum(1 for ln in patch.splitlines() if ln.startswith("-"))
            ok = r.get("ok", True) is not False
            body = _diff(patch) + ("" if ok else f'<pre class="out">{html.escape(str(r.get("error", "")))}</pre>')
            names = ", ".join(rel(f) for f in files)
            tool = _tool("" if ok else "bad", "编辑" if zh else "Edit", names, f"+{adds} −{dels}", body)
            out.append(f'<div class="entry">{tool}</div>')
        elif k == "view_image":
            r = e.get("result") or {}
            path = Path(str(r.get("path") or e["args"].get("path") or ""))
            ok = r.get("ok", True) is not False
            tool = _tool("" if ok else "bad", "查看" if zh else "View", rel(str(path)), "", _img(path) if ok else "")
            out.append(f'<div class="entry">{tool}</div>')
        elif k == "finish":
            missing = "… 日志没有保存其余回复" if zh else "… the rest of this reply was not kept in the log"
            cut = f'<p class="note">{missing}</p>' if e.get("partial") else ""
            out.append(f'<div class="entry done reply">{render(e["summary"])}{cut}</div>')
        elif k == "edit" and e.get("viewed"):
            tool = _tool("", "查看" if zh else "View", context_note(e, zh), "", "")
            out.append(f'<div class="entry">{tool}</div>')
        elif k in ("edit", "compaction", "compaction_failed"):
            out.append(f'<div class="note">{html.escape(context_note(e, zh))}</div>')
        elif k == "interrupt":
            out.append(f'<div class="note">{"已中断" if zh else "Interrupted"}</div>')
        elif k == "refusal":
            note = "模型拒绝继续" if zh else "The model declined to continue"
            out.append(f'<div class="note">{note}</div>')
    stats = usage(meta, zh)
    started = str(s.get("created") or "").replace("T", " ")[:16]
    info = [project_name(s), cfg.get("model"), cfg.get("reasoning_effort"), started]
    metadata = html.escape(" · ".join(str(value) for value in info if value))
    index = ""
    if len(questions) > 1:
        label = f"提问目录 · {len(questions)}" if zh else f"{len(questions)} questions"
        index = (f'<nav aria-label="{label}"><details><summary>{label}</summary>'
                 f'<ol>{"".join(questions)}</ol></details></nav>')
    if stats:
        items = "".join(f'<div class="stat"><b>{html.escape(v)}</b>{html.escape(k)}</div>' for k, v in stats)
        label = "用量" if zh else "Usage"
        index += f'<details><summary>{label}</summary><div class="stats">{items}</div></details>'
    head = (f'<header>{_brand()}<h1 dir="auto">{html.escape(title)}</h1>'
            f'<div class="meta">{metadata}</div><div class="index">{index}</div></header>')
    policy = "default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'"
    css = (WEB / "export.css").read_text(encoding="utf-8")
    lang = "zh-CN" if zh else "en"
    date = time.strftime("%Y-%m-%d %H:%M")
    foot = f"导出自 NOIC {__version__} · {date}" if zh else f"Exported from NOIC {__version__} on {date}"
    return (f'<!doctype html><html lang="{lang}"><head><meta charset="utf-8">'
            f'<meta http-equiv="Content-Security-Policy" content="{policy}">'
            '<meta name="referrer" content="no-referrer"><link rel="icon" href="data:,">'
            '<meta name="viewport" content="width=device-width, initial-scale=1">'
            f'<title>{html.escape(title)} · NOIC</title><style>{css}</style></head><body><main id="top">{head}'
            + "\n".join(out)
            + f'<footer>{foot} · {html.escape(d.name)} · <a href="#top">{back} ↑</a>'
              "</footer></main></body></html>\n")
