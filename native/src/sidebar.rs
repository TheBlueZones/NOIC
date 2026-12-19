use super::*;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[path = "recent.rs"]
mod recent;
use recent::Status;
pub(super) use recent::{History, elapsed};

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
    Session(&'a Value, Status, Option<&'a str>, bool, Option<usize>),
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

fn status_dot(ui: &Ui, center: egui::Pos2, status: Status) {
    let color = match status {
        Status::Idle => return,
        Status::Running => return busy_dot(ui, center),
        Status::Waiting => ripple::rgb(if ui.visuals().dark_mode { 0xe9a34b } else { 0xbb670e }),
        Status::Failed => ui.visuals().error_fg_color,
        Status::Unread => ripple::palette(ui).accent,
    };
    ui.painter().circle_filled(center, 3.5, color);
}

// Keep all hit targets stable even when the title can borrow the hidden menu's space.
fn tree_row(ui: &mut Ui, entry: Entry<'_>, selected: bool, menu: Option<impl FnOnce(&mut Ui)>) -> (bool, bool) {
    use egui::{Align2, FontId, Rect, Sense};
    let p = ripple::palette(ui);
    let id = ui.id();
    let project = matches!(entry, Entry::Project(..));
    let (_, mut rect) = ui.allocate_space(vec2(ui.available_width(), 32.));
    if matches!(entry, Entry::Session(_, _, _, true, _)) {
        rect.min.x += 18.;
    }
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
        Entry::Session(session, status, workspace, _, shortcut) => {
            let title = text(&session["title"]);
            let center = rect.left_center() + vec2(12., 0.);
            status_dot(ui, center, status);
            let info = if let Some(n) = shortcut {
                if cfg!(target_os = "macos") {
                    format!("⌘{n}")
                } else {
                    format!("Ctrl+{n}")
                }
            } else if session["pinned"] == true
                && workspace.is_none()
                && !matches!(status, Status::Waiting | Status::Failed)
            {
                "◆".to_owned()
            } else {
                status.label(session)
            };
            (if title.is_empty() { "新会话" } else { title }, Some(info))
        }
    };
    let mut end = rect.right() - 8.;
    if show_menu {
        end = body.right() - 3.;
    } else if let Some(meta) = meta {
        let tone = match entry {
            Entry::Session(_, Status::Failed, ..) => ui.visuals().error_fg_color,
            Entry::Session(_, Status::Waiting, ..) => ui.visuals().warn_fg_color,
            Entry::Session(_, Status::Unread, ..) => p.accent,
            Entry::Session(_, Status::Running, ..) => p.soft,
            _ => p.muted,
        };
        let number = ui.painter().text(
            rect.right_center() - vec2(8., 0.),
            Align2::RIGHT_CENTER,
            meta,
            FontId::proportional(11.5),
            tone,
        );
        end = number.left() - 8.;
    }
    if !show_menu
        && let Entry::Session(_, _, Some(name), _, None) = &entry
        && !name.is_empty()
    {
        let g = egui::WidgetText::from(RichText::new(*name).size(11.)).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            rect.width() * 0.24,
            egui::TextStyle::Small,
        );
        end -= g.size().x;
        ui.painter()
            .galley(egui::pos2(end, rect.center().y - g.size().y / 2.), g, p.muted);
        end -= 8.;
    }
    let inset = match entry {
        Entry::Project(..) => 29.,
        Entry::Session(_, _, _, true, _) => 24.,
        _ => 23.,
    };
    let left = rect.left_center() + vec2(inset, 0.);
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
    if let Entry::Session(task, status, ..) = entry
        && status != Status::Idle
    {
        let mut detail = format!("{title} · {}", status.title());
        if status == Status::Running {
            if let Some(duration) = recent::elapsed(task) {
                detail.push_str(&format!(" · {duration}"));
            }
            let label = text(&task["doing"]["label"]);
            if !label.is_empty() {
                detail.push_str(&format!("\n{label}"));
            }
            if let (Some(steps), Some(commands)) = (task["steps"].as_u64(), task["commands"].as_u64()) {
                detail.push_str(&format!("\n会话累计 {steps} 次模型调用 · {commands} 条命令"));
            }
        }
        row.on_hover_text(detail);
    } else if clipped {
        row.on_hover_text(title);
    } else if project {
        row.on_hover_text("在此项目中新建会话");
    }
    (clicked, expanded)
}

