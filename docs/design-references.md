# NOIC 的设计取舍

**在终端和桌面之间接着做同一件事，回来看得懂当时发生了什么。**

例如，终端里复现了运费错误，桌面上通过了测试，另一个会话随后又改了运费。
用户需要知道哪次修改通过了测试、现在的文件和当时差多少，以及该在哪个目录继续。
[免登录演示](../scripts/try_noic.py)可以复现这个过程。

## 调研边界

2026 年 12 月 19 日，用 GitHub 仓库搜索 `stars:>=10000 is:public fork:true`，
按创建日期分段翻页并按仓库 ID 去重。开始、结束的搜索总量和去重结果均为 5,926。
其中 5,925 个超过一万星，1 个正好一万星。GitHub 搜索索引会变化。

将 GitHub 标注的许可证标识与 [SPDX 列表](https://spdx.org/licenses/) 的 OSI 批准字段精确匹配，
4,360 个符合，其中 4,132 个未归档。其余 1,566 个单列，包含多许可证、未标注和内容许可等情况。
Git、Zed 和 Neovim 就需要另读许可证。星数反映关注度，不能证明某项设计有效，也不能授予复用权。

全部仓库用于元数据筛查，5,920 个有可读的默认 README。另 6 个没有返回默认文件，计算比例时排除。
下文是另外挑选的 20 个万星项目和 NOIC 作者自己的会话插件，按具体问题查看源码或文档。
这些选择有意偏向开发者工具。每一项都可以回查原项目，NOIC 的实现与测试在本仓库内。

## 先让访客试一次

4,131 个未归档、许可证直接匹配且有 README 的项目中，有 218 个在名称、简介或主题中出现
coding agent、Claude Code、AI 编程等开发助手相关词。这里也包括教程、插件和工具集。
在这 218 份 README 中，207 份有围栏代码块，109 份在前 60 行出现，161 份提及安全、隐私或权限。
代码块可能只是配置或输出，关键词也可能只出现在链接里。

这组项目更新、更长，直接和所有其他项目比较容易夸大差异。只看 2025 和 2026 年创建的项目，
按创建年份和 README 长度分层（以 100、200、400、800 行分界），按相关组在各层的占比加权。
195 个相关项目和 463 个其余项目均落在两组都有样本的 10 层中。

| 可观察特征 | 开发助手相关 | 其余项目加权后 |
| --- | ---: | ---: |
| 前 60 行出现围栏代码块 | 51.3% | 38.9% |
| 提及演示、截图或在线体验 | 67.2% | 65.4% |
| 提及安全、隐私或权限 | 74.9% | 70.1% |

这是一次中英文关键词观察。按去掉 HTML 注释后的文本计行，不推断收获星标的原因。
对 NOIC 更有用的检验是，第一次来的人能否在没有账号的情况下跑通一个真实任务。
[首页](../README.zh-CN.md)先给出可运行的示例和预期结果，在登录前说明权限，复杂配置单独查阅。

## 切换任务时先看需要回应的会话

沿用用户熟悉的一列侧栏。等待、运行、未读和普通历史互斥，置顶独立。
有大量后台任务时，筛选仍然保留完整的项目树。快捷键按当前可见顺序分配。
不同时引入看板、第二条项目栏和通知中心，以免同一任务出现更多副本。

[排序和已读状态](../native/src/recent.rs) · [侧栏](../native/src/sidebar.rs) ·
[侧栏交互测试](../native/tests/probe/interactions/navigation.rs)

- [TheBlueZones/noic-dsh-plugins][1] · `client.js` 第 198 行。按等待、运行、未读、最近的顺序归组。
  沿用插件原有的优先级。置顶独立，同一会话只占一个快捷键。
- [microsoft/vscode][2] · `agentSessionsViewer.ts` 第 1854 行。需要用户输入的会话排在普通活动之前。
  源码位于 `src/vs/workbench/contrib/chat/browser/agentSessions/`。
  区分需处理和运行中，避免让用户翻找正在等人的任务。
- [anomalyco/opencode][3] · `status.rs` 第 37 行。列表和其他入口共用状态，并预先汇总活动。
  源码位于 `packages/desktop/apps/desktop/src/session/meta/`。
  复用会话状态和最近活动，列表刷新不读取每条消息正文。
- [pingdotgg/t3code][4] · `SidebarThreadGroup.tsx` 第 89 行。折叠分组后仍然提示最紧急的状态。
  收起最近会话后保留数量，避免在每一行叠加一串徽标。
- [earendil-works/pi][5] · `Row.tsx` 第 1 行。空闲时减少装饰，失败和新回复有不同提示。
  状态文字配合色彩，已读的失败仍可识别。
- [OrchestratorInc/agent-orchestrator][6] · `list_page.go` 第 83 行。同一更新时间的记录按稳定键排序。
  源码位于 `backend/internal/service/session/`。
  消除同一秒内多条记录顺序抖动，让数字切换可预测。
- [BloopAI/vibe-kanban][7] · `WorkspacesSidebar.tsx` 第 24 行。工作区一行可同时携带运行、改动和待处理状态。
  提醒同目录并行编辑，提供工作树入口。保留一个侧栏。

## 别把还没发的话弄丢

原生端按会话保存最多 2 MiB 的输入正文。附件、引用和长粘贴生成的附件只留在内存。
两个窗口改动同一草稿时，暂停覆盖，让用户预览本窗口和磁盘版本，再选择保留一份或合并。
确认时在文件锁内重新比较磁盘内容，写入前再次检查本机草稿设置。切换对话会清除上一份草稿的撤销记录。
默认启用，本机明文，可关闭。关闭后保留已有文件。恢复不会触发发送。

[草稿存储](../native/src/drafts.rs) · [冲突处理与测试](../native/src/draft_review.rs) · [发送确认和恢复](../native/src/app.rs)

- [zed-industries/zed][8] · `draft_prompt_store.rs` 第 28 行。草稿以对话标识为键单独读写。
  保存正文，空白对话还要区分项目和目录。
- [cline/cline][9] · `use-prompt-draft.ts` 第 27 行。更新草稿前校验当前值与预期是否匹配。
  窗口间比较上次保存的内容，晚到的发送确认不能删掉别处的新内容。
- [ccch1mneyyy/dsh-Go][10] · `draft_store.dart` 第 107 行。短延迟写入，允许主动刷新。
  输入后约 450 毫秒写入，切换或退出时主动保存。
- [openai/codex][11] · `draft_state.rs` 第 18 行。导入正文时显式处理命令前缀。
  恢复文字只填回输入框，绝不自动提交命令。
- [signalapp/Signal-Desktop][12] · `getDraftPreview.preload.ts` 第 16 行。文字与附件草稿分开处理。
  原生端只持久化未发正文，图片、引用和文档不写入文字草稿。
- [neovim/neovim][13] · `recover.txt` 第 8 行。恢复机制要交代能找回什么。
  界面区分已恢复、已暂存和冲突，说明磁盘明文与容量上限。

## 让历史结论可以复查

命令输出、整轮差异、测试开始时与当前文件的差异分别展示。
核对时不重新执行命令。执行期间的文件变化、未识别的统计和缺失的快照都有单独提示。
处理长日志时只在展开后显示实时预览。停止命令不会把部分输出记作成功。

[使用与限制](test-review.md) · [测试记录](../src/freehand/checks.py) ·
[快照回归](../tests/test_check_snapshots.py) · [浏览器回归](../tests/test_web_check_snapshots.py)

- [microsoft/FreeHand][14] · `snapshots.py` 第 1 行。同一目录的会话共享私有 Git 快照存储。
  保留现有撤销语义，额外记录测试命令的文件版本。
- [google-gemini/gemini-cli][15] · `checkpointing.md` 第 31 行。对话历史和私有 Git 快照分开存放。
  仅在本机关联会话与测试，不改变项目提交历史。
- [git/git][16] · `git-write-tree.adoc` 第 16 行。可以把索引内容记录成树对象。
  用临时索引记录文件，项目暂存区与撤销索引不变。
- [rust-lang/cargo][17] · `mod.rs` 第 42 行。构建指纹难以覆盖所有环境状态。
  文件相同只表示覆盖范围内暂未发现差异，不保证复测通过。
- [pytest-dev/pytest][18] · `exit-codes.rst` 第 6 行。失败、执行中断与未收集测试是不同结果。
  保留原始输出，缺统计时不凭退出码宣布全部通过。
- [microsoft/playwright][19] · `workbench.tsx` 第 126 行。用户选中的具体操作决定当前查看的内容。
  按工具次序和命令摘要匹配测试，同一命令执行两次也能分开核对。
- [Aider-AI/aider][20] · `lint-test.md` 第 61 行。显式命令可以复现一次验证。
  支持复制测试命令，不在对比时自动重新执行。
- [cline/cline][21] · `checkpoints.mdx` 第 37 行。大型仓库的频繁快照会增加时间和存储成本。
  只为可识别的直接测试命令记录边界，复合命令保留历史输出。
- [laurent22/joplin][22] · `RevisionService.ts` 第 38 行。缺少历史时需要明确处理原始版本。
  旧记录没有对应快照时给出提示，避免用当前目录冒充历史结果。

## 下一次如何判断是否有改进

1. 在干净环境里运行一次演示，确认可以从真实输出解释两次失败和一次通过。
2. 同时打开 30 轮对话和多个运行中的会话，验证筛选、按编号切换、重开和恢复草稿。
3. 在大型仓库测量有无快照时的等待时间和磁盘占用，再决定是否扩展到更多命令。
4. 在 Apple Silicon 真机上复查首次登录、输入法、粘贴和系统签名提示。构建机通过不能替代这些检查。

[1]: https://github.com/TheBlueZones/noic-dsh-plugins/blob/4fd495a8adfb/packages/dsh-inline-sessions/client.js#L198
[2]: https://github.com/microsoft/vscode/tree/efda38e70c05a91a89e6d8261990aa2463b935bd
[3]: https://github.com/anomalyco/opencode/tree/1cba60e411ff4d8b83444803176195af35e976c9
[4]: https://github.com/pingdotgg/t3code/blob/b7d2c80ab99f/apps/web/src/components/sidebar/SidebarThreadGroup.tsx#L89
[5]: https://github.com/earendil-works/pi/blob/8227aaf8f2bf/apps/p2/plugins/sessions/sidebar/Row.tsx#L1
[6]: https://github.com/OrchestratorInc/agent-orchestrator/tree/a1c85c979a251d0e60cc0fade7b91aca059a4f52
[7]: https://github.com/BloopAI/vibe-kanban/blob/09576b3e6589/packages/ui/src/components/WorkspacesSidebar.tsx#L24
[8]: https://github.com/zed-industries/zed/blob/ea378e1a69fa/crates/agent_ui/src/draft_prompt_store.rs#L28
[9]: https://github.com/cline/cline/blob/9989d14323e8/apps/examples/desktop-app/webview/hooks/use-prompt-draft.ts#L27
[10]: https://github.com/ccch1mneyyy/dsh-Go/blob/f5fd6e51f97f/app/lib/state/draft_store.dart#L107
[11]: https://github.com/openai/codex/blob/8aedba0c4f5e/codex-rs/tui/src/bottom_pane/chat_composer/draft_state.rs#L18
[12]: https://github.com/signalapp/Signal-Desktop/blob/2ad75a9dd52d/ts/util/getDraftPreview.preload.ts#L16
[13]: https://github.com/neovim/neovim/blob/0c941b03320b/runtime/doc/recover.txt#L8
[14]: https://github.com/microsoft/FreeHand/blob/e4bfb390e25f/src/freehand/snapshots.py#L1
[15]: https://github.com/google-gemini/gemini-cli/blob/84cf74b131c2/docs/cli/checkpointing.md#L31
[16]: https://github.com/git/git/blob/2b8f67cf0262/Documentation/git-write-tree.adoc#L16
[17]: https://github.com/rust-lang/cargo/blob/9b86efbd066f/src/compiler/fingerprint/mod.rs#L42
[18]: https://github.com/pytest-dev/pytest/blob/6fe3bfc970f9/doc/en/reference/exit-codes.rst#L6
[19]: https://github.com/microsoft/playwright/blob/e9e9edc4517c/packages/trace-viewer/src/ui/workbench.tsx#L126
[20]: https://github.com/Aider-AI/aider/blob/5dc9490bb35f/aider/website/docs/usage/lint-test.md#L61
[21]: https://github.com/cline/cline/blob/9989d14323e8/docs/core-workflows/checkpoints.mdx#L37
[22]: https://github.com/laurent22/joplin/blob/ea9fdf338c34/packages/lib/services/RevisionService.ts#L38
