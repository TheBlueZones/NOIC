use super::{ActionUi, Page, Write};
use crate::chat::{rows, text};
use eframe::egui::{self, Button, ScrollArea, TextEdit, Ui};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Changes,
    History,
    Branches,
    Remotes,
    Worktrees,
}

#[derive(Default)]
pub(super) struct GitPanel {
    tab: Tab,
    pub chosen: BTreeSet<String>,
    pub message: String,
    branch: String,
    remote: String,
    remote_name: String,
    remote_url: String,
}

fn can_auto_push(data: &Value) -> bool {
    let count = rows(&data["remotes"]).len();
    count > 0 && !text(&data["branch"]).is_empty() && (count == 1 || !text(&data["upstream"]).is_empty())
}

fn conflict(file: &Value) -> bool {
    matches!(
        (text(&file["index"]), text(&file["worktree"])),
        ("U", _) | (_, "U") | ("A", "A") | ("D", "D")
    )
}

fn eligible(file: &Value, op: &str) -> bool {
    let index = text(&file["index"]);
    let tree = text(&file["worktree"]);
    match op {
        "stage" => tree != " ",
        "discard" => !matches!(tree, " " | "?") && !conflict(file),
        "unstage" | "commit" => !matches!(index, " " | "?") && !conflict(file),
        _ => true,
    }
}

pub(super) fn git(data: &Value, action: &str, label: &'static str, mut body: Value, detail: String) -> Write {
    body["guard"] = data["guard"].clone();
    body["action"] = json!(action);
    let detail = if detail.is_empty() {
        detail
    } else {
        format!(
            "{}\n当前分支：{}\n\n{}",
            text(&data["root"]),
            text(&data["branch"]),
            detail
        )
    };
    Write {
        route: "git",
        label,
        body,
        detail,
    }
}

impl GitPanel {
    pub fn sync(&mut self, data: &Value) {
        self.chosen
            .retain(|path| rows(&data["files"]).iter().any(|file| file["path"] == *path));
        let remotes = rows(&data["remotes"]);
        if !remotes.iter().any(|r| r == &self.remote) {
            self.remote = remotes
                .iter()
                .find(|r| *r == "origin")
                .or(remotes.first())
                .map(text)
                .unwrap_or("")
                .into();
        }
    }

    pub fn finished(&mut self, action: &str, ok: bool) {
        if !ok {
            return;
        }
        self.chosen.clear();
        match action {
            "commit" | "commit-all" | "commit-push" => self.message.clear(),
            "branch" | "worktree-add" => self.branch.clear(),
            "remote-add" => {
                self.remote_name.clear();
                self.remote_url.clear();
            }
            _ => (),
        }
    }