fn session_link(ui: &mut Ui, row: &Value, state: &Value) -> bool {
    ui.push_id(text(&row["id"]), |ui| {
        let status = if row["busy"] == true {
            Status::Running
        } else {
            Status::Idle
        };
        tree_row(
            ui,
            Entry::Session(row, status, None, false, None),
            row["id"] == state["id"],
            None::<fn(&mut Ui)>,
        )
        .0
    })
    .inner
}

fn section(ui: &mut Ui, title: &str, collapsed: &mut bool, items: &[(&Value, Status)]) -> bool {
    let p = ripple::palette(ui);
    let icon = if *collapsed { "right" } else { "down" };
    let toggle = Button::image_and_text(
        ripple::icon(ui, icon, p.muted, 11.),
        RichText::new(title).size(12.).color(p.muted),
    )
    .frame_when_inactive(false);
    let types = [Status::Waiting, Status::Running, Status::Unread, Status::Failed];
    let counts: Vec<_> = types
        .into_iter()
        .filter_map(|state| {
            let count = items.iter().filter(|(_, s)| *s == state).count();
            (count > 0).then_some((state, count))
        })
        .collect();
    let summary = counts
        .iter()
        .map(|(status, n)| format!("{} {n}", status.title()))
        .collect::<Vec<_>>()
        .join(" · ");
    let response = ui.add(toggle);
    let changed = response.clicked();
    if changed {
        *collapsed = !*collapsed;
    }
    if !summary.is_empty() {
        response.on_hover_text(&summary);
    }
    if *collapsed && !counts.is_empty() {
        let width = |n: usize| 18. + n.ilog10() as f32 * 7.;
        let space: f32 = counts
            .iter()
            .map(|(_, n)| width(*n) + ui.spacing().item_spacing.x)
            .sum();
        if space + 36. > ui.available_width() {
            // Leave room for preferences even in a narrow sidebar with many active conversations.
            let total: usize = counts.iter().map(|(_, n)| n).sum();
            ui.small(format!("共 {total}")).on_hover_text(&summary);
        } else {
            for (state, n) in counts {
                let (rect, row) = ui.allocate_exact_size(vec2(width(n), 22.), egui::Sense::hover());
                status_dot(ui, rect.left_center() + vec2(4., 0.), state);
                ui.painter().text(
                    rect.right_center(),
                    egui::Align2::RIGHT_CENTER,
                    n,
                    egui::FontId::proportional(12.),
                    p.soft,
                );
                row.on_hover_text(format!("{} {n}", state.title()));
            }
        }
    }
    changed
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

fn number_shortcuts(ui: &Ui) -> (bool, Option<usize>) {
    const KEYS: [Key; 9] = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    if egui::Popup::is_any_open(ui.ctx()) || ui.memory(|m| m.top_modal_layer().is_some()) {
        return (false, None);
    }
    ui.input_mut(|input| {
        let mut jump = None;
        input.events.retain(|e| {
            if let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } = e
                && modifiers.matches_exact(egui::Modifiers::COMMAND)
                && let Some(index) = KEYS.iter().position(|k| k == key)
            {
                jump = Some(index + 1);
                return false;
            }
            true
        });
        (
            jump.is_some() || input.modifiers.matches_exact(egui::Modifiers::COMMAND),
            jump,
        )
    })
}

