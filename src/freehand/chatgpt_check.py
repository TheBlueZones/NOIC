"""An opt-in ChatGPT round trip. No project context, history, tools, third-party endpoints or silent retries."""
from __future__ import annotations

import json
import re
import secrets
import threading
import time
from typing import Callable, Iterable
import urllib.error
import urllib.request

from freehand.runtime import auth, providers

QUESTION = "请只回复 OK。"
TIMEOUT = 25
COOLDOWN = 5


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def open_response(request: urllib.request.Request, *, timeout: float):
    return urllib.request.build_opener(_NoRedirect()).open(request, timeout=timeout)


def _lines(response, end: float) -> Iterable[bytes]:
    # readline() can keep reading forever if bytes arrive regularly without a newline.
    remaining = 1024 * 1024
    partial = bytearray()
    while remaining:
        chunk = response.read1(min(16384, remaining))
        if time.monotonic() > end:
            raise TimeoutError
        if not chunk:
            if partial:
                yield bytes(partial)
            return
        remaining -= len(chunk)
        start = 0
        while (newline := chunk.find(b"\n", start)) >= 0:
            partial.extend(chunk[start:newline + 1])
            yield bytes(partial)
            partial.clear()
            start = newline + 1
        partial.extend(chunk[start:])
    # Artificial EOF could turn the prefix of an oversized event into a valid completed response.
    raise providers.StreamInterrupted("connection check exceeded the response limit")


def _reply(model: str, token: str) -> bool:
    body = {**providers.Responses.target(model, auth.RESOURCE), "stream": True, "input": QUESTION, "store": False}
    req = urllib.request.Request(auth.RESOURCE + "/responses", method="POST", data=json.dumps(body).encode(),
                                 headers={"Content-Type": "application/json", "User-Agent": auth.USER_AGENT})
    req.add_unredirected_header("Authorization", f"Bearer {token}")
    end = time.monotonic() + TIMEOUT
    with open_response(req, timeout=TIMEOUT) as response:
        data = providers.read_stream(_lines(response, end))
    if data.get("status") != "completed":
        return False
    answer = "".join(part["text"] for item in data.get("output", []) if item.get("type") == "message"
                     and item.get("role") == "assistant" for part in item.get("content", [])
                     if part.get("type") == "output_text" and isinstance(part.get("text"), str))
    return answer.strip().upper() == "OK"


def _failure(exc: Exception) -> str:
    # Provider exceptions can include the whole response, account information or a proxy URL.
    if isinstance(exc, auth.NeedLogin):
        return "unauthorized"
    if isinstance(exc, auth.AuthError):
        return "refresh"
    if isinstance(exc, urllib.error.HTTPError):
        exc.close()
        return {400: "model", 401: "unauthorized", 403: "forbidden", 404: "model", 408: "timeout",
                429: "limit", 504: "timeout"}.get(exc.code, "service")
    if isinstance(exc, providers.StreamFailure):
        return {"rate_limit_exceeded": "limit", "insufficient_quota": "limit", "model_not_found": "model",
                "invalid_api_key": "unauthorized"}.get(exc.code, "service")
    if isinstance(exc, providers.StreamInterrupted):
        return "unexpected"
    if isinstance(getattr(exc, "reason", exc), TimeoutError):
        return "timeout"
    return "network" if isinstance(exc, OSError) else "unknown"


class ChatGPTCheck:
    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._flight = threading.Lock()
        self._identity = None
        self._id = None
        self._recent = None
        self._until = 0.0

    def offer(self, cfg: dict) -> dict | None:
        model = cfg.get("model")
        if (cfg.get("provider") != providers.RESPONSES or cfg.get("gateway")
                or cfg.get("auth") not in ("chatgpt", "auto")
                or str(cfg.get("api_base", "")).rstrip("/") != auth.RESOURCE
                or auth.auth_base() != "https://auth.openai.com"
                or cfg.get("api_key_env") not in (None, "", providers.Responses.api_key_env)
                or not isinstance(model, str) or not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9.-]{0,126}", model)):
            return None
        store = auth.Store()
        if not store.has_login():
            return None
        account = store.load().get("active")
        if not account:
            return None
        # Keep the account ID on the server. If a different account becomes active, ask for a new confirmation.
        identity = (account, cfg.get("connection_id"), model)
        with self._lock:
            if identity != self._identity:
                self._identity = identity
                self._id = secrets.token_hex(12)
            return {"id": self._id, "model": model, "question": QUESTION}

    def run(self, confirmation: dict, current: Callable[[], dict]) -> dict:
        if not self._flight.acquire(blocking=False):
            return {"status": "busy"}
        try:
            proposal = self.offer(current())
            if not proposal:
                return {"status": "unavailable"}
            if proposal != confirmation:
                return {"status": "changed"}
            if self._recent == proposal and time.monotonic() < self._until:
                return {"status": "cooldown"}
            self._recent = proposal
            start = time.monotonic()
            try:
                # Keep the normal refresh timeout: an interrupted rotation can invalidate the previous credential.
                token = auth.Store().access_token()
                if not token or proposal != self.offer(current()):
                    return {"status": "changed"}
                ok = _reply(proposal["model"], token)
                if proposal != self.offer(current()):
                    return {"status": "changed"}
                if ok:
                    return {"status": "ok", "elapsed_ms": round(1000 * (time.monotonic() - start))}
                return {"status": "unexpected"}
            finally:
                self._until = time.monotonic() + COOLDOWN
        except Exception as exc:
            return {"status": _failure(exc)}
        finally:
            self._flight.release()
