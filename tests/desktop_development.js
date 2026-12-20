"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const vm = require("node:vm");
const { install } = require("../desktop/development");
const root = fs.mkdtempSync(path.join(os.tmpdir(), "freehand-ui-source-"));

async function check() {
  fs.writeFileSync(path.join(root, "index.html"), "current page");
  fs.writeFileSync(path.join(root, "app.js"), "current script");
  fs.writeFileSync(path.join(root, "private.json"), "not a UI asset");
  fs.writeFileSync(path.join(root, "splash.js"), "new script");
  let handler, registrations = 0, forwarded, upstream;
  const session = {
    protocol: { handle(scheme, fn) { assert.equal(scheme, "http"); handler = fn; registrations++; } },
    async fetch(request, options) {
      assert.equal(options.bypassCustomProtocolHandlers, true);
      forwarded = request;
      return upstream;
    },
  };
  const origin = "http://127.0.0.1:8123";
  const request = (route, options) => new Request(origin + route, options);
  const old = () => new Response("old UI", { headers: { "content-length": "6", etag: "old",
    "content-security-policy": "default-src 'self'", "x-content-type-options": "nosniff" } });
  install(session, root, () => origin);
  install(session, root, () => origin);
  assert.equal(registrations, 1);
  upstream = old();
  const page = await handler(request("/"));
  assert.equal(await page.text(), "current page");
  assert.equal(page.headers.get("content-security-policy"), "default-src 'self'");
  assert.equal(page.headers.get("cache-control"), "no-store");
  assert.equal(page.headers.get("content-type"), "text/html; charset=utf-8");
  assert.equal(page.headers.get("content-length"), null);
  assert.equal(page.headers.get("etag"), null);
  upstream = new Response('<!doctype html>\n<html lang="en" data-theme="dark">\nold page');
  fs.writeFileSync(path.join(root, "index.html"), '<!doctype html>\n<html lang="en">\ncurrent page');
  assert.equal(await (await handler(request("/"))).text(),
    '<!doctype html>\n<html data-theme="dark" lang="en">\ncurrent page', "the chosen theme is kept");
  fs.writeFileSync(path.join(root, "app.js"), "edited after launch");
  upstream = old();
  assert.equal(await (await handler(request("/app.js"))).text(), "edited after launch");

  for (const status of [303, 401, 403, 404, 503]) {
    upstream = new Response("service response", { status, headers: { location: "/" } });
    assert.equal(await handler(request("/")), upstream, `keep service status ${status}`);
  }
  // a file added to the UI after the service started: the old service does not know it
  upstream = new Response("not found", { status: 404, headers: { "content-type": "text/plain" } });
  const added = await handler(request("/splash.js"));
  assert.equal(added.status, 200);
  assert.equal(await added.text(), "new script");
  assert.equal(added.headers.get("content-type"), "text/javascript; charset=utf-8");
  upstream = new Response("not found", { status: 404 });
  assert.equal(await handler(request("/missing.js")), upstream);
  upstream = new Response("sign in", { status: 403 });
  assert.equal(await handler(request("/splash.js")), upstream, "a refused sign-in is never bypassed");
  upstream = old();
  const signedIn = await handler(request("/?token=test-only"));
  assert.equal(signedIn.status, 200);
  assert.match(await signedIn.text(), /current page/);      // auth.js reads the token from the address
  upstream = old();
  assert.equal(await handler(request("/private.json")), upstream);
  assert.equal(await handler(new Request("http://localhost:9000/app.js")), upstream);
  const post = request("/api/workbench/state", { method: "POST", body: '{"changes":{}}' });
  assert.equal(await handler(post), upstream);
  assert.equal(forwarded, post);
  assert.equal(await forwarded.text(), '{"changes":{}}');
  const stream = new ReadableStream({ start(controller) { controller.enqueue(new TextEncoder().encode("data: hi\n"));
    controller.close(); } });
  upstream = new Response(stream, { headers: { "content-type": "text/event-stream" } });
  assert.equal(await handler(request("/api/sessions/test/events")), upstream);
  assert.equal(await upstream.text(), "data: hi\n");

  const main = fs.readFileSync(path.join(__dirname, "..", "desktop", "main.js"), "utf8");
  const accessible = new Set(["/repo/.venv/bin/noic", "/resources/noic/noic", "/installed/noic", "/chosen/noic"]);
  let savedState = {};
  const context = vm.createContext({ __dirname: "/repo/desktop", path, os, app: { isPackaged: false },
    process: { env: { PATH: "/installed" }, platform: "darwin", resourcesPath: "/resources" },
    fs: { constants: { X_OK: 1 }, accessSync(file) { if (!accessible.has(file)) throw new Error("missing"); } },
    readState: () => savedState,
  });
  vm.runInContext(main.slice(main.indexOf("function findNoic()"), main.indexOf("const statePath =")), context);
  const cli = () => vm.runInContext("findNoic()", context);
  assert.equal(cli(), "/repo/.venv/bin/noic");
  savedState = { cli: "/chosen/noic" };
  assert.equal(cli(), "/chosen/noic");
  context.app.isPackaged = true;
  assert.equal(cli(), "/chosen/noic");
  context.process.env.NOIC_BIN = "/explicit/noic";
  assert.equal(cli(), "/explicit/noic");
  delete context.process.env.NOIC_BIN;
  savedState = { cli: "/moved/noic" };
  assert.equal(cli(), "/resources/noic/noic");
  savedState = {};
  context.app.isPackaged = false;
  accessible.delete("/repo/.venv/bin/noic");
  accessible.delete("/resources/noic/noic");
  assert.equal(cli(), "/installed/noic");

  accessible.delete("/installed/noic");
  accessible.add("/installed/freehand");
  context.process.env.FREEHAND_BIN = "/installed/freehand";
  assert.equal(cli(), null);  // The upstream executable is not a fallback, even on PATH.

  let setShortcuts, remembered;
  const shortcuts = vm.createContext({ trusted: () => true, buildMenu() {},
    remember(value) { remembered = value; }, ipcMain: { handle(name, handler) {
      assert.equal(name, "set-shortcuts"); setShortcuts = handler;
    } },
  });
  vm.runInContext(main.slice(main.indexOf('ipcMain.handle("set-shortcuts"')), shortcuts);
  setShortcuts({}, { new: "Mod+N", panel: "Mod+Alt+B" });
  assert.equal(remembered.shortcuts.panel, "Mod+Alt+B");
  assert.throws(() => setShortcuts({}, { panel: "Mod+Q" }), /conflicting/);

  // Verify profileDir, statePath, recoveryPath, remember() permissions, NOIC_HOME override, and SMOKE isolation.
  const runMainPaths = (env, homeDir) => {
    let userDataPath = null;
    const ctx = vm.createContext({
      __dirname: path.join(__dirname, "..", "desktop"), URL, AbortSignal,
      process: { env, platform: "darwin", pid: process.pid },
      setTimeout() { return 1; }, clearTimeout() {}, setInterval() {},
      require(name) {
        if (name === "electron") return {
          app: {
            isPackaged: true, getPath: () => "/unused-userdata",
            setPath(key, val) { if (key === "userData") userDataPath = val; },
            requestSingleInstanceLock: () => false, quit() {},
          },
          BrowserWindow: class {}, ipcMain: { on() {}, handle() {} },
        };
        if (name === "node:os") return { ...os, homedir: () => homeDir };
        if (name === "node:fs" || name === "node:path") return require(name);
        if (name === "node:child_process") return { spawn() { throw new Error("unexpected spawn"); } };
        if (name === "./recovery") return require(path.join(__dirname, "..", "desktop", "recovery.js"));
        if (name === "./notice") return { createNotices: () => ({ close() {} }) };
        throw new Error(`Unexpected dependency: ${name}`);
      },
    });
    vm.runInContext(main, ctx, { timeout: 1000 });
    return {
      userDataPath,
      profileDir: () => vm.runInContext("profileDir()", ctx),
      options: () => vm.runInContext("serviceOptions()", ctx),
      checkImage: vm.runInContext("hasContent", ctx),
      statePath: () => vm.runInContext("statePath()", ctx),
      recoveryPath: () => vm.runInContext("recoveryPath()", ctx),
      remember: (changes) => vm.runInContext(`remember(${JSON.stringify(changes)})`, ctx),
      readState: () => vm.runInContext("readState()", ctx),
    };
  };
  const fakeHome = path.join(root, "fake-home");
  fs.mkdirSync(fakeHome);
  const def = runMainPaths({}, fakeHome);
  assert.equal(def.profileDir(), path.join(fakeHome, ".noic"));
  assert.equal(def.statePath(), path.join(fakeHome, ".noic", "desktop-state.json"));
  assert.equal(def.recoveryPath(), path.join(fakeHome, ".noic", "draft-recovery.json"));
  def.remember({ folder: fakeHome });
  assert.equal(fs.statSync(path.join(fakeHome, ".noic")).mode & 0o777, 0o700);
  assert.equal(fs.statSync(def.statePath()).mode & 0o777, 0o600);
  assert.equal(def.readState().folder, fakeHome);

  const custom = runMainPaths({ NOIC_HOME: `  ~/custom-profile  ` }, fakeHome);
  assert.equal(custom.profileDir(), path.join(fakeHome, "custom-profile"));
  assert.equal(custom.statePath(), path.join(fakeHome, "custom-profile", "desktop-state.json"));
  assert.equal(custom.recoveryPath(), path.join(fakeHome, "custom-profile", "draft-recovery.json"));

  const smoke = runMainPaths({ NOIC_DESKTOP_SMOKE: "1", NOIC_HOME: path.join(fakeHome, "real-noic") }, fakeHome);
  try {
    assert.ok(smoke.userDataPath && smoke.userDataPath.startsWith(path.join(os.tmpdir(), "noic-smoke-")));
    assert.equal(smoke.profileDir(), smoke.userDataPath);
    const launch = smoke.options();
    assert.equal(launch.env.NOIC_HOME, path.join(smoke.userDataPath, "data"));
    assert.equal(launch.env.HOME, smoke.userDataPath);
    assert.equal(launch.cwd, smoke.userDataPath);
    assert.equal(def.options().env, undefined);
    assert.equal(smoke.checkImage({ isEmpty: () => true }), false);
    const pixels = Buffer.alloc(80, 17);
    const shot = { isEmpty: () => false, toBitmap: () => pixels };
    assert.equal(smoke.checkImage(shot), false, "a splash background alone is not a screenshot");
    pixels[41] = 200;
    assert.equal(smoke.checkImage(shot), false, "a stale frame with only a centered logo is not a screenshot");
    pixels[73] = 200;
    assert.equal(smoke.checkImage(shot), true);
    const area = [0, 0, .4, .25];
    for (const scale of [1, 2]) {
      const frame = Buffer.alloc(5 * 4 * scale * scale * 4, 17);
      const page = { ...shot, toBitmap: () => frame, getSize: () => ({ width: 5, height: 4 }) };
      frame[frame.length - 3] = 210;
      assert.equal(smoke.checkImage(page, area), false, "controls behind a moving logo are not a settled frame");
      frame[5] = 210;
      assert.equal(smoke.checkImage(page, area), true, "the sidebar logo and composer have both painted");
    }
    assert.equal(smoke.statePath(), path.join(smoke.userDataPath, "desktop-state.json"));
    assert.equal(smoke.recoveryPath(), path.join(smoke.userDataPath, "draft-recovery.json"));
    smoke.remember({ session: "#smoke" });
    assert.equal(fs.existsSync(path.join(fakeHome, "real-noic")), false);
  } finally {
    if (smoke.userDataPath) fs.rmSync(smoke.userDataPath, { recursive: true, force: true });
  }
}

check().then(() => console.log("ok")).catch((error) => { console.error(error); process.exitCode = 1; })
  .finally(() => fs.rmSync(root, { recursive: true, force: true }));
