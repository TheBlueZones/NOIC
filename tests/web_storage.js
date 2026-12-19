"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const tick = () => new Promise((resolve) => setImmediate(resolve));

function browser(initial = {}) {
  const requests = [], reports = [], timers = new Map(), intervals = [], events = new Map();
  let count = 0;
  class Storage {
    constructor() { this.data = new Map(); }
    get length() { return this.data.size; }
    key(n) { return [...this.data.keys()][n]; }
    getItem(key) { return this.data.get(key) ?? null; }
    setItem(key, value) {
      if (this.full) throw new Error("quota exceeded");
      this.data.set(key, String(value));
    }
    removeItem(key) { this.data.delete(key); }
  }
  const localStorage = new Storage();
  for (const [key, value] of Object.entries(initial)) localStorage.setItem(key, value);
  const context = vm.createContext({
    Storage, localStorage, console, Blob, AbortController,
    crypto: { randomUUID: () => "test-window" },
    CustomEvent: class { constructor(type, data) { this.type = type; this.detail = data.detail; } },
    setTimeout(fn, ms) { const id = ++count; timers.set(id, { fn, ms }); return id; },
    clearTimeout(id) { timers.delete(id); },
    setInterval(fn) { intervals.push(fn); },
    addEventListener(type, fn) { events.set(type, fn); },
    dispatchEvent(event) { reports.push(event.detail); },
    document: { addEventListener() {} },
    fetch(url, options) {
      return new Promise((resolve, reject) => {
        requests.push({ url, options, body: JSON.parse(options.body), resolve, reject });
        options.signal.addEventListener("abort", () => reject(Object.assign(new Error(), { name: "AbortError" })));
      });
    },
  });
  context.window = context;
  context.freehandAuthHeaders = () => ({});
  vm.runInContext(fs.readFileSync(process.argv[3], "utf8"), context);
  return { context, localStorage, requests, reports, events, timers,
    retry: () => intervals.forEach((fn) => fn()),
    flush: (...args) => context.freehandStorage.flush(...args),
    ok: (n = requests.length - 1) => requests[n].resolve({ ok: true }),
    error: () => context.freehandStorage.error,
    put(key, value) { localStorage.setItem(key, JSON.stringify(value)); },
  };
}

