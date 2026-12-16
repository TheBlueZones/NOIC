---
name: noic-config
description: 当用户要求配置 NOIC 的模型、第三方网关、登录方式、思考强度、主题或绘图偏好时使用。仅针对 NOIC，不管理其他客户端。
---

# 配置 NOIC

修改目标是运行 NOIC 的用户自己的 `config.json`。第三方只需拿到此 Skill 和同目录的
[config.example.json](config.example.json)，不要向对方提供真实配置文件、凭据或会话。

## 确认配置范围

1. 使用目标进程非空的 `NOIC_HOME`，否则用 `~/.noic/`。从 Finder 启动的应用不一定能看到终端变量。
   使用 `noic --version` 确认程序。若仅安装了 macOS 应用，可在终端使用应用包内的
   `NOIC.app/Contents/Resources/core/noic` 代替 `noic`。不要改 `~/.freehand/`。
2. 仅读取目标配置中涉及的字段，不输出整个文件。配置必须是合法的 JSON 对象；损坏、符号链接、
   目录归属不明或运行环境不一致时停止并提示用户。缺少配置文件时才用示例作起点。
3. 先确认要修改的字段、供应商和服务地址。已有 `gateway`、`active_connection` 或 `model_options`
   可能覆盖新模型；发生冲突时先确认目标，不要默默清空连接、重定向凭据或改写历史会话。

## 按请求修改

- **ChatGPT**：使用示例的官方地址和 `auth: "chatgpt"`。由用户在本机运行 `noic login` 完成授权。
  示例模型和 `max` 仅是示例；先核实账号可用的模型和强度，不确定就询问。普通请求用基础模型名；
  仅在用户要求且服务支持时使用快速档（基础模型名加 `service_tier: "priority"`）。
- **API 密钥**：官方 OpenAI 使用 `auth: "api_key"`，由用户执行 `noic login openai`。
  第三方服务须确认 HTTPS 地址、协议、模型 ID 和独立的密钥变量名。例如使用 Chat Completions 的网关：

  ```json
  {
    "provider": "openai-chat",
    "api_base": "https://gateway.example/v1",
    "model": "replace-with-model-id",
    "auth": "api_key",
    "api_key_env": "NOIC_GATEWAY_KEY"
  }
  ```

  不要照抄占位地址。由用户在本机运行 `noic login --key-env NOIC_GATEWAY_KEY` 交互录入；
  不要读取 `auth.json`，不要把密钥放进 JSON、对话或命令行参数。不要向第三方发送 ChatGPT 凭据。
- **外观与绘图**：`web_theme` 为 `system`、`light` 或 `dark`；`native_diagram_guide` 为布尔值，
  关闭后原生端仍渲染图表，只是不再附加绘图偏好。仅改主题时不要改模型、登录或地址。

## 保存与验收

仅合并用户授权的键，保留其余字段。已有文件先在本机私有目录备份，写入前复查原文件未变，
用同目录临时文件原子替换，目录权限 `0700`、文件权限 `0600`。不要把备份发给第三方。
重新解析 JSON 并核对目标键。失败时恢复本次备份，不覆盖并发修改。

由用户运行 `noic status` 检查登录；不回传邮箱、凭据或完整输出。在桌面右上角「••• → 刷新」后新建对话，
在「模型与思考」核对模型。已开启的会话可保留自己的选择。未获授权不要执行 `noic check` 或发送测试消息，
它们会使用真实模型。交付时说明修改了哪些键、是否只做了离线验证，以及如何回退。
