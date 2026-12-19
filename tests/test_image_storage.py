"""New attachments must never replace an existing saved image."""
from __future__ import annotations

from freehand import export

PNG = b"\x89PNG\r\n\x1a\n" + b"\0" * 32


def test_saving_after_an_image_was_removed_keeps_every_remaining_attachment(tmp_path):
    first = export.store_image(tmp_path, PNG + b"first")
    second = export.store_image(tmp_path, PNG + b"second")
    third = export.store_image(tmp_path, PNG + b"third")
    second.unlink()
    newest = export.store_image(tmp_path, PNG + b"newest")
    assert first.read_bytes() == PNG + b"first"
    assert third.read_bytes() == PNG + b"third"
    assert newest.read_bytes() == PNG + b"newest"
    assert newest.name == "0004.png"


def test_numbering_continues_across_image_formats(tmp_path):
    folder = tmp_path / "images"
    folder.mkdir()
    (folder / "0007.jpg").write_bytes(b"saved jpeg")
    (folder / "notes.txt").write_text("ignore me")
    image = export.store_image(tmp_path, PNG)
    assert image.name == "0008.png"
    assert (folder / "0007.jpg").read_bytes() == b"saved jpeg"


def _write_journal(folder, events):
    import json

    log = folder / "log"
    log.mkdir(exist_ok=True)
    (log / "journal.jsonl").write_text("".join(json.dumps(event) + "\n" for event in events), encoding="utf-8")


def test_rewinding_and_sending_a_new_picture_never_exports_the_removed_picture(tmp_path):
    from freehand import control

    for label in (b"original", b"withdrawn", b"current"):
        export.store_image(tmp_path, PNG + label)
    _write_journal(tmp_path, [
        {"kind": "user", "text": "first", "images": 1, "ts": 1},
        {"kind": "user", "text": "do not include", "images": 1, "ts": 2},
        {"kind": "rewind", "users": 1},
        {"kind": "user", "text": "keep this", "images": 1, "ts": 3},
    ])
    page = export.export_html(tmp_path)
    assert "0002.png" not in page and "do not include" not in page
    assert page.index("0001.png") < page.index("0003.png")
    assert [e["pictures"] for e in control.history(tmp_path)] == [["0001.png"], ["0003.png"]]


def test_coincident_timestamps_and_a_missing_file_do_not_move_photos_to_another_message(tmp_path):
    from freehand import control

    for i in range(4):
        export.store_image(tmp_path, PNG + bytes([i]))
    folder = tmp_path / "images"
    (folder / "0002.png").unlink()
    (folder / ".DS_Store").write_bytes(b"metadata")
    _write_journal(tmp_path, [
        {"kind": "user", "text": "album", "images": 2, "ts": 1},
        {"kind": "user", "text": "same timestamp", "images": 1, "ts": 1, "queued": True},
        {"kind": "user", "text": "last", "images": 1},
    ])
    assert [e["pictures"] for e in control.history(tmp_path)] == [["0001.png"], ["0003.png"], ["0004.png"]]
    page = export.export_html(tmp_path)
    assert page.index("same timestamp") < page.index("0003.png") < page.index(">last</div>") < page.index("0004.png")


def test_image_slots_are_numeric_and_unrelated_files_do_not_get_exported(tmp_path):
    folder = tmp_path / "images"
    folder.mkdir()
    for name in ["9999.jpg", "10000.png", "private.jpg", "0001.png", "0001.jpg", "0000.gif"]:
        (folder / name).write_bytes(PNG)
    assert [p.name for p in export.stored_images(tmp_path)] == ["9999.jpg", "10000.png"]


def test_a_link_to_an_unrelated_image_is_not_embedded(tmp_path):
    import pytest

    external = tmp_path / "outside.png"
    external.write_bytes(PNG)
    folder = tmp_path / "images"
    folder.mkdir()
    try:
        (folder / "0001.png").symlink_to(external)
    except OSError:
        pytest.skip("Creating a symbolic link is unavailable here")
    _write_journal(tmp_path, [{"kind": "user", "text": "photo", "images": 1}])
    assert 'class="att"' not in export.export_html(tmp_path)


def test_a_deleted_last_slot_cannot_be_reused_by_a_later_message(tmp_path):
    from freehand import control

    old = export.store_image(tmp_path, PNG + b"expired")
    first = {"kind": "user", "text": "old", "images": 1}
    _write_journal(tmp_path, [first])
    old.unlink()
    saved = export.store_image(tmp_path, PNG + b"replacement")
    _write_journal(tmp_path, [first, {"kind": "user", "text": "new", "images": 1}])
    assert saved.name == "0002.png"
    assert [e["pictures"] for e in control.history(tmp_path)] == [[], ["0002.png"]]


def test_an_orphan_before_a_message_with_explicit_images_is_not_replayed(tmp_path):
    from freehand import control

    for label in (b"old", b"not submitted", b"active", b"queued"):
        export.store_image(tmp_path, PNG + label)
    _write_journal(tmp_path, [
        {"kind": "user", "text": "old journal", "images": 1},
        {"kind": "user", "text": "modern", "images": 1, "pictures": ["0003.png"]},
        {"kind": "user", "text": "queued", "images": 1, "queued": True},
        {"kind": "user", "text": "damaged", "images": 1, "pictures": ["../0002.png"]},
    ])
    assert [e["pictures"] for e in control.history(tmp_path)] == [["0001.png"], ["0003.png"], ["0004.png"], []]
    assert "0002.png" not in export.export_html(tmp_path)
    assert export.store_image(tmp_path, PNG + b"after").name == "0006.png"


def test_saving_into_a_link_does_not_write_outside_the_session(tmp_path):
    import pytest

    outside = tmp_path / "other"
    outside.mkdir()
    try:
        (tmp_path / "images").symlink_to(outside, target_is_directory=True)
    except OSError:
        pytest.skip("symlinks unavailable")
    with pytest.raises(OSError):
        export.store_image(tmp_path, PNG)
    assert not list(outside.iterdir())


def test_an_unsaved_queued_image_and_every_later_message_can_be_returned(tmp_path, monkeypatch):
    import pytest
    from freehand import session
    from freehand.runtime.agent import Agent, image_part

    a = Agent(session.create(tmp_path, interactive=True))
    a.start()

    def broken(*_):
        raise OSError("full disk")

    def no_call():
        pytest.fail("a failed attachment write should not reach the model")

    monkeypatch.setattr(a, "store_pictures", broken)
    monkeypatch.setattr(a, "call_model", no_call)
    a.queue_message("first")
    a.queue_message("with picture", [image_part(PNG)])
    a.queue_message("after")
    with pytest.raises(OSError, match="full disk"):
        a.submit("start")
    assert a.take_pending() == [("with picture", [image_part(PNG)]), ("after", [])]
    assert [e["text"] for e in export.timeline(a.h) if e["kind"] == "user"] == ["start", "first"]
