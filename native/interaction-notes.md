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
