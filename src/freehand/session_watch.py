"""A single lightweight journal scan, with independent reloads for sessions that actually changed."""
from __future__ import annotations

import threading
import time
import weakref
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from freehand.control import Controller

WATCH_EVERY_S = 0.5
RELOAD_LIMIT = 4


class JournalWatch:
    def __init__(self) -> None:
        self.lock = threading.Lock()
        self.sessions: weakref.WeakSet[Controller] = weakref.WeakSet()
        self.loading: set[Controller] = set()
        self.running = False

    def add(self, controller: Controller) -> None:
        with self.lock:
            self.sessions.add(controller)
            if not self.running:
                self.running = True
                threading.Thread(target=self.run, name="freehand-watch", daemon=True).start()

    def run(self) -> None:
        while True:
            time.sleep(WATCH_EVERY_S)
            if not self.scan():
                return

    def scan(self) -> bool:
        # Keep strong references for this pass only. A session can be released between polls.
        with self.lock:
            sessions = [c for c in self.sessions if not c.closed and c not in self.loading]
            if not sessions and not self.loading:
                self.running = False
                return False
        for controller in sessions:
            if controller.busy or not controller.journal_changed():
                continue
            with self.lock:
                if len(self.loading) >= RELOAD_LIMIT:
                    break
                self.loading.add(controller)
            threading.Thread(target=self.reload, args=(controller,), name="freehand-reload", daemon=True).start()
        return True

    def reload(self, controller: Controller) -> None:
        try:
            controller.refresh_external()
        finally:
            with self.lock:
                self.loading.discard(controller)


watch = JournalWatch()
