# NOIC 原生桌面端（本地预览）

`native/` 用 Rust、eframe/egui 和 OpenGL 绘制窗口，不加载网页。`desktop/` 仍是可回退的 Electron 版本。

- 聊天通过随包的 Python 核心 `web --background` 访问回环 API 与事件流，共享 NOIC 的配置和会话。
  退出窗口不会中断正在运行的 Agent。模型配置由[配置 Skill](../skills/noic-config/SKILL.md) 和配置文件管理。
- 打开或创建会话后，从右上角「工作台」进入「会话变更」「项目文件」或「Git」。
  新建会话用 `⌘/Ctrl + N`，收起侧栏用 `⌘/Ctrl + B`，`Enter` 发送，`Shift + Enter` 换行，仍支持 `⌘/Ctrl + Enter`。
- 右上角「•••」可添加图片、选择工作目录、查看模型；已有会话可在「模型与思考」里切换模型和思考强度。
  新对话未登录时会保留草稿。运行 `noic login` 登录，点击「刷新」后再发送。
- 内置核心为 `core/noic`，不需要另装 CLI。设置和会话在 `~/.noic/`，可用 `NOIC_HOME` 覆盖。
  可切换到本仓库的 NOIC Electron 版继续会话。两端均不读取或迁移上游 `~/.freehand/` 中的会话。

### 配置与登录

- 原生客户端不提供设置页。编辑 `~/.noic/config.json` 时只改需要的键；
  [配置示例](../skills/noic-config/config.example.json) 供首次配置参考，不要整份覆盖已有配置。
- 未安装 CLI 时，可在仓库根目录用 `build/NOIC.app/Contents/Resources/core/noic login` 登录。
  配置生效后用「••• → 刷新」并新建对话。现有会话保留各自的模型选择。
- 官方 OpenAI Responses 连接将 GPT 模型的 `-fast` 后缀转换为基础模型和快速档，
  不改写第三方网关的模型名。能否使用相应档位取决于账户和模型。

## 会话与项目

- 侧栏「项目」旁的「＋」只创建分类。点项目名新建会话，发送前可单独选择工作目录，不选则使用独立工作区。
  通过会话左侧的「···」移动会话；重命名或删除分类都不会改变工作目录或删除文件。未归类的会话显示在「未分类」。
  名称最多 64 个字符，不可重名或使用「未分类」。按回车提交有效名称，按 Esc 取消。删除分类需再次确认。
  分类保存在 NOIC 配置目录下的 `native-projects.json`，与 Web 项目列表独立。
- 在助手消息上点「引用」，拖选一段再点「添加选中内容」，可跨消息重复添加。逐段回复后一起发送。
  发送普通文本时附加「先复述再执行」偏好，悬停查看原文。它随消息保存，不强制拦截工具调用，
  也不等待二次确认。斜杠命令和纯图片不追加。
- 「进度悬浮窗」为独立置顶窗口，每两秒查询后台状态。执行中的会话优先显示，点标题回到会话。
- [DeepSeek 接入可行性和交互调研](interaction-notes.md)

## 双端实时会话

- 在右上角「••• → 复制 CLI 实时接续命令」复制 `noic --live --resume <会话 ID>`，在同一 `NOIC_HOME` 的终端中运行。
  原生服务在线时，普通 `noic --resume <会话 ID>` 和 `noic -c` 在没有模型覆盖选项时也会自动接入。
- 终端先开时使用 `noic --live`，发送首条消息后从客户端的未分类列表打开。两端同时打开时，发送、流式回复、
  工具和结束状态来自同一后台。终端断线后尝试补读事件，不重发消息。`/stop` 停止任务，`/exit` 仅退出终端。
- 共享模式用于文本交互。需要完整的本地快捷键、附件或内置指令时，用 `noic --local --resume <会话 ID>`。
  独立模式、未启动共享服务时的普通新会话和 `-p` 仍由本地执行，不承诺双向实时显示。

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

## 微澜 · 图文对话和工作副本

- 点击侧栏「图表」或「••• → 离线画布」试用退款流程图，无需登录。
  左上方菜单可切换 12 个独立示例。对话里的图表、代码和 diff 卡片可以直接复制、放大或编辑。
