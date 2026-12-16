use super::*;
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

#[derive(Default)]
pub(super) struct ProjectDialog {
    old: String,
    name: String,
    deleting: bool,
    focused: bool,
    error: String,
}

enum Entry<'a> {
    Project(&'a str, usize),
    Session(&'a Value),
}

fn relative_time(seconds: f64) -> String {
    if seconds < 90. {
        "刚刚".into()
    } else if seconds < 3600. {
        format!("{}m", (seconds / 60.).round())
    } else if seconds < 86400. {
        format!("{}h", (seconds / 3600.).round())
    } else {
        format!("{}d", (seconds / 86400.).round())
    }
}

// Keep the status in its own gutter so starting a task never moves the title.
fn busy_dot(ui: &Ui, center: egui::Pos2) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, ripple::rgb(0xff4d8d));
    for i in 0..16 {
        let dir = egui::Vec2::angled(std::f32::consts::TAU * i as f32 / 16.);
        let t = (dir.x + dir.y) * std::f32::consts::FRAC_1_SQRT_2;
        let edge = if t < 0. { 0xff8a2a } else { 0x7a4dff };
        let color = ripple::rgb(0xff4d8d).lerp_to_gamma(ripple::rgb(edge), t.abs());
        mesh.colored_vertex(center + dir * 4., color);
        mesh.add_triangle(0, i + 1, (i + 1) % 16 + 1);
    }
    ui.painter().add(mesh);
}

// Keep all hit targets stable even when the title can borrow the hidden menu's space.
fn tree_row(ui: &mut Ui, entry: Entry<'_>, selected: bool, menu: Option<impl FnOnce(&mut Ui)>) -> (bool, bool) {
    use egui::{Align2, FontId, Rect, Sense};
    let p = ripple::palette(ui);
    let id = ui.id();
    let project = matches!(entry, Entry::Project(..));
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 30.));
    let mut body = rect;
    let mut expanded = true;
    let mut secondary = false;
    let mut arrow = None;
    if project {
        let key = id.with("collapse");
        expanded = ui.data(|d| d.get_temp(key)).unwrap_or(true);
        let (left, rest) = body.split_left_right_at_x(body.left() + 26.);
        body = rest;
        let toggle = ui
            .interact(left, key, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if toggle.clicked() {
            expanded = !expanded;
            ui.data_mut(|d| d.insert_temp(key, expanded));
        }
        secondary = toggle.secondary_clicked();
        arrow = Some(toggle.on_hover_text(if expanded { "折叠" } else { "展开" }));
    }
    let more = menu.as_ref().map(|_| {
        let (rest, end) = body.split_left_right_at_x(body.right() - 28.);
        body = rest;
        ui.interact(end, id.with("more"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
    });
    let row = ui
        .interact(body, id.with("open"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = ui.rect_contains_pointer(rect);
    let show_menu = more
        .as_ref()
        .is_some_and(|r| hovered || r.has_focus() || row.has_focus() || egui::Popup::menu(r).is_open());
    if selected && !project {
        ui.painter().rect_filled(rect, 8, p.tint);
    } else if hovered || row.has_focus() || show_menu {
        ui.painter().rect_filled(rect, 8, p.hover);
    }
    if let Some(toggle) = arrow {
        let glyph = if expanded { "down" } else { "right" };
        let color = if toggle.hovered() || toggle.has_focus() {
            p.ink
        } else {
            p.muted
        };
        let left = toggle.rect.left_center();
        ripple::icon(ui, glyph, color, 11.)
            .paint_at(ui, Rect::from_center_size(left + vec2(5., 0.), vec2(11., 11.)));
        ripple::icon(ui, "folder", if selected { p.soft } else { color }, 15.)
            .paint_at(ui, Rect::from_center_size(left + vec2(18., 0.), vec2(15., 15.)));
    }
    let (title, meta) = match entry {
        Entry::Project(name, count) => (name, Some(count.to_string())),
        Entry::Session(session) => {
            let title = text(&session["title"]);
            let center = rect.left_center() + vec2(13., 0.);
            if session["busy"] == true {
                busy_dot(ui, center);
            } else if session["pinned"] == true {
                ui.painter()
                    .text(center, Align2::CENTER_CENTER, "★", FontId::proportional(12.), p.muted);
            }
            let age = session["updated"].as_f64().filter(|t| *t > 0.).map(|updated| {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs_f64();
                relative_time(now - updated)
            });
            (if title.is_empty() { "新会话" } else { title }, age)
        }
    };
    let mut end = rect.right() - 8.;
    if show_menu {
        end = body.right() - 3.;
    } else if let Some(meta) = meta {
        let number = ui.painter().text(
            rect.right_center() - vec2(8., 0.),
            Align2::RIGHT_CENTER,
            meta,
            FontId::proportional(11.5),
            p.faint,
        );
        end = number.left() - 8.;
    }
    let left = rect.left_center() + vec2(29., 0.);
    let label = egui::WidgetText::from(RichText::new(title).size(13.5)).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (end - left.x).max(1.),
        egui::TextStyle::Button,
    );
    let clipped = label.elided;
    ui.painter().galley(
        left - vec2(0., label.size().y / 2.),
        label,
        if selected || hovered {
            p.ink
        } else if project {
            p.muted
        } else {
            p.soft
        },
    );
    row.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    if let (Some(more), Some(menu)) = (more, menu) {
        if show_menu {
            let center = more.rect.center();
            if more.hovered() || more.has_focus() {
                ui.painter()
                    .rect_filled(Rect::from_center_size(center, vec2(24., 24.)), 7, p.border);
            }
            ripple::icon(ui, "more", p.muted, 16.).paint_at(ui, Rect::from_center_size(center, vec2(16., 16.)));
        }
        more.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "更多操作"));
        if secondary || row.secondary_clicked() || more.secondary_clicked() {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&more));
        }
        egui::Popup::menu(&more).show(menu);
    }
    let clicked = row.clicked();
    if clipped {
        row.on_hover_text(title);
    } else if project {
        row.on_hover_text("在此项目中新建会话");
    }
    (clicked, expanded)
}

