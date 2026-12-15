# NOIC 原生桌面端（本地预览）

`native/` 用 Rust、eframe/egui 和 OpenGL 绘制窗口，不加载网页。`desktop/` 仍是可回退的 Electron 版本。

- 聊天通过随包的 Python 核心 `web --background` 访问回环 API 与事件流，共享 NOIC 的配置和会话。
  退出窗口不会中断正在运行的 Agent。设置中可选择已保存的连接或登录。
- 打开或创建会话后，从右上角「工作台」进入「会话变更」「项目文件」或「Git」。
  新建会话用 `⌘/Ctrl + N`，收起侧栏用 `⌘/Ctrl + B`，发送用 `⌘/Ctrl + Enter`。
- 内置核心为 `core/noic`，不需要另装 CLI。设置和会话在 `~/.noic/`，可用 `NOIC_HOME` 覆盖。
  可切换到本仓库的 NOIC Electron 版继续会话。两端均不读取或迁移上游 `~/.freehand/` 中的会话。

## 项目工作台

- 「项目文件」：进入文件夹，选择「编辑」或填写文件名后点击「新建文本」。按 `⌘S` / `Ctrl+S` 保存。
  支持不超过 2 MB 的 UTF-8 普通文件，保留原有 BOM、统一的换行格式和执行权限。二进制、混合换行、
  符号链接以及 `.git` 内的文件不在编辑范围。也可以调用本机已安装的外部编辑器。
- 保存时会复查文件版本。遇到外部修改，草稿会保留；先「复制全文」，再「放弃修改」以重读磁盘版本。
  草稿仅在内存中，切换会话、关闭工作台或退出应用前请保存或明确放弃。
- 「Git → 改动」：勾选用于批量暂存、取消暂存或丢弃未暂存修改。点击「工作区」「暂存区」分别查看差异。
  **「提交暂存区」提交整个暂存区**，并不只提交勾选项。「全部改动」菜单另有全量提交选项，包含未跟踪文件。
  提交、推送、丢弃等请求需确认。状态变化时刷新并重新核对；工作目录有运行中的会话时不能写入。
- 「Git」还提供分支、贮藏、工作树、远端管理、抓取、仅快进拉取及推送。远端操作沿用本机 Git 凭据；
  创建 PR 依赖 `gh` 或可用的比对页面。若有多个远端，先显式选择首次推送目标，再使用组合操作。
- 如果旧客户端有任务执行中，新窗口可能复用了旧服务。任务结束后重启新版客户端再使用写入功能。

## 绘图

「智能绘图」默认开启，悬停可读完整提示。发送普通文本时，将绘图格式偏好追加到该条消息，图型由模型选择；
关闭后不再追加。斜杠命令、纯图片消息不追加。该说明随消息保存，其他界面可能显示原文。
助手回复中的 `plantuml`、`puml` 和 `d2` 完整围栏可直接显示。出错时保留源码并可重试。

「本地图表」直接渲染源码，无需模型、网络、Docker 或另外安装 Java。可载入时序、架构、泳道流程、状态、
数据关系、依赖、思维导图、甘特图示例，点击图放大，可复制源码、复制图片、导出 PNG。

渲染路径：Rust → 私有 Unix 套接字 → 随包 Kroki → PlantUML（PNG）或 D2（SVG 在内存中转图片）。
按需启动，空闲两分钟或正常退出时回收；不调用外部渲染服务。限制为 64 KiB 源码、12 MiB 输出、800 万像素。
不支持外部资源。**离线渲染不等于离线推理**：聊天消息和上下文仍由所选模型服务处理。

## 本机构建

构建机需要 Python 3.12+、`uv`、Rust 1.88+、`curl` 和平台开发工具。macOS 使用 Xcode Command Line Tools。
Linux 需要 C/C++ 编译工具、图形库、`pkg-config`、桌面文件选择器和中文字体。已实测 Apple Silicon macOS；
另有 Intel Mac、Linux x86-64 / arm64 资源映射，尚未实测。构建时下载依赖并验证固定版本的渲染组件摘要。

在仓库根目录执行：

```sh
uv sync --extra dev
uv run --python 3.12 python native/bundle.py
```

产物为 `build/NOIC.app` 或 `build/NOIC/`，不要单独复制主程序。
打包时先在临时目录运行 `--check-install` 验证核心版本和 8 张示例图，成功才替换旧构建。
macOS 是本地临时签名，不是已公证发行版。分发前参见 [第三方组件说明](NOTICE.md)。

## 开发与验收

[NOIC 客户端性能基线](../docs/client-performance.md)：独立测量交互 CLI、单次命令、Electron 与 Rust。

```sh
uv run --python 3.12 python native/bundle.py --resources-only
cargo run --locked --manifest-path native/Cargo.toml
cargo test --locked --manifest-path native/Cargo.toml -- --include-ignored
cargo clippy --locked --manifest-path native/Cargo.toml --all-features --all-targets -- -D warnings
uv run python native/tests/window.py
```

窗口测试需要图形会话，使用临时工作区和脚本化本地模型，覆盖会话回放、绘图、编辑、暂存及提交确认。
深浅色截图在 `build/native-*.png`。Git 端到端测试只向临时目录中的裸仓库推送，不访问真实远端。

## 迁移范围

- 文件编辑和 Git 写操作已接入原生工作台，Electron 仍保留为回退入口。
- 不纳入 Rust 客户端的开发和验收范围：自动更新、内嵌终端。独立 CLI 和 Agent 执行命令的能力不受影响。