impl App {
    pub(super) fn poll_sessions(&mut self, ctx: &Context) {
        let now = Instant::now();
        if self.next_poll <= now && !self.disconnected && !self.loading {
            self.dispatch(Action::Tasks);
            let active = rows(&self.tasks["items"]).iter().any(|task| task["busy"] == true);
            let seconds = if active && ctx.input(|i| i.focused) { 3 } else { 12 };
            self.next_poll = now + Duration::from_secs(seconds);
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
        let mut create = None;
        let items = rows(&self.tasks["items"]);
        let mut groups = BTreeMap::<&str, Vec<&Value>>::new();
        let mut pinned = Vec::new();
        for task in items {
            if task["pinned"] == true && task["archived"] != true {
                pinned.push(task);
            }
            groups
                .entry(self.projects.group(text(&task["id"])))
                .or_default()
                .push(task);
        }
        recent(&mut pinned);
        for group in groups.values_mut() {
            recent(group);
        }
        let tickets = rows(&self.tasks["development"]);
        let mut linked = BTreeMap::new();
        for ticket in tickets {
            let mut members = items
                .iter()
                .filter(|t| rows(&ticket["sessions"]).contains(&t["id"]))
                .collect();
            recent(&mut members);
            linked.insert(text(&ticket["id"]), members);
        }
        let recent_rows = self.history.list(items);
        egui::SidePanel::left("projects")
            .default_width(270.)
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
                ScrollArea::vertical()
                    .id_salt(("session-list", &self.query))
                    .max_height((ui.available_height() - 50.).max(1.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if !self.results.is_null() {
                            ui.weak("搜索结果");
                            for row in rows(&self.results["hits"]) {
                                if session_link(ui, row, &self.chat.state) {
                                    open = Some((text(&row["id"]).to_owned(), None));
                                }
                            }
                            if rows(&self.results["hits"]).is_empty() {
                                ui.label("没有匹配的会话");
                            }
                            return;
                        }
                        // A pinned item can also occur in recent sessions and the project tree.
                        let mut highlighted = false;
                        let (reveal, jump) = if self.loading
                            || self.sending
                            || self.cards.editing()
                            || self.workbench.is_open()
                            || self.search_open
                            || self.disconnected
                        {
                            (false, None)
                        } else {
                            number_shortcuts(ui)
                        };
                        let mut slots = Vec::new();
                        let mut session = |ui: &mut Ui, row: &Value, state: Status, workspace, nested, idea| {
                            let id = text(&row["id"]);
                            let number = if reveal && slots.len() < 9 && !slots.iter().any(|s| s == id) {
                                slots.push(id.to_owned());
                                Some(slots.len())
                            } else {
                                None
                            };
                            ui.push_id(id, |ui| {
                                let menu = |ui: &mut Ui| {
                                    let pinned = row["pinned"] == true;
                                    if ui.button(if pinned { "取消置顶" } else { "置顶" }).clicked() {
                                        request = Some(Action::Flag(id.to_owned(), "pinned", !pinned));
                                        ui.close();
                                    }
                                    if ui.button("归档").clicked() {
                                        request = Some(Action::Flag(id.to_owned(), "archived", true));
                                        ui.close();
                                    }
                                    ui.separator();
                                    ui.weak("移至项目");
                                    for target in self.projects.groups.keys().map(String::as_str).chain([""]) {
                                        let label = if target.is_empty() { "未分类" } else { target };
                                        if ui.selectable_label(self.projects.group(id) == target, label).clicked() {
                                            move_to = Some((id.to_owned(), target.to_owned()));
                                            ui.close();
                                        }
                                    }
                                };
                                let entry = Entry::Session(row, state, workspace, nested, number);
                                let y = ui.next_widget_position().y + 16.;
                                let selected = !highlighted
                                    && self.chat.state["id"] == id
                                    && ui.clip_rect().y_range().contains(y);
                                highlighted |= selected;
                                if tree_row(ui, entry, selected, Some(menu)).0
                                    || (number.is_some() && number == jump && self.chat.state["id"] != id)
                                {
                                    open = Some((id.to_owned(), idea));
                                }
                            });
                        };
                        let mut changed = false;
                        if !pinned.is_empty() {
                            changed |= section(ui, "置顶", &mut self.history.pins_collapsed, &[]);
                            if !self.history.pins_collapsed {
                                ui.push_id("pinned", |ui| {
                                    for row in pinned {
                                        session(ui, row, self.history.status(row), None, false, None);
                                    }
                                });
                            }
                            ui.add_space(6.);
                        }
                        if !recent_rows.is_empty() || self.history.collapsed {
                            ui.horizontal(|ui| {
                                changed |= section(ui, "最近会话", &mut self.history.collapsed, &recent_rows);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let toggle = Button::image(ripple::icon(ui, "tune", self.palette.muted, 15.))
                                        .frame_when_inactive(false);
                                    let r = ui.add(toggle).on_hover_text("最近会话设置");
                                    egui::Popup::menu(&r).show(|ui| {
                                        ui.set_min_width(182.);
                                        ui.horizontal(|ui| {
                                            ui.label("显示条数");
                                            changed |= ui
                                                .add(
                                                    egui::DragValue::new(&mut self.history.limit)
                                                        .range(1..=usize::MAX),
                                                )
                                                .changed();
                                        });
                                        changed |=
                                            ui.checkbox(&mut self.history.show_workspace, "显示项目名").changed();
                                        ui.weak("待处理、运行中和未读全部显示");
                                        ui.weak(if cfg!(target_os = "macos") {
                                            "按住 ⌘ 查看切换键，⌘1–9 打开会话"
                                        } else {
                                            "按住 Ctrl 查看切换键，Ctrl+1–9 打开会话"
                                        });
                                    });
                                });
                            });
                            if !self.history.collapsed {
                                ui.push_id("recent", |ui| {
                                    let filter = recent::filters(ui, &recent_rows);
                                    for (row, state) in &recent_rows {
                                        if !filter.includes(*state) {
                                            continue;
                                        }
                                        let group = self.projects.group(text(&row["id"]));
                                        let name = if !group.is_empty() {
                                            group
                                        } else {
                                            match text(&row["project"]) {
                                                "" | "No project" => "未分类",
                                                name => name,
                                            }
                                        };
                                        let workspace = Some(if self.history.show_workspace { name } else { "" });
                                        session(ui, row, *state, workspace, false, None);
                                    }
                                });
                            }
                            ui.add_space(8.);
                        }
                        if changed && let Err(e) = self.history.save() {
                            self.error = e.into();
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(6.);
                            ui.label(RichText::new("项目").size(12.).color(self.palette.muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if tool(ui, "plus", "新建项目分类") {
                                    self.edit_group = Some(ProjectDialog::default());
                                }
                            });
                        });
                        for (name, ticket) in self
                            .projects
                            .groups
                            .keys()
                            .map(|n| (n.as_str(), None))
                            .chain(tickets.iter().map(|t| (text(&t["id"]), Some(t))))
                            .chain([("", None)])
                        {
                            let scope = (ticket.is_some(), name);
                            let selected = if ticket.is_some() {
                                self.linked.as_deref() == Some(name)
                            } else {
                                self.linked.is_none() && self.group == name
                            };
                            let members = if ticket.is_some() {
                                linked.get(name)
                            } else {
                                groups.get(name)
                            };
                            let tasks = members.map(Vec::as_slice).unwrap_or_default();
                            if name.is_empty() && tasks.is_empty() && !selected {
                                continue;
                            }
                            let label = if name.is_empty() { "未分类" } else { name };
                            ui.push_id(("project", scope), |ui| {
                                let menu = (ticket.is_none() && !name.is_empty())
                                    .then_some(|ui: &mut Ui| project_menu(ui, &mut self.edit_group, name));
                                let (clicked, expanded) =
                                    tree_row(ui, Entry::Project(label, tasks.len()), selected, menu);
                                if clicked {
                                    create = Some((name.to_owned(), ticket.map(|t| text(&t["active"]).to_owned())));
                                }
                                if !expanded {
                                    return;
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
                                let key = ui.id().with("limit");
                                let limit = ui.data(|d| d.get_temp(key)).unwrap_or(PAGE);
                                let current = &self.chat.state["id"];
                                let end = page_end(tasks, current, limit);
                                for row in &tasks[..end] {
                                    session(
                                        ui,
                                        row,
                                        self.history.status(row),
                                        None,
                                        true,
                                        ticket.map(|_| name.to_owned()),
                                    );
                                }
                                if tasks.is_empty() && selected {
                                    ui.horizontal(|ui| {
                                        ui.add_space(29.);
                                        ui.weak("暂无会话");
                                    });
                                } else if end < tasks.len() && ripple::nav(ui, "down", "加载更多", "", false) {
                                    ui.data_mut(|d| d.insert_temp(key, end + PAGE));
                                } else if end == tasks.len()
                                    && limit > PAGE
                                    && page_end(tasks, current, PAGE) < end
                                    && ripple::nav(ui, "up", "收起更多", "", false)
                                {
                                    ui.data_mut(|d| d.insert_temp(key, PAGE));
                                }
                            });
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
        if let Some((id, linked)) = open
            && self.navigate(Action::Open(id))
        {
            self.linked = linked;
        }
        if let Some((name, path)) = create {
            if let Some(path) = path {
                if self.navigate(Action::Home(Some(path))) {
                    self.group.clear();
                    self.linked = Some(name);
                }
            } else {
                self.new_chat(name);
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
                        self.move_draft();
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
