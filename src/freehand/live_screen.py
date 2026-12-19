"""Terminal rendering of shared snapshots and the live events that follow them."""
from __future__ import annotations

import re
from typing import Any, Callable

from freehand.terminal_text import clean, one_line


_VISIBLE = {"user", "assistant", "shared", "tool", "interrupt", "turn_end"}


def _recorded(event: dict) -> bool:
    # A successful interactive turn ends with an assistant message on disk. Its live completion is transient.
    return event["type"] in _VISIBLE and not (
        event["type"] == "turn_end" and event.get("status") in ("done", "replied", "interrupted")
    )


def _tool_label(event: dict) -> str:
    args = event.get("args") or {}
    label = args.get("description") or args.get("command") or ""
    return f"· {event['name']}  {label}"


def _identity(event: dict) -> int:
    """Compare displayed records in this process without retaining a second copy of the conversation."""
    kind = event["type"]
    if kind == "tool":
        return hash((kind, _tool_label(event), event.get("done"), event.get("ok"),
                     event.get("status"), event.get("output")))
    return hash((kind, event.get("text"), event.get("status"), event.get("summary") or ""))


def _record(event: dict) -> str:
    kind = event["type"]
    body = event.get("text", "")
    if kind == "user":
        return f"› {body}"
    if kind in ("assistant", "shared"):
        return body
    if kind == "tool":
        line = _tool_label(event)
        if event.get("output"):
            line += "\n" + event["output"].rstrip("\n")
        if event.get("done") and event.get("status"):
            line += "\n" + ("✓ " if event.get("ok") else "✗ ") + event["status"]
        return line
    if kind == "turn_end":
        status = event.get("status")
        return "✓ 已完成" if status in ("done", "replied") else f"· {status} {event.get('summary', '')}"
    return "已停止" if kind == "interrupt" else ""


