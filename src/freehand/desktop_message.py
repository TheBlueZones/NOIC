"""Display-only decoding of existing NOIC desktop messages. Never changes the saved or submitted text."""
from __future__ import annotations

import re

# Match the exact two optional suffixes emitted by the native composer. A partial match is user content.
_GUIDE = (
    "\n\n请根据任务自行选择最能说明问题的图。仅在需要画图时，输出完整的 ```plantuml 或 ```d2 代码块，"
    "由 NOIC 本地渲染，不使用外部资源。可按过程、职责、调用先后、状态、数据关系、层级或工期选用"
    "流程/泳道、时序、状态、ER、思维导图或甘特图（PlantUML，带对应的 @start 和 @end 标记）；"
    "架构或依赖也可用 D2。无需图时直接回答。"
)
_RESTATE = "\n\n请先用一两句话简要复述我的需求，再开始执行，包括调用工具。"
_HEADER = re.compile(r"^【附件 · ([^\r\n]+) · ([0-9]{1,12}) 字节】\n".encode(), re.MULTILINE)


def visible(text: str) -> str:
    return text.removesuffix(_GUIDE).removesuffix(_RESTATE)


def _documents(data: bytes, start: int) -> list[tuple[str, str]]:
    result = []
    pos = start
    while len(result) < 16:
        header = _HEADER.match(data, pos)
        if not header:
            break
        end = header.end() + int(header[2])
        if end > len(data) or (end != len(data) and not data.startswith(b"\n\n", end)):
            break
        result.append((header[1].decode(), data[header.end():end].decode()))
        if end == len(data):
            return result
        pos = end + 2
    return []


def split(text: str, zh: bool) -> tuple[str, list[tuple[str, str]]]:
    """Keep files and desktop instructions readable without mixing them into the question."""
    question = visible(text)
    suffix = text[len(question):]
    extra: list[tuple[str, str]] = []
    if "【附件 · " in question:
        # Native length fields count UTF-8 bytes. A complete run must end at the end of the message.
        data = question.encode()
        for candidate in _HEADER.finditer(data):
            pos = candidate.start()
            if pos and data[pos - 2:pos] != b"\n\n":
                continue
            if documents := _documents(data, pos):
                question = data[:max(0, pos - 2)].decode()
                extra.extend(documents)
                break
    if suffix:
        extra.append(("桌面端附加说明" if zh else "Desktop instructions", suffix[2:]))
    return question, extra