- 点图表「编辑」打开右侧画布与源码分屏，点图形进入全屏。代码工作台显示原文差异，窄窗口自动全屏。
  保存按钮「完成」和关闭编辑器都会把修改写到 `~/.noic/native-cards/`（支持 `NOIC_HOME`）。
  副本可能包含私有源码，按会话和内容区分，不改聊天原文、项目文件或发给模型的消息。
  工具栏可撤销、重做、恢复原文；「查看原文」可复制初始内容。修改真实文件请另用项目工作台。
- 简单 Mermaid 流程图（`flowchart` 或 `graph`，方向 LR、TD、TB，无环、最多 48 节点和 72 条边）
  支持拖动、双击改名、配色、添加节点与连线。文字和新增连接回写源码；位置、颜色等单独保存在副本。
  更复杂的语法交给通用 Mermaid 渲染器，不尝试从图片反推或重写源码。可复制图片、导出 PNG；
  本地生成的可编辑流程图还可导出 SVG。

### 本机渲染范围

| 围栏语言 | 渲染方式 |
|---|---|
| Mermaid / `mmd` | Rust 流程图画布或 mermaid-rs-renderer，非完整 Mermaid.js 语法 |
| PlantUML / `puml`、D2、C4PlantUML / `c4`、Structurizr、Ditaa | 随包 Kroki 和本地组件 |
| 其他识别出的 Kroki 类型（如 BPMN、Graphviz、Vega） | 仅源码卡片、编辑和复制，未内置对应引擎 |

只在助手回复形成完整围栏后渲染。失败时可改源码或重试，不回退到公共渲染服务。
配置 `"native_diagram_guide": false` 可关闭发送时附加的绘图偏好，不影响展示。斜杠命令和纯图片不追加。
聊天沿用原先的 PlantUML / D2 格式偏好；要让回复生成可拖动图，明确要求简单 Mermaid 流程图。

Kroki 使用私有 Unix 套接字，按需启动，空闲两分钟或正常退出时回收。无需另装 Java 或 Docker。
限制为 64 KiB 源码、12 MiB 输出、800 万像素，不支持外部资源。**离线渲染不等于离线推理**：
聊天消息和上下文仍由所选模型服务处理。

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
打包时先在临时目录运行 `--check-install` 验证核心版本和 12 张示例图，成功才替换旧构建。
macOS 是本地临时签名，不是已公证发行版。分发前参见 [第三方组件说明](NOTICE.md)。

## 开发与验收

[NOIC 客户端性能基线](../docs/client-performance.md)：独立测量交互 CLI、单次命令、Electron 与 Rust。

```sh
uv run --python 3.12 python native/bundle.py --resources-only
cargo run --locked --manifest-path native/Cargo.toml
cargo test --locked --manifest-path native/Cargo.toml -- --include-ignored
cargo clippy --locked --manifest-path native/Cargo.toml --all-features --all-targets -- -D warnings
uv run python native/tests/window.py
uv run python native/tests/tour.py
```

窗口测试需要图形会话，使用临时工作区和脚本化本地模型，覆盖会话回放、绘图、编辑、暂存及提交确认。
深浅色截图在 `build/native-*.png`。Git 端到端测试只向临时目录中的裸仓库推送，不访问真实远端。

`tour.py` 向隔离的原生窗口发送点击、悬停和键盘事件，不移动系统指针。默认依次运行深色和浅色，
覆盖项目分类、会话、画布、文件和 Git，检查弹窗边界、焦点、菜单返回及 800 × 530 小窗口布局。
每个主题用离线模型连续发送 15 轮，逐轮核对历史，重开后核对 30 条消息，不使用真实账号。
截图保存在 `build/native-{dark,light}-*.png`。使用 `NOIC_TOUR_QUICK=1 uv run python native/tests/tour.py dark`
可跳过截图快速复测深色界面。巡检不进行实际账号授权、系统文件选择或远端写入。

## 迁移范围

- 文件编辑和 Git 写操作已接入原生工作台，Electron 仍保留为回退入口。
- 不纳入 Rust 客户端的开发和验收范围：自动更新、内嵌终端。独立 CLI 和 Agent 执行命令的能力不受影响。
