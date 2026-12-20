// NOIC's desktop app: a window around `noic web`.
//
// The shell has no agent logic. It asks the bundled (or development) CLI for the browser interface's server running
// in the background (`noic web --background`, which starts one when there is none), and shows its page. The
// server outlives the app: quitting it, or closing its window, leaves running turns running, and opening it again
// shows them. The server ends by itself once idle. Sessions, settings and credentials are the terminal's, in
// ~/.noic.
const { app, BrowserWindow, Menu, dialog, ipcMain, shell, nativeImage, nativeTheme, screen } = require("electron");
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const ICON = path.join(__dirname, "build", "icon.png");
// macOS draws an icon as it is given, so the Dock's has the margin every Mac icon has; the full one would look large
const DOCK_ICON = path.join(__dirname, "build", "icon-mac.png");
const SMOKE = process.env.NOIC_DESKTOP_SMOKE === "1";   // load the page, report, quit: for checking a build
const recovery = require("./recovery");
const { createNotices } = require("./notice");
const INSTALL = "sh install.sh (from the NOIC checkout)";
let win = null;
let unseenTurns = 0;
let serviceBin = null, restarting = null, serviceStale = false;
let address = null;                                   // the page's address, token included
let allowedOrigin = null;                             // updated whenever keepServer starts a server on a new port
let smokeDir = null;                                  // isolated profile and userData directory for SMOKE runs

// An app started from the Finder or a launcher does not get the shell's PATH, so the usual install locations are
// looked at too. NOIC_BIN names the command outright.
function findNoic() {
  if (process.env.NOIC_BIN) return process.env.NOIC_BIN;
  // An explicitly chosen recovery executable overrides the default checkout or bundled CLI.
  const chosen = readState().cli;
  if (chosen) { try { fs.accessSync(chosen, fs.constants.X_OK); return chosen; } catch { /* moved */ } }
  if (!app.isPackaged) {
    const local = path.join(__dirname, "..", ".venv", process.platform === "win32" ? "Scripts" : "bin",
      process.platform === "win32" ? "noic.exe" : "noic");
    try { fs.accessSync(local, fs.constants.X_OK); return local; } catch { /* use the installed CLI */ }
  }
  const bundled = path.join(process.resourcesPath || __dirname, "noic", "noic");
  try { fs.accessSync(bundled, fs.constants.X_OK); return bundled; } catch { /* development checkout */ }
  const dirs = [...(process.env.PATH || "").split(path.delimiter), path.join(os.homedir(), ".local", "bin"),
                "/opt/homebrew/bin", "/usr/local/bin"];
  for (const dir of dirs) {
    const candidate = path.join(dir, "noic");
    try {
      fs.accessSync(candidate, fs.constants.X_OK);
      return candidate;
    } catch {
      // not here
    }
  }
  return null;
}

const statePath = () => path.join(profileDir(), "desktop-state.json");

function profileDir() {
  if (smokeDir) return smokeDir;
  const custom = (process.env.NOIC_HOME || "").trim();
  if (!custom) return path.join(os.homedir(), ".noic");
  if (custom === "~") return os.homedir();
  if (custom.startsWith("~/")) return path.join(os.homedir(), custom.slice(2));
  return custom;
}

// What the app keeps between starts: the folder last worked in, and where the window was.
function readState() {
  try {
    const state = JSON.parse(fs.readFileSync(statePath(), "utf8"));
    return state && typeof state === "object" ? state : {};
  } catch {
    return {};                                        // first start
  }
}

