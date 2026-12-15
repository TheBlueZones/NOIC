use super::*;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

type Groups = BTreeMap<String, Vec<String>>;

#[derive(Default)]
pub(super) struct Projects {
    file: PathBuf,
    groups: Groups,
}

impl Projects {
    pub(super) fn load(file: PathBuf) -> Result<Self, String> {
        let groups = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "项目索引格式错误，未覆盖原文件")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Groups::new(),
            Err(_) => return Err("无法读取项目索引".into()),
        };
        Ok(Self { file, groups })
    }

    fn save(&mut self, groups: Groups) -> Result<(), String> {
        let parent = self.file.parent().ok_or("项目索引不可用")?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| "无法写入项目目录")?;
        serde_json::to_writer_pretty(&mut tmp, &groups).map_err(|_| "无法写入项目索引")?;
        if Self::load(self.file.clone())?.groups != self.groups {
            return Err("其他窗口修改了项目，请重新载入后再试".into());
        }
        tmp.persist(&self.file).map_err(|_| "项目保存失败")?;
        self.groups = groups;
        Ok(())
    }

    pub(super) fn group(&self, id: &str) -> &str {
        self.groups
            .iter()
            .find(|(_, list)| list.iter().any(|s| s == id))
            .map(|(name, _)| name.as_str())
            .unwrap_or_default()
    }

    pub(super) fn rename(&mut self, old: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name == "未分类" || self.groups.contains_key(name) {
            return Err("请输入不重复的项目名称".into());
        }
        let mut groups = self.groups.clone();
        let members = if old.is_empty() {
            vec![]
        } else {
            groups.remove(old).ok_or("找不到项目")?
        };
        groups.insert(name.into(), members);
        self.save(groups)
    }

    pub(super) fn delete(&mut self, name: &str) -> Result<(), String> {
        let mut groups = self.groups.clone();
        groups.remove(name).ok_or("找不到项目")?;
        self.save(groups)
    }

    pub(super) fn assign(&mut self, id: &str, target: &str) -> Result<(), String> {
        if id.is_empty() {
            return Err("请先选择会话".into());
        }
        let mut groups = self.groups.clone();
        for members in groups.values_mut() {
            members.retain(|s| s != id);
        }
        if !target.is_empty() {
            groups.get_mut(target).ok_or("找不到项目")?.push(id.into());
        }
        self.save(groups)
    }
}

pub(super) fn phase(row: &Value) -> &'static str {
    if row["busy"] == true {
        match text(&row["doing"]["kind"]) {
            "thinking" => "思考中",
            "writing" => "回复中",
            "command" => "执行命令",
            "tool" => "调用工具",
            "compacting" => "压缩上下文",
            "retrying" => "重试中",
            _ => "处理中",
        }
    } else {
        match text(&row["status"]) {
            "replied" | "done" => "已完成",
            "error" | "failed" => "出错",
            "interrupted" | "cancelled" => "已停止",
            _ => "空闲",
        }
    }
}

