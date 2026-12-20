# NOIC desktop (Electron)

A window around `noic web`. The Electron shell has no agent logic: released builds include the CLI, while a
development checkout prefers its own `.venv` CLI, then an installed `noic`. It asks for the background server
(`noic web --background`, which starts one when there
is none) and shows its page. Sessions, settings and credentials are the ones the terminal uses (`~/.noic`), so
a session started in one can be continued in the other.

The server outlives the app: quitting the app, or closing its window, leaves running turns running, and opening it
again shows them where they are. It is found through `~/.noic/web.json` (address and token, readable by your
account only), ends by itself after ten minutes with nothing running and no window open, and is replaced by the
next start when NOIC was updated, unless something is running in it.

```
desktop app (Electron)  ──asks──▶  noic web --background  ──▶  http://127.0.0.1:<port>/?token=…
        │                                   │
        └──────── shows the page ◀──────────┘   src/freehand/web/ (the same page a browser gets)
```

The app starts in **No project** when no folder was selected before. Each new session then gets a persistent
working directory under `~/.noic/workspaces/`; reopening a session keeps its files. Select a project or
**No project** in the sidebar to switch. The selection is remembered across app restarts.

Local Markdown file links in replies open in the default application. The adjacent `⋯` or right-click menu
provides **Show in Finder**, **Open in Preview** (PDFs and images on macOS), **Download**, and **Copy path**.
These actions use the shared local server API, so they also work in `noic web`; no new desktop bridge is needed.

## Supported platforms

Desktop builds target **macOS (Apple Silicon and Intel)** and **Linux x64**. The release workflow builds on native
macOS runners and Ubuntu 24.04; Linux packaging produces AppImage, deb and x86_64 RPM files.
RPM packages are intended for Fedora users; the build matrix does not test every Linux distribution.
Linux ARM64 desktop builds are not covered by the release matrix. There is no native Windows build.
The CLI and web interface support macOS and Linux, including Linux under WSL2; WSL2 desktop GUI builds are not a
release target.

## Run from source

Needs Node 22.12 or later and `noic` installed (`noic --version` works in a terminal).

```bash
cd desktop
npm install
npm start          # NOIC_BIN=/path/to/noic npm start   uses a particular build
npm run smoke      # loads the page in a hidden window, prints one JSON line about it, quits
```

`npm start` reads UI files from this checkout's `src/freehand/web/`, including when the background service is busy
and still running an older build. Reopen or reload the window after UI edits. Authentication and API requests still
go to the shared service, so running turns and terminals keep working. Packaged apps use their bundled UI snapshot;
Python/backend edits take effect when the service can restart after its running work finishes.

Use `NOIC_DESKTOP_SHOT=/path/to/window.png npm run smoke` to save the first screen once the logo animation
finishes and the composer is visible. A blank capture fails the check. The run uses its own temporary
profile and local service, then shuts that service down. It does not require a model account.
The JSON field `signedIn` confirms that the local access token has left the address bar.

## Build the app

```bash
npm run app        # desktop/dist/mac-arm64/NOIC Desktop.app (or the unpacked app for your system); no installer
```

`npm run app` is a development build: macOS uses an ad-hoc signature with hardened runtime disabled so Electron's
frameworks can load without a Developer ID team. Do not distribute this build as a signed release.
A reply that finishes while the app is in the background is announced by NOIC's own card in the top right
corner (`notice.js`, `notice.html`), not a system notification: macOS delivers none to a build without an Apple
team signature. A click on the card opens its session.

## Build installers

Build on the target OS/architecture so the bundled CLI matches Electron. Linux builds also need `rpmbuild` and xz:
install `rpm xz-utils` with apt on Ubuntu, or `rpm-build xz` with dnf on Fedora. The release workflow installs these
build tools on its Ubuntu x64 runner.

```bash
npm run dist       # dmg and zip on macOS, AppImage, deb and rpm on Linux, in desktop/dist/
```

`build/icon.png` is the logo's square icon, edge to edge, for Linux and Windows. `build/icon-mac.png` is the same
icon at 824 of 1024 pixels with a soft shadow, the margin every macOS icon has: without it the Dock's icon looks
larger than its neighbours. Both are generated from `src/freehand/web/favicon.svg`;
regenerate them from the repository root with `uv run --no-project desktop/scripts/render-icons.py`.

## What the app adds to the page

`preload.js` gives the page a small `window.freehandDesktop`:

- `pickFolder()`: the system's folder dialog, for "Open another folder…" (in a browser that asks for a path
  instead). The folder is where the app starts next time.
- `lastFolder()` and `rememberFolder(folder)`: read and save the selected project, with `null` for **No project**.
- `onCommand(listener)`: the application menu. File has New Session (`⌘N`), Open Folder… (`⌘O`) and Go Anywhere
  (`⌘K`, the same switcher as the page); Settings… (`⌘,`) is in the app menu on macOS and in File elsewhere.
- `attention()`: called when a turn ends while the window is not in front; the Dock icon gets a dot (the taskbar
  entry flashes on Windows and Linux) until the window is looked at again.

On macOS the window has no title bar: its buttons sit over the sidebar and the top edge of the page drags the
window. The window's size and place are remembered. Links open in the default browser; the window never navigates
away from the local page.

## Self-contained workbench builds

Release packages include a frozen Python CLI under `Resources/noic/`; end users do not need Python, uv,
Node or a separately installed `noic`. `NOIC_BIN` still overrides it for development. Building from source
requires uv, Node and the target OS/architecture:

```sh
cd desktop
npm ci
npm run app                 # bundle CLI, then unpacked Electron app
npm run dist                # bundle CLI, then installers
```

The `bundle` group in `uv.lock` pins PyInstaller and its hooks for both desktop clients. `bundle:cli` collects
only package code and resources, verifies the packaged version and checks that the command parser loads.
The build backend stays out of the shipped CLI.
`npm run app` supplies development-only signing flags via `scripts/dev-app.js`. `npm run dist` does not use them:
release installers keep hardened runtime and notarization enabled. Do not distribute a development build as a release.

### Local NOIC builds

NOIC does not use the upstream Freehand update feed. Rebuild from this checkout to update the desktop client.
Its local service, shell state (`desktop-state.json`) and draft recovery (`draft-recovery.json`) all live under
`NOIC_HOME` (default `~/.noic/`). Electron keeps only browser cache and single-instance locks in its `NOIC Desktop`
`userData` profile; `NOIC_DESKTOP_SMOKE=1` isolates both in a temporary directory.
