# NOIC 客户端性能基线

只测试 NOIC 仓库中的三种入口。Electron 是本仓库的对照实现，不会启动或替换独立的 Freehand 项目。
基准工具按需运行，不随应用启动，不安装全局 CLI，不修改已安装的应用、登录状态或历史会话。

## 如何复测

在仓库根目录操作。需要图形会话、Python 3.12、uv、Rust 1.88+ 和 Node.js 22.12+。
准备依赖和构建资源时需要网络。已验证 Apple Silicon macOS。

```sh
uv sync --extra dev
npm ci --prefix desktop
uv run --python 3.12 python native/bundle.py --resources-only
uv run --python 3.12 python scripts/client_baseline.py
```

更改 Python 核心后重新构建资源。脚本会编译带窗口测试探针的 Rust release 程序，不覆盖 `build/NOIC.app`。
测试期间会短暂显示桌面窗口，保持前台负载、供电、屏幕及缩放设置一致，不操作测试窗口。

只测 CLI 不需要桌面进程或 Rust 编译器，需先准备好随包核心：

```sh
uv run --python 3.12 python scripts/client_baseline.py --clients cli print --runs 8
```

每次完整运行生成 `build/noic-perf/<UTC 时间>.json`。`samples` 是每轮观测值，`summary` 是中位数和
最近秩 P95。默认各 8 次时，P95 就是本批最大值，不能据此推断长期尾延迟。

## 采集口径

- 轮换启动顺序，逐个运行。每个样本使用独立临时用户目录、配置、空会话和本地脚本化模型。
  所有端共用 `build/native-resources/core/freehand`。不清除操作系统缓存，因此测的是新进程启动，
  不是重启电脑后的冷启动。测试不依赖用户账号，不请求真实模型。
- `ready_ms`：启动到交互 CLI 的 100×30 伪终端出现输入提示，或桌面端已收到可用的会话概览。
  不等欢迎动画结束，不等同于首个像素显示时间。Electron 用仓库源码入口，Rust 用带验收探针的优化构建。
- `idle_rss_mib`：就绪后静置 2 秒，再采样 2 秒，取末次 RSS 总和。桌面含独立 Python 服务与应用子进程，
  `client_rss_mib` 排除独立服务。CLI 不含终端模拟器。RSS 可能重复统计共享页，不等于独占物理内存。
- `idle_cpu_pct`：两次进程 CPU 累计时间之差除以实测间隔，100% 表示一个逻辑核。短窗口内的零值仅表示
  低于采样分辨率。进程集合改变时本次测量报错，不把不完整的统计计为零。
- `reply_ms`：发出统一测试消息到客户端收到固定短回复的时间，含新会话初始化、回环通信和客户端处理，
  不代表在线模型首字时间或完整绘制耗时。关闭智能绘图附加提示，不触发 Kroki。
- `print.total_ms`：非交互 CLI `-p` 从启动至返回同一条回复并退出的总耗时，不能与交互启动时间直接比较。

配置、凭据、会话内容、进程命令行和完整本机路径不会写入报告。每个桌面样本退出时只关闭该样本的临时服务。
本基线不改变日常应用的数据目录；需要并行隔离日常配置时，单独为 NOIC 进程指定 `FREEHAND_HOME`。

## 首份基线 · 2026-12-15

被测 NOIC 代码 `2e3b905`，macOS arm64（Darwin 25.2.0），Electron 45.3.4，Rust release。
每种模式 8 次，按默认采样参数执行。表中耗时单位为毫秒，以「中位数 / 最大值」表示；资源列为中位数。

| 入口 | 就绪耗时 | 空闲总 RSS（MiB） | 不含独立服务的 RSS（MiB） | 空闲 CPU | 离线短回复耗时 |
|---|---:|---:|---:|---:|---:|
| CLI 交互 | 188 / 783 | 61.2 | 61.2 | 1.22% | 69 / 136 |
| Rust | 1059 / 3027 | 237.3 | 188.9 | 低于采样精度 | 47 / 58 |
| Electron | 1351 / 1722 | 491.8 | 444.8 | 9.09% | 73 / 83 |

CLI `-p` 独立进程总耗时：中位数 241 ms，最大值 422 ms。
Rust 在 8 轮中每轮空闲总 RSS 均低于 Electron，中位数低 51.7%。就绪时间有 7 轮更短，
但最慢一次高于 Electron。本批结果仅用于对照，不代表发布包、长会话、持续负载或绘图场景。
