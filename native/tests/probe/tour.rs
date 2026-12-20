//! Send real egui press/release events to visible controls in an isolated, scripted window.
use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2};
use std::path::Path;

#[path = "draft_race.rs"]
mod race;

#[derive(Default)]
pub(in crate::app) struct Tour {
    #[cfg(target_os = "macos")]
    pub(super) text_input: mac_input::Stage,
    next: usize,
    skipped: usize,
    clicks: usize,
    views: usize,
    submitted: usize,
    events: Vec<Event>,
    drops: Vec<egui::DroppedFile>,
    press: Option<Pos2>,
    drag: Option<Pos2>,
    release: Option<Pos2>,
    delay: u8,
    retries: u8,
    capturing: bool,
    pub(super) preview_busy: bool,
    settle_until: Option<f64>,
}

impl Tour {
    fn next_pointer(&mut self) -> bool {
        if let Some(pos) = self.press.take() {
            self.events.push(button(pos, true));
            // A busy compositor can take longer than egui's click timeout between input batches.
            if self.drag.is_none() {
                self.events.push(button(pos, false));
            }
            return true;
        }
        if let Some(pos) = self.drag.take() {
            self.events.push(Event::PointerMoved(pos));
            self.release = Some(pos);
            return true;
        }
        if let Some(pos) = self.release.take() {
            self.events.push(button(pos, false));
            return true;
        }
        false
    }

    fn press_key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.events.push(Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
        }
    }

    pub(in crate::app) fn input(&mut self, input: &mut egui::RawInput) {
        if std::env::var_os("NOIC_UI_TOUR").is_some() {
            // Only the isolated tour owns this window's pointer between a press and its release.
            input.events.retain(|event| {
                !matches!(
                    event,
                    Event::PointerMoved(_)
                        | Event::PointerGone
                        | Event::PointerButton { .. }
                        | Event::MouseWheel { .. }
                )
            });
        }
        // Deliver Return in the very same input batch as the real AppKit commit.
        #[cfg(target_os = "macos")]
        if input
            .events
            .iter()
            .any(|e| matches!(e, Event::Ime(egui::ImeEvent::Commit(_))))
            && self.text_input.confirm()
        {
            self.press_key(Key::Enter);
        }
        input.events.append(&mut self.events);
        input.dropped_files.append(&mut self.drops);
    }
}

