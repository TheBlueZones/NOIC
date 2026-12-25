<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="src/freehand/web/logo-on-dark.svg?v=noic-1">
    <img src="src/freehand/web/logo-on-light.svg?v=noic-1" alt="NOIC" width="172">
  </picture>
</p>

<p align="center">
  <strong>One coding session across your terminal and desktop. See what changed after the tests passed.</strong>
</p>
<p align="center">
  English · <a href="README.zh-CN.md">简体中文</a> ·
  <a href="#try-it-without-an-account">Try the demo</a> · <a href="native/README.md">Mac app</a> ·
  <a href="docs/security.md">Security</a> · <a href="LICENSE">MIT</a>
</p>

NOIC is a coding agent for macOS and Linux. Start a task in the terminal, continue it in the native app
and inspect the files behind a test result, even after another session has edited the same folder.

## The tests passed. Which files did they run against?

A shop offers free shipping on orders of ¥100 or more. An order of exactly ¥100 still gets charged ¥8.
The agent fixes one character. All three tests pass. Later, somebody changes the fee to ¥6.

![Three stages of the shipping test, from the boundary fix to a later change](docs/assets/test-review.svg)

Open **核对当前文件** beside the passing run to see `return 8` change to `return 6`.
The original turn still shows only `> 100` becoming `>= 100`. You can copy the test command and run it again.

## Try it without an account

**Already have the native Mac app?** In a new conversation, choose **免登录体验** or open
**••• → 测试核对示例**. Try a shipping fee of ¥6, ¥8 or ¥10, compare the file and recalculate.
This local example never creates a conversation or opens a project.

**To run the tests yourself**, you need [uv](https://docs.astral.sh/uv/), Git and Bash on macOS or Linux.
The first run downloads Python and dependencies. The demo itself uses only loopback connections.

```sh
git clone --branch noic-v0.3.1 --depth 1 https://github.com/TheBlueZones/NOIC.git
cd NOIC
uv run --locked --python 3.12 python scripts/try_noic.py
```

The [demo](scripts/try_noic.py) scripts the model replies. It starts the real interactive CLI and local
desktop service, edits a temporary project and runs three rounds of Python tests. Expect a failure at ¥100,
three passes, then a failure at ¥99 after the later edit. The last line starts with `PASS`.
No sign-in or model credits are needed. The temporary session and files are removed on exit.

## Use it on a project

**Commands run with your account's permissions, without a per-command prompt.** Model requests go to the
provider you choose. Use a [container](docs/container.md) or VM for untrusted projects. Read the
[security model](docs/security.md) before connecting an account.

From the checkout above, install the CLI in its own environment.

```sh
uv tool install --python 3.12 .
noic login                  # ChatGPT, or use noic login openai for an API key
cd /path/to/your/project
noic --live
```

After your first message, open the same conversation on the desktop or run `noic web`.
Find a conversation with `noic sessions --all --search "shipping"`. Use `noic --live --resume ID`
to rejoin from a different terminal. In a live session, `/exit` leaves the
terminal and `/stop` interrupts the task. Keep the browser URL private. It contains a local access token.

| Interface | How to start | Good for |
| --- | --- | --- |
| Terminal | `noic` or `noic --live` | Work in a repo or share a live session |
| Browser | `noic web` | Review files, commands and test comparisons |
| [Native app](native/README.md) | `uv run --python 3.12 python native/bundle.py` | Chinese UI and bundled CLI |
| [Electron](desktop/README.md) | Node 22.12+, `cd desktop && npm ci && npm start` | Web UI in a desktop window |

The Apple Silicon app requires macOS 13 or later. Each GitHub **draft** lists the signature and Apple
notarization status, checksum and build checks. See the [install check](native/README.md#安装与自检)
or [build from source](native/README.md#本机构建) if the draft is unavailable to you.
Read the [component notices](native/NOTICE.md) before redistribution.
On first launch, choose **使用 ChatGPT 登录** to sign in through your browser. Your draft stays unsent.
For terminal sign-in, **••• → 复制登录命令** copies the command for the bundled CLI.
To verify a reply after signing in, use **设置 → 连接 → 验证 ChatGPT 回复…** and confirm the displayed
one-line prompt. It uses account quota and excludes your project, conversations and tools.

## Keep parallel work understandable

- **Find the task that needs you.** Filter recent conversations by running, needs attention or unread.
  Hold ⌘ or Ctrl to see numbered shortcuts. A conversation listed twice gets one number.
- **Check what ran.** Expand a command for live output. Inspect a saved turn separately from files changed
  after a test run. [How comparisons work](docs/test-review.md) covers missing snapshots and excluded files.
- **Keep edits apart.** When sessions share a directory, open the worktree list and start a conversation
  in a different checkout. Branching a conversation alone shares the original directory.
- **Come back to your draft.** The native client saves unsent text in `~/.noic/native-drafts/` by default.
  To keep attachments, quotes or unsaved file edits, confirm a copy under **设置 → 草稿 → 完整副本**.
  Drafts are unencrypted. Manual copies remain until you delete them. Turning off **本机保存文字草稿**
  stops future reads and writes and leaves existing files in place.

## Projects in this repository

| Project | Path | Purpose |
| --- | --- | --- |
| NOIC | `src/`, `native/`, `desktop/` | CLI, Web, [Mac app](native/README.md) and [Electron](desktop/README.md) |
| [NOIC · IDEA plugin](idea-plugin/README.md) | `idea-plugin/` | IntelliJ IDEA plugin linking worktrees and NOIC sessions |
| [Call Chain Viewer](call-chain-viewer/README.md) | `call-chain-viewer/` | Local web viewer for JACG Java call chains |

## More

Quick starts in [Español](README.es.md) · [Français](README.fr.md) · [日本語](README.ja.md) ·
[한국어](README.ko.md)

[Commands and providers](docs/usage.md) · [Configuration](docs/config.md) · [Editor integration](docs/acp.md) ·
[Design decisions](docs/design-references.md) · [Contributing](CONTRIBUTING.md) · [Support](SUPPORT.md)

NOIC is an independent fork of [Microsoft FreeHand](https://github.com/microsoft/FreeHand).
It uses the `noic` command and `~/.noic` profile. The Python import name remains `freehand`.
See the [MIT license](LICENSE) and [third-party notices](THIRD_PARTY_NOTICES.md).
