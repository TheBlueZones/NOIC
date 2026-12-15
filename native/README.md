# NOIC 原生桌面端（本地预览）

`native/` 用 Rust、eframe/egui 和 OpenGL 绘制窗口，不加载网页。`desktop/` 仍是可回退的 Electron 版本。

- 聊天通过随包的 Python 核心 `web --background` 访问回环 API 与事件流，沿用现有配置和会话。
  退出窗口不会中断正在运行的 Agent。设置中可选择已保存的连接或登录。
- 打开会话后，「工作台」可查看会话变更、项目文件、Git 状态及差异。工作台是只读的。
  新建会话用 `⌘/Ctrl + N`，收起侧栏用 `⌘/Ctrl + B`，发送用 `⌘/Ctrl + Enter`。
- 首次打开时不迁移数据。要切回原版，退出本应用并启动原 Electron 客户端即可。
  两端共用设置和会话，回退应用不会撤销你对项目或会话的更改。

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

```sh
uv run --python 3.12 python native/bundle.py --resources-only
cargo run --locked --manifest-path native/Cargo.toml
cargo test --locked --manifest-path native/Cargo.toml -- --include-ignored
cargo clippy --locked --manifest-path native/Cargo.toml --all-features --all-targets -- -D warnings
uv run python native/tests/window.py
```

窗口测试需要图形会话，使用隔离目录与脚本化本地模型，不调用真实模型。深浅色截图在 `build/native-*.png`。

## 迁移范围

- 待迁移：文件编辑和 Git 写操作。目前可通过原客户端使用。
- 不纳入 Rust 客户端的开发和验收范围：自动更新、内嵌终端。独立 CLI 和 Agent 执行命令的能力不受影响。