enum Step {
    Click(&'static str),
    ClickFirst(&'static str),
    RightClick(&'static str),
    Hover(&'static str),
    Paste(&'static str),
    AttachmentCount(usize),
    RemoveAttachment(&'static str),
    ReviewPictures(usize),
    Race(race::Check),
    Workspace,
    AwaitFolder,
    ContinueChat,
    ReopenChat,
    VerifyChat,
    Thinking,
    QueuePreview,
    AwaitFollowUp,
    SendLater,
    CheckWithdrawal,
    Resize,
    WindowClose,
    Select(&'static str, usize, usize),
    Progress,
    Type(&'static str),
    Press(Key),
    Shortcut(Key),
    See(&'static str),
    Shot(&'static str, &'static str),
}

use Step::*;
const ATTACHMENTS: &[Step] = &[
    Click("描述一个任务，或直接粘贴代码…"),
    Paste("png"),
    AttachmentCount(1),
    Shot("paste", "@attachment"),
    Click("@attachment"),
    See("100%"),
    Click("@plus"),
    Shot("paste-zoom", "130%"),
    Press(Key::Escape),
    Press(Key::Enter),
    See("收到图片"),
    Shot("photo", "@attachment"),
    Click("继续提问，或描述下一个任务…"),
    Paste("file"),
    Paste("drop"),
    Paste("long"),
    Paste("table"),
    AttachmentCount(4),
    Click("项目 说明.txt"),
    See("文档内容"),
    Press(Key::Escape),
    Click("4 个附件"),
    RemoveAttachment("粘贴的文本"),
    AttachmentCount(3),
    Click("完成编辑"),
    Shot("paste-mixed", "项目 说明.txt"),
    Press(Key::Enter),
    See("收到混合消息"),
    ReopenChat,
    See("图片消息"),
    ReviewPictures(0),
    Shot("paste-first", "@attachment"),
    ReviewPictures(1),
    Shot("paste-reopen", "项目 说明.txt"),
    Click("@attachment"),
    See("100%"),
    Press(Key::Escape),
];

const EVIDENCE: &[Step] = &[
    AwaitFollowUp,
    Click("描述一个任务，或直接粘贴代码…"),
    Type("写两个单元测试，跑完后把结果告诉我。"),
    Press(Key::Enter),
    Click("补充当前任务…"),
    Type("核对这两个附件"),
    Paste("bundle"),
    AttachmentCount(2),
    SendLater,
    See("1 条排队"),
    Click("补充当前任务…"),
    Type("原有草稿"),
    Click("1 条排队"),
    Shot("awaiting", "撤回编辑"),
    Click("撤回编辑"),
    AttachmentCount(2),
    CheckWithdrawal,
    Shot("evidence", "测试　1 通过  ·  1 跳过"),
    Click("测试　1 通过  ·  1 跳过"),
    Shot("command-output", "测试　1 通过  ·  1 跳过"),
    Click("测试　1 通过  ·  1 跳过"),
    See("测试后又有修改"),
    Click("核对当前文件"),
    Shot("test-patch", "本次核对有 1 个文件不同，建议复测"),
    See("+1  −1"),
    Click("@close"),
    Click("本轮修改 1 个文件   +5  −0"),
    Shot("turn-patch", "test_check.py"),
    Click("@close"),
    ReopenChat,
    See("测试　1 通过  ·  1 跳过"),
    See("测试后又有修改"),
    Click("核对当前文件"),
    See("本次核对有 1 个文件不同，建议复测"),
    Click("@close"),
    See("本轮修改 1 个文件   +5  −0"),
    CheckWithdrawal,
    WindowClose,
    Shot("close-files", "关闭前检查"),
    Click("继续编辑"),
    CheckWithdrawal,
    WindowClose,
    Click("仍然关闭"),
];

const STEPS: &[Step] = &[
    Shot("start", "新建对话"),
    Shortcut(Key::O),
    Shot("folder-picker", "离线项目"),
    Click("离线项目"),
    Shot("folder-trust", "不加载"),
    Click("不加载"),
    AwaitFolder,
    Click("离线项目"),
    Click("新建独立工作区"),
    See("独立工作区"),
    Click("设置"),
    Shot("preferences", "本机保存文字草稿"),
    Shortcut(Key::Equals),
    Shot("preferences-scale", "110%"),
    Shortcut(Key::Num0),
    See("100%"),
    Click("连接"),
    Click("刷新连接状态"),
    Shot("preferences-connection", "已刷新"),
    Click("切换连接…"),
    Click("编辑组"),
    Shot("connection-choice", "设为默认"),
    Click("设为默认"),
    Shot("connection-applied", "新对话默认连接已更新"),
    See("offline-other"),
    Click("切换连接…"),
    Click("本地测试"),
    Click("设为默认"),
    See("新对话默认连接已更新"),
    See("offline-start"),
    Shortcut(Key::Slash),
    Shot("preferences-shortcuts", "在当前对话中查找"),
    Press(Key::Escape),
    Click("@plus"),
    Shot("project", "新建项目"),
    Click("创建"),
    See("取消"),
    Click("例如：客户端设计"),
    Type("界面验收"),
    Shot("project-ready", "4 / 64"),
    Click("创建"),
    See("界面验收"),
    Click("@plus"),
    Type("界面验收"),
    Shot("duplicate", "已有同名项目"),
    Press(Key::Escape),
    Click("@plus"),
    Type("未分类"),
    See("「未分类」是默认分组，请换一个名称"),
    Press(Key::Escape),
    Click("@plus"),
    Type("临时分类"),
    Press(Key::Enter),
    See("临时分类"),
    Shot("sidebar-rest", "临时分类"),
    Hover("临时分类"),
    Shot("sidebar-hover", "@more"),
    Click("@more"),
    Click("删除项目，保留会话"),
    See("删除项目"),
    Click("删除项目"),
    See("界面验收"),
    RightClick("界面验收"),
    Click("重命名"),
    Shot("rename", "重命名项目"),
    Click("取消"),
    RightClick("界面验收"),
    Click("重命名"),
    Press(Key::End),
    Type("组"),
    Click("保存"),
    Click("界面验收组"),
    See("界面验收组"),
    RightClick("界面验收组"),
    Click("删除项目，保留会话"),
    Shot("remove-project", "删除项目"),
    Click("取消"),
    Click("搜索对话"),
    Type("图表"),
    Press(Key::Enter),
    Shot("search", "没有匹配的会话"),
    Press(Key::Escape),
    Click("会话管理"),
    // The modal re-centers on the frame after the loading spinner gives way to the list.
    See("暂无归档会话"),
    Shot("archive", "暂无归档会话"),
    Press(Key::Escape),
    Click("@side"),
    Click("@side"),
    Click("•••"),
    Shot("main-menu", "模型与思考"),
    Hover("模型与思考"),
    Shot("models", "$model"),
    Press(Key::Escape),
    Press(Key::Escape),
    Click("图表"),
    Shot("studio-split", "分屏"),
    ClickFirst("源码"),
    Shot("studio-source", "查看原文"),
    Click("查看原文"),
    Shot("original", "复制原文"),
    Press(Key::Escape),
    Click("画布"),
    Shot("studio-canvas", "完成"),
    Click("圆角矩形"),
    Shot("shape-menu", "矩形"),
    Press(Key::Escape),
    Click("离线画布  /  退款流程"),
    Shot("studio-menu", "切换示例 · 各自保存，不发送给模型"),
    Press(Key::Escape),
    Click("导出"),
    Shot("export-menu", "保存 PNG"),
    Press(Key::Escape),
    Click("完成"),
    Click("新建对话"),
    Click("描述一个任务，或直接粘贴代码…"),
    Type("测试对话"),
    Click("offline-start · 本地测试 · high"),
    Click("获取模型列表"),
    Shot("new-choices", "offline-review"),
    Click("offline-review"),
    Click("offline-review · 本地测试 · 默认"),
    Click("low"),
    Shot("new-choice", "offline-review · 本地测试 · low"),
    Press(Key::Enter),
    Shot("conversation", "这是一条离线测试回复。"),
    Workspace,
    Select("这是一条离线测试回复。", 4, 8),
    Shot("quote", "引用"),
    Click("引用"),
    See("引用 1 · 离线测试"),
    See("回复这段引用…"),
    Click("@chat"),
    See("引用 2 · 这是一条离线测试回复。"),
    Click("×"),
    Click("×"),
    Click("@wrap"),
    Click("编辑"),
    Shot("code-window", "代码工作台"),
    Click("完成"),
    Click("•••"),
    Shot("conversation-menu", "保存名称"),
    Hover("模型与思考"),
    Hover("$model"),
    Shot("model-choice", "获取模型列表"),
    Press(Key::Escape),
    Press(Key::Escape),
    Press(Key::Escape),
    Click("代码"),
    Shot("workbench", "项目文件"),
    Click("项目文件"),
    Shot("files", "draft.txt"),
    Click("外部编辑器"),
    Shot("external", "VS Code"),
    Press(Key::Escape),
    Click("新文件名"),
    Type("sample.md"),
    Click("新建文本"),
    Shot("new-file", "未保存"),
    Click("放弃修改…"),
    Shot("discard-check", "确认放弃修改"),
    Click("取消"),
    See("未保存"),
    Click("放弃修改…"),
    Click("放弃修改"),
    Click("draft.txt"),
    Shot("preview", "编辑文本"),
    Click("编辑文本"),
    Shot("file-editor", "已与保存版本一致"),
    Shortcut(Key::F),
    See("查找当前文件"),
    Type("临时"),
    Shot("file-find", "1 / 1"),
    Press(Key::Escape),
    Type("隔离"),
    See("仅在隔离目录中创建"),
    Shortcut(Key::S),
    See("文件已保存"),
    Click("返回目录"),
    Click("Git"),
    Shot("git-changes", "工作区"),
    Click("origin"),
    Shot("publish-remote", "local-only"),
    Press(Key::Escape),
    Click("推送"),
    Shot("push-check", "确认推送"),
    Click("取消"),
    Click("全部改动"),
    Shot("commit-menu", "提交全部…"),
    Press(Key::Escape),
    Click("工作区"),
    Shot("git-patch", "返回 Git"),
    Click("返回 Git"),
    Click("分支"),
    Shot("branches", "创建并切换分支"),
    Click("工作树"),
    Shot("worktrees", "新建独立工作树"),
    Click("远端"),
    Shot("remote", "添加远端…"),
    Click("历史"),
    Shot("history", "最近提交"),
    See("推送"),
    Click("更多…"),
    Shot("git-menu", "贮藏改动"),
    Click("贮藏改动"),
    Shot("stash-check", "确认贮藏改动"),
    Click("取消"),
    Click("@close"),
    Click("工作台"),
    See("项目文件"),
    Click("@close"),
    Click("@tune"),
    Shot("recent-settings", "显示项目名"),
    Press(Key::Escape),
    Click("最近会话"),
    Shot("sidebar-collapsed", "@right"),
    Click("最近会话"),
    Hover("$session"),
    Click("@more"),
    Shot("move", "移至项目"),
    Press(Key::Escape),
    RightClick("$session"),
    See("移至项目"),
    Press(Key::Escape),
    Click("•••"),
    Click("归档"),
    See("0"),
    Shortcut(Key::K),
    Type("离线测试回复"),
    See("这是一条离线测试回复。"),
    Shot("search-archive", "搜索结果"),
    Press(Key::Enter),
    Shot("search-in-conversation", "1 / 1"),
    Press(Key::Escape),
    Click("会话管理"),
    Shot("restore", "打开后可从右上角「•••」菜单移出归档。"),
    Click("@close"),
    Click("•••"),
    Click("移出归档"),
    See("1"),
    See("这是一条离线测试回复。"),
    Resize,
    Shortcut(Key::Comma),
    Shot("compact-preferences", "界面缩放"),
    Press(Key::Escape),
    Click("@plus"),
    Shot("compact-project", "新建项目"),
    Press(Key::Escape),
    Select("这是一条离线测试回复。", 4, 8),
    Shot("compact-quote", "引用"),
    Press(Key::Escape),
    Click("工作台"),
    Click("Git"),
    Click("改动"),
    Shot("compact-git", "工作区"),
    Click("@close"),
    Click("•••"),
    Hover("工作区与输入"),
    Shot("compact-workspace", "离线画布"),
    Click("离线画布"),
    Shot("compact-studio", "分屏"),
    Click("查看原文"),
    Shot("compact-original", "复制原文"),
    Press(Key::Escape),
    Click("完成"),
    Select("这是一条离线测试回复。", 8, 4),
    Click("引用"),
    See("引用 1 · 离线测试"),
    Type("只核对这一段"),
    Shot("quote-reply", "只核对这一段"),
    Shortcut(Key::Equals),
    Shortcut(Key::Equals),
    Shortcut(Key::Equals),
    Shortcut(Key::Equals),
    Shortcut(Key::Equals),
    Click("1 条引用"),
    Shot("compact-draft", "只核对这一段"),
    Click("正文"),
    See("输入正文…"),
    Click("引用 (1)"),
    See("只核对这一段"),
    Click("完成编辑"),
    Shortcut(Key::Num0),
    See("只核对这一段"),
    Press(Key::Enter),
    See("第 2 轮回复"),
    ContinueChat,
    ReopenChat,
    VerifyChat,
    Shot("chat-reopened", "第 15 轮回复"),
    Click("15 轮"),
    Shot("jump-to-question", "按提问跳转"),
    Click("3　第 3 轮问题"),
    See("第 3 轮回复"),
    Click("回到最新 ↓"),
    See("第 15 轮回复"),
    Click("@search"),
    Type("第 5 轮问题"),
    Shot("find-in-chat", "1 / 1"),
    Press(Key::Escape),
    ClickFirst("@git"),
    Shot("branch-confirm", "创建分支"),
    Click("创建分支"),
    Shot("new-branch", "5 轮"),
    Thinking,
    Shot("thinking", "正在思考"),
    QueuePreview,
    Shot("queued", "1 条排队"),
    Click("1 条排队"),
    Shot("queue-open", "下一轮"),
    Click("@close"),
    Progress,
    Shot("harness", "查看详情"),
    Click("查看详情"),
    Shot("harness-details", "收起详情"),
    Click("收起详情"),
    Select("侧栏筛选规则", 0, 6),
    Click("引用"),
    See("引用 1 · 侧栏筛选规则"),
    WindowClose,
    Shot("close-quote", "关闭前检查"),
    Press(Key::Escape),
    See("引用 1 · 侧栏筛选规则"),
    WindowClose,
    Click("仍然关闭"),
];

fn visible(ctx: &Context, screenshot: bool) -> Vec<(String, Pos2)> {
    // A backdrop still paints the editor, but "未保存" cannot indicate a cancelled dialog until it is reachable.
    let layers = ctx.memory(|m| {
        m.layer_ids()
            .filter(|&id| screenshot || m.allows_interaction(id))
            .collect::<Vec<_>>()
    });
    let textures = ctx.tex_manager();
    let textures = textures.read();
    let mut targets = vec![];
    ctx.graphics(|g| {
        for layer in layers {
            if layer.order > egui::Order::Foreground {
                continue;
            }
            let Some(list) = g.get(layer) else { continue };
            for e in list.all_entries() {
                let (label, rect) = match &e.shape {
                    egui::Shape::Text(t) => (t.galley.text().to_owned(), t.visual_bounding_rect()),
                    egui::Shape::Mesh(_) | egui::Shape::Rect(_) => {
                        if e.shape.texture_id() == egui::TextureId::default() {
                            continue;
                        }
                        let Some(tex) = textures.meta(e.shape.texture_id()) else {
                            continue;
                        };
                        (format!("@{}", tex.name), e.shape.visual_bounding_rect())
                    }
                    _ => continue,
                };
                if e.clip_rect.contains(rect.center()) {
                    targets.push((label, rect.center()));
                }
            }
        }
    });
    targets
}

fn shows(ctx: &Context, texture: egui::TextureId) -> bool {
    let layers = ctx.memory(|m| m.layer_ids().collect::<Vec<_>>());
    ctx.graphics(|g| {
        layers.into_iter().filter_map(|layer| g.get(layer)).any(|list| {
            list.all_entries().any(|entry| {
                entry.shape.texture_id() == texture
                    && entry.clip_rect.contains(entry.shape.visual_bounding_rect().center())
            })
        })
    })
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

impl App {
    pub(super) fn tour(&mut self, ctx: &Context, dir: &str) {
        ctx.request_repaint();
        let tour = &mut self.probe.tour;
        if tour.next_pointer() {
            return;
        }
        if tour.delay > 0 && self.closing != closing::State::Confirmed {
            tour.delay -= 1;
            return;
        }
        let attachments = std::env::var("NOIC_UI_TOUR").as_deref() == Ok("attachments");
        let steps = match std::env::var("NOIC_UI_TOUR").as_deref() {
            Ok("attachments") => ATTACHMENTS,
            Ok("draft-writer") => race::WRITER,
            Ok("draft-reader") => race::READER,
            Ok("evidence") => EVIDENCE,
            _ => STEPS,
        };
        let Some(step) = steps.get(tour.next) else {
            if matches!(steps.last(), Some(Click("仍然关闭"))) {
                assert!(self.closing == closing::State::Confirmed, "unconfirmed close");
            }
            if tour.next == steps.len() {
                std::fs::write(Path::new(dir).join("tour.ok"), "OK").unwrap();
                tour.next += 1;
                eprintln!(
                    "UI walk: {} steps including {} clicks and {} views OK",
                    steps.len() - tour.skipped,
                    tour.clicks,
                    tour.views
                );
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        match *step {
            Race(check) => {
                if !check.run(ctx, Path::new(dir), tour, &self.draft, &self.local) {
                    return;
                }
            }
            AwaitFolder => {
                assert!(self.cwd.is_some() && self.chat.state.is_null());
                if self.home["trust"] != false {
                    tour.retries += 1;
                    assert!(tour.retries < 180, "project instructions decision was not saved");
                    return;
                }
            }
            Paste(kind) => {
                assert!(ctx.memory(|m| m.has_focus(egui::Id::new("input-message"))));
                match kind {
                    "drop" | "bundle" => {
                        let second = if kind == "bundle" { "说明.txt" } else { "other.png" };
                        for name in ["screenshot.png", second] {
                            tour.drops.push(egui::DroppedFile {
                                path: Some(Path::new(dir).join(name)),
                                ..Default::default()
                            });
                        }
                    }
                    "long" => tour.events.push(Event::Paste("  SELECT 1;\n".repeat(32))),
                    #[cfg(target_os = "macos")]
                    _ => {
                        if !crate::paste::probe::post(Path::new(dir), kind) {
                            tour.retries += 1;
                            assert!(tour.retries < 180, "test window did not become main");
                            return;
                        }
                    }
                    // Other platforms can reproduce the layout with the same files and pasted table.
                    #[cfg(not(target_os = "macos"))]
                    "png" | "file" => {
                        let name = if kind == "png" {
                            "screenshot.png"
                        } else {
                            "项目 说明.txt"
                        };
                        tour.drops.push(egui::DroppedFile {
                            path: Some(Path::new(dir).join(name)),
                            ..Default::default()
                        });
                    }
                    #[cfg(not(target_os = "macos"))]
                    "table" => tour.events.push(Event::Paste("名称\t数量\n纸张\t2".into())),
                    #[cfg(not(target_os = "macos"))]
                    _ => unreachable!(),
                }
            }
            AttachmentCount(n) => {
                if self.draft.attachments.len() != n || self.draft.attachments.iter().any(|a| a.result.is_none()) {
                    tour.retries += 1;
                    assert!(
                        tour.retries < 180,
                        "expected {n} attachments, got {}",
                        self.draft.attachments.len()
                    );
                    return;
                }
                self.draft.check().unwrap();
            }
            RemoveAttachment(name) => {
                let controls = visible(ctx, false);
                let target = controls.iter().find(|(s, _)| s == name).and_then(|(_, label)| {
                    controls
                        .iter()
                        .find(|(s, pos)| s == "移除" && (pos.y - label.y).abs() < 9.)
                });
                let Some((_, pos)) = target else {
                    tour.retries += 1;
                    assert!(tour.retries < 120, "the named attachment has no visible remove action");
                    return;
                };
                tour.events.push(Event::PointerMoved(*pos));
                tour.press = Some(*pos);
            }
            ReviewPictures(turn) => {
                // Large messages don't fit on screen together. Bring each turn into view, then check that
                // its own textures are painted and their bytes match the original files in order.
                let (index, user) = self
                    .chat
                    .messages
                    .iter()
                    .enumerate()
                    .filter_map(|(i, row)| {
                        if let Message::User(user) = row {
                            Some((i, user))
                        } else {
                            None
                        }
                    })
                    .nth(turn)
                    .expect("missing reopened turn");
                let expected = ["screenshot.png", "other.png"];
                assert_eq!(user.pictures.len(), turn + 1);
                assert_eq!(user.image_count, user.pictures.len());
                if tour.retries == 0 {
                    self.navigation.jump = Some(index);
                    tour.retries += 1;
                    return;
                }
                for (name, file) in user.pictures.iter().zip(expected) {
                    let photo = self.album.stored_photo(name).filter(|p| shows(ctx, p.thumb.id()));
                    let Some(photo) = photo else {
                        tour.retries += 1;
                        assert!(tour.retries < 240, "the selected turn did not display its images");
                        return;
                    };
                    let original = std::fs::read(Path::new(dir).join(file)).unwrap();
                    assert!(photo.bytes.as_ref() == original, "the displayed image changed");
                }
            }
            AwaitFollowUp => tour.preview_busy = true,
            SendLater => {
                tour.events.push(Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                });
            }
            CheckWithdrawal => {
                assert_eq!(self.draft.text, "核对这两个附件\n\n原有草稿");
                assert_eq!(self.draft.attachments.len(), 2);
                assert_eq!(self.draft.images().count(), 1);
                assert_eq!(self.draft.images().next().unwrap().size, [320, 180]);
                assert!(
                    self.draft.payload(false, true).unwrap()["text"]
                        .as_str()
                        .unwrap()
                        .contains("文档内容")
                );
                assert!(rows(&self.chat.state["queued_messages"]).is_empty());
                let cwd = Path::new(text(&self.chat.state["cwd"])).canonicalize().unwrap();
                assert_eq!(
                    cwd.parent().unwrap(),
                    Path::new(dir).canonicalize().unwrap().join("workspaces")
                );
                std::fs::write(Path::new(dir).join("withdrawn"), "OK").unwrap();
                tour.preview_busy = false;
            }
            WindowClose => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Resize => ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(800., 530.))),
            Workspace => {
                let root = Path::new(text(&self.chat.state["cwd"])).canonicalize().unwrap();
                assert_eq!(
                    root.parent().unwrap(),
                    Path::new(dir).canonicalize().unwrap().join("workspaces")
                );
                assert!(!root.join(".git").exists());
                assert!(
                    std::process::Command::new("git")
                        .current_dir(&root)
                        .args(["init", "-q", "-b", "main"])
                        .status()
                        .unwrap()
                        .success()
                );
                for remote in ["origin", "local-only"] {
                    assert!(
                        std::process::Command::new("git")
                            .current_dir(&root)
                            .args(["remote", "add", remote, "../not-a-repository"])
                            .status()
                            .unwrap()
                            .success()
                    );
                }
                std::fs::write(root.join("draft.txt"), "仅在临时目录中创建").unwrap();
            }
            ContinueChat => {
                // The first exchange opened the workbench. Keep using its conversation, not a fresh session.
                let round = tour.submitted + 2;
                if self.chat.messages.len() < round * 2 {
                    tour.retries += 1;
                    assert!(tour.retries < 240, "no reply for round {round}");
                    return;
                }
                assert_eq!(self.chat.messages.len(), round * 2);
                assert!(self.draft.text.is_empty());
                if round < 15 {
                    ctx.memory_mut(|m| m.request_focus(egui::Id::new("input-message")));
                    tour.submitted += 1;
                    tour.events.push(Event::Text(format!("第 {} 轮问题", round + 1)));
                    tour.press_key(Key::Enter);
                    tour.retries = 0;
                    tour.delay = 3;
                    return;
                }
            }
            ReopenChat => {
                let id = self.chat.state["id"].as_str().unwrap().to_owned();
                tour.next += 1;
                assert!(self.navigate(Action::Open(id)));
                return;
            }
            VerifyChat => {
                assert_eq!(self.chat.messages.len(), 30);
                for (i, pair) in self.chat.messages.as_chunks::<2>().0.iter().enumerate() {
                    let [Message::User(user), Message::Assistant(reply, _)] = pair else {
                        panic!("unexpected message order in round {}", i + 1);
                    };
                    if i == 0 {
                        assert_eq!(clean_prompt(&user.text), "测试对话");
                        assert!(reply.contains("离线测试回复"));
                    } else if i == 1 {
                        assert_eq!(clean_prompt(&user.text), "> 离线测试\n\n只核对这一段");
                        assert_eq!(reply, "第 2 轮回复");
                    } else {
                        assert_eq!(clean_prompt(&user.text), format!("第 {} 轮问题", i + 1));
                        assert_eq!(reply, &format!("第 {} 轮回复", i + 1));
                    }
                }
            }
            Shortcut(key) => {
                for pressed in [true, false] {
                    tour.events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: Modifiers::COMMAND,
                    });
                }
            }
            Press(key) => {
                if matches!(key, Key::Enter) && attachments {
                    assert!(
                        ctx.memory(|m| m.has_focus(egui::Id::new("input-message"))),
                        "preview must return focus to chat"
                    );
                }
                tour.press_key(key);
            }
            Thinking => {
                tour.preview_busy = true;
                self.chat = Conversation::default();
                self.chat
                    .apply(&json!({"type":"user", "text":"请帮我检查侧栏的布局。"}));
                self.chat.apply(&json!({"type":"model_call"}));
            }
            QueuePreview => {
                self.chat.state["queued_messages"] = json!([
                    {"mode":"steer","id":"a","text":"也检查一下窄窗口。"},
                    {"mode":"queue","id":"b","text":"再跑一遍启动测试。"}
                ]);
                self.draft.text = "同时检查浅色模式".into();
            }
            Progress => {
                tour.preview_busy = false;
                self.draft = Draft::default();
                self.chat = Conversation::default();
                self.title = "会话分组排查".into();
                self.chat
                    .apply(&json!({"type":"user","text":"帮我看看未分类会话是怎么筛选的。"}));
                for title in [
                    "检查工作区和会话目录",
                    "核对项目索引",
                    "检查归档状态",
                    "核对侧栏筛选规则",
                ] {
                    self.chat
                        .apply(&json!({"type":"tool_start", "args":{"description":title}}));
                    self.chat
                        .apply(&json!({"type":"tool_end", "ok":true,"output":"示例结果", "status":"0.1s"}));
                }
                self.chat
                    .apply(&json!({"type":"tool_start", "args":{"description":"查询会话接口"}}));
                self.chat
                    .apply(&json!({"type":"tool_end", "ok":false, "status":"exit 1", "output":"连接失败"}));
                self.chat
                    .apply(&json!({"type":"tool_start", "args":{"description":"核对本地服务状态"}}));
            }
            Select(needle, from, to) => {
                let (start, end) = ctx
                    .graphics(|g| {
                        g.get(egui::LayerId::background())?.all_entries().find_map(|e| {
                            let egui::Shape::Text(t) = &e.shape else { return None };
                            let line = t.galley.text();
                            let offset = line[..line.find(needle)?].chars().count();
                            let at = |i| {
                                t.pos + t.galley.pos_from_cursor(egui::text::CCursor::new(i)).center().to_vec2()
                            };
                            Some((at(offset + from), at(offset + to)))
                        })
                    })
                    .expect("visible reply");
                tour.events.push(Event::PointerMoved(start));
                tour.press = Some(start);
                tour.drag = Some(end);
            }
            Type(text) => tour.events.push(Event::Text(text.to_owned())),
            Hover(target)
            | ClickFirst(target)
            | RightClick(target)
            | Click(target)
            | See(target)
            | Shot(_, target) => {
                if matches!(step, Shot("studio-split" | "compact-studio", _))
                    && !self.cards.preview_ready(&self.drawings, self.dark)
                {
                    return;
                }
                let mut controls = visible(ctx, matches!(step, Shot(_, _)));
                if matches!(step, ClickFirst(_)) {
                    controls.reverse();
                }
                if matches!(
                    step,
                    RightClick(_) | Hover("临时分类") | Hover("$session") | Click("界面验收组")
                ) {
                    controls.retain(|(_, pos)| pos.x < 297.);
                }
                let target = if target == "$session" {
                    text(&self.tasks["items"][0]["title"]).trim()
                } else if target == "$model" {
                    let scope = if self.chat.state.is_null() {
                        &self.home
                    } else {
                        &self.chat.state
                    };
                    scope["model"].as_str().expect("model in test profile")
                } else {
                    target
                };
                let Some((_, pos)) = controls.iter().rev().find(|(s, _)| s.trim() == target) else {
                    tour.retries += 1;
                    assert!(
                        tour.retries < 120,
                        "step {} missing {target}; visible {:?}",
                        tour.next,
                        controls
                            .iter()
                            .map(|(s, _)| s.chars().take(15).collect::<String>())
                            .collect::<Vec<_>>()
                    );
                    return;
                };
                if let Shot(name, _) = step {
                    if matches!(*name, "thinking" | "queued") {
                        assert!(!controls.iter().any(|(s, _)| matches!(s.as_str(), "排队" | "停止")));
                        let send = controls.iter().any(|(s, _)| s == "@send");
                        assert_eq!(send, *name == "queued", "only a non-empty draft should offer send");
                        assert_eq!(controls.iter().any(|(s, _)| s.ends_with("条排队")), *name == "queued");
                        let prompt = controls.iter().find(|(s, _)| s == "请帮我检查侧栏的布局。").unwrap();
                        assert!(
                            pos.y > prompt.1.y && pos.y - prompt.1.y < 85.,
                            "activity belongs in chat"
                        );
                    }
                    if *name == "new-choice" {
                        assert!(self.chat.state.is_null());
                        assert_eq!(self.home["model"], "offline-start");
                        assert_eq!(self.draft.text, "测试对话");
                    }
                    if *name == "new-branch" {
                        assert_eq!(self.chat.turns.len(), 5);
                        assert_eq!(self.chat.messages.len(), 10);
                        assert_eq!(self.projects.group(text(&self.chat.state["id"])), "界面验收组");
                    }
                    if *name == "sidebar-rest" {
                        assert!(!controls.iter().any(|(s, _)| matches!(s.as_str(), "···" | "@more")));
                    }
                    if *name == "sidebar-hover" {
                        assert_eq!(controls.iter().filter(|(s, _)| s == "@more").count(), 1);
                        assert!(pos.x > 224. && pos.x < 297.);
                    }
                    if *name == "sidebar-collapsed" {
                        let title = text(&self.tasks["items"][0]["title"]);
                        assert!(controls.iter().any(|(s, _)| s == "最近会话"));
                        let in_projects = controls.iter().filter(|(s, p)| p.x < 270. && s == title).count();
                        assert_eq!(in_projects, 1, "one session remains in its project");
                    }
                    if *name == "harness" {
                        assert_eq!(controls.iter().filter(|(s, _)| s == "Harness").count(), 1);
                        assert!(!controls.iter().any(|(s, _)| s == "示例结果"));
                        assert!(
                            controls
                                .iter()
                                .any(|(s, _)| s.contains("失败") && s.contains("正在核对"))
                        );
                    }
                    if *name == "harness-details" {
                        assert!(
                            controls
                                .iter()
                                .any(|(s, _)| s.contains("执行中") && s.contains("本地服务")),
                            "opening details should show the current operation"
                        );
                    }
                    if matches!(*name, "start" | "main-menu") {
                        assert!(
                            !controls
                                .iter()
                                .any(|(s, _)| matches!(s.as_str(), "本地工作区" | "@activity")),
                            "unexpected workspace or activity footer"
                        );
                        // Keep preferences on the archive row without taking height from the conversation list.
                        let one = |label: &str| {
                            let mut hits = controls.iter().filter(|(name, _)| name == label);
                            let center = hits.next().expect("missing sidebar control").1;
                            assert!(hits.next().is_none(), "duplicate {label}");
                            center
                        };
                        let prefs = one("设置");
                        let archive = one("会话管理");
                        assert!(one("@gear").x < prefs.x && prefs.x < archive.x);
                        assert!((prefs.y - archive.y).abs() < 4.);
                    }
                    if *name == "studio-source" {
                        assert!(
                            !controls.iter().any(|(s, _)| s == "节点属性"),
                            "source tab not selected"
                        );
                    }
                    if name.starts_with("compact-") {
                        assert!(ctx.content_rect().width() <= 802., "app did not resize");
                    }
                    let view = name.strip_prefix("compact-").unwrap_or(name);
                    if *name == "project" {
                        assert!(
                            !controls.iter().any(|(s, _)| s.starts_with("今天想做些什么")),
                            "greeting peeks out behind project dialog"
                        );
                    }
                    if *name == "compact-git" {
                        let bounds = ctx.memory(|m| m.area_rect(egui::Id::new("项目工作台"))).unwrap();
                        assert!(
                            ctx.content_rect().shrink(12.).contains_rect(bounds),
                            "workbench inset: {bounds:?}"
                        );
                    }
                    if view == "quote" {
                        assert!(ctx.memory(|m| m.top_modal_layer().is_none()));
                        assert!(!controls.iter().any(|(label, _)| label == "引用全文"));
                        let button = ctx.memory(|m| m.area_rect(egui::Id::new("quote-selection"))).unwrap();
                        let copy = controls.iter().find(|(s, _)| s == "@copy").unwrap().1;
                        assert!(
                            !button.intersects(egui::Rect::from_center_size(copy, vec2(28., 28.))),
                            "selection button {button:?} covers message controls at {copy:?}"
                        );
                        let reply = controls.iter().find(|(s, _)| s == "这是一条离线测试回复。").unwrap().1;
                        assert!(button.bottom() < reply.y && button.distance_to_pos(reply) < 130.);
                    }
                    if view == "original" {
                        let top =
                            |name: &str| controls.iter().rev().find(|(s, _)| s.starts_with(name)).unwrap().1.y;
                        assert!(top("flowchart") > top("原始内容") + 70., "source covers the heading");
                    }
                    if matches!(
                        view,
                        "discard-check"
                            | "project-ready"
                            | "project"
                            | "archive"
                            | "duplicate"
                            | "rename"
                            | "remove-project"
                            | "original"
                            | "stash-check"
                            | "push-check"
                    ) {
                        let layer = ctx
                            .memory(|m| m.top_modal_layer())
                            .expect("modal must block background clicks");
                        let bounds = ctx.memory(|m| m.area_rect(layer.id)).unwrap();
                        assert!(
                            bounds.center().distance(ctx.content_rect().center()) < 2.,
                            "{name} {bounds:?}"
                        );
                        assert!(
                            ctx.content_rect().contains_rect(bounds),
                            "modal {name} outside viewport: {bounds:?}"
                        );
                    }
                    if std::env::var_os("NOIC_TOUR_QUICK").is_some() {
                        tour.skipped += 1;
                        tour.next += 1;
                        return;
                    }
                    // Menus fade in over wall-clock time, not a fixed number of frames.
                    let now = ctx.input(|i| i.time);
                    let wait = ctx.style().animation_time as f64 + 0.08;
                    if now < *tour.settle_until.get_or_insert(now + wait) {
                        return;
                    }
                    if !tour.capturing {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                        tour.capturing = true;
                        return;
                    }
                    let Some(image) = ctx.input(|i| {
                        i.events.iter().find_map(|e| match e {
                            Event::Screenshot { image, .. } => Some(image.clone()),
                            _ => None,
                        })
                    }) else {
                        return;
                    };
                    crate::drawings::save_png(&image, &Path::new(dir).join(format!("{name}.png"))).unwrap();
                    tour.capturing = false;
                    tour.views += 1;
                    tour.settle_until = None;
                } else if matches!(step, RightClick(_)) {
                    tour.events.push(Event::PointerMoved(*pos));
                    for pressed in [true, false] {
                        tour.events.push(Event::PointerButton {
                            pos: *pos,
                            button: PointerButton::Secondary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        });
                    }
                } else if matches!(step, Hover(_)) {
                    tour.events.push(Event::PointerMoved(*pos));
                } else if matches!(step, Click(_) | ClickFirst(_)) {
                    tour.events.push(Event::PointerMoved(*pos));
                    tour.press = Some(*pos);
                }
            }
        }
        if matches!(step, Click(_) | ClickFirst(_) | RightClick(_) | RemoveAttachment(_)) {
            tour.clicks += 1;
        }
        tour.retries = 0;
        tour.next += 1;
        tour.delay = if matches!(step, Resize | Hover(_)) { 20 } else { 3 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_redraw_does_not_turn_a_scripted_tap_into_a_hold() {
        let ctx = Context::default();
        let mut tour = Tour::default();
        let mut center = Pos2::ZERO;
        let mut clicks = 0;
        for frame in 0..5 {
            if frame == 1 {
                tour.events.push(Event::PointerMoved(center));
                tour.press = Some(center);
            } else {
                tour.next_pointer();
            }
            let input = egui::RawInput {
                time: Some(frame as f64),
                events: std::mem::take(&mut tour.events),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = ui.button("Drafts");
                    center = response.rect.center();
                    clicks += usize::from(response.clicked());
                });
            });
        }
        assert_eq!(clicks, 1);
    }

    #[test]
    fn a_drag_has_distinct_press_move_and_release_frames() {
        let (a, b) = (egui::pos2(1., 2.), egui::pos2(300., 2.));
        let mut tour = Tour {
            press: Some(a),
            drag: Some(b),
            ..Tour::default()
        };
        for event in [button(a, true), Event::PointerMoved(b), button(b, false)] {
            assert!(tour.next_pointer());
            assert_eq!(std::mem::take(&mut tour.events), [event]);
        }
        assert!(!tour.next_pointer());
    }
}
