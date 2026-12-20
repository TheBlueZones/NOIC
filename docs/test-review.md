# Which files did a test run against?

A test result, a turn's changes and a later edit answer different questions. The native app and web UI
keep them separate when a session runs through the NOIC service. You can reproduce this with
[`scripts/try_noic.py`](../scripts/try_noic.py).

| Open | What you see |
| --- | --- |
| A command's details | The command, its reported result and available output |
| 本轮修改 / turn changes | The files at the start of the turn compared with its saved end |
| 核对当前文件 / compare with current files | The files immediately before that test command compared with a fresh snapshot |

In the demo, the saved turn fixes the boundary from `> 100` to `>= 100`. The comparison against the
passing test later shows just the second edit, `return 8` to `return 6`. A manual rerun fails at ¥99.

## Reading the result

- **Same** means the selected files match at the time you opened the comparison. Refresh it after editing.
- **Different** means at least one included file differs. The original test output is still historical.
- **Changed during the run** means the before and after snapshots differ. Generated files or another
  editor could have changed them. There is no single confirmed tested version.
- **Changed later in the turn** means the test ended before the final edit. This can happen even when
  the final message says the checks passed.
- **Unavailable** means NOIC cannot establish the comparison. Older conversations, disabled snapshots,
  interrupted commands and removed Git objects can all prevent a comparison.

A matching snapshot does not establish that the tests still pass. It does not record dependencies outside
the folder, environment variables, services, time or a file edited and reverted between samples.
A skipped test stays skipped. Inspect the command and its output, then rerun it when you need a fresh result.

## Scope and storage

NOIC recognizes direct invocations such as `python -m unittest`, `uv run pytest`, `cargo test`,
`go test`, `npm test` and `node --test`. Shell pipelines, command chains and custom wrappers can lack a
comparison even when output is visible. Commands you run in a separate terminal are outside the session.
The feature never reruns a command or sends a diff to a model.

Snapshots use the same file selection as undo. This excludes ignored files, dependency caches, large new
files over 1 MiB and the contents of nested Git repositories. A comparison does not decide who changed a
file. Use separate Git worktrees for independent edits. Keep the [profile](security.md) outside the project.
If nested, the active profile is excluded from new snapshots, comparison results and restores.
Use [`noic doctor --snapshots`](security.md#check-local-storage-and-old-snapshots) to check whether
earlier snapshots include the current profile's paths. The inspection leaves the snapshots intact.

The service writes Git objects in the private snapshot store under `$NOIC_HOME` (default `~/.noic`).
A temporary index keeps both the project's staging area and the undo index intact. Run records reference
these objects, so removing snapshot data may break past comparisons. Treat the profile as private.
There is no extra undo step or project commit. A long patch can be truncated in the viewer.

## 中文速查

- 点 **本轮修改** 看这一轮开始到结束时的差异。其他会话也可能在这个时间段里写入同一目录。
- 点某次测试旁的 **核对当前文件**，将命令开始前的版本与点击时的文件比较。继续编辑后需要刷新。
- **测试前后文件不同** 表示执行期间发生了变化。**测试后又有修改** 表示同一轮结束时已和测试时不同。
- 只比较快照覆盖的文件。忽略文件、新增的大文件、依赖、环境变量和外部服务都可能影响实际结果。
  旧记录、复合命令和快照丢失时可能无法核对。界面不会自动重跑测试。
- 建议把 `NOIC_HOME` 放在项目外。若放在项目里，新快照、差异对比和恢复会跳过当前配置目录。
  旧的快照对象和日志仍会保留，项目自身的 Git 和命令仍可读取这些文件。
  在「设置 → 存储」点「检查本机存储」，或用 `noic doctor --snapshots` 检查历史快照中是否有当前资料目录的路径。
  检查不会删除历史。路径已变更、日志中的内容和已不可达的 Git 对象不在检查范围内。

[Implementation](../src/freehand/checks.py) · [Integration tests](../tests/test_check_snapshots.py) ·
[Snapshot and undo code](../src/freehand/snapshots.py)
