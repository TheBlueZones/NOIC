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
