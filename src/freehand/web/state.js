// Mirror browser preferences to the authenticated local service. A new HTTP port is not a new person.
(() => {
  const nativeGet = Storage.prototype.getItem, nativeSet = Storage.prototype.setItem;
  const nativeRemove = Storage.prototype.removeItem;
  const known = (key) => key.startsWith("noic.");
  const memoryOnly = new Set();
  const dictionary = new Set(["noic.drafts", "noic.draftImages", "noic.draftFiles", "noic.seen"]);
  const saved = window.freehandSavedState || {};
  const values = { ...saved };
  let pending = {}, timer = 0, flight = null, sending = null, lastError = "", seq = 0;
  let refused = false;
  const seenUndo = new Map();
  const client = crypto.randomUUID();
  const report = () => window.dispatchEvent(new CustomEvent("freehand-storage", { detail: lastError }));
  const enqueue = (key, value, old) => {
    if (!known(key) || old === value) return;
    if (dictionary.has(key)) {
      try {
        const before = JSON.parse(old || "{}"), after = JSON.parse(value || "{}");
        const delta = pending[key] || {};
        for (const name of new Set([...Object.keys(before), ...Object.keys(after)])) {
          if (JSON.stringify(before[name]) === JSON.stringify(after[name])) continue;
          delta[name] = after[name] ?? null;
          if (key === "noic.seen") {
            if (Number.isFinite(before[name]) && Number.isFinite(after[name]) && before[name] > after[name]) {
              seenUndo.set(name, before[name]);
            } else seenUndo.delete(name);
          }
        }
        if (!Object.keys(delta).length) return;
        pending[key] = delta;
      } catch { pending[key] = value; }
    } else pending[key] = value;
    queue(key);
  };
  const queue = (key) => {
    window.freehandDesktop?.saveUIState?.({ [key]: pending[key] }).catch(() => {
      lastError = "Desktop recovery backup could not be saved. Check disk space."; report();
    });
    clearTimeout(timer);
    timer = setTimeout(() => flush(), 150);
  };
  function cache(key, value) {
    try {
      nativeSet.call(localStorage, key, value);
      memoryOnly.delete(key);
    } catch { memoryOnly.add(key); }                // Large attachments still live on the local service.
  }
  // Save only edited conversations. A different tab can have changed the native map before its storage
  // event reaches this one. Reading the latest map also keeps both drafts local during a service restart.
  function patchDraft(key, changes) {
    if (!dictionary.has(key) || key === "noic.seen" || !Object.keys(changes).length) return;
    let raw = values[key];
    if (!memoryOnly.has(key)) {
      try { raw = nativeGet.call(localStorage, key) ?? raw; } catch { /* private browsing */ }
    }
    const stored = Object.create(null);
    try {
      const data = JSON.parse(raw || "{}");
      if (data && typeof data === "object" && !Array.isArray(data)) Object.assign(stored, data);
    } catch { /* replace a broken entry with the edits we still have */ }
    for (const [name, value] of Object.entries(changes)) {
      if (value == null) delete stored[name]; else stored[name] = value;
    }
    values[key] = JSON.stringify(stored);
    pending[key] = { ...(typeof pending[key] === "object" && pending[key]), ...changes };
    queue(key);
    cache(key, values[key]);
  }
  const merge = (older, newer) => {
    const result = { ...older };
    for (const [key, value] of Object.entries(newer)) {
      result[key] = dictionary.has(key) && value && typeof value === "object" && result[key]
        ? { ...result[key], ...value } : value;
    }
    return result;
  };
  async function flush(leaving = false) {
    clearTimeout(timer);
    if (flight && leaving !== true) { const ok = await flight; return ok ? flush() : false; }
    // Unloading cannot wait for an older request. Its higher revision covers that request too, in case it dies.
    if (flight && leaving === true) pending = merge(sending, pending);
    if (!Object.keys(pending).length) return !lastError;
    const changes = pending;
    sending = changes;
    pending = {};
    const sent = ++seq;
    const request = (async () => {
      const abort = new AbortController();
      const timeout = setTimeout(() => abort.abort(), 15000);
      try {
        const previous = [...seenUndo].filter(([id]) => Object.hasOwn(changes["noic.seen"] || {}, id));
        const body = JSON.stringify({ changes, client, seq: sent,
          seen_before: previous.length ? Object.fromEntries(previous) : undefined });
        const response = await fetch("/api/workbench/state", { method: "POST",
          headers: { "Content-Type": "application/json", ...window.freehandAuthHeaders() }, body,
          signal: abort.signal,
          // keepalive has a shared byte quota, not a JavaScript character limit (notably for Chinese drafts).
          keepalive: leaving === true && new Blob([body]).size < 50000 });
        if (!response.ok) {
          const details = await response.json().catch(() => ({}));
          const error = new Error(details.error || "Draft storage unavailable");
          error.refused = response.status >= 400 && response.status < 500;
          throw error;
        }
        await window.freehandDesktop?.ackUIState?.(changes);
        if (sent === seq) {
          lastError = ""; refused = false;
          for (const [id] of previous) if (!Object.hasOwn(pending["noic.seen"] || {}, id)) seenUndo.delete(id);
        }
      } catch (error) {
        // A pagehide save supersedes the older one; its late failure must not resurrect stale drafts or warnings.
        if (sent === seq) {
          pending = merge(changes, pending);
          refused ||= Boolean(error.refused);
          const why = error.name === "AbortError" ? "the local service did not respond" : error.message;
          lastError = "Changes have not synced to the local service: " + why
            + ". Retrying automatically; keep this window open or export your draft.";
        }
      } finally { clearTimeout(timeout); }
      if (sent === seq) report();
      return !lastError;
    })();
    flight = request;
    await request;
    if (flight === request) { flight = null; sending = null; }
    return !lastError;
  }
  // Restarting an unreachable service can still be safe: Electron replays its recovery file before loading
  // the new page. A rejected payload, on the other hand, would be quarantined rather than restored.
  async function prepareRestart() {
    if (await flush()) return true;
    const backup = window.freehandDesktop?.saveUIState;
    if (refused || !backup || !Object.keys(pending).length) return false;
    try { await backup(pending); return true; } catch { return false; }
  }
  try {
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      if (known(key) && !(key in saved)) {
        values[key] = nativeGet.call(localStorage, key);
        enqueue(key, values[key], null);
      }
    }
    for (const [key, value] of Object.entries(saved)) {
      cache(key, value);
    }
  } catch { /* memory + the server also work when browser storage is disabled */ }
  Storage.prototype.getItem = function(key) {
    if (this === localStorage && known(String(key)) && key in values) return values[key];
    return nativeGet.call(this, key);
  };
  // A storage event is asynchronous. If two windows review different sessions in one turn, patch the
  // latest native map instead of overwriting the other window's change with this window's older copy.
  function mergeSeen(before, after, shared) {
    if (!shared || shared === before) return [before, after];
    try {
      const previous = JSON.parse(before || "{}"), proposed = JSON.parse(after), latest = JSON.parse(shared);
      if (!latest || typeof latest !== "object" || Array.isArray(latest)) return [before, after];
      for (const [id, at] of Object.entries(latest)) {
        // A deliberate undo may lower the marker, but only from the version we actually saw.
        if (Number.isFinite(at) && at >= 0 && at <= Number.MAX_SAFE_INTEGER
            && (proposed[id] === previous[id] || (previous[id] !== at && !(proposed[id] > at)))) {
          proposed[id] = at;
        }
      }
      return [shared, JSON.stringify(proposed)];
    } catch { return [before, after]; }
  }
  Storage.prototype.setItem = function(key, value) {
    key = String(key); value = String(value);
    if (this === localStorage && known(key)) {
      let old = values[key] ?? nativeGet.call(this, key);
      if (key === "noic.seen") [old, value] = mergeSeen(old, value, nativeGet.call(this, key));
      values[key] = value;
      enqueue(key, value, old);
      cache(key, value);
    } else nativeSet.call(this, key, value);
  };
  Storage.prototype.removeItem = function(key) {
    if (this === localStorage && known(key)) {
      enqueue(key, null, values[key]);
      delete values[key];
      memoryOnly.delete(key);
    }
    nativeRemove.call(this, key);
  };
  addEventListener("storage", (event) => {
    if (known(event.key || "")) {
      if (memoryOnly.has(event.key)) return;
      const value = dictionary.has(event.key) ? nativeGet.call(localStorage, event.key) : event.newValue;
      if (value === null) delete values[event.key]; else values[event.key] = value;
    }
  });
  addEventListener("pagehide", () => { window.saveDrafts?.(); flush(true); });
  document.addEventListener("visibilitychange", () => { if (document.hidden) flush(); });
  addEventListener("online", () => flush());
  setInterval(() => { if (lastError) flush(); }, 5000);
  window.freehandStorage = { flush, patchDraft, prepareRestart, get error() { return lastError; } };
})();
