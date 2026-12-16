# NOIC · IntelliJ IDEA 插件

一个需求对应一个开发项目。插件根据选中文件定位工作树；跨仓切换时保留该需求下的会话列表、
执行状态和文档。已有会话保持创建时的工作目录，新会话才使用当前工作树。不会修改 Git、需求档案或普通会话分组。

## 启用

1. 在仓库根目录执行 `python3 idea-plugin/build.py`。使用本机 IntelliJ IDEA 2026.2 的 SDK 和自带 JBR，
   可用 `IDEA_HOME` 指定其他安装包的 `Contents`。构建会用两个临时仓库和工作树做离线测试。
2. 在 IDEA 的「设置 → 插件 → 齿轮 → 从磁盘安装插件」选择 `build/NOIC-IDEA.zip`。
3. 在本机私有目录 `~/.noic/idea-plugin.json`（或通过 `NOIC_IDEA_CONFIG` 指定路径）配置需求根目录和允许跳转的文档域名，例如：

   ```json
   {
     "records_root": "~/work/requirements",
     "ticket_url_base": "https://tracker.example.invalid/requirement/",
     "ticket_label": "Requirement",
     "allowed_doc_hosts": ["docs.example.invalid", ".wiki.example.invalid"]
   }
   ```

   也可通过 `NOIC_RECORDS_ROOT` 单独覆盖 `records_root`。仓库内不硬编码任何工作目录或内部域名。
4. 打开「视图 → 工具窗口 → NOIC」，选择需求工作树里的源文件。选中不同仓库文件会更新当前工作树。
   共享工作树匹配到多个需求时，手动选择；同工作树内切换标签页会保留当前选择，点击刷新可重新选择。
5. 单击工作树复制新会话命令；单击会话复制 `noic --live --resume <ID>`。命令由你粘贴执行。
   终端需要支持 `--live` 的新版 `noic`。点击文档链接交给浏览器或 Obsidian 打开，仍需原账号的访问权限。

## 数据来源

- 读取 `<records_root>/{ing,todo}/<需求>/` 下的 `STATE.md` 主工单、`airecord/WORKTREES.md` 工作树路径列、
  `config.md` 的 Markdown 链接。未配置 `ticket_url_base` 时，识别 `**Requirement:** <ID>` 或 `**Ticket:** <ID>`。
- `config.md` 中仅放行 `allowed_doc_hosts` 配置的 HTTPS 域名，以及
  `obsidian://open?vault=...&file=...` 本地笔记链接。只跳转，插件不下载或回写正文。
- 工具窗可见时，选择文件立即更新，每 8 秒刷新一次。插件从 `~/.noic/sessions/` 读取未归档会话的目录、标题和状态，
  在 `~/.noic/idea-projects/<需求编号>.json` 原子更新工作树和会话 ID，并自动清理已移出 `ing`/`todo` 的旧索引。
  不会读取模型凭证或对话正文。IDEA、桌面端和 CLI 若指定 `NOIC_HOME`，应指向同一路径。
- 桌面端按索引显示开发项目。点项目标题在对应工作树新建会话，仍需通过目录信任检查。
  项目下的会话是跨仓视图，不改变普通侧栏里的手动分类。工作树已删除时，桌面端忽略该条失效索引。