fn session_link(ui: &mut Ui, row: &Value, state: &Value) -> bool {
    ui.push_id(text(&row["id"]), |ui| {
        tree_row(ui, Entry::Session(row), row["id"] == state["id"], None::<fn(&mut Ui)>).0
    })
    .inner
}

impl App {
    pub(super) fn poll_sessions(&mut self, ctx: &Context) {
        let now = Instant::now();
        if self.next_poll <= now && !self.disconnected && !self.loading {
            self.dispatch(Action::Tasks);
            self.next_poll = now + Duration::from_secs(12);
        }
        if !self.disconnected {
            ctx.request_repaint_after(
                self.next_poll
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(250)),
            );
        }
    }

    pub(super) fn sidebar(&mut self, ctx: &Context) {
        let mut open = None;
        let mut new_group = None;
        let mut development = None;
        let mut move_to = None;
        egui::SidePanel::left("projects")
            .default_width(264.)
            .width_range(220.0..=385.)
            .frame(Frame::new().fill(self.palette.side).inner_margin(12))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    ui.add_space(8.);
                    self.logo(ui, 92.);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let hint = if cfg!(target_os = "macos") {
                            "收起侧栏  ⌘B"
                        } else {
                            "收起侧栏  Ctrl+B"
                        };
                        if tool(ui, "side", hint) {
                            self.sidebar = false;
                        }
                    });
                });
                ui.add_space(14.);
                let (new, search) = if cfg!(target_os = "macos") {
                    ("⌘N", "⌘K")
                } else {
                    ("Ctrl+N", "Ctrl+K")
                };
                if ripple::nav(ui, "new", "新建对话", new, false) {
                    new_group = Some(self.group.clone());
                }
                let toggle_search = ripple::nav(ui, "search", "搜索对话", search, self.search_open);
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
                        self.dispatch(Action::Search(self.query.clone()));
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
                    self.cards.open_studio(0);
                }
                if ripple::nav(ui, "code", "代码", "", false) {
                    if self.chat.state["id"].is_string() {
                        self.workbench.open(&mut self.bridge);
                    } else {
                        self.drawings.note = "选择一个已有会话即可打开项目工作台".into();
                    }
                }
                ui.add_space(16.);
                ui.horizontal(|ui| {
                    ui.add_space(8.);
                    ui.label(RichText::new("项目").size(12.).color(self.palette.faint));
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
                    .id_salt("session-list")
                    .max_height((ui.available_height() - 48.).max(1.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.;
                        if !self.results.is_null() {
                            ui.weak("搜索结果");
                            for row in rows(&self.results["hits"]) {
                                if session_link(ui, row, &self.chat.state) {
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
                            ui.push_id(("linked-project", id), |ui| {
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
                                        && session_link(ui, row, &self.chat.state)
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
                                let menu = (!name.is_empty()).then_some(|ui: &mut Ui| {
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
                                let (clicked, expanded) =
                                    tree_row(ui, Entry::Project(label, tasks.len()), self.group == name, menu);
                                if clicked {
                                    new_group = Some(name.to_owned());
                                }
                                if !expanded {
                                    return;
                                }
                                for row in tasks {
                                    let id = text(&row["id"]);
                                    ui.push_id(id, |ui| {
                                        let menu = |ui: &mut Ui| {
                                            ui.weak("移至项目");
                                            for target in
                                                self.projects.groups.keys().map(String::as_str).chain([""])
                                            {
                                                let label = if target.is_empty() { "未分类" } else { target };
                                                if ui.selectable_label(target == name, label).clicked() {
                                                    move_to = Some((id.to_owned(), target.to_owned()));
                                                    ui.close();
                                                }
                                            }
                                        };
                                        let selected = self.chat.state["id"] == id;
                                        if tree_row(ui, Entry::Session(row), selected, Some(menu)).0 {
                                            open = Some(id.to_owned());
                                        }
                                    });
                                }
                                ui.add_space(6.);
                            });
                        }
                    });
                ui.add_space(6.);
                if ripple::nav(ui, "inbox", "已归档", "", self.show_archive) {
                    self.show_archive = true;
                    self.archive = Value::Null;
                    self.dispatch(Action::Archived);
                }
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
                .stroke(Stroke::new(1_f32, border))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_age_matches_the_web_minute_and_hour_cutoffs() {
        for (seconds, expected) in [(-2., "刚刚"), (89., "刚刚"), (90., "2m"), (3600., "1h"), (86400., "1d")] {
            assert_eq!(relative_time(seconds), expected);
        }
    }

    #[test]
    fn status_and_time_leave_room_for_long_session_titles() {
        let ctx = Context::default();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
        let viewport = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(212., 120.))),
            ..Default::default()
        };
        let output = ctx.run(viewport, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for busy in [false, true] {
                    let row = json!({
                        "id": busy.to_string(), "title": "long ".repeat(50), "busy": busy, "updated": now - 7200.
                    });
                    session_link(ui, &row, &Value::Null);
                }
            });
        });
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t),
                _ => None,
            })
            .collect();
        let titles: Vec<_> = labels.iter().filter(|t| t.galley.text().starts_with("long")).collect();
        assert_eq!(titles.len(), 2);
        assert_eq!(titles[0].pos.x, titles[1].pos.x);
        let times: Vec<_> = labels.iter().filter(|t| t.galley.text() == "2h").collect();
        assert_eq!(times.len(), 2);
        for (title, time) in titles.iter().zip(times) {
            assert!(title.galley.elided);
            assert!(title.pos.x + title.galley.size().x < time.pos.x);
        }
    }
}
