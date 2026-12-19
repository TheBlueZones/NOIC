# Contributing to NOIC

Start with the [two-client demo](README.md#try-it-without-an-account) or the
[native UI walkthrough](native/README.md). Both use scripted model responses and disposable files.

For a larger change, describe the user problem and how to verify the result in an issue if available
or a draft pull request. Target **TheBlueZones/NOIC** and check the base repository before submitting.
If the default branch still shows the upstream project, target `noic-freehand-style`.
The [code of conduct](CODE_OF_CONDUCT.md) and [security reporting guidance](SECURITY.md) apply.
Upstream contributions to Microsoft FreeHand follow its own contribution and CLA processes.

## Before you write code

Keep the model-facing interface small and help the person using it inspect decisions.

- Changes that serve the person at the keyboard (display, sessions, undo, export, providers, installation) are
  welcome.
- Changes that decide something for the model are out of scope: plan mode, todo tools, built-in sub-agents, automatic
  compaction, per-command approval prompts, fixed poll intervals.
- Changes to what the model sees (the system prompt in `src/freehand/prompt.md`, the tool descriptions, the status
  line, harness notes) change benchmark behaviour. Such a pull request needs benchmark evidence that it helps.

## Pull requests

```bash
uv sync --locked --extra dev
uv run --no-sync pyflakes src tests .github/scripts
uv run --no-sync python .github/scripts/ci.py parallel --shards 3 -- uv run --no-sync pytest -q --suite=core
uv run --no-sync pytest -q --suite=browser --require-browser
```

See [CI checks and troubleshooting](docs/ci.md) for partitions, failure artifacts and the required PR check.

Both suites must pass before merging code changes. In addition:

- Add or update a test for any change in behaviour. Tests run offline against the scripted fake model APIs in
  `tests/`.
- `src/freehand/runtime/` uses only the standard library and must import on Python 3.9.
- Do not edit [CHANGELOG.md](CHANGELOG.md) in ordinary pull requests; maintainers update it at release time.
- Keep a pull request to one change, and keep open pull requests to 2-3 at a time so reviews stay thorough.
- For visual or interactive changes (CLI/TUI, web UI, desktop, HTML export), attach a before/after screenshot,
  terminal snippet, or short recording in the pull request description.

AI-assisted pull requests are welcome. Please test the change yourself, describe in plain language what changed and
how you verified it, and be ready to follow up on review questions. Run your agent from the repository root so it
loads [AGENTS.md](AGENTS.md), and disclose AI assistance in the pull request template.

## Layout

```
src/freehand/runtime/    stdlib-only agent loop (agent.py, providers.py, auth.py, run.sh); also runs in task containers
src/freehand/cli.py      command line; ui.py the interactive session; tui.py the input area and pickers;
                         session.py sessions and first-message context; export.py the HTML export
src/freehand/control.py  a session driven by a program; server.py and web/ the browser interface on top of it
src/freehand/mcp.py      MCP client behind `noic mcp`
desktop/                 Electron shell around `noic web`
native/                  Rust desktop and local CLI bundle
src/freehand/prompt.md   system prompt ({transcript_path} and {image_part} are filled in at startup)
src/freehand/integrations/harbor.py   Harbor adapter for benchmark runs
tests/                   offline tests against scripted fake model APIs
```

The runtime needs only Python 3.9+ and no packages, so the code that ships is the code that runs in benchmark
containers.

## Reporting bugs

Use the bug template when available. Include the NOIC version (`noic --version`), operating system, provider,
model and minimal steps to reproduce. Remove sensitive data, private code and access URLs. Keep full session
exports private.

Security problems are not reported in issues: see [SECURITY.md](SECURITY.md).

## Releases

See [the release checklist](docs/releasing.md) for mandatory checks, desktop dependency overrides and platform targets.

For native changes, run the following from the repository root. The [native guide](native/README.md)
also covers bundled service tests and window tests on a real display.

```sh
cargo fmt --manifest-path native/Cargo.toml --check
cargo test --locked --all-features --manifest-path native/Cargo.toml
cargo clippy --locked --all-features --all-targets --manifest-path native/Cargo.toml -- -D warnings
```
