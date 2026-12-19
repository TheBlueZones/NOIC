"""Withdrawing a queued follow-up must preserve messages with identical text and their images."""
from __future__ import annotations

import base64
import urllib.error

import pytest

from freehand import session
import test_server as api

client = api.client


def test_withdraw_a_deferred_message_by_id_keeps_its_identical_neighbor(client):
    session.set_trust(client.hub.cwd, True)
    sid = client.request("/api/sessions", {})[1]["id"]
    c = client.hub.controller(sid)
    c.busy = True
    first, second = b"first picture", b"second picture"
    try:
        c.send("same", [("first.png", first)], mode="queue")
        c.send("same", [("second.png", second)], mode="queue")
        queued = c.state()["queued_messages"]
        status, data = client.request(f"/api/sessions/{sid}/unqueue", {"queue_id": queued[0]["id"]})
        assert status == 200, data
        assert c.deferred == [("same", [("second.png", second)])]
        assert c.state()["queued_messages"] == [queued[1]]
        assert c.queued == ["same"]
        assert client.request(f"/api/sessions/{sid}/unqueue", {"queue_id": queued[1]["id"]})[0] == 200
        assert c.deferred == [] and c.waiting == [] and c.queued == []
    finally:
        c.busy = False


@pytest.mark.parametrize("mode", ["steer", "queue"])
def test_previews_exist_only_until_the_corresponding_message_leaves_the_queue(client, mode):
    session.set_trust(client.hub.cwd, True)
    sid = client.request("/api/sessions", {})[1]["id"]
    at = f"/api/sessions/{sid}"
    c = client.hub.controller(sid)
    c.busy = True
    try:
        previews = []
        for label in (b"first", b"second", b"replacement"):
            png = b"\x89PNG\r\n\x1a\n" + label
            data = {"name": "same.png", "data": base64.b64encode(png).decode()}
            assert client.request(at + "/message", {"mode": mode, "text": "photo", "images": [data]})[0] == 200
            item = client.request(at)[1]["state"]["queued_messages"][-1]
            preview = at + "/queued-images/" + item["images"][0]["picture"]
            headers, body = client.raw(preview)
            assert headers["Content-Type"] == "image/png" and body == png
            assert headers["Cache-Control"] == "no-store"
            assert not (c.dir / ".state" / "queue").exists()
            assert not (c.dir / "images").exists()
            if previews:
                assert client.request(at + "/unqueue", {"queue_id": item["id"]})[0] == 200
                with pytest.raises(urllib.error.HTTPError) as caught:
                    client.raw(preview)
                assert caught.value.code == 404
                assert client.raw(previews[0])[1].endswith(b"first")
            assert preview not in previews
            previews.append(preview)
        assert client.request(at + "/unqueue", {"text": "photo"})[0] == 200
        assert all(client.request(url)[0] == 404 for url in previews)
        assert c.state()["queued_messages"] == []
    finally:
        c.busy = False


@pytest.mark.parametrize("taken", [True, False])
def test_only_the_selected_steer_is_withdrawn_even_during_a_delivery(client, taken):
    session.set_trust(client.hub.cwd, True)
    sid = client.request("/api/sessions", {})[1]["id"]
    c = client.hub.controller(sid)
    at = f"/api/sessions/{sid}"
    c.busy = True
    try:
        png = b"\x89PNG\r\n\x1a\n"
        for name in ("red", "green", "blue"):
            c.send("same", [(name + ".png", png + name.encode())], mode="steer")
        first, second, third = c.state()["queued_messages"]
        if taken:
            # The worker takes the inbox before the delivery receipt reaches the controller.
            c.agent.take_pending(limit=1)
            assert client.request(at + "/unqueue", {"queue_id": first["id"]})[0] == 409
            assert c.waiting == [first, second, third]
            c.observe("delivered", {"text": "same"})
        assert client.request(at + "/unqueue", {"queue_id": second["id"]})[0] == 200
        keep = [third] if taken else [first, third]
        assert c.waiting == keep
        data = [base64.b64decode(parts[0]["image_url"].split(",", 1)[1]) for _, parts in c.agent.take_pending()]
        assert data == [c.queued_picture(e["images"][0]["picture"]) for e in keep]
        assert c.queued_picture(second["images"][0]["picture"]) is None
    finally:
        c.busy = False