    pub fn paths<'a>(&self, data: &'a Value, op: &str) -> Vec<&'a str> {
        rows(&data["files"])
            .iter()
            .filter(|f| self.chosen.contains(text(&f["path"])) && eligible(f, op))
            .flat_map(|f| {
                let old = f["from"].as_str().filter(|_| op == "unstage" && f["index"] == "R");
                std::iter::once(text(&f["path"])).chain(old)
            })
            .collect()
    }

    pub fn commit(&self, data: &Value, op: &str) -> Write {
        let paths = rows(&data["files"])
            .iter()
            .filter(|f| eligible(f, op))
            .map(|f| match f["from"].as_str() {
                Some(old) => format!("{old} → {}", text(&f["path"])),
                None => text(&f["path"]).to_owned(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let (label, note) = match op {
            "commit-all" => ("提交全部", "包括未暂存和未跟踪的文件。"),
            "commit-push" => ("提交全部并推送", "包括未跟踪文件；随后推送到配置的远端。"),
            _ => ("提交暂存区", "只提交当前暂存区，不自动添加勾选的其他文件。"),
        };
        let message = self.message.trim();
        git(
            data,
            op,
            label,
            json!({"message":message}),
            format!("{note}\n\n{message}\n\n{paths}"),
        )
    }

    fn changes(&mut self, ui: &mut Ui, data: &Value) -> Option<ActionUi> {
        let mut next = None;
        let files = rows(&data["files"]);
        if files.is_empty() {
            ui.label("工作区没有改动");
            return None;
        }
        let staged = files.iter().filter(|f| eligible(f, "commit")).count();
        let conflicts = files.iter().any(conflict);
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("已选 {} / {}", self.chosen.len(), files.len()));
            for (op, label) in [
                ("stage", "暂存"),
                ("unstage", "取消暂存"),
                ("discard", "丢弃未暂存修改"),
            ] {
                let count = files
                    .iter()
                    .filter(|f| self.chosen.contains(text(&f["path"])) && eligible(f, op))
                    .count();
                if ui
                    .add_enabled(count > 0, Button::new(format!("{label} ({count})")))
                    .clicked()
                {
                    let paths = self.paths(data, op);
                    let detail = if op == "discard" {
                        format!("以下文件将恢复至暂存版本，无法撤销：\n{}", paths.join("\n"))
                    } else {
                        String::new()
                    };
                    next = Some(ActionUi::Write(git(data, op, label, json!({"paths":paths}), detail)));
                }
            }
        });
        ScrollArea::vertical()
            .id_salt("status")
            .max_height((ui.available_height() - 138.).max(92.))
            .show(ui, |ui| {
                for file in files {
                    let path = text(&file["path"]);
                    let code = format!("{}{}", text(&file["index"]), text(&file["worktree"]));
                    ui.horizontal(|ui| {
                        let mut checked = self.chosen.contains(path);
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                self.chosen.insert(path.to_owned());
                            } else {
                                self.chosen.remove(path);
                            }
                        }
                        ui.monospace(code);
                        for (staged, label) in [(true, "暂存区"), (false, "工作区")] {
                            if eligible(file, if staged { "commit" } else { "stage" })
                                && ui.small_button(label).clicked()
                            {
                                next = Some(ActionUi::Visit(Page::Diff {
                                    path: path.into(),
                                    staged,
                                    untracked: file["index"] == "?",
                                }));
                            }
                        }
                        let name = match file["from"].as_str() {
                            Some(old) => format!("{old} → {path}"),
                            None => path.into(),
                        };
                        ui.add(egui::Label::new(&name).truncate()).on_hover_text(&name);
                    });
                }
            });
        ui.separator();
        if conflicts {
            ui.colored_label(ui.visuals().error_fg_color, "存在冲突，请解决后暂存，再提交。");
        }
        ui.add(
            TextEdit::multiline(&mut self.message)
                .desired_width(ui.available_width())
                .desired_rows(2)
                .hint_text("提交说明")
                .char_limit(10000),
        );
        let ready = !conflicts && !self.message.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(ready && staged > 0, Button::new(format!("提交暂存区 ({staged})…")))
                .clicked()
            {
                next = Some(ActionUi::Write(self.commit(data, "commit")));
            }
            ui.menu_button("全部改动", |ui| {
                for (op, name) in [("commit-all", "提交全部…"), ("commit-push", "提交全部并推送…")] {
                    // With multiple remotes, publish explicitly before combining a commit with a push.
                    let allowed = op == "commit-all" || can_auto_push(data);
                    if ui.add_enabled(ready && allowed, Button::new(name)).clicked() {
                        next = Some(ActionUi::Write(self.commit(data, op)));
                        ui.close();
                    }
                }
            });
            ui.weak("提交暂存区只包含已暂存内容，与勾选无关");
        });
        next
    }

    fn branches(&mut self, ui: &mut Ui, data: &Value) -> Option<Write> {
        let mut next = self.new_branch(ui, data, false);
        for branch in rows(&data["branches"]).iter().map(text) {
            ui.horizontal_wrapped(|ui| {
                if data["branch"] == branch {
                    ui.strong(format!("当前 · {branch}"));
                    return;
                }
                for (op, label) in [
                    ("switch", "切换"),
                    ("merge", "合并到当前分支"),
                    ("branch-delete", "删除已合并分支"),
                ] {
                    if ui.small_button(label).clicked() {
                        next = Some(git(
                            data,
                            op,
                            label,
                            json!({"branch":branch}),
                            format!("目标分支：{branch}"),
                        ));
                    }
                }
                ui.label(branch);
            });
        }
        next
    }

    fn new_branch(&mut self, ui: &mut Ui, data: &Value, worktree: bool) -> Option<Write> {
        let (op, label) = if worktree {
            ("worktree-add", "新建独立工作树")
        } else {
            ("branch", "创建并切换分支")
        };
        ui.horizontal_wrapped(|ui| {
            ui.add(TextEdit::singleline(&mut self.branch).hint_text("新分支名"));
            let name = self.branch.trim();
            ui.add_enabled(!name.is_empty(), Button::new(label))
                .clicked()
                .then(|| git(data, op, label, json!({"branch":name}), format!("新分支：{name}")))
        })
        .inner
    }

    pub(super) fn select_worktrees(&mut self) {
        self.tab = Tab::Worktrees;
    }

    fn worktrees(&mut self, ui: &mut Ui, data: &Value) -> Option<ActionUi> {
        let mut next = self.new_branch(ui, data, true).map(ActionUi::Write);
        let trees = rows(&data["worktrees"]);
        if let Some(main) = trees.first()
            && main["worktree"] != data["root"]
            && ui.button("合并回主目录…").clicked()
        {
            let target = text(&main["worktree"]);
            let branch = text(&main["branch"]);
            next = Some(ActionUi::Write(git(
                data,
                "merge-back",
                "合并回主目录",
                json!({}),
                format!("将当前分支合并到 {target} · {branch}"),
            )));
        }
        for tree in trees {
            let path = text(&tree["worktree"]);
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(text(&tree["branch"]).trim_start_matches("refs/heads/"));
                if data["root"] == path {
                    ui.weak("当前目录");
                } else {
                    let main = trees.first() == Some(tree);
                    if main {
                        ui.weak("主目录");
                    }
                    if tree.get("prunable").is_none()
                        && tree.get("bare").is_none()
                        && std::path::Path::new(path).is_absolute()
                        && !path.chars().any(char::is_control)
                        && ui
                            .small_button("在此新建对话")
                            .on_hover_text("保留当前会话，使用这个工作目录")
                            .clicked()
                    {
                        next = Some(ActionUi::NewChat(path.into()));
                    }
                    if !main && ui.small_button("移除…").clicked() {
                        let detail = format!("仅可移除无活动会话的干净工作树，分支保留。\n{path}");
                        let op = git(data, "worktree-remove", "移除工作树", json!({"path":path}), detail);
                        next = Some(ActionUi::Write(op));
                    }
                }
                ui.label(path);
            });
        }
        next
    }

    fn remotes(&mut self, ui: &mut Ui, data: &Value) -> Option<Write> {
        let mut next = None;
        for name in rows(&data["remotes"]).iter().map(text) {
            ui.horizontal(|ui| {
                ui.strong(name);
                if ui.small_button("移除…").clicked() {
                    next = Some(git(
                        data,
                        "remote-remove",
                        "移除远端",
                        json!({"name":name}),
                        format!("只移除本地远端配置：{name}"),
                    ));
                }
            });
        }
        ui.separator();
        ui.add(TextEdit::singleline(&mut self.remote_name).hint_text("远端名，例如 origin"));
        ui.add(
            TextEdit::singleline(&mut self.remote_url)
                .desired_width(ui.available_width())
                .hint_text("HTTPS 或 git@host:repo，地址中不要包含凭据"),
        );
        let name = self.remote_name.trim();
        let url = self.remote_url.trim();
        if ui
            .add_enabled(!name.is_empty() && !url.is_empty(), Button::new("添加远端…"))
            .clicked()
        {
            next = Some(git(
                data,
                "remote-add",
                "添加远端",
                json!({"name":name,"url":url}),
                format!("{name} → {url}"),
            ));
        }
        next
    }

    fn history(&self, ui: &mut Ui, data: &Value) -> Option<ActionUi> {
        let mut next = None;
        ui.strong("贮藏");
        for stash in rows(&data["stashes"]) {
            ui.monospace(text(stash));
        }
        if rows(&data["stashes"]).is_empty() {
            ui.weak("暂无贮藏");
        }
        ui.separator();
        ui.strong("最近提交");
        for line in text(&data["log"]).lines() {
            if let Some((id, _)) = line.split_once('\t')
                && ui.button(line.replace('\t', "   ")).clicked()
            {
                next = Some(ActionUi::Visit(Page::Commit(id.into())));
            }
        }
        next
    }

    fn sync_bar(&mut self, ui: &mut Ui, data: &Value) -> Option<ActionUi> {
        let mut next = None;
        let branch = text(&data["branch"]);
        let upstream = text(&data["upstream"]);
        let remotes = rows(&data["remotes"]);
        ui.horizontal_wrapped(|ui| {
            ui.strong(if branch.is_empty() { "游离 HEAD" } else { branch })
                .on_hover_text(text(&data["root"]));
            if !upstream.is_empty() {
                ui.weak(format!("{upstream}   ↑{} ↓{}", data["ahead"], data["behind"]));
            } else if !remotes.is_empty() {
                egui::ComboBox::from_id_salt("publish-remote")
                    .selected_text(&self.remote)
                    .show_ui(ui, |ui| {
                        for remote in remotes.iter().map(text) {
                            ui.selectable_value(&mut self.remote, remote.into(), remote);
                        }
                    });
            } else {
                ui.weak("未配置远端");
            }
            for (op, label) in [("fetch", "抓取"), ("pull", "快进拉取"), ("push", "推送")] {
                let enabled = match op {
                    "fetch" => !remotes.is_empty(),
                    "pull" => !upstream.is_empty(),
                    _ => !branch.is_empty() && !remotes.is_empty(),
                };
                if ui.add_enabled(enabled, Button::new(label)).clicked() {
                    let mut args = json!({});
                    let note = if op == "push" && upstream.is_empty() {
                        args["upstream"] = json!(self.remote);
                        format!("首次推送并设置上游：{}/{branch}", self.remote)
                    } else {
                        format!("使用当前 Git 远端配置。上游：{upstream}\n拉取仅快进，推送不加 --force。")
                    };
                    next = Some(ActionUi::Write(git(data, op, label, args, note)));
                }
            }
            ui.menu_button("更多…", |ui| {
                let actions = [
                    ("stash", "贮藏改动", "包含未跟踪文件，贮藏后将从工作区移走。"),
                    ("stash-pop", "恢复最近的贮藏", "应用最近一次贮藏，成功后删除该贮藏。"),
                    (
                        "create-pr",
                        "创建 PR",
                        "必要时会先推送当前分支。使用 gh 创建 PR 或返回比对链接。",
                    ),
                ];
                for (op, label, detail) in actions {
                    let allowed = match op {
                        "stash" => !rows(&data["files"]).is_empty(),
                        "stash-pop" => !rows(&data["stashes"]).is_empty(),
                        _ => can_auto_push(data),
                    };
                    if ui.add_enabled(allowed, Button::new(label)).clicked() {
                        next = Some(ActionUi::Write(git(data, op, label, json!({}), detail.into())));
                        ui.close();
                    }
                }
            });
        });
        next
    }

    pub fn show(&mut self, ui: &mut Ui, data: &Value) -> Option<ActionUi> {
        let mut next = None;
        let current = data["guard"].is_string();
        if !current {
            ui.weak("当前后台服务为旧版本，仅供查看。任务结束后重启客户端可写入。");
        }
        ui.add_enabled_ui(current, |ui| next = self.sync_bar(ui, data));
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Changes, "改动"),
                (Tab::History, "历史"),
                (Tab::Branches, "分支"),
                (Tab::Remotes, "远端"),
                (Tab::Worktrees, "工作树"),
            ] {
                ui.selectable_value(&mut self.tab, tab, label);
            }
        });
        ui.separator();
        let response = next.or_else(|| match self.tab {
            Tab::Changes => self.changes(ui, data),
            tab => {
                ScrollArea::vertical()
                    .id_salt("git-panel")
                    .show(ui, |ui| match tab {
                        Tab::Branches => self.branches(ui, data).map(ActionUi::Write),
                        Tab::Worktrees => self.worktrees(ui, data),
                        Tab::Remotes => self.remotes(ui, data).map(ActionUi::Write),
                        _ => self.history(ui, data),
                    })
                    .inner
            }
        });
        // A running older service can still serve diffs, but cannot check for stale writes.
        response.filter(|action| current || !matches!(action, ActionUi::Write(_)))
    }
}