def _tail(records: list[dict], sid: str) -> str:
    """Bound scrollback on attach. Live text and tool deltas are never clipped here."""
    parts: list[str] = []
    trimmed = False
    size = lines = 0
    for item in reversed(records):
        text = clean(_record(item))
        chars, rows = (1800, 16) if item["type"] == "tool" else (8000, 70)
        if len(text) > chars:
            text = text[:chars // 2] + "\n…\n" + text[-chars // 2:]
            trimmed = True
        if text.count("\n") >= rows:
            split = text.split("\n")
            text = "\n".join([*split[:rows // 2], "…", *split[-rows // 2:]])
            trimmed = True
        size += len(text) + 1
        lines += text.count("\n") + 1
        if size > 18_000 or lines > 160:
            trimmed = True
            break
        parts.append(text + "\n")
    if trimmed:
        name = sid if re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]*", sid) else "ID"
        parts.append(f"· 部分历史已收起，完整记录可用 noic sessions export {name} 查看。\n")
    return "".join(reversed(parts))


class Screen:
    def __init__(self, write: Callable[[str], Any]):
        self.write = write
        self.streaming = False
        self._output = ""
        self._sid: str | None = None
        self._seen: list[int] = []
        self._partial: list[str] = []
        self._tool: dict | None = None

    def _catch_up(self, output: str) -> None:
        # The final file read may contain a suffix produced after the last streaming poll.
        if output.startswith(self._output):
            extra = output[len(self._output):]
        elif self._output.startswith(output):
            return
        elif "\n… " in output and self._output.startswith(output.split("\n… ", 1)[0]):
            extra = output[output.index("\n… "):]
        else:
            extra = "\n· 命令最终输出\n" + output
        if extra:
            self.write(clean(extra))
            self.streaming = not extra.endswith("\n")
            self._output = output

    def _finish_tool(self, event: dict) -> None:
        self._catch_up(event.get("output") or "")
        status = ("✓ " if event.get("ok") else "✗ ") + event.get("status", "")
        self.write(("\n" if self.streaming else "") + clean(status) + "\n")
        self.streaming = False
        self._tool, self._output = None, ""

    def show(self, event: dict) -> None:
        kind = event.get("type")
        if kind in ("text", "tool_output"):
            delta = event.get("delta", "")
            if kind == "tool_output":
                self._output += delta
            else:
                self._partial.append(delta)
            self.write(clean(delta))
            self.streaming = True
            return
        if kind in ("retry", "transport_fallback"):
            self._partial.clear()
        if self._partial and kind in ("block_end", "tool_start", "turn_end", "idle", "model_call", "interrupt"):
            self._seen.append(_identity({"type": "assistant", "text": "".join(self._partial)}))
            self._partial.clear()
        line = ""
        if kind in _VISIBLE:
            if _recorded(event):
                self._seen.append(_identity(event))
            line = _record(event)
        elif kind == "model_call":
            line = "· 思考中"
        elif kind == "tool_start":
            self._tool = event
            line = _tool_label(event)
            self._output = ""
        elif kind == "tool_end":
            if self._tool:
                self._seen.append(_identity({**self._tool, **event, "type": "tool", "done": True}))
            self._finish_tool(event)
            return
        elif kind == "queue_changed":
            pending = event["state"].get("queued", [])
            if pending:
                line = f"· 已排队：{pending[-1]}"
        elif kind in ("stopping", "retry", "compaction_start"):
            line = {"stopping": "停止中", "retry": "重试中", "compaction_start": "压缩上下文"}[kind]
        elif kind == "deleted":
            line = "会话已删除，已断开实时连接。"
        elif kind == "idle" and event.get("problem"):
            line = str(event["problem"])
        if line or (self.streaming and kind in ("block_end", "idle")):
            self.write(("\n" if self.streaming else "") + (clean(line) + "\n" if line else ""))
            self.streaming = False

    def restore(self, snapshot: dict) -> None:
        state = snapshot["state"]
        sid = state["id"]
        first = self._sid != sid
        items = [item for item in snapshot["history"] if _recorded(item)]
        active = items.pop() if items and items[-1]["type"] == "tool" and items[-1].get("running") else None
        keys = [_identity(item) for item in items]
        start = 0
        if not first:
            for saved, current in zip(self._seen, keys):
                if saved != current:
                    break
                start += 1
        changed = not first and start < len(self._seen)
        self._sid, self._seen = sid, keys
        fresh = items[start:]
        if self._tool and not (first or changed):
            label = _tool_label(self._tool)
            if active and not fresh and _tool_label(active) == label:
                self._catch_up(active.get("output") or "")
                return
            if fresh and fresh[0]["type"] == "tool" and fresh[0].get("done") and _tool_label(fresh[0]) == label:
                self._finish_tool(fresh.pop(0))

        # If an SSE replay gap straddles completion, the same prefix can now be in the journal.
        prefix = "".join(self._partial)
        incoming = snapshot.get("streamed_text", "")
        continued = False
        if prefix and not (first or changed):
            if not fresh and incoming.startswith(prefix):
                if len(incoming) > len(prefix):
                    self.show({"type": "text", "delta": incoming[len(prefix):]})
                return
            if fresh and fresh[0]["type"] == "assistant" and fresh[0]["text"].startswith(prefix):
                fresh[0] = {**fresh[0], "text": fresh[0]["text"][len(prefix):]}
                continued = True
        self._partial.clear()
        message = "\n" if self.streaming and not continued else ""
        self.streaming = False
        if first:
            message += f"\nNOIC · 实时会话 {one_line(sid)} · {one_line(state['cwd'])}\n"
        elif changed:
            message += "· 会话记录已更新\n"
        message += _tail(fresh, sid)
        if first:
            message += "共享模式 · /stop 停止任务 · /exit 仅断开终端 · 独立模式使用 --local\n"
        if first and (state.get("busy") or state.get("elsewhere")):
            message += "· 进行中\n"
        if message:
            self.write(message)
        self._tool = None
        self._output = ""
        if active:
            self.show({**active, "type": "tool_start"})
            self._catch_up(active.get("output") or "")
        if incoming:
            self.show({"type": "text", "delta": incoming})
