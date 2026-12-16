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

    pub(super) fn first_group(&self, tasks: &Value) -> Option<&str> {
        if rows(&tasks["items"])
            .iter()
            .any(|row| row["archived"] != true && self.group(text(&row["id"])).is_empty())
        {
            return None;
        }
        self.groups.keys().next().map(String::as_str)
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

pub(super) const PAGE: usize = 5;

fn page_end(tasks: &[&Value], current: &Value, limit: usize) -> usize {
    let active = tasks
        .iter()
        .position(|task| task["id"] == *current)
        .map_or(0, |i| i + 1);
    limit.max(active).min(tasks.len())
}

fn recent(tasks: &mut Vec<&Value>) {
    tasks.retain(|task| task["archived"] != true);
    tasks.sort_by(|a, b| {
        (b["pinned"] == true).cmp(&(a["pinned"] == true)).then_with(|| {
            b["updated"]
                .as_f64()
                .unwrap_or_default()
                .total_cmp(&a["updated"].as_f64().unwrap_or_default())
        })
    });
}

fn project_tile(ui: &mut Ui, name: &str, index: usize, active: bool, busy: bool) -> egui::Response {
    use egui::{Align2, FontId, Sense, StrokeKind};
    let p = ripple::palette(ui);
    let (rect, button) = ui.allocate_exact_size(vec2(40., 40.), Sense::click());
    let tone = [0xe49c68, 0x83bd82, 0x59c3b1, 0xb193e8, 0x65b5d4, 0xe18aa9][index % 6];
    let color = ripple::rgb(tone);
    let label = if name.is_empty() { "未分类" } else { name };
    if active || button.hovered() || button.has_focus() {
        ui.painter().rect_filled(rect, 9, p.hover);
        if active || button.has_focus() {
            ui.painter()
                .rect_stroke(rect, 9, Stroke::new(1.5_f32, p.ink), StrokeKind::Inside);
        }
    }
    let inner = rect.shrink(4.);
    if name.is_empty() {
        ripple::icon(ui, "folder", p.soft, 18.).paint_at(ui, inner.shrink(7.));
    } else {
        ui.painter().rect_filled(inner, 7, p.side.lerp_to_gamma(color, 0.24));
        let initial = name.chars().next().unwrap().to_ascii_uppercase();
        let ink = if ui.visuals().dark_mode {
            color
        } else {
            color.lerp_to_gamma(p.ink, 0.5)
        };
        ui.painter().text(
            inner.center(),
            Align2::CENTER_CENTER,
            initial,
            FontId::proportional(16.),
            ink,
        );
    }
    if busy {
        let pos = inner.right_bottom() - vec2(1., 1.);
        ui.painter().circle_filled(pos, 5.5, p.side);
        busy_dot(ui, pos);
    }
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    button
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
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
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 32.));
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
        ui.painter().rect_filled(rect, 6, p.tint);
    } else if hovered || row.has_focus() || show_menu {
        ui.painter().rect_filled(rect, 6, p.hover);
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
            } else if matches!(text(&session["status"]), "failed" | "error" | "waiting") {
                let tone = if session["status"] == "waiting" {
                    0xe9a34b
                } else {
                    0xed7078
                };
                ui.painter().circle_filled(center, 3., ripple::rgb(tone));
            }
            (
                if title.is_empty() { "新会话" } else { title },
                (session["pinned"] == true).then(|| "◆".to_owned()),
            )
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
    let left = rect.left_center() + vec2(if project { 29. } else { 24. }, 0.);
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