const cases = {
  async restart_safety() {
    for (const mode of ["online", "offline", "disk full", "refused"]) {
      const b = browser();
      const backups = [];
      b.context.freehandDesktop = { async saveUIState(changes) {
        if (mode === "disk full") throw new Error("storage unavailable");
        backups.push(JSON.parse(JSON.stringify(changes)));
      } };
      b.context.freehandStorage.patchDraft("noic.drafts", { first: "important text" });
      const restart = b.context.freehandStorage.prepareRestart();
      if (mode === "online") b.ok();
      else if (mode === "refused") {
        b.requests[0].resolve({ ok: false, status: 400, json: async () => ({ error: "too large" }) });
      } else b.requests[0].reject(new Error("offline"));
      assert.equal(await restart, ["online", "offline"].includes(mode));
      if (mode === "offline") {
        assert.equal(backups.length, 2, "confirm recovery is durable before replacing an unreachable service");
        assert.deepEqual(backups.at(-1), { "noic.drafts": { first: "important text" } });
      }
    }
  },
  async partial_drafts() {
    const b = browser();
    const { patchDraft } = b.context.freehandStorage;
    // Another window wrote before our storage event. Publish only this window's edits to the service.
    const key = "noic.draftFiles";
    b.localStorage.data.set(key, JSON.stringify({ other: ["keep"] }));
    patchDraft(key, { first: ["a"] });
    patchDraft(key, { second: ["b"] });
    assert.deepEqual(JSON.parse(b.localStorage.getItem(key)), { first: ["a"], second: ["b"], other: ["keep"] });
    const first = b.flush();
    assert.deepEqual(b.requests[0].body.changes, { [key]: { first: ["a"], second: ["b"] } });
    b.ok();
    await first;
    // A quota failure must not restore the stale browser copy over a newer, larger draft.
    b.localStorage.full = true;
    patchDraft(key, { first: null });
    patchDraft(key, { third: ["c"] });
    assert.deepEqual(JSON.parse(b.localStorage.getItem(key)), { second: ["b"], other: ["keep"], third: ["c"] });
    b.localStorage.full = false;
    patchDraft(key, { third: ["changed"] });
    assert.deepEqual(JSON.parse(b.localStorage.data.get(key)), { second: ["b"], other: ["keep"], third: ["changed"] });
    const second = b.flush();
    assert.deepEqual(b.requests[1].body.changes, { [key]: { first: null, third: ["changed"] } });
    b.ok();
    assert.equal(await second, true);
  },
  async isolated_origin() {
    // A recycled loopback port can still hold the other application's browser storage.
    const b = browser({ "freehand.drafts": '{"chat":"old"}', folded: "[]", next: "{}" });
    b.put("noic.drafts", { chat: "new" });
    const flush = b.flush();
    assert.deepEqual(b.requests[0].body.changes, { "noic.drafts": { chat: "new" } });
    assert.equal(b.localStorage.getItem("freehand.drafts"), '{"chat":"old"}');
    b.ok();
    await flush;
  },
  async unicode() {
    for (const leaving of [false, true]) {
      const b = browser();
      b.put("noic.drafts", { chat: "草".repeat(30000) });
      const done = b.flush(leaving);
      const { options } = b.requests[0];
      assert.ok(options.body.length < 50000 && new Blob([options.body]).size > 65536);
      assert.equal(options.keepalive, false, "Unicode drafts must not repeatedly fail the keepalive byte limit");
      b.ok();
      assert.equal(await done, true);
      assert.equal(b.error(), "");
    }
  },
  async keepalive_only_when_leaving() {
    for (const leaving of [false, true]) {
      const b = browser();
      b.put("noic.drafts", { chat: "draft" });
      const done = b.flush(leaving);
      assert.equal(b.requests[0].options.keepalive, leaving);
      b.ok();
      assert.equal(await done, true);
    }
  },
  async no_op() {
    const b = browser();
    b.put("noic.drafts", {});
    assert.equal(await b.flush(), true);
    assert.equal(b.requests.length, 0, "empty draft saves must not create spurious sync failures");
    b.put("noic.sideWidth", 300);
    const done = b.flush();
    b.ok();
    await done;
    b.put("noic.sideWidth", 300);
    await b.flush();
    assert.equal(b.requests.length, 1);
  },
  async serialized_events() {
    const b = browser();
    b.put("noic.drafts", { chat: "first" });
    const first = b.flush();
    b.put("noic.drafts", { chat: "latest" });
    b.events.get("online")({ type: "online" });
    b.events.get("online")({ type: "online" });
    assert.equal(b.requests.length, 1, "online events must not bypass an in-flight save");
    b.ok();
    await first;
    await tick();
    assert.equal(b.requests.length, 2);
    assert.equal(b.requests[1].body.changes["noic.drafts"].chat, "latest");
    b.ok();
    await tick();
    assert.equal(b.error(), "");
    assert.equal(b.requests.length, 2);
  },
  async leaving_supersedes() {
    for (const newestFails of [false, true]) {
      const b = browser();
      b.put("noic.drafts", { a: "first", b: "unchanged" });
      const first = b.flush();
      b.put("noic.drafts", { a: "latest", b: "unchanged" });
      const leaving = b.flush(true);
      assert.equal(b.requests.length, 2, "unloading cannot wait for an unprotected request");
      assert.deepEqual(b.requests[1].body.changes["noic.drafts"], { a: "latest", b: "unchanged" });
      assert.ok(b.requests[1].body.seq > b.requests[0].body.seq);
      if (newestFails) b.requests[1].reject(new Error("New request failed")); else b.ok(1);
      assert.equal(await leaving, !newestFails);
      if (newestFails) b.ok(0); else b.requests[0].reject(new Error("Old request failed"));
      await first;
      assert.equal(Boolean(b.error()), newestFails, "an obsolete result must not change the save warning");
      const retry = b.flush();
      if (newestFails) {
        assert.equal(b.requests.length, 3);
        assert.equal(b.requests[2].body.changes["noic.drafts"].a, "latest");
        b.ok(2);
      } else assert.equal(b.requests.length, 2, "an obsolete failure must not requeue an older draft");
      assert.equal(await retry, true);
      assert.equal(b.error(), "");
    }
  },
  async retry_latest() {
    const b = browser();
    b.put("noic.drafts", { a: "old", b: "remove me" });
    b.put("noic.lastSession", "old");
    const done = b.flush();
    b.put("noic.drafts", { a: "new", c: "new chat" });
    b.localStorage.removeItem("noic.lastSession");
    b.requests[0].reject(new Error("Failed to fetch"));
    assert.equal(await done, false);
    assert.match(b.error(), /Retrying automatically/);
    b.retry();
    assert.deepEqual(b.requests[1].body.changes, {
      "noic.drafts": { a: "new", b: null, c: "new chat" }, "noic.lastSession": null,
    });
    b.ok();
    await tick();
    assert.equal(b.error(), "");
    assert.equal(b.reports.at(-1), "", "recovery must dismiss the warning");
  },
  async timeout() {
    const b = browser();
    b.put("noic.drafts", { chat: "keep this" });
    const done = b.flush();
    const timeout = [...b.timers.values()].find((timer) => timer.ms === 15000);
    assert.ok(timeout, "a stalled service must not trap every later save behind the same request");
    timeout.fn();
    assert.equal(await done, false);
    assert.match(b.error(), /did not respond/);
    b.retry();
    assert.equal(b.requests[1].body.changes["noic.drafts"].chat, "keep this");
    b.ok();
    await tick();
    assert.equal(b.error(), "");
  },
};
cases[process.argv[2]]().then(() => console.log("ok"))
  .catch((err) => { console.error(err); process.exitCode = 1; });
