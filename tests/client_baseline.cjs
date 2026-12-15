// Only the benchmark launches this Electron entry point. Keep its profile, lock and service private.
const { app } = require("electron");
const fs = require("node:fs");
const path = require("node:path");
const env = process.env;
if (!env.NOIC_CLIENT_BASELINE || !/^http:\/\/127\.0\.0\.1:\d+$/.test(env.NOIC_WINDOW_FAKE)) process.exit(2);
const home = env.FREEHAND_HOME;
const config = JSON.parse(fs.readFileSync(path.join(home, "config.json"), "utf8"));
if (config.api_base !== env.NOIC_WINDOW_FAKE || config.auth !== "none") process.exit(2);
app.setPath("userData", path.join(home, "electron"));
app.once("browser-window-created", (_event, win) => {
  const page = win.webContents;
  page.once("did-finish-load", async () => {
    if (new URL(page.getURL()).hostname !== "127.0.0.1") return app.exit(3);
    // Use the desktop app's own actions and stream consumer; no browser driver or model connection.
    await page.executeJavaScript(`new Promise(resolve => {
      function check() {
        if (view.overview?.ready && !view.session) resolve(true);
        else requestAnimationFrame(check);
      }
      check();
    })`);
    process.stdin.once("data", async data => {
      if (data.toString().trim() !== "send") return app.exit(4);
      const ok = await page.executeJavaScript(`new Promise(resolve => {
        const consume = showEvent;
        let reply = "";
        showEvent = event => {
          consume(event);
          if (event.type === "text") reply += event.delta;
          if (event.type === "assistant") reply = event.text;
          if (reply === "NOICBENCHOK") resolve(true);
          else if (event.type === "turn_end") resolve(false);
        };
        setInput("NOIC check");
        send();
      })`);
      if (!ok) return app.exit(5);
      process.stdout.write("NOICBENCHOK\n", () => app.exit(0));
    });
    process.stdout.write("NOIC_READY\n");
  });
});
require("../desktop/main.js");
