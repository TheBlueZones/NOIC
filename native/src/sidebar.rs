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

    fn validate(&self, name: &str) -> Result<(), &'static str> {
        match name.trim() {
            "" => Err("请输入项目名称"),
            "未分类" => Err("「未分类」是默认分组，请换一个名称"),
            key if self.groups.contains_key(key) => Err("已有同名项目"),
            _ => Ok(()),
        }
    }

    pub(super) fn rename(&mut self, old: &str, name: &str) -> Result<(), String> {
        self.validate(name)?;
        let name = name.trim();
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

#[derive(Default)]
pub(super) struct ProjectDialog {
    old: String,
    name: String,
    deleting: bool,
    focused: bool,
    error: String,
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
                                let name = self.projects.group(text(&row["id"]));
                                ui.add(egui::Label::new(RichText::new(name).weak()).truncate())
                                    .on_hover_text(name);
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
        egui::SidePanel::left("projects")
            .default_width(252.)
            .width_range(220.0..=385.)
            .frame(Frame::new().fill(self.palette.side).inner_margin(13))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                ui.horizontal(|ui| {
                    ui.add_space(8.);
                    self.logo(ui, 82.);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if tool(ui, "side", "收起侧栏  ⌘B") {
                            self.sidebar = false;
                        }
                    });
                });
                ui.add_space(18.);
                if ripple::nav(ui, "new", "新建对话", "⌘ N", false) {
                    new_group = Some(self.group.clone());
                }
                let toggle_search = ripple::nav(ui, "search", "搜索对话", "⌘ K", self.search_open);
                if toggle_search {
                    self.search_open = !self.search_open;
                    self.results = Value::Null;
                    self.query.clear();
                }
                if self.search_open {
                    let search = ui.add(
                        TextEdit::singleline(&mut self.query)
                            .id(egui::Id::new("search"))
                            .margin(egui::Margin::symmetric(10, 8))
                            .hint_text("输入关键词，回车查找")
                            .desired_width(f32::INFINITY),
                    );
                    if toggle_search {
                        search.request_focus();
                    }
                    if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.query.is_empty() {
                        self.bridge.go(Action::Search(self.query.clone()));
                    }
                    if search.changed() {
                        self.results = Value::Null;
                    }
                    if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                        self.query.clear();
                        self.results = Value::Null;
                        self.search_open = false;
                    }
                }
                if ripple::nav(ui, "flow", "图表", "", false) {
                    self.show_settings = false;
                    self.cards.open_studio(0);
                }
                if ripple::nav(ui, "code", "代码", "", false) {
                    if self.chat.state["id"].is_string() {
                        self.workbench.open(&mut self.bridge);
                    } else {
                        self.drawings.note = "选择一个已有会话即可打开项目工作台".into();
                    }
                }
                ui.add_space(13.);
                ui.horizontal(|ui| {
                    ui.add_space(5.);
                    ui.weak("项目");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if tool(ui, "plus", "新建项目分类") {
                            self.edit_group = Some(ProjectDialog::default());
                        }
                    });
                });
                if !self.task_error.is_empty() {
                    ui.weak(&self.task_error);
                }
                ScrollArea::vertical()
                    .max_height((ui.available_height() - 73.).max(60.))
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
                        self.cards.conversation_links(ui);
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
                            let label = if name.is_empty() {
                                "最近对话 · 未分类"
                            } else {
                                name
                            };
                            let mut tasks = grouped.remove(name).unwrap_or_default();
                            tasks.sort_by_key(|row| row["pinned"] != true);
                            ui.push_id(name, |ui| {
                                let color = if self.group == name {
                                    self.palette.accent
                                } else {
                                    self.palette.ink
                                };
                                ui.horizontal(|ui| {
                                    ui.style_mut().visuals.button_frame = false;
                                    if !name.is_empty() {
                                        ui.add(ripple::icon(ui, "folder", self.palette.accent, 16.));
                                        ui.menu_button("···", |ui| {
                                            if ui.button("重命名").clicked() {
                                                self.edit_group = Some(ProjectDialog {
                                                    old: name.into(),
                                                    name: name.into(),
                                                    ..Default::default()
                                                });
                                                ui.close();
                                            }
                                            if ui.button("删除项目，保留会话").clicked() {
                                                self.edit_group = Some(ProjectDialog {
                                                    old: name.into(),
                                                    deleting: true,
                                                    ..Default::default()
                                                });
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
                                            ui.style_mut().visuals.button_frame = false;
                                            ui.menu_button("···", |ui| {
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
                        if ui
                            .add(caption(ui, "inbox", "已归档").frame_when_inactive(false))
                            .clicked()
                        {
                            self.show_archive = true;
                            self.archive = Value::Null;
                            self.bridge.go(Action::Archived);
                        }
                    });
                ui.separator();
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(35., 35.), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 17., self.palette.action);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "N",
                        egui::FontId::proportional(16.),
                        self.palette.base,
                    );
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 83.).max(70.));
                        ui.label(RichText::new("NOIC").size(13.).strong());
                        ui.small("本地工作区");
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().button_padding = vec2(5., 4.);
                        if tool(ui, "gear", "设置") {
                            self.open_preferences();
                        }
                        if tool(ui, "activity", "进度悬浮窗") {
                            self.floating = !self.floating;
                            self.next_poll = Instant::now();
                            ctx.request_repaint();
                        }
                    });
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
    }

    pub(super) fn project_dialog(&mut self, ctx: &Context) {
        let Some(mut form) = self.edit_group.take() else { return };
        let creating = form.old.is_empty();
        let (title, button) = if form.deleting {
            ("删除项目", "删除项目")
        } else if creating {
            ("新建项目", "创建")
        } else {
            ("重命名项目", "保存")
        };
        let (mut submit, mut cancel) = (false, false);
        let symbol = if form.deleting { "trash" } else { "folder" };
        let closed = ripple::dialog(ctx, symbol, title, 382., |ui| {
            if form.deleting {
                ui.label(format!("删除「{}」后，其中的会话会移至「未分类」。", form.old));
                ui.weak("不会删除会话、文件或工作目录。");
                if !form.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &form.error);
                }
                (submit, cancel) = ripple::confirm_row(ui, button, true);
                return;
            }
            ui.label(RichText::new("项目名称").size(13.).color(self.palette.muted));
            let id = ui.id().with("project-name");
            let border = if ui.memory(|m| m.has_focus(id)) {
                self.palette.border.lerp_to_gamma(self.palette.accent, 0.6)
            } else {
                self.palette.border
            };
            let field = Frame::new()
                .fill(self.palette.base)
                .stroke(Stroke::new(1., border))
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::singleline(&mut form.name)
                            .id(id)
                            .frame(false)
                            .margin(0)
                            .desired_width(f32::INFINITY)
                            .char_limit(64)
                            .hint_text("例如：客户端设计"),
                    )
                })
                .inner;
            // The opening pointer release and the invisible area sizing pass can both surrender focus.
            if !form.focused && !ui.is_sizing_pass() && field.enabled() && !ui.input(|i| i.pointer.any_released()) {
                field.request_focus();
                form.focused = true;
            }
            if field.changed() {
                form.error.clear();
            }
            let name = form.name.trim();
            let invalid = self.projects.validate(name).err();
            ui.horizontal(|ui| {
                if !form.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, RichText::new(&form.error).size(13.));
                } else if name != form.old
                    && let Some(reason) = invalid
                {
                    ui.colored_label(ui.visuals().error_fg_color, RichText::new(reason).size(13.));
                } else {
                    ui.label(RichText::new("用于整理对话，不会创建文件夹。").size(13.).weak());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(format!("{} / 64", form.name.chars().count()));
                });
            });
            (submit, cancel) = ripple::confirm_row(ui, button, invalid.is_none());
            submit |= invalid.is_none() && field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        });
        if closed || cancel {
            return;
        }
        if submit {
            let result = if form.deleting {
                self.projects.delete(&form.old)
            } else {
                self.projects.rename(&form.old, &form.name)
            };
            match result {
                Ok(()) => {
                    if creating {
                        self.new_chat(form.name.trim().into());
                    } else if form.old == self.group {
                        self.group = form.name.trim().into();
                    }
                    return;
                }
                Err(e) => form.error = e,
            }
        }
        self.edit_group = Some(form);
    }
}