impl App {
    pub(super) fn activity(&mut self, ctx: &Context) {
        let now = Instant::now();
        if self.next_poll <= now && !self.disconnected && !self.loading {
            self.bridge.go(Action::Tasks);
            self.next_poll = now + Duration::from_secs(if self.floating { 2 } else { 12 });
        }
        if !self.disconnected {
            ctx.request_repaint_after(
                self.next_poll
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(250)),
            );
        }
        if !self.floating {
            return;
        }
        let mut open = None;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("noic-progress"),
            egui::ViewportBuilder::default()
                .with_title("NOIC · 会话进度")
                .with_inner_size([340., 330.])
                .with_min_inner_size([250., 140.])
                .with_always_on_top(),
            |ctx, _| {
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.floating = false;
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    let tasks = rows(&self.tasks["items"]);
                    let busy = tasks.iter().filter(|s| s["busy"] == true).count();
                    ui.horizontal(|ui| {
                        self.logo(ui, 65.);
                        ui.strong(format!("{busy} 个会话进行中"));
                    });
                    if self.disconnected || !self.task_error.is_empty() {
                        ui.label("进度暂时无法刷新");
                    }
                    if tasks.is_empty() {
                        ui.weak("暂无会话");
                    }
                    ScrollArea::vertical().show(ui, |ui| {
                        for row in tasks
                            .iter()
                            .filter(|r| r["busy"] == true)
                            .chain(tasks.iter().filter(|r| r["busy"] != true && r["archived"] != true))
                        {
                            ui.separator();
                            ui.horizontal(|ui| {
                                if row["busy"] == true {
                                    ui.spinner();
                                }
                                ui.colored_label(self.palette.accent, phase(row));
                                ui.weak(self.projects.group(text(&row["id"])));
                            });
                            if session_row(ui, row, &self.chat.state) {
                                open = Some(text(&row["id"]).to_owned());
                            }
                            if let Some(label) = row["doing"]["label"].as_str() {
                                ui.add(egui::Label::new(RichText::new(label).small().weak()).truncate());
                            }
                        }
                    });
                });
            },
        );
        if let Some(id) = open {
            self.navigate(Action::Open(id));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    pub(super) fn sidebar(&mut self, ctx: &Context) {
        let mut open = None;
        let mut new_group = None;
        let mut development = None;
        let mut move_to = None;
        let mut remove = None;
        egui::SidePanel::left("projects")
            .default_width(265.)
            .width_range(220.0..=385.)
            .frame(Frame::new().fill(self.palette.side).inner_margin(15))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    self.logo(ui, 95.);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("＋ 项目").clicked() {
                            self.edit_group = Some((String::new(), String::new()));
                        }
                    });
                });
                ui.add_space(9.);
                if ui
                    .add_sized(
                        [ui.available_width(), 35.],
                        Button::new(RichText::new("＋  新会话").color(self.palette.accent))
                            .fill(self.palette.tint)
                            .corner_radius(8),
                    )
                    .clicked()
                {
                    new_group = Some(self.group.clone());
                }
                let search = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text("搜索历史消息，回车确认")
                        .desired_width(f32::INFINITY),
                );
                if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.query.is_empty() {
                    self.bridge.go(Action::Search(self.query.clone()));
                }
                if search.changed() {
                    self.results = Value::Null;
                }
                if !self.task_error.is_empty() {
                    ui.weak(&self.task_error);
                }
                ScrollArea::vertical()
                    .max_height((ui.available_height() - 92.).max(60.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if !self.results.is_null() {
                            ui.weak("搜索结果");
                            for row in rows(&self.results["hits"]) {
                                if session_row(ui, row, &self.chat.state) {
                                    open = Some(text(&row["id"]).to_string());
                                }
                            }
                            if rows(&self.results["hits"]).is_empty() {
                                ui.label("没有匹配的会话");
                            }
                            return;
                        }
                        for ticket in rows(&self.tasks["development"]) {
                            let id = text(&ticket["id"]);
                            let active = text(&ticket["active"]);
                            let folder = std::path::Path::new(active).file_name().unwrap_or_default();
                            let sessions = rows(&ticket["sessions"]);
                            ui.push_id(("brook", id), |ui| {
                                let heading = format!("{id} · {}", folder.to_string_lossy());
                                if ui
                                    .add(Button::new(RichText::new(heading).strong()).frame(false).truncate())
                                    .on_hover_text(format!("在 IDEA 当前工作树中新建会话：{active}"))
                                    .clicked()
                                {
                                    development = Some(active.to_owned());
                                }
                                for row in rows(&self.tasks["items"]) {
                                    if row["archived"] != true
                                        && sessions.contains(&row["id"])
                                        && session_row(ui, row, &self.chat.state)
                                    {
                                        open = Some(text(&row["id"]).to_owned());
                                    }
                                }
                                ui.separator();
                            });
                        }
                        let mut grouped = BTreeMap::<&str, Vec<&Value>>::new();
                        for row in rows(&self.tasks["items"]) {
                            if row["archived"] != true {
                                grouped
                                    .entry(self.projects.group(text(&row["id"])))
                                    .or_default()
                                    .push(row);
                            }
                        }
                        for name in self.projects.groups.keys().map(String::as_str).chain([""]) {
                            let label = if name.is_empty() { "未分类" } else { name };
                            let mut tasks = grouped.remove(name).unwrap_or_default();
                            tasks.sort_by_key(|row| row["pinned"] != true);
                            ui.push_id(name, |ui| {
                                let color = if self.group == name {
                                    self.palette.accent
                                } else {
                                    self.palette.ink
                                };
                                ui.horizontal(|ui| {
                                    if !name.is_empty() {
                                        ui.menu_button("···", |ui| {
                                            if ui.button("重命名").clicked() {
                                                self.edit_group = Some((name.into(), name.into()));
                                                ui.close();
                                            }
                                            if ui.button("删除项目，保留会话").clicked() {
                                                remove = Some(name.to_owned());
                                                ui.close();
                                            }
                                        });
                                    }
                                    let title = RichText::new(format!("{label}  ·  {}", tasks.len()))
                                        .strong()
                                        .color(color);
                                    if ui
                                        .add(Button::new(title).frame(false).truncate())
                                        .on_hover_text("在此项目中新建会话")
                                        .clicked()
                                    {
                                        new_group = Some(name.to_owned());
                                    }
                                });
                                for row in tasks {
                                    let id = text(&row["id"]);
                                    ui.push_id(id, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.menu_button("→", |ui| {
                                                ui.weak("移至项目");
                                                for target in
                                                    self.projects.groups.keys().map(String::as_str).chain([""])
                                                {
                                                    let label =
                                                        if target.is_empty() { "未分类" } else { target };
                                                    if ui.selectable_label(target == name, label).clicked() {
                                                        move_to = Some((id.to_owned(), target.to_owned()));
                                                        ui.close();
                                                    }
                                                }
                                            });
                                            if session_row(ui, row, &self.chat.state) {
                                                open = Some(id.to_owned());
                                            }
                                        })
                                    });
                                }
                                ui.add_space(4.);
                            });
                        }
                        if ui.small_button("已归档").clicked() {
                            self.show_archive = true;
                            self.archive = Value::Null;
                            self.bridge.go(Action::Archived);
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.selectable_label(self.floating, "进度悬浮窗").clicked() {
                        self.floating = !self.floating;
                        self.next_poll = Instant::now();
                        ctx.request_repaint();
                    }
                    if ui.button("本地图表").clicked() {
                        self.show_studio = true;
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("设置").clicked() {
                        self.show_settings = true;
                        self.bridge.go(Action::Settings);
                    }
                    ui.weak(format!("NOIC  {}", env!("CARGO_PKG_VERSION")));
                });
            });
        if let Some(id) = open {
            self.navigate(Action::Open(id));
        }
        if let Some(path) = development
            && self.navigate(Action::Home(Some(path)))
        {
            self.group.clear();
        }
        if let Some(group) = new_group {
            self.new_chat(group);
        }
        if let Some((id, group)) = move_to {
            if let Err(e) = self.projects.assign(&id, &group) {
                self.error = e;
            } else if self.chat.state["id"] == id {
                self.group = group;
            }
        }
        if let Some(name) = remove {
            if let Err(e) = self.projects.delete(&name) {
                self.error = e;
            } else if self.group == name {
                self.group.clear();
            }
        }
        if let Some((old, mut name)) = self.edit_group.take() {
            let mut shown = true;
            let title = if old.is_empty() {
                "新建项目"
            } else {
                "重命名项目"
            };
            let mut done = false;
            egui::Window::new(title)
                .open(&mut shown)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    let field = ui.add(TextEdit::singleline(&mut name).char_limit(64).hint_text("项目名称"));
                    ui.weak("仅用于归类会话，无需选择目录。");
                    if ui.button("保存").clicked() || field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                    {
                        match self.projects.rename(&old, &name) {
                            Ok(()) => {
                                if old.is_empty() {
                                    self.new_chat(name.trim().into());
                                } else if old == self.group {
                                    self.group = name.trim().into();
                                }
                                done = true;
                            }
                            Err(e) => self.error = e,
                        }
                    }
                });
            if shown && !done {
                self.edit_group = Some((old, name));
            }
        }
    }
}