def test_withdrawal_by_id_cannot_steal_matching_live_text(client):
    session.set_trust(client.hub.cwd, True)
    sid = client.request("/api/sessions", {})[1]["id"]
    c = client.hub.controller(sid)
    c.busy = True
    live = []
    c.agent._steer = live.append
    try:
        c.send("same")
        c.send("same", [("queued.png", b"\x89PNG\r\n\x1a\nlater")])
        first, second = c.waiting
        path = f"/api/sessions/{sid}/unqueue"
        assert client.request(path, {"queue_id": first["id"]})[0] == 409
        assert live == ["same"] and c.waiting == [first, second]
        assert client.request(path, {"queue_id": second["id"]})[0] == 200
        assert c.agent.take_pending() == [("same", [])]
    finally:
        c.busy = False
        c.agent._steer = None


@pytest.mark.parametrize("stop", [True, False])
def test_unsent_images_keep_their_names_and_the_visible_order_even_with_interleaved_modes(client, monkeypatch, stop):
    session.set_trust(client.hub.cwd, True)
    sid = client.request("/api/sessions", {})[1]["id"]
    c = client.hub.controller(sid)
    c.busy = True
    seen = []
    c.listeners.append(seen.append)
    png = b"\x89PNG\r\n\x1a\n"
    expected = []
    for name, mode in (("甲", "queue"), ("乙", "steer"), ("丙", "queue"), ("丁", "steer")):
        c.send(name, [(name + ".png", png + name.encode())], mode=mode)
        expected.append(name)
    if stop:
        c.agent.cancel()
        expected.insert(0, "original")
    else:
        monkeypatch.setattr(c, "turn", lambda text, images: False)
    c.work("original", [("original.png", png + b"original")])
    events = [e for e in seen if e.get("give_back") or e["type"] == "returned"]
    assert len(events) == 1
    returned = events[0]
    assert returned["give_back" if stop else "texts"] == expected
    photos = returned["returned_images" if stop else "images"]
    assert [picture["name"] for picture in photos] == [name + ".png" for name in expected]
    assert [base64.b64decode(p["data"]) for p in photos] == [png + name.encode() for name in expected]
    assert c.waiting == [] and c.agent.take_pending() == []


def test_new_followup_during_stop_cleanup_is_returned_only_once(client, monkeypatch):
    from freehand.runtime.agent import Cancelled

    session.set_trust(client.hub.cwd, True)
    sid = client.request("/api/sessions", {})[1]["id"]
    c = client.hub.controller(sid)
    seen = []
    c.listeners.append(seen.append)
    c.busy = True
    c.send("before", mode="queue")

    def cancel(*args, **kwargs):
        c._turn_tools = 1
        raise Cancelled()

    def cleanup(_):
        c.send("during", mode="steer")

    monkeypatch.setattr(c.agent, "submit", cancel)
    monkeypatch.setattr(c, "report_changes", cleanup)
    c.work("original", [])
    receipts = [e for e in seen if e.get("give_back") or e["type"] == "returned"]
    returned = [text for e in receipts for text in e.get("give_back", e.get("texts", []))]
    assert returned == ["original", "before", "during"]
    assert c.state()["queued_messages"] == []


def test_unfinished_shell_output_is_not_inserted_into_the_draft_on_stop(client):
    sid = client.request("/api/sessions", {"project": None})[1]["id"]
    c = client.hub.controller(sid)
    c.busy = True
    events = []
    c.listeners.append(events.append)
    c.agent.queue_message("command output")
    c.send("command output")
    c.send("typed later", mode="queue")
    c.agent.cancel()
    c.work("start", [])
    receipt = next(event for event in events if event["type"] == "turn_end")
    assert receipt["give_back"] == ["start", "command output", "typed later"]
    assert receipt["not_sent"].count("command output") == 2


def test_steer_that_starts_its_own_turn_still_has_its_original_file_names(client, monkeypatch):
    sid = client.request("/api/sessions", {"project": None})[1]["id"]
    c = client.hub.controller(sid)
    c.busy = True
    png = b"\x89PNG\r\n\x1a\n"
    c.send("photo", [("inbox.png", png)])
    turns = []

    def capture(text, images):
        turns.append((text, images))
        return True

    monkeypatch.setattr(c, "turn", capture)
    c.work("start", [])
    assert turns == [("start", []), ("photo", [("inbox.png", png)])]
