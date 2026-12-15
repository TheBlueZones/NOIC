//! File access stays on the core's session-scoped routes, including the worktree and symlink checks.
use crate::api::{Api, Reply};
use crate::bridge::{Action, Bridge};
use crate::chat::{rows, text};
use eframe::egui::{self, Ui};
use serde_json::Value;
use std::path::Path;

#[derive(Clone)]
pub enum Page {
    Changes,
    Folder(String),
    Preview(String),
    Git,
    Diff {
        path: String,
        staged: bool,
        untracked: bool,
    },
}

impl Page {
    pub fn load(&self, api: &Api, id: &str) -> Reply {
        let session = ("session", id);
        match self {
            Self::Changes => api.get(&format!("sessions/{id}/changes")),
            Self::Folder(path) => api.query("workbench/files", &[session, ("path", path)]),
            Self::Preview(path) => api.query(&format!("sessions/{id}/file-preview"), &[("path", path)]),
            Self::Git => api.query("workbench/git", &[session]),
            Self::Diff {
                path,
                staged,
                untracked,
            } => api.query(
                "workbench/git-diff",
                &[
                    session,
                    ("path", path),
                    ("staged", if *staged { "1" } else { "0" }),
                    ("untracked", if *untracked { "1" } else { "0" }),
                ],
            ),
        }
    }

    fn show(&self, ui: &mut Ui, data: &Value) -> Option<Page> {
        let mut next = None;
        match self {
            Self::Changes | Self::Diff { .. } => {
                let patch = text(&data["patch"]);
                if patch.is_empty() {
                    ui.weak(data["off"].as_str().unwrap_or("没有可用的变更"));
                } else {
                    ui.monospace(patch);
                }
            }
            Self::Folder(_) => {
                let folder = text(&data["folder"]);
                ui.label(folder);
                if folder != text(&data["root"]) && ui.button("上一级").clicked() {
                    next = parent(folder);
                }
                for item in rows(&data["items"]) {
                    let name = text(&item["name"]);
                    let dir = item["directory"] == true;
                    if ui.button(if dir { format!("{name}/") } else { name.into() }).clicked() {
                        let path = text(&item["path"]).to_owned();
                        next = Some(if dir { Page::Folder(path) } else { Page::Preview(path) });
                    }
                }
            }
            Self::Preview(path) => {
                ui.label(path);
                if ui.button("返回所在目录").clicked() {
                    next = parent(path);
                }
                if let Some(content) = data["text"].as_str() {
                    ui.monospace(content);
                } else if data["rows"].is_array() {
                    for row in rows(&data["rows"]) {
                        ui.monospace(rows(row).iter().map(text).collect::<Vec<_>>().join("  |  "));
                    }
                } else {
                    ui.weak("当前仅预览文本文件与表格。");
                }
            }
            Self::Git => {
                ui.strong(text(&data["branch"]));
                if rows(&data["files"]).is_empty() {
                    ui.label("工作区没有改动");
                }
                for file in rows(&data["files"]) {
                    let path = text(&file["path"]);
                    let index = text(&file["index"]);
                    let tree = text(&file["worktree"]);
                    ui.horizontal(|ui| {
                        ui.label(path);
                        if !matches!(index, " " | "?") && ui.button("暂存区").clicked() {
                            next = Some(Page::Diff {
                                path: path.into(),
                                staged: true,
                                untracked: false,
                            });
                        }
                        if tree != " " && ui.button(if tree == "?" { "未跟踪" } else { "工作区" }).clicked() {
                            next = Some(Page::Diff {
                                path: path.into(),
                                staged: false,
                                untracked: tree == "?",
                            });
                        }
                    });
                }
                ui.separator();
                ui.monospace(text(&data["log"]));
            }
        }
        if data["cut"] == true {
            ui.weak("仅显示部分内容");
        }
        next
    }
}

fn parent(path: &str) -> Option<Page> {
    Path::new(path).parent()?.to_str().map(|p| Page::Folder(p.into()))
}

#[derive(Default)]
pub struct Workbench {
    pub open: bool,
    pub result: Option<(Page, Reply)>,
}

impl Workbench {
    pub fn show(&mut self, ctx: &egui::Context, bridge: &mut Bridge) {
        let mut next = None;
        egui::Window::new("项目工作台")
            .open(&mut self.open)
            .default_size([780., 500.])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("会话变更").clicked() {
                        next = Some(Page::Changes);
                    }
                    if ui.button("项目文件").clicked() {
                        next = Some(Page::Folder(".".into()));
                    }
                    if ui.button("Git 状态").clicked() {
                        next = Some(Page::Git);
                    }
                    if let Some((current, _)) = &self.result
                        && ui.button("刷新").clicked()
                    {
                        next = Some(current.clone());
                    }
                });
                ui.separator();
                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match &self.result {
                        None => {
                            ui.spinner();
                        }
                        Some((page, Ok(data))) => {
                            if let Some(dest) = page.show(ui, data) {
                                next = Some(dest);
                            }
                        }
                        Some((_, Err(message))) => {
                            ui.colored_label(ui.visuals().error_fg_color, message);
                        }
                    });
            });
        if let Some(page) = next {
            self.result = None;
            bridge.go(Action::Inspect(page));
        }
    }
}