fn project_menu(ui: &mut Ui, edit: &mut Option<ProjectDialog>, name: &str) {
    if ui.button("重命名").clicked() {
        *edit = Some(ProjectDialog {
            old: name.into(),
            name: name.into(),
            ..Default::default()
        });
        ui.close();
    }
    if ui.button("删除项目，保留会话").clicked() {
        *edit = Some(ProjectDialog {
            old: name.into(),
            deleting: true,
            ..Default::default()
        });
        ui.close();
    }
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

    fn ticket(&self) -> Option<&Value> {
        let id = self.linked.as_deref()?;
        rows(&self.tasks["development"]).iter().find(|t| t["id"] == id)
    }

    pub(super) fn start_here(&mut self) {
        if let Some(ticket) = self.ticket() {
            let path = text(&ticket["active"]).to_owned();
            if self.navigate(Action::Home(Some(path))) {
                self.group.clear();
            }
        } else {
            self.new_chat(self.group.clone());
        }
    }

    pub(super) fn sidebar(&mut self, ctx: &Context) {
        let mut open = None;
        let mut new_here = false;
        let mut request = None;
        let mut move_to = None;
        let mut choose = None;
        let mut groups = BTreeMap::<&str, Vec<&Value>>::new();
        for task in rows(&self.tasks["items"]) {
            groups
                .entry(self.projects.group(text(&task["id"])))
                .or_default()
                .push(task);
        }
        for group in groups.values_mut() {
            recent(group);
        }
        let tickets = rows(&self.tasks["development"]);
        let mut linked = BTreeMap::new();
        for ticket in tickets {
            let mut members = rows(&self.tasks["items"])
                .iter()
                .filter(|t| rows(&ticket["sessions"]).contains(&t["id"]))
                .collect();
            recent(&mut members);
            linked.insert(text(&ticket["id"]), members);
        }
        let rail = egui::SidePanel::left("workspaces")
            .exact_width(60.)
            .resizable(false)
            .frame(Frame::new().fill(self.palette.base).inner_margin(10));
        rail.show(ctx, |ui| {
            ui.add_space(3.);
            ui.spacing_mut().item_spacing.y = 8.;
            ScrollArea::vertical()
                .id_salt("tiles")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (i, (name, idea)) in self
                        .projects
                        .groups
                        .keys()
                        .map(|n| (n.as_str(), false))
                        .chain(tickets.iter().map(|t| (text(&t["id"]), true)))
                        .chain([("", false)])
                        .enumerate()
                    {
                        let active = if idea {
                            self.linked.as_deref() == Some(name)
                        } else {
                            self.linked.is_none() && name == self.group
                        };
                        let items = if idea { linked.get(name) } else { groups.get(name) };
                        let busy = items.is_some_and(|list| list.iter().any(|t| t["busy"] == true));
                        let tile = ui
                            .push_id((name, idea), |ui| project_tile(ui, name, i, active, busy))
                            .inner;
                        if tile.clicked() && (!active || self.search_open) {
                            let first = items.and_then(|list| list.first()).map(|t| text(&t["id"]).to_owned());
                            choose = Some((name.to_owned(), idea, first));
                        }
                        if !idea && !name.is_empty() {
                            tile.context_menu(|ui| project_menu(ui, &mut self.edit_group, name));
                        }
                    }
                    ui.vertical_centered(|ui| {
                        if tool(ui, "plus", "新建项目分类") {
                            self.edit_group = Some(ProjectDialog::default());
                        }
                    });
                });
        });
        let ticket = self
            .linked
            .as_deref()
            .and_then(|id| tickets.iter().find(|t| t["id"] == id));
        let active = ticket.map(|t| text(&t["id"])).unwrap_or(&self.group);
        let tasks = if ticket.is_some() {
            linked.get(active)
        } else {
            groups.get(active)
        };
        let tasks = tasks.map(Vec::as_slice).unwrap_or_default();
        let label = if active.is_empty() { "未分类" } else { active };
        egui::SidePanel::left("projects")
            .default_width(236.)
            .width_range(202.0..=330.)
            .frame(Frame::new().fill(self.palette.side).inner_margin(12))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    ui.add_space(8.);
                    ui.image((self.mark[self.dark as usize].id(), vec2(86., 86. * 74. / 253.)));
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
                ui.add_space(12.);
                let (new, search) = if cfg!(target_os = "macos") {
                    ("⌘N", "⌘K")
                } else {
                    ("Ctrl+N", "Ctrl+K")
                };
                let width = ui.available_width();
                let rect = egui::Rect::from_min_size(ui.next_widget_position(), vec2(width, 36.));
                ui.painter().rect_filled(rect, 8, self.palette.surface);
                ui.painter().rect_stroke(
                    rect,
                    8,
                    Stroke::new(1_f32, self.palette.border),
                    egui::StrokeKind::Inside,
                );
                new_here = ripple::nav(ui, "new", "新建对话", new, false);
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
                        request = Some(Action::Search(self.query.clone()));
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
                ui.columns(2, |cols| {
                    if ripple::nav(&mut cols[0], "flow", "图表", "", false) {
                        self.cards.open_studio(0);
                    }
                    if ripple::nav(&mut cols[1], "code", "代码", "", false) {
                        if self.chat.state["id"].is_string() {
                            self.workbench.open(&mut self.bridge);
                        } else {
                            self.drawings.note = "选择一个已有会话即可打开项目工作台".into();
                        }
                    }
                });
                ui.add_space(6.);
                ui.separator();
                if !self.task_error.is_empty() {
                    ui.weak(&self.task_error);
                }
                let scope = (ticket.is_some(), active);
                ScrollArea::vertical()
                    .id_salt(("session-list", scope, &self.query))
                    .max_height((ui.available_height() - 50.).max(1.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if !self.results.is_null() {
                            ui.weak("搜索结果");
                            for row in rows(&self.results["hits"]) {
                                if session_link(ui, row, &self.chat.state) {
                                    open = Some(text(&row["id"]).to_owned());
                                }
                            }
                            if rows(&self.results["hits"]).is_empty() {
                                ui.label("没有匹配的会话");
                            }
                            return;
                        }
                        let menu = (ticket.is_none() && !active.is_empty())
                            .then_some(|ui: &mut Ui| project_menu(ui, &mut self.edit_group, active));
                        let (clicked, expanded) = ui
                            .push_id(("heading", scope), |ui| {
                                tree_row(ui, Entry::Project(label, tasks.len()), true, menu)
                            })
                            .inner;
                        if clicked {
                            new_here = true;
                        }
                        if let Some(t) = ticket {
                            let path = text(&t["active"]);
                            let folder = std::path::Path::new(path).file_name().unwrap_or_default();
                            ui.add(
                                egui::Label::new(RichText::new(folder.to_string_lossy()).weak().size(12.))
                                    .truncate(),
                            )
                            .on_hover_text(path);
                        }
                        if expanded {
                            let end = page_end(tasks, &self.chat.state["id"], self.session_limit);
                            for row in &tasks[..end] {
                                let id = text(&row["id"]);
                                ui.push_id(("session", id), |ui| {
                                    let menu = |ui: &mut Ui| {
                                        ui.weak("移至项目");
                                        for target in self.projects.groups.keys().map(String::as_str).chain([""]) {
                                            let label = if target.is_empty() { "未分类" } else { target };
                                            if ui
                                                .selectable_label(self.projects.group(id) == target, label)
                                                .clicked()
                                            {
                                                move_to = Some((id.to_owned(), target.to_owned()));
                                                ui.close();
                                            }
                                        }
                                    };
                                    if tree_row(ui, Entry::Session(row), self.chat.state["id"] == id, Some(menu)).0
                                    {
                                        open = Some(id.to_owned());
                                    }
                                });
                            }
                            if tasks.is_empty() {
                                ui.add_space(4.);
                                ui.horizontal(|ui| {
                                    ui.add_space(14.);
                                    ui.weak("暂无会话");
                                });
                            } else if end < tasks.len() && ripple::nav(ui, "down", "加载更多", "", false) {
                                self.session_limit = end + PAGE;
                            }
                        }
                        if self.chat.state["id"].is_string() {
                            ui.add_space(8.);
                            self.cards.conversation_links(ui);
                        }
                    });
                ui.add_space(6.);
                if ripple::nav(ui, "inbox", "已归档", "", self.show_archive) {
                    self.show_archive = true;
                    self.archive = Value::Null;
                    request = Some(Action::Archived);
                }
            });
        if let Some(action) = request {
            self.dispatch(action);
        }
        if let Some(id) = open {
            self.navigate(Action::Open(id));
        }
        if let Some((name, idea, first)) = choose {
            let path = || {
                rows(&self.tasks["development"])
                    .iter()
                    .find(|t| t["id"] == name)
                    .map(|t| text(&t["active"]).to_owned())
            };
            let action = first
                .map(Action::Open)
                .unwrap_or_else(|| Action::Home(if idea { path() } else { None }));
            if self.navigate(action) {
                self.session_limit = PAGE;
                self.linked = idea.then(|| name.clone());
                self.group = if idea { String::new() } else { name };
            }
        }
        if new_here {
            self.start_here();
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
    fn projects_page_pinned_and_recent_sessions_without_hiding_the_active_one() {
        let items: Vec<_> = (0..13)
            .map(|i| json!({"id":i,"updated":i,"pinned":i==0,"archived":i==11}))
            .collect();
        let mut tasks = items.iter().collect();
        recent(&mut tasks);
        assert_eq!(tasks.len(), 12);
        assert_eq!(tasks[0]["id"], 0);
        assert_eq!(tasks[1]["id"], 12);
        assert_eq!(tasks[2]["id"], 10);
        assert_eq!(page_end(&tasks, &Value::Null, PAGE), 5);
        assert_eq!(page_end(&tasks, &json!(12), 2 * PAGE), 10);
        assert_eq!(page_end(&tasks, &json!(1), PAGE), 12);
        assert_eq!(page_end(&[], &Value::Null, PAGE), 0);
    }

    #[test]
    fn status_and_pin_leave_room_for_long_session_titles() {
        let ctx = Context::default();
        let viewport = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(212., 120.))),
            ..Default::default()
        };
        let output = ctx.run(viewport, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for busy in [false, true] {
                    let row = json!({"id":busy.to_string(),"title":"long ".repeat(50),"busy":busy,"pinned":true});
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
        let pins: Vec<_> = labels.iter().filter(|t| t.galley.text() == "◆").collect();
        assert_eq!(titles.len(), 2);
        assert_eq!(titles[0].pos.x, titles[1].pos.x);
        assert_eq!(pins.len(), 2);
        for (title, pin) in titles.iter().zip(pins) {
            assert!(title.galley.elided);
            assert!(title.pos.x + title.galley.size().x < pin.pos.x);
        }
    }
}