function remember(changes) {
  try {
    const file = statePath();
    fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
    const tmp = `${file}.${process.pid}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify({ ...readState(), ...changes }) + "\n", { mode: 0o600 });
    fs.renameSync(tmp, file);
  } catch {
    // not worth stopping for
  }
}

const isFolder = (folder) => {
  try {
    return typeof folder === "string" && fs.statSync(folder).isDirectory();
  } catch {
    return false;
  }
};
const selectedFolder = () => {
  const { folder } = readState();
  return isFolder(folder) ? folder : null;
};
const lastFolder = () => selectedFolder() || os.homedir();
const rememberFolder = (folder) => { if (folder === null || isFolder(folder)) remember({ folder }); };

function serviceOptions() {
  const stdio = ["ignore", "pipe", "pipe"];
  if (!smokeDir) return { cwd: lastFolder(), stdio };
  // A screenshot must never borrow a live service, the user's conversations, or provider credentials.
  const env = { HOME: smokeDir, USERPROFILE: smokeDir, NOIC_HOME: path.join(smokeDir, "data") };
  for (const key of ["PATH", "LANG", "LC_ALL", "TMPDIR", "SystemRoot"]) {
    if (process.env[key]) env[key] = process.env[key];
  }
  return { cwd: smokeDir, stdio, env };
}

// Resolves to the page's address and whether a busy older build is still serving it.
function startServer(bin) {
  return new Promise((resolve, reject) => {
    let out = "", err = "";
    const run = spawn(bin, ["web", "--background"], serviceOptions());
    const timer = setTimeout(() => { run.kill();
      reject(new Error("Local service startup timed out (45 seconds).")); }, 45000);
    run.on("error", (error) => { clearTimeout(timer); reject(error); });
    run.stdout.on("data", (chunk) => { out += chunk; });
    run.stderr.on("data", (chunk) => { err = (err + chunk).slice(-4000); });
    run.on("exit", (code) => {
      clearTimeout(timer);
      try {
        const server = JSON.parse(out.split("\n")[0]);
        if (smokeDir && server.reused !== false) throw new Error("Expected a new test service.");
        const url = new URL(server.url);
        if (url.protocol !== "http:" || url.hostname !== "127.0.0.1" || !url.searchParams.get("token"))
          throw new Error("The CLI returned an invalid local service address.");
        resolve({ url: url.href, stale: server.stale === true });
      } catch {
        reject(new Error(err.trim() || `noic web --background exited with status ${code}`));
      }
    });
  });
}

// While the app is open it keeps the server alive and recovers it if it stops answering. A busy older build is
// replaced once idle; ensure() checks again before stopping it, since another window may have started a task.
function keepServer(bin) {
  let misses = 0, checking = false;
  setInterval(async () => {
    if (!address || !win || restarting || checking) return;
    checking = true;
    try {
      let replace = false;
      const url = new URL(address);
      try {
        const reply = await fetch(`${url.origin}/api/ping`,
          { headers: { Authorization: `Bearer ${url.searchParams.get("token")}` }, signal: AbortSignal.timeout(5000) });
        misses = reply.ok ? 0 : misses + 1;
        if (reply.ok && serviceStale) replace = (await reply.json()).busy === false;
      } catch {
        misses += 1;
      }
      if (replace || misses >= 2) {
        misses = 0;
        try {
          await restartService(false, bin);
        } catch {
          // tried again in a minute
        }
      }
    } finally { checking = false; }
  }, 60_000);
}

function showServiceUpdate() {
  if (!win || !serviceStale) return;
  win.webContents.executeJavaScript("notice(document.documentElement.lang === 'zh-CN' ? " +
    "'应用已更新，本地服务将在当前任务结束后自动切换到新版。' : " +
    "'The app was updated. The local service will switch to the new version when running tasks finish.');")
    .catch(() => {});
}

// Asks the page to do something its own keys also do: "new", "settings", "find" (sessions), "findtext", "findnext",
// "findprev" (the conversation), "sidebar", or "folder" with a path.
const tell = (name, value) => { if (win) win.webContents.send("command", name, value); };

async function pickFolder() {
  const picked = await dialog.showOpenDialog(win, { properties: ["openDirectory", "createDirectory"] });
  if (picked.canceled || !picked.filePaths.length) return null;
  rememberFolder(picked.filePaths[0]);
  return picked.filePaths[0];
}

function buildMenu() {
  const mac = process.platform === "darwin";
  const shortcuts = readState().shortcuts || {};
  const accelerator = (name, fallback) => (shortcuts[name] || fallback).replace("Mod", "CmdOrCtrl");
  const settings = { label: "Settings…", accelerator: accelerator("settings", "Mod+,"), click: () => tell("settings") };
  Menu.setApplicationMenu(Menu.buildFromTemplate([
    ...(mac ? [{ role: "appMenu", submenu: [{ role: "about" }, { type: "separator" }, settings,
                                             { type: "separator" }, { role: "hide" }, { role: "hideOthers" },
                                             { role: "unhide" }, { type: "separator" }, { role: "quit" }] }] : []),
    { label: "File", submenu: [
      { label: "New Session", accelerator: accelerator("new", "Mod+N"), click: () => tell("new") },
      { label: "Open Folder…", accelerator: "CmdOrCtrl+O",
        click: async () => { const folder = await pickFolder(); if (folder) tell("folder", folder); } },
      { label: "Go Anywhere…", accelerator: accelerator("switcher", "Mod+K"), click: () => tell("find") },
      ...(mac ? [] : [{ type: "separator" }, settings, { type: "separator" }, { role: "quit" }]),
    ] },
    { label: "Edit", submenu: [
      { role: "undo" }, { role: "redo" }, { type: "separator" }, { role: "cut" }, { role: "copy" },
      { role: "paste" }, { role: "selectAll" }, { type: "separator" },
      // Electron has no find of its own: the page's looks through the conversation, folded work included
      { label: "Find…", accelerator: "CmdOrCtrl+F", click: () => tell("findtext") },
      { label: "Find Next", accelerator: "CmdOrCtrl+G", click: () => tell("findnext") },
      { label: "Find Previous", accelerator: "CmdOrCtrl+Shift+G", click: () => tell("findprev") },
    ] },
    { label: "View", submenu: [
      ...[["files", "Files", "Alt+1"], ["git", "Git", "Alt+2"], ["terminal", "Terminal", "Alt+3"],
        ["tasks", "Inbox", "Alt+4"], ["health", "Service Health", "Alt+5"]].map(([key, label, fallback]) => ({
          label, accelerator: accelerator(key, fallback), click: () => tell("workbench", key),
        })),
      { type: "separator" }, { label: "Toggle Sidebar", accelerator: accelerator("sidebar", "Mod+B"),
        click: () => tell("sidebar") },
                               { type: "separator" }, { role: "reload" }, { role: "toggleDevTools" },
                               { type: "separator" },
                               { role: "resetZoom" }, { role: "zoomIn" }, { role: "zoomOut" },
                               { type: "separator" }, { role: "togglefullscreen" }] },
    { role: "windowMenu" },
    { label: "Help", submenu: [
      { label: "Service Health & Recovery", click: () => tell("workbench", "health") },
      { label: "Check for Updates…", click: async () => {
        const result = await checkUpdates();
        dialog.showMessageBox(win, { type: "info", message: result.message });
      } },
    ] },
  ]));
}

// Run in the hidden renderer. A populated overview can precede the first paint and the logo's flight.
async function renderedPage() {
  const started = performance.now();
  const ready = () => typeof view !== "undefined" && view.overview && !document.querySelector("#splash")
    && document.getElementById("input")?.clientHeight > 0 && document.fonts.status === "loaded";
  while (!ready() && performance.now() - started < 10000) await new Promise(resolve => setTimeout(resolve, 50));
  if (ready()) await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
  const logo = [...document.querySelectorAll("#side .logo img, .welcome-brand img")]
    .map(img => img.getBoundingClientRect()).find(r => r.width > 5 && r.height > 5
      && r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight);
  const brandArea = logo ? [logo.left / innerWidth, logo.top / innerHeight,
    logo.right / innerWidth, logo.bottom / innerHeight] : null;
  return { title: document.title, page: Boolean(document.getElementById("app")), brandArea,
    bridge: typeof window.freehandDesktop?.pickFolder, about: document.getElementById("about")?.textContent,
    headerButtons: document.querySelectorAll(".head-tools > button").length,
    workspaceOverview: Boolean(document.querySelector(".workspace-menu.icon")), ready: Boolean(ready()),
    signedIn: !location.search.includes("token=") };
}

function hasContent(image, brandArea) {
  if (image.isEmpty()) return false;
  const pixels = image.toBitmap();
  // A hidden compositor can show the input before the flying logo has reached its destination.
  if (brandArea) {
    const size = image.getSize();
    const scale = Math.sqrt(pixels.length / (4 * size.width * size.height));
    const width = Math.round(size.width * scale), height = Math.round(size.height * scale);
    if (!width || !height || width * height * 4 !== pixels.length) return false;
    const [left, top, right, bottom] = brandArea.map((n, i) => Math.round(n * (i % 2 ? height : width)));
    if (left >= right || top >= bottom) return false;
    const base = pixels.readUInt32LE(4 * (top * width + left));
    let painted = false;
    for (let y = top; y < bottom && !painted; y++) {
      for (let x = left; x < right; x++) {
        if (pixels.readUInt32LE(4 * (y * width + x)) !== base) { painted = true; break; }
      }
    }
    if (!painted) return false;
  }
  // A splash with only a centered wordmark still has a blank bottom fifth.
  const first = Math.floor(pixels.length / 5) * 4;
  for (let i = first + 4; i + 4 <= pixels.length; i += 4) {
    if (pixels.readUInt32LE(i) !== pixels.readUInt32LE(first)) return true;
  }
  return false;
}

async function captureWindow(brandArea) {
  let previous;
  for (let attempt = 0; attempt < 20; attempt++) {
    win.webContents.invalidate();
    const image = await win.webContents.capturePage();
    const frame = hasContent(image, brandArea) ? image.toBitmap() : null;
    if (frame && previous?.equals(frame)) return image;
    previous = frame;
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw new Error("The welcome screen did not settle");
}

async function checkWindow(loading) {
  let passed = false, timer;
  try {
    const rendered = loading.then(() => win.webContents.executeJavaScript(`(${renderedPage.toString()})()`));
    const report = await Promise.race([rendered, new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error("Render timeout")), 20000);
    })]);
    passed = report.page && report.ready && report.bridge === "function" && report.signedIn;
    if (passed && process.env.NOIC_DESKTOP_SHOT) {
      const image = await captureWindow(report.brandArea);
      fs.writeFileSync(process.env.NOIC_DESKTOP_SHOT, image.toPNG());
    }
    console.log(JSON.stringify(report));
  } catch {
    passed = false;
    console.error("NOIC could not render or capture the test window.");
  } finally { clearTimeout(timer); }
  try { await callService("/api/shutdown", {}); } catch { passed = false; }
  app.exit(passed ? 0 : 1);
}

function createWindow(url) {
  allowedOrigin = new URL(url).origin;
  const bounds = readState().bounds || {};
  win = new BrowserWindow({
    width: bounds.width || 1280, height: bounds.height || 860, x: bounds.x, y: bounds.y, minWidth: 420,
    // shown once the page has drawn its first frame, never as an empty window first; until then, and while it is
    // resized, the window is the colour of the system's appearance
    minHeight: 480, show: false, title: "NOIC", icon: ICON,
    backgroundColor: nativeTheme?.shouldUseDarkColors ? "#0f0f11" : "#ffffff",
    // on macOS the page draws its own top edge and the window's buttons sit in the sidebar
    ...(process.platform === "darwin" ? { titleBarStyle: "hiddenInset" } : {}),
    webPreferences: { preload: path.join(__dirname, "preload.js"), contextIsolation: true, nodeIntegration: false,
                      sandbox: true, backgroundThrottling: !SMOKE },
  });
  if (!app.isPackaged) {
    require("./development").install(win.webContents.session,
      path.join(__dirname, "..", "src", "freehand", "web"), () => allowedOrigin);
  }
  win.on("close", () => { if (!SMOKE && !win.isFullScreen()) remember({ bounds: win.getNormalBounds() }); });
  win.on("focus", () => {
    notices.clear();
    unseenTurns = 0;
    if (app.dock) app.dock.setBadge("");
    win.flashFrame(false);
  });
  // The window shows NOIC's own page and nothing else: links the model writes open in the browser.
  win.webContents.setWindowOpenHandler(({ url: target }) => {
    if (/^https?:\/\//.test(target)) shell.openExternal(target);
    return { action: "deny" };
  });
  win.webContents.on("will-navigate", (event, target) => {
    let targetOrigin = "";
    try { targetOrigin = new URL(target).origin; } catch { targetOrigin = ""; }
    if (targetOrigin !== allowedOrigin) {
      event.preventDefault();
      if (/^https?:\/\//.test(target)) shell.openExternal(target);
    }
  });
  if (!SMOKE) {
    let shown = false;
    const reveal = () => {
      if (shown || !win || win.isDestroyed()) return;
      shown = true;
      win.show();
    };
    win.once("ready-to-show", reveal);
    // a page that failed to load, or never drew, still gets its window
    win.webContents.once("did-finish-load", reveal);
    win.webContents.once("did-fail-load", reveal);
  }
  win.webContents.on("did-finish-load", showServiceUpdate);
  const loading = win.loadURL(url);
  if (SMOKE) void checkWindow(loading);
  win.webContents.on("did-navigate-in-page", (_event, target, isMainFrame) => {
    if (isMainFrame) {
      const url = new URL(target);
      if (url.origin === allowedOrigin) remember({ session: url.hash });
    }
  });
  win.on("closed", () => { win = null; notices.close(); });
}

ipcMain.handle("pick-folder", (event) => { assertTrusted(event); return pickFolder(); });
ipcMain.handle("last-folder", (event) => { assertTrusted(event); return selectedFolder(); });
ipcMain.on("folder", (event, folder) => { if (trusted(event)) rememberFolder(folder); });
ipcMain.on("focus", (event) => {                     // a notification of the page was clicked
  if (!trusted(event) || !win) return;
  if (win.isMinimized()) win.restore();
  win.show();
  win.focus();
});
// A turn ended out of sight, with notifications on: NOIC's own card (notice.js), which needs no signature.
const notices = createNotices({ BrowserWindow, screen, platform: process.platform, onOpen(id) {
  if (!win) return;
  if (win.isMinimized()) win.restore();
  win.show();
  win.focus();
  if (id) tell("session", id);
} });
ipcMain.on("notify", (event, title, body, id, look) => {
  if (!trusted(event) || !win || win.isFocused()) return;
  look = look && typeof look === "object" ? look : {};
  void notices.show({ title: String(title || "NOIC").slice(0, 200), body: String(body || "").slice(0, 500),
                      id: String(id || ""), ok: Boolean(look.ok), dark: Boolean(look.dark),
                      lang: String(look.lang || "en").slice(0, 16) });
});
ipcMain.on("notice-resize", (event, height) => notices.resized(event.sender, height));
ipcMain.on("notice-open", (event, id) => notices.clicked(event.sender, id));
ipcMain.on("notice-pointer", (event, over) => notices.pointer(event.sender, over));
ipcMain.on("attention", (event) => {                 // a turn ended while the person was looking elsewhere
  if (!trusted(event) || !win || win.isFocused()) return;
  unseenTurns += 1;
  if (app.dock) app.dock.setBadge(String(unseenTurns)); else win.flashFrame(true);
});

// A check of a build is an app of its own: with the app's folder it would find the open app's lock and quit at once,
// reporting nothing, as if it had passed (and bring the open app's window forward).
if (SMOKE) {
  smokeDir = fs.mkdtempSync(path.join(os.tmpdir(), "noic-smoke-"));
  app.setPath("userData", smokeDir);
}
if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  if (SMOKE) app.on("quit", () => {
    try { fs.rmSync(smokeDir, { recursive: true, force: true }); } catch { /* OS temporary directory */ }
  });
  app.on("second-instance", () => { if (win) { if (win.isMinimized()) win.restore(); win.focus(); } });
  app.on("before-quit", () => { app.isQuitting = true; });   // the server and its running turns carry on
  app.on("window-all-closed", () => app.quit());
  app.whenReady().then(async () => {
    if (app.dock && !app.isPackaged) app.dock.setIcon(DOCK_ICON);   // run from source, the Dock would show Electron's
    buildMenu();
    await launchWithRecovery();
  });
}

const recoveryPath = () => path.join(profileDir(), "draft-recovery.json");
function trusted(event) {
  const source = event?.senderFrame?.url || "";
  try { return event.sender === win?.webContents && new URL(source).origin === allowedOrigin; } catch { return false; }
}
function assertTrusted(event) {
  if (!trusted(event)) throw new Error("Untrusted window");
}
async function callService(route, body, url = address) {
  const base = new URL(url);
  const result = await fetch(base.origin + route, { method: body === undefined ? "GET" : "POST",
    headers: { Authorization: `Bearer ${base.searchParams.get("token")}`, "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }), signal: AbortSignal.timeout(10000) });
  const data = await result.json().catch(() => ({}));
  if (!result.ok) {
    const error = new Error(data.error || "The local service refused this operation.");
    error.status = result.status;
    throw error;
  }
  return data;
}
async function replayRecovery() {
  const changes = recovery.read(recoveryPath());
  if (!Object.keys(changes).length) return;
  try {
    await callService("/api/workbench/state", { changes });
    recovery.ack(recoveryPath(), changes);
  } catch (error) {
    // A 4xx response means the service rejected this payload; quarantine it so startup still opens.
    if (error?.status >= 400 && error.status < 500) {
      recovery.quarantine?.(recoveryPath());
      return;
    }
    throw error;
  }
}
async function restartService(stop = true, bin = serviceBin) {
  if (restarting) return restarting;
  restarting = (async () => {
    let hash = readState().session || "";
    if (win && !win.isDestroyed()) {
      try {
        const current = win.webContents.getURL();
        if (current) hash = new URL(current).hash || hash;
      } catch {
        // Keep the remembered session hash when the page has not loaded a valid URL.
      }
      let safe;
      try {
        safe = await win.webContents.executeJavaScript(`(async () => {
          try {
            if (document.body) document.body.inert = true;
            if (typeof attachmentReads !== "undefined" && attachmentReads.some(r => !r.error)) return false;
            if (typeof keepDraft === "function") keepDraft();
            if (typeof saveDrafts === "function") saveDrafts();
            if (typeof notice === "function") notice("Reconnecting to the local service…");
            const storage = window.freehandStorage;
            return await (storage?.prepareRestart ? storage.prepareRestart() : storage?.flush());
          } catch { return false; }
        })()`);
      } catch {
        // An unloaded or failed page cannot flush drafts; continue recovering the service.
      }
      if (safe === false) {
        const message = "Wait for attachments and save or export your draft before restarting.";
        await win.webContents.executeJavaScript(`if (typeof notice === "function") {
          notice(document.documentElement.lang === "zh-CN"
            ? "草稿尚未保存。请等附件读取完毕，保存或导出草稿后再重试。" : ${JSON.stringify(message)});
        }`).catch(() => {});
        throw new Error(message);
      }
    }
    if (stop && address) {
      try {
        await callService("/api/shutdown", {});
        await new Promise((resolve) => setTimeout(resolve, 750));
      } catch (error) {
        // A live service refusing shutdown (e.g. 409 busy) aborts; an unreachable one is already gone.
        if (error?.status) throw error;
      }
    }
    const server = await startServer(bin);
    serviceStale = server.stale;
    if (server.stale && server.url === address) {
      showServiceUpdate();
      return;                                         // it became busy again: leave its page and stream in place
    }
    address = server.url;
    allowedOrigin = new URL(address).origin;
    await replayRecovery();
    if (win && !win.isDestroyed()) await win.loadURL(address + hash);
  })();
  try { await restarting; } finally {
    restarting = null;
    if (win && !win.isDestroyed()) {
      win.webContents.executeJavaScript("if (document.body) document.body.inert = false").catch(() => {});
    }
  }
}
async function launchWithRecovery() {
  let error = "";
  while (true) {
    serviceBin = findNoic();
    if (serviceBin) {
      try {
        const server = await startServer(serviceBin);
        address = server.url;
        serviceStale = server.stale;
        await replayRecovery();
        createWindow(address + (readState().session || ""));
        if (!SMOKE) keepServer(serviceBin);
        return;
      } catch (failure) { error = failure.message; }
    } else error = "The bundled CLI is missing. Reinstall NOIC, or choose an existing CLI for development.";
    if (SMOKE) {
      console.error("NOIC could not start an isolated test service.");
      app.exit(1);
      return;
    }
    const answer = await dialog.showMessageBox({ type: "error", title: "NOIC recovery",
      message: "The local service could not start",
      detail: error + "\n\nConversations and credentials were not removed.",
      buttons: ["Retry", "Choose CLI…", "Open data folder", "Installation help", "Quit"], defaultId: 0, cancelId: 4 });
    if (answer.response === 4) { app.quit(); return; }
    if (answer.response === 1) {
      const chosen = await dialog.showOpenDialog({ title: "Choose the noic executable", properties: ["openFile"] });
      if (!chosen.canceled && chosen.filePaths[0]) remember({ cli: chosen.filePaths[0] });
    }
    if (answer.response === 2) await shell.openPath(profileDir());
    if (answer.response === 3) await dialog.showMessageBox({ type: "info", message: "Development installation",
      detail: "Released builds include the CLI. For a source checkout, install it with:\n\n" + INSTALL });
  }
}
ipcMain.handle("file-thumbnail", async (event, file) => {
  if (!trusted(event)) throw new Error("Untrusted window");
  // Ask the OS for a thumbnail, never launch the file or a document application. Unsupported types stay as icons.
  if (!["darwin", "win32"].includes(process.platform) || typeof file !== "string" || file.includes("\0")
    || !path.isAbsolute(file) || /^(?:\\\\|\/\/)/.test(file)
    || !/\.(pdf|xlsx?|ods|docx?|odt|pptx?|odp|pages|numbers|key)$/i.test(file)) return "";
  try {
    const stat = await fs.promises.stat(file);
    if (!stat.isFile() || stat.size > 64_000_000) return "";
    const image = await nativeImage.createThumbnailFromPath(file, { width: 320, height: 180 });
    return image.isEmpty() ? "" : image.toDataURL();
  } catch { return ""; }
});
ipcMain.handle("save-as", async (event, name) => {
  if (!trusted(event)) throw new Error("Untrusted window");
  const result = await dialog.showSaveDialog(win, { defaultPath: path.basename(String(name || "artifact")) });
  return result.canceled ? null : result.filePath;
});
ipcMain.handle("restart-service", async (event) => {
  if (!trusted(event)) throw new Error("Untrusted window");
  await restartService(true);
  return { ok: true };
});
ipcMain.handle("save-ui-state", (event, changes) => {
  if (!trusted(event)) throw new Error("Untrusted window");
  recovery.save(recoveryPath(), changes);
});
ipcMain.handle("ack-ui-state", (event, changes) => {
  if (!trusted(event)) throw new Error("Untrusted window");
  recovery.ack(recoveryPath(), changes);
});
// The upstream release feed cannot install NOIC. Never offer a cross-product update.
async function checkUpdates() {
  return { message: "Update NOIC from your NOIC checkout." };
}
ipcMain.handle("check-updates", (event) => {
  if (!trusted(event)) throw new Error("Untrusted window");
  return checkUpdates();
});

ipcMain.handle("set-shortcuts", (event, keys) => {
  if (!trusted(event) || !keys || typeof keys !== "object") throw new Error("Untrusted shortcut request");
  const allowed = new Set(["new", "switcher", "settings", "sidebar", "files", "git", "terminal", "tasks", "health",
    "panel"]);
  const values = Object.values(keys);
  if (new Set(values).size !== values.length || Object.entries(keys).some(([key, value]) => !allowed.has(key)
    || typeof value !== "string" || !/^(?:Mod\+)?(?:Alt\+)?(?:Shift\+)?[A-Z0-9,./;`=-]$/.test(value)
    || !value.includes("+") || ["Mod+Q", "Mod+W", "Mod+R", "Mod+L", "Mod+T", "Mod+C", "Mod+V", "Mod+X",
      "Mod+Z", "Mod+A"].includes(value))) throw new Error("Invalid or conflicting shortcut");
  remember({ shortcuts: keys });
  buildMenu();
});
