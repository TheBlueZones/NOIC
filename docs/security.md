# Security model

NOIC is a local tool that acts with your permissions. It has no sandbox and no approval prompt: you draw the
boundary around NOIC, and inside it every decision is the model's.

- **Commands run as you.** Every command the model runs can read and write any file your account can, use the
  network, and use your credentials (SSH keys, git, cloud CLIs). Nothing asks first, in the terminal, the browser or a
  headless run or an ACP client. A `pre_bash` hook in `~/.noic/config.json` sees each command first and can
  refuse it.
- **For code you do not trust, use a container or a VM.** [container.md](container.md) has a Dockerfile
  and the commands to run NOIC in it on your project, signed in, without the rest of your home directory.
- **Repository content is untrusted input.** The first time you start NOIC in a folder it asks whether you trust
  it. `AGENTS.md` (or `CLAUDE.md`) and project skills are loaded into the first message of a session **only** in a
  folder you have trusted. The model still reads whatever files and command output it asks for, and a hostile file
  or web page can try to steer it (prompt injection); without a sandbox, a steered model can do anything a command
  can.
- **Opening a folder runs nothing from it.** NOIC reads a folder (git's file list for `@` mentions, the snapshots
  `/undo` uses) without running hooks or commands a repository's own `.git/config` names.
- **Your environment is passed on.** Commands inherit your environment variables, API keys among them, unless
  `shell_environment_policy` in `config.json` leaves them out (`{"ignore_default_excludes": false}` drops every
  `*KEY*`, `*SECRET*` and `*TOKEN*` variable).
- **Undo is a convenience, not a backup.** `/undo` restores files in the working directory from per-turn snapshots.
  Files your `.gitignore` excludes, files over 1 MB, dependency and cache folders (`node_modules`, `.venv`, ...),
  anything outside the working directory and anything sent over the network are not covered.
  Two sessions in one folder can edit the same files. Whole-turn recovery refuses overlapping turns when
  ownership is ambiguous, even after a newer client has moved a conversation to Trash and emptied it.
  For each new turn, `turns.sqlite3` in the private snapshot store records the private Git commit ID and the
  order of start and finish events. It contains no prompts, conversation titles or file contents.
  Removing the index disables automatic recovery of those turns. For older turns NOIC can check only the
  session records still available. Keep independent tasks in separate worktrees.
  When a file has become a directory, recovery checks its contents before replacing it. Move any ignored
  or unselected files aside first. Forcing a merge conflict does not override that check.
- **Local files.** `~/.noic` is private to you (mode 0700). Credentials (the sign-in and saved API keys) are
  stored in `~/.noic/auth.json` (mode 0600). Commands run as you, so they can read it too. Sessions in
  `~/.noic/sessions/` are plain text and contain everything the model saw, including any secret a command printed.
- **Native drafts.** Unsent message text is saved by default to plain text files under
  `~/.noic/native-drafts/`. Attachments, references and editor buffers stay in memory unless you confirm
  a complete copy. These `.copy` files are also unencrypted. They contain the selected message and its
  prepared attachments and quotes, or the text of an unsaved edit. They remain when you send a message,
  save the original file, or restart the app. Remove them individually in Settings → Drafts.
  Disabling local drafts stops draft reads and writes and leaves existing files in place.
- **Private snapshots.** The private snapshot store can contain file content from multiple sessions.
  [Test comparisons](test-review.md) follow the same exclusions as undo.
  Keep `NOIC_HOME` outside your project. If it is nested inside, new snapshots exclude the active profile,
  and comparisons and restores skip its paths even for older snapshots. Existing objects and logs remain on
  disk. Project Git settings are unchanged, and commands can still read those files.
- **ChatGPT sign-in.** Desktop sign-in opens the OpenAI authorization page in the system browser on request.
  The local service receives the callback on loopback. Windows using that service share the pending sign-in.
  Dismissing the dialog keeps it running. Cancelling stops the wait but cannot undo a completed sign-in or
  revoke access. Avoid sharing the authorization URL or callback URL.
  The optional **Verify ChatGPT reply** action in native connection settings or web model settings requires
  a separate confirmation. It sends the displayed prompt (`请只回复 OK。`) to the selected default model
  using the official ChatGPT account connection. This consumes quota. It includes no conversation history,
  tools, project files or custom instructions. It does not start an agent session or retry a failed request.
- **The browser interface is local.** `noic web` listens on 127.0.0.1 and answers only requests that carry the
  token in the address it prints. Whoever has that address while it runs can run commands as you.
- **MCP servers are yours.** They come from your own `config.json` or, in ACP sessions, from the connected client,
  never automatically from a repository. A call runs with your permissions like any other command. Client-supplied
  MCP connection details remain session-local; tool results can still contain secrets and become part of history.
- **ACP clients are trusted local applications.** `noic acp` accepts commands and session MCP servers from the
  client that started it. It adds no sandbox and does not use ACP permission prompts or a client's filesystem and
  terminal tools. Client-injected stdio MCP servers execute as you; an editor's approval UI is not a boundary around
  NOIC commands. See [acp.md](acp.md) for the supported capabilities and connection lifetime.
- **No telemetry.** NOIC sends no analytics or usage reports. Beyond the model service you configure and the MCP
  servers you add, network activity includes the following.
  - in the web and desktop interfaces, public web links in replies load site favicons from Google's favicon service
    (`https://www.google.com/s2/favicons`, sent with `no-referrer`; private/internal hosts, IP addresses and major code
    hosts are never sent, and model brand icons are bundled locally);
  - `noic models --sync`, when you run it, reads `model_catalog_url` (default `https://models.dev/api.json`; set it
    to `null` in `config.json` to disable);
  - explicit actions such as signing in, using Git remotes and downloading provider runtimes may access the network.

The native client and Electron shell do not check the upstream release feed.

- **Safety refusals stop the turn.** When a provider's safety classifier stops a response, nothing from that response
  is kept or run, and the request is not retried on another model.

To report a vulnerability, see [SECURITY.md](../SECURITY.md).

## Check local storage and old snapshots

In the native app open Settings → Storage. In the web client choose Settings → About → Check storage.
The same inspection is available from the CLI with `noic doctor --snapshots`. The check reports aggregates
and does not upload or remove files. Size estimates count regular files in the listed categories. They can
differ from allocated disk space, for example with compression or hard links. A partial result is a lower
bound. The inspection limits traversal to 200,000 entries and uses a six-second time budget. Retry after active
operations finish if a store is busy or unreadable.

A match means the active profile path appeared in reachable history or reflogs of a private snapshot store.
The check includes older per-session stores. It cannot rule out copies under a different name, unreachable Git
objects, command logs or independent backups. A match alone does not establish that credentials were present.
Keep profiles outside project roots. If a sensitive value could have been shared, revoke or rotate it with
the provider. Do not post your profile or raw snapshot store in a bug report.

To review ordinary maintenance, start with `noic gc --dry-run` and check the retention period. Running
`noic gc` can permanently remove old trash, orphaned traces, outputs, logs and stale stores for missing projects.
This operation leaves the history of live projects in place.

Attach drives containing workspaces first. Cleanup skips a missing project if its parent is unavailable, the
path is a dangling link, or no mount can be confirmed under `/Volumes`, `/media`, `/mnt` or `/run/media`.
It checks the directory identity and project marker again after measuring the store.

New stores record the parent directory's device and inode. A different parent, a project at the root of
a separate drive or an unreadable marker keeps the store out of cleanup. For older stores without this
marker, a custom mount point that remains visible while disconnected can still look like a deleted folder.
