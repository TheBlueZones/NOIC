# NOIC 原生客户端接入与交互调研 · 2026-12-15

## DeepSeek SuperAgent

**保留已有 DeepSeek 模型连接，暂不承诺 SuperAgent 内容同步。**

- [官方接入指南](https://api-docs.deepseek.com/zh-cn/)说明可通过兼容接口调用模型。
  NOIC 已在 `src/freehand/session.py` 的 `SERVICES` 中注册 DeepSeek，普通模型调用不需要另接 SDK。
- [对话接口](https://api-docs.deepseek.com/zh-cn/api/create-chat-completion)接收应用传入的消息。
  在官方 API 文档中搜索 `SuperAgent` 未找到匹配项，
  尚未核实托管任务列表、历史会话、进度订阅或产物下载接口。
  不能据此断定接口不存在，亦不能把 API Key 视为读取个人应用会话的授权。
- [DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness) 公开了本地插件机制，
  与托管产品的会话授权是两个问题。若要复用内容，先确认官方导出样例，再按用户选择导入文件；
  仅在有官方授权、稳定的任务 ID 和增量接口后考虑同步。不抓取登录态，不自动上传历史。

## 值得引入的交互

按个人跨仓开发的使用频率排序。以下为候选，不自动纳入实现范围。

- **高** · [Pi](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/usage.md)
  排队消息可撤回编辑，修改补充条件时不必打断正在执行的工具。
- **高** · [Codex](https://developers.openai.com/codex/app-server/)
  从指定消息分叉，在同一需求下并排比较两种实现，不覆盖原会话。
- **中** · [OpenCode](https://github.com/anomalyco/opencode/blob/v2.5.1/packages/cli-rs/docs/architecture.md)
  在会话菜单复制终端接续命令，直接订阅同一任务，省去手抄 ID。
- **中** · [Pi 消息树](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/keybindings.md)
  按提问和工具步骤跳转长会话，定位上次决策，避免滚动查找。

## 客户端交互案例索引

以 `~/projects/open-source/` 为本地根目录。下表按「仓库目录、提交、仓库内路径」定位阅读入口。
部分项目只检出相关子目录。版本号用于复查代码，不代表已运行或实测这些产品。

### 侧栏与会话层级

NOIC 保留点项目名新建会话，用独立箭头折叠。把常驻的行首菜单移到行尾，悬停、键盘聚焦或菜单打开时显示。
右键打开同一菜单，避免每行重复显示操作图标。标题左边缘保持固定。

| 仓库 | 提交 | 阅读入口 | 关注点 |
|---|---|---|---|
| opencode | `53d1eabb61` | `packages/app/src/pages/layout/sidebar-items.tsx` | 悬停后显示操作 |
| orca | `bf0ca3cc` | `src/renderer/src/components/sidebar/hidden-projects/HiddenProjectsSectionSurface.tsx` | 键盘焦点 |
| OpenHands | `20ea01a` | `src/components/features/sidebar/sidebar-projects.tsx` | 折叠箭头与右键菜单 |
| open-webui | `f8e9e6c` | `src/lib/components/layout/Sidebar/RecursiveFolder.svelte` | 目录树与行内编辑 |
| openclaw | `10cc493` | `ui/src/pages/sessions/custom-groups.ts` | 自定义分组 |

### 输入与停止

NOIC 按当前草稿切换发送和停止。快捷键只决定本次发送方式，不能改变之后消息的行为。
保留中文输入法选词、换行和按键防重复，不照搬终端的按键布局。

| 仓库 | 提交 | 阅读入口 | 关注点 |
|---|---|---|---|
| opencode | `53d1eabb61` | `packages/app/src/components/prompt-input-v2.tsx` | 忙时空草稿显示停止 |
| FreeHand | `aa1bace` | `src/freehand/web/app.js` | 网页端 Enter 与组合键 |
| pi-mono | `8a7b0c03d` | `packages/coding-agent/docs/usage.md` | 本轮补充与后续任务 |
| codex | `58c431d` | `codex-rs/tui/src/bottom_pane/chat_composer.rs` | 快捷键与长按保护 |
| aider | `5dc9490` | `aider/io.py` | 终端多行输入 |
| continue | `5522c6f` | `gui/src/components/mainInput/InputToolbar.tsx` | 输入工具栏与修饰键 |
| kilocode | `21a1e76` | `packages/kilo-vscode/webview-ui/src/components/chat/PromptInput.tsx` | 发送与终止 |
| vscode-copilot-chat | `5863f5a` | `src/extension/chat/vscode-node/chatHookService.ts` | IDE 扩展侧事件处理 |

### 任务进度与消息队列

NOIC 在对话末尾展示进度。只统计明确延后的消息，不把等待模型读取的本轮补充算进去。
可编辑队列、重排和跨重启恢复是研究方向，尚未纳入本次交互。

| 仓库 | 提交 | 阅读入口 | 关注点 |
|---|---|---|---|
| cline | `df56020` | `apps/vscode/webview-ui/src/components/chat/chat-view/components/layout/QueuedPrompts.tsx` | 计数 |
| DeepSeek-Harness | `d87fa15` | `packages/client/ui-conversation/src/client/queue/QueueDock.tsx` | 空队列隐藏 |
| goose | `aef2817` | `ui/desktop/src/components/MessageQueue.tsx` | 队首预览和编辑 |
| Roo-Code | `b867ec9` | `webview-ui/src/components/chat/QueuedMessages.tsx` | 编辑和移除 |
| zed | `329ef48` | `crates/agent_ui/src/conversation_view/message_queue.rs` | 消息状态与避免重复发送 |
| gemini-cli | `35d7eb3` | `packages/cli/src/ui/hooks/useMessageQueue.ts` | 空闲后处理队列 |
| qwen-code | `cd24b5b` | `packages/cli/src/ui/opentui/queued-message.tsx` | 限制可见消息条数 |
| crush | `dbbabb6` | `internal/ui/model/prompt_queue.go` | 合并已确认与本地待确认消息 |
| cherry-studio | `0e8034f` | `src/main/ai/ComposerFollowupQueueService.ts` | 后续消息缓存 |

### 只参考公开行为记录

以下两个入口用于查产品行为和边界案例，不能据此推断完整客户端内部实现。

| 仓库 | 提交 | 阅读入口 | 关注点 |
|---|---|---|---|
| claude-code | `6db6a63` | `CHANGELOG.md` | 窗口重载后的待发消息 |
| copilot-cli | `dbd7932` | `changelog.md` | 取消、超时与待发消息 |
