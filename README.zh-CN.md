<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="src/freehand/web/logo-on-dark.svg?v=noic-1">
    <img src="src/freehand/web/logo-on-light.svg?v=noic-1" alt="NOIC" width="172">
  </picture>
</p>

<p align="center">
  <strong>终端里开始，桌面上继续。测试通过后，哪些文件又改了？</strong>
</p>
<p align="center">
  <a href="README.md">English</a> · 简体中文 · <a href="#免登录体验">免登录体验</a> ·
  <a href="native/README.md">Mac 客户端</a> · <a href="docs/security.md">安全说明</a> ·
  <a href="LICENSE">MIT</a>
</p>

NOIC 是一款面向 macOS 和 Linux 的编程助手。终端和桌面可以接着同一个会话工作。
哪怕另一个会话后来改过同一目录，你也可以查到某次测试对应的文件版本。

## 刚才通过的测试，测的是哪个版本？

店铺规定满 100 元免运费，刚好 100 元的订单却收了 8 元。助手改了一个字符，三项测试都通过了。
后来，有人把基础运费改成了 6 元。

![从临界值修复到后续运费变化的三次测试](docs/assets/test-review.zh-CN.svg)

在通过的那次测试旁点 **核对当前文件**，可以看到 `return 8` 变成了 `return 6`。
点 **本轮修改**，依然只看到 `> 100` 改成了 `>= 100`。展开测试结果可以复制命令，自己决定何时复测。

## 免登录体验

**已装 Mac 原生版？** 在新对话里点 **免登录体验**，或从右上角 **••• → 测试核对示例** 进入。
试着把运费改成 6、8 或 10 元，核对文件后再重新计算。示例只在本机演算，不创建会话或访问项目。

**想实际运行测试？** 在 macOS 或 Linux 上准备好 [uv](https://docs.astral.sh/uv/)、Git 和 Bash。首次运行会下载 Python 和依赖。

```sh
git clone --branch noic-v0.3.1 --depth 1 https://github.com/TheBlueZones/NOIC.git
cd NOIC
uv run --locked --python 3.12 python scripts/try_noic.py
```

[示例脚本](scripts/try_noic.py)用本机脚本模拟模型回复，实际启动终端和桌面后台服务，在临时项目中修改文件并运行测试。
你会依次看到 100 元用例失败、三项全部通过、后续改动导致 99 元用例失败。最后一行以 `PASS` 开头。
无需登录，不消耗模型额度，退出时删除临时会话和文件。

## 用在自己的项目里

**模型可以直接用你的系统权限执行命令，执行前没有逐条确认。** 聊天内容与所需上下文会发送给选定的模型服务。
使用前请阅读[安全说明](docs/security.md)。不熟悉的项目建议放进[容器](docs/container.md)或虚拟机。

在上面克隆的仓库中安装命令行工具。

```sh
uv tool install --python 3.12 .
noic login                  # 登录 ChatGPT。如需使用 API Key，运行 noic login openai
cd /path/to/your/project
noic --live
```

发送第一条消息后，在客户端打开同一会话，也可以运行 `noic web` 在浏览器里查看。
用 `noic sessions --all --search "运费"` 从标题、目录和对话正文中找回会话编号。
用 `noic --live --resume ID` 从其他终端接入。实时模式下，`/exit` 退出终端，`/stop` 中断任务。
浏览器的本机访问地址包含授权令牌，请勿分享。

| 入口 | 启动方式 | 适合做什么 |
| --- | --- | --- |
| 终端 | `noic` 或 `noic --live` | 直接在项目里开发，按需接入共享会话 |
| 浏览器 | `noic web` | 查看项目文件、命令和测试后的差异 |
| [原生预览版](native/README.md) | `uv run --python 3.12 python native/bundle.py` | 中文桌面界面，自带 CLI |
| [Electron](desktop/README.md) | Node 22.12+，`cd desktop && npm ci && npm start` | 在桌面窗口使用 Web 界面 |

Apple Silicon（Apple 芯片）版需要 macOS 13 或更高版本。GitHub 预发布**草稿**会列出本次签名、公证状态和构建记录。
按[安装与自检](native/README.md#安装与自检)核对下载文件。
看不到草稿时可[从源码构建](native/README.md#本机构建)。再分发前请阅读[组件说明](native/NOTICE.md)。
首次打开 Mac 应用时，点击 **使用 ChatGPT 登录**，在浏览器里完成授权。登录后草稿不会自动发送。
也可以从 **••• → 复制登录命令** 获取内置 CLI 的完整路径。
登录后要确认能收到回复，可点 **设置 → 连接 → 验证 ChatGPT 回复…**。
确认后只发出界面显示的一句提示，会使用账号额度，不携带会话、项目文件或工具。

## 多个会话一起工作

- **先看需要你处理的任务。** 最近会话可按运行中、需处理、未读筛选。按住 ⌘ 或 Ctrl 查看数字快捷键。
  同一条会话出现在多个位置时，只占一个编号。
- **查清楚每次执行的结果。** 展开命令可看实时输出。历史改动和测试后的变化分别查看。
  [核对范围](docs/test-review.md)列出了快照缺失、排除文件等限制。
- **把并行编辑分开。** 同一目录有其他会话在运行时，可直接查看工作树，在另一个目录新建对话。
  单独创建对话分支仍会共用原目录。
- **下次接着写。** 原生端默认在 `~/.noic/native-drafts/` 以明文保存未发送的正文。
  要保留附件、引用或工作台里未保存的编辑，可到 **设置 → 草稿 → 完整副本** 手动确认。
  副本同样是明文，保留到手动删除。关闭 **本机保存文字草稿** 会停止读写，已存文件保留。

## 仓库中的项目

| 项目 | 目录 | 说明 |
| --- | --- | --- |
| NOIC 主体 | `src/`、[`native/`](native/README.md)、[`desktop/`](desktop/README.md) | 终端 CLI、Web 界面、Mac 原生端与 Electron 客户端 |
| [NOIC · IntelliJ IDEA 插件](idea-plugin/README.md) | `idea-plugin/` | Java IDE 插件，按需求关联工作树、文档与 NOIC 会话 |
| [Call Chain Viewer](call-chain-viewer/README.md) | `call-chain-viewer/` | 本地优先的 JACG Java 调用链与影响面分析查看工具 |

## 继续了解

其他语言的快速入门 · [Español](README.es.md) · [Français](README.fr.md) · [日本語](README.ja.md) ·
[한국어](README.ko.md)

[命令与模型服务](docs/usage.md) · [配置](docs/config.md) · [编辑器接入](docs/acp.md) ·
[设计取舍](docs/design-references.md) · [参与开发](CONTRIBUTING.md) · [获取帮助](SUPPORT.md)

NOIC 基于 [Microsoft FreeHand](https://github.com/microsoft/FreeHand) 独立开发。
命令为 `noic`，数据保存在 `~/.noic`，内部 Python 包沿用 `freehand` 名称。
详见 [MIT 许可证](LICENSE)和[第三方声明](THIRD_PARTY_NOTICES.md)。
