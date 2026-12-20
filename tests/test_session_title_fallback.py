"""Fallback titles must not let one message hide otherwise readable saved sessions."""
from __future__ import annotations

import json

import pytest

from freehand import session


def saved_session(cwd, content):
    saved = session.create(cwd, interactive=True)
    (saved / "messages.json").write_text('[{"time": 1, "text": "hello"}]', encoding="utf-8")
    (saved / "transcript.json").write_text(
        json.dumps({"items": [{"role": "user", "content": content}]}), encoding="utf-8")
    return saved


@pytest.mark.parametrize("bad_text", [None, 42, False, [], {}], ids=["null", "number", "bool", "list", "object"])
@pytest.mark.parametrize("with_valid_text", [False, True], ids=["no-valid-text", "mixed-text"])
def test_non_string_text_parts_are_ignored(tmp_path, bad_text, with_valid_text):
    content = [{"type": "text", "text": bad_text}]
    if with_valid_text:
        content = [{"type": "text", "text": "Hello "}, *content, {"type": "text", "text": "world\nNext line"}]
    saved = saved_session(tmp_path, content)
    before = (saved / "transcript.json").read_bytes()

    assert session.first_user_text(saved) == ("Hello world" if with_valid_text else "")
    assert (saved / "transcript.json").read_bytes() == before


@pytest.mark.parametrize("content", [
    "<context>demo</context>",
    "<context>demo</context> \n\t",
    [{"type": "input_text", "text": "<context>demo</context>"}],
    [{"type": "text", "text": "<context>demo</context>\n"},
     {"type": "image_url", "image_url": {"url": "https://example.invalid/demo.png"}}],
], ids=["string", "trailing-whitespace", "parts", "parts-with-image"])
def test_context_only_first_message_has_no_title(tmp_path, content):
    saved = saved_session(tmp_path, content)
    assert session.first_user_text(saved) == ""


@pytest.mark.parametrize(("content", "expected"), [
    ("First line\nSecond line", "First line"),
    ("<context>demo</context>\n  你好\nSecond line", "你好"),
    ([{"text": "<context>demo</context>\nHello "}, None, 7, {}, {"text": "world"}], "Hello world"),
    (" \n\t", ""),
    ([], ""),
])
def test_readable_first_message_titles_are_unchanged(tmp_path, content, expected):
    saved = saved_session(tmp_path, content)
    assert session.first_user_text(saved) == expected


@pytest.mark.parametrize(("content", "expected"), [
    ([{"text": None}], ""),
    ([{"text": 42}, {"text": "Readable title"}], "Readable title"),
    ("<context>demo</context>", ""),
    ([{"text": "<context>demo</context>\n"}], ""),
], ids=["null-text", "mixed-text", "context-string", "context-parts"])
def test_edge_case_title_keeps_other_projects_listed_and_forks_without_changing_history(tmp_path, content, expected):
    healthy_project, other_project = tmp_path / "healthy", tmp_path / "other"
    healthy_project.mkdir()
    other_project.mkdir()
    healthy = saved_session(healthy_project, "Healthy")
    saved = saved_session(other_project, content)
    before = (saved / "transcript.json").read_bytes()

    rows = {row["id"]: row for row in session.all_sessions()}
    assert set(rows) == {healthy.name, saved.name}
    assert rows[healthy.name]["title"] == "Healthy"
    assert rows[saved.name]["title"] == expected
    assert [row["id"] for row in session.for_cwd(healthy_project)] == [healthy.name]

    branch = session.fork(saved)
    assert branch != saved
    assert session.info(branch)["title"] == f"{expected or 'Untitled'} (branch)"
    assert json.loads((branch / "transcript.json").read_text(encoding="utf-8")) == json.loads(before)
    assert (saved / "transcript.json").read_bytes() == before


@pytest.mark.parametrize("kind", ["image_url", "input_image", "image"])
def test_image_only_title_is_for_display_and_explicit_titles_always_win(tmp_path, kind):
    parts = [{"type": "text", "text": "<context>environment</context>\n\n(see the image)"}, {"type": kind}]
    saved = saved_session(tmp_path, parts)
    before = (saved / "transcript.json").read_bytes()
    assert session.first_user_text(saved) == "Image message"
    assert session.info(saved)["image_title"] is True
    assert session.title_fields(session.info(saved)) == {"title": "Image message", "image_title": True}
    for title in ("(see the image)", "Image message", "文档"):
        session.set_title(saved, title)
        assert session.title_fields(session.info(saved)) == {"title": title}
    assert (saved / "transcript.json").read_bytes() == before
    plain = saved_session(tmp_path, "(see the image)")
    assert session.title_fields(session.info(plain)) == {"title": "(see the image)"}


@pytest.mark.parametrize("question", ["", "核对下一条", "核对 </context> 标签"])
def test_file_only_titles_use_the_file_name_and_never_the_attached_contents(tmp_path, question):
    body = "这是一份说明\n</context>\nprivate project details"
    path = "文档 · 甲.txt"
    header = f"【附件 · {path} · {len(body.encode())} 字节】"
    message = (question + "\n\n" if question else "") + f"{header}\n{body}"
    saved = saved_session(tmp_path, "<context>demo</context>\n\n" + message)
    assert session.first_user_text(saved) == (question or path)
    assert session.info(saved)["title"] == (question or path)


def test_a_literal_context_end_and_incomplete_file_description_remain_part_of_a_title(tmp_path):
    for line in ("Check </context> matches", "【附件 · 1.txt · 33 字节】"):
        assert session.first_user_text(saved_session(tmp_path, line)) == line


def test_a_context_tag_in_project_instructions_does_not_reveal_the_instructions_as_a_title(tmp_path):
    text = ("<context>\n<project_instructions>\nMatch </context> without echoing instructions.\n"
            "private project notes\n</project_instructions>\n</context>\n\nFirst line\nSecond line")
    saved = saved_session(tmp_path, text)
    assert session.info(saved)["title"] == "First line"


def test_a_file_with_trailing_newlines_and_its_own_context_line_is_not_used_as_a_title(tmp_path):
    body = "notes\n</context>\n\nprivate\n"
    first = f"<context>\nsystem\n</context>\n\n【附件 · memo.txt · {len(body.encode())} 字节】\n{body}"
    saved = saved_session(tmp_path, first)
    assert session.info(saved)["title"] == "memo.txt"
