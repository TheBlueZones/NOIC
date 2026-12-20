//! Search and switch conversations without changing the open draft.
use super::*;
use crate::api::Reply;
use regex::{Regex, RegexBuilder};
use std::collections::HashSet;
use std::time::Duration;

const DELAY: Duration = Duration::from_millis(180);
const LIMIT: usize = 40;

use super::search::snippet;

struct Hit {
    id: String,
    title: String,
    project: String,
    line: String,
    archived: bool,
    busy: bool,
    rank: u8,
    asked: f64,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Scheduled(Instant),
    Searching,
}

#[derive(Default)]
pub(super) struct Library {
    pub(super) open: bool,
    previous: Option<egui::Id>,
    focus: bool,
    composing: bool,
    query: String,
    matcher: Option<Regex>,
    generation: u64,
    phase: Phase,
    error: String,
    items: Vec<Hit>,
    selected: usize,
    moved: bool,
    reveal: bool,
}

impl Library {
    pub(super) fn begin(&mut self, ctx: &Context, tasks: &Value, projects: &Projects) {
        self.previous = ctx.memory(|m| m.focused());
        self.open = true;
        self.focus = true;
        self.changed(tasks, projects);
    }

    pub(super) fn close(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Default::default()
        };
    }

    fn changed(&mut self, tasks: &Value, projects: &Projects) {
        self.generation = self.generation.wrapping_add(1);
        self.error.clear();
        self.selected = 0;
        self.moved = false;
        self.reveal = true;
        let term = self.query.trim();
        self.matcher = (!term.is_empty())
            .then(|| {
                RegexBuilder::new(&regex::escape(term))
                    .case_insensitive(true)
                    .build()
                    .ok()
            })
            .flatten();
        self.phase = if term.is_empty() {
            Phase::Idle
        } else {
            Phase::Scheduled(Instant::now() + DELAY)
        };
        self.collect(tasks, projects, &Value::Null);
    }

    pub(super) fn refresh_recents(&mut self, tasks: &Value, projects: &Projects) {
        if self.open && self.query.trim().is_empty() {
            self.collect(tasks, projects, &Value::Null);
        }
    }

    fn collect(&mut self, tasks: &Value, projects: &Projects, reply: &Value) {
        let term = self.query.trim().to_lowercase();
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        // Prefer the fresh, on-disk row when the sidebar and the search service know the same id.
        for row in rows(&reply["hits"]).iter().chain(rows(&tasks["items"])) {
            let id = text(&row["id"]);
            let archived = row["archived"] == true;
            if id.is_empty() || (term.is_empty() && archived) || !seen.insert(id) {
                continue;
            }
            let group = projects.group(id);
            let folder = text(&row["project"]);
            let project = match (group, folder) {
                ("", "No project" | "") => "未分类",
                ("", name) => name,
                (name, _) => name,
            };
            let title = match conversation_name::display_name(row) {
                "" => "新会话",
                other => other,
            };
            let lower = title.to_lowercase();
            let line = text(&row["line"]);
            let rank = if term.is_empty() || lower == term {
                0
            } else if lower.starts_with(&term) {
                1
            } else if lower.contains(&term) {
                2
            } else if project.to_lowercase().contains(&term) || folder.to_lowercase().contains(&term) {
                3
            } else if !line.is_empty() {
                4
            } else {
                continue;
            };
            items.push(Hit {
                id: id.into(),
                title: title.into(),
                project: project.into(),
                line: snippet(line, self.matcher.as_ref()),
                archived,
                busy: row["busy"] == true,
                rank,
                asked: row["asked"].as_f64().unwrap_or_default(),
            });
            if term.is_empty() && items.len() == 12 {
                break;
            }
        }
        items.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| b.asked.total_cmp(&a.asked)));
        items.truncate(LIMIT);
        // The reply can insert an exact title above what the person just selected by keyboard.
        if self.moved
            && let Some(previous) = self.items.get(self.selected)
        {
            self.selected = items.iter().position(|item| item.id == previous.id).unwrap_or(0);
            self.reveal = true;
        }
        self.items = items;
    }

    fn request(&mut self, now: Instant, force: bool) -> Option<Action> {
        let due = match self.phase {
            Phase::Scheduled(deadline) => force || now >= deadline,
            Phase::Idle => force && !self.error.is_empty(),
            Phase::Searching => false,
        };
        if !due || self.composing {
            return None;
        }
        self.error.clear();
        self.phase = Phase::Searching;
        Some(Action::Search(self.generation, self.query.trim().to_owned()))
    }

    pub(super) fn receive(&mut self, generation: u64, response: Reply, tasks: &Value, projects: &Projects) {
        if self.open && self.generation == generation {
            self.phase = Phase::Idle;
            match response {
                Ok(reply) => self.collect(tasks, projects, &reply),
                Err(err) => self.error = err,
            }
        }
    }

    fn step(&mut self, back: bool) {
        let len = self.items.len();
        if len > 0 {
            self.selected = (self.selected + if back { len - 1 } else { 1 }) % len;
            self.reveal = true;
            self.moved = true;
        }
    }

    fn choice(&self) -> Option<(String, String)> {
        let hit = self.items.get(self.selected)?;
        let term = if hit.line.is_empty() { "" } else { self.query.trim() };
        Some((hit.id.clone(), term.into()))
    }
}

// Paint within one clickable row. Truncation keeps long file names and code from widening the palette.
fn label(
    ui: &Ui,
    rect: egui::Rect,
    value: &str,
    matcher: Option<&Regex>,
    size: f32,
    color: egui::Color32,
    right: bool,
) {
    use egui::{FontId, TextFormat, text::LayoutJob};
    let normal = TextFormat::simple(FontId::proportional(size), color);
    let mut job = LayoutJob::default();
    let mut end = 0;
    if let Some(pattern) = matcher {
        let accent = TextFormat::simple(FontId::proportional(size), ripple::palette(ui).accent);
        for m in pattern.find_iter(value) {
            job.append(&value[end..m.start()], 0., normal.clone());
            job.append(m.as_str(), 0., accent.clone());
            end = m.end();
        }
    }
    job.append(&value[end..], 0., normal);
    let galley = egui::WidgetText::from(job).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        rect.width().max(1.),
        egui::TextStyle::Button,
    );
    let x = if right {
        rect.right() - galley.size().x
    } else {
        rect.left()
    };
    let start = egui::pos2(x, rect.center().y - galley.size().y / 2.);
    ui.painter().galley(start, galley, color);
}

fn row(ui: &mut Ui, hit: &Hit, matcher: Option<&Regex>, selected: bool) -> egui::Response {
    let p = ripple::palette(ui);
    let h = if hit.line.is_empty() { 40. } else { 61. };
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &hit.title));
    if !ui.is_rect_visible(area) {
        return response;
    }
    if selected || response.has_focus() || response.hovered() {
        ui.painter()
            .rect_filled(area, 8, if selected { p.tint } else { p.hover });
    }
    let header = egui::Rect::from_min_size(area.min, vec2(area.width(), 40.));
    let center = header.left_center() + vec2(18., 0.);
    if hit.busy {
        sidebar::busy_dot(ui, center);
    } else {
        let name = if hit.archived { "inbox" } else { "chat" };
        ripple::icon(ui, name, p.muted, 15.).paint_at(ui, egui::Rect::from_center_size(center, vec2(15., 15.)));
    }
    let (mut title, mut suffix) = header.split_left_right_at_x(area.right() - (area.width() * 0.32).min(196.));
    title.min.x += 36.;
    title.max.x -= 8.;
    suffix.max.x -= 12.;
    label(ui, title, &hit.title, matcher, 14., p.ink, false);
    let status = if hit.archived {
        "已归档 · "
    } else if hit.busy {
        "进行中 · "
    } else {
        ""
    };
    let project = format!("{status}{}", hit.project);
    label(ui, suffix, &project, matcher, 12., p.muted, true);
    if !hit.line.is_empty() {
        let mut line = area;
        line.min += vec2(36., 31.);
        line.max -= vec2(12., 7.);
        // Reserve space for the actual match even on narrow windows with wide CJK text.
        let start = matcher.and_then(|re| re.find(&hit.line)).and_then(|m| {
            hit.line[..m.start()]
                .char_indices()
                .rev()
                .nth(13)
                .map(|(index, _)| index)
        });
        let snippet = start.filter(|i| *i > 0).map(|index| format!("…{}", &hit.line[index..]));
        label(
            ui,
            line,
            snippet.as_deref().unwrap_or(&hit.line),
            matcher,
            12.5,
            p.soft,
            false,
        );
    }
    response.on_hover_text(format!("{} · {project}", hit.title))
}

impl Library {
    fn keys(&mut self, ctx: &Context) -> bool {
        use egui::{Event, ImeEvent, Modifiers};
        let mut blocked = self.composing;
        ctx.input_mut(|input| {
            for event in &input.events {
                if let Event::Ime(ime) = event {
                    self.composing = matches!(ime, ImeEvent::Preedit(mark) if !mark.is_empty());
                    blocked |= self.composing || matches!(ime, ImeEvent::Commit(_));
                }
            }
            // Keep the field focused when Return chooses an IME candidate, even on a split event.
            let enter = input.consume_key(Modifiers::NONE, Key::Enter);
            if blocked {
                input.consume_key(Modifiers::NONE, Key::Escape);
                return false;
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                self.step(true);
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                self.step(false);
            }
            enter
        })
    }

    fn header(&mut self, ui: &mut Ui, tasks: &Value, projects: &Projects) -> bool {
        let p = ripple::palette(ui);
        let close = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.;
                ui.add(ripple::icon(ui, "search", p.muted, 18.));
                let field = TextEdit::singleline(&mut self.query)
                    .id(egui::Id::new("library-input"))
                    .hint_text("搜索标题、项目或对话内容")
                    .char_limit(200)
                    .font(egui::FontId::proportional(16.))
                    .margin(egui::Margin::symmetric(0, 8))
                    .frame(false)
                    .desired_width((ui.available_width() - 58.).max(80.));
                let input = ui.add(field);
                ripple::name_control(&input, "搜索标题、项目或对话内容");
                if std::mem::take(&mut self.focus) {
                    input.request_focus();
                }
                if input.changed() {
                    self.changed(tasks, projects);
                }
                let button = ui.add(
                    Button::new(RichText::new("Esc").size(12.).color(p.muted))
                        .fill(p.surface)
                        .stroke(Stroke::new(1_f32, p.border))
                        .corner_radius(5),
                );
                ripple::name_control(&button, "关闭搜索");
                button.on_hover_text("关闭搜索").clicked()
            })
            .inner;
        ui.add_space(3.);
        ui.separator();
        close
    }

    fn listing(&mut self, ui: &mut Ui, height: f32) -> bool {
        let active = !matches!(self.phase, Phase::Idle);
        let recent = self.query.trim().is_empty();
        ui.horizontal(|ui| {
            ui.add_space(2.);
            ui.small(if recent { "最近会话" } else { "搜索结果" });
            if active {
                ui.add(egui::Spinner::new().size(12.));
            } else if !recent && !self.items.is_empty() {
                let n = self.items.len();
                ui.weak(if n >= LIMIT {
                    format!("前 {n} 项")
                } else {
                    n.to_string()
                });
            }
        });
        let mut activate = false;
        ScrollArea::vertical()
            .id_salt("library-list")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                if self.items.is_empty() {
                    ui.set_min_height(height.min(104.));
                    ui.add_space((height.min(104.) * 0.5 - 21.).max(0.));
                    ui.vertical_centered(|ui| {
                        if !self.error.is_empty() {
                            ui.label("搜索暂时不可用");
                            ui.weak(&self.error);
                        } else if active {
                            ui.weak("正在查找对话…");
                        } else if recent {
                            ui.weak("暂无最近会话");
                        } else {
                            ui.label("没有匹配的会话");
                            ui.add_space(4.);
                            ui.weak("试试更短的关键词或原句中的一部分");
                        }
                    });
                }
                for (index, hit) in self.items.iter().enumerate() {
                    let response = ui
                        .push_id(&hit.id, |ui| {
                            row(ui, hit, self.matcher.as_ref(), index == self.selected)
                        })
                        .inner;
                    if index == self.selected && self.reveal {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        self.selected = index;
                        activate = true;
                    }
                }
            });
        self.reveal = false;
        ui.separator();
        ui.horizontal(|ui| {
            ui.small("↑ ↓ 选择     Enter 打开");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.error.is_empty() {
                    ui.small("正文搜索失败 · Enter 重试").on_hover_text(&self.error);
                } else {
                    ui.small("仅在本机搜索");
                }
            });
        });
        activate
    }
}

impl App {
    pub(super) fn library_panel(&mut self, ctx: &Context) {
        if !self.library.open {
            return;
        }
        let library = &mut self.library;
        let enter = library.keys(ctx);
        let id = egui::Id::new("conversation-library");
        // Anchor the top so that filtering to one match shrinks the sheet without shifting the input.
        let height = ctx.content_rect().height();
        let cap = (height * 0.46).clamp(70., 354.);
        let y = ((height - cap - 160.) * 0.42).max(8.);
        let area = egui::Modal::default_area(id)
            .anchor(egui::Align2::CENTER_TOP, vec2(0., y))
            .fade_in(false);
        let modal = egui::Modal::new(id)
            .area(area)
            .frame(ripple::sheet_frame(ctx).inner_margin(16))
            .backdrop_color(egui::Color32::from_black_alpha(if self.dark { 122 } else { 52 }))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 68.).clamp(180., 616.));
                let close = library.header(ui, &self.tasks, &self.projects);
                (close, library.listing(ui, cap))
            });
        crate::dialog_access::mark(ctx, id, "搜索对话");
        if modal.inner.0 || modal.should_close() {
            if let Some(previous) = library.previous {
                ctx.memory_mut(|m| m.request_focus(previous));
            }
            library.close();
            return;
        }
        if self.disconnected && !matches!(library.phase, Phase::Idle) {
            library.phase = Phase::Idle;
            library.error = "本地服务已断开，请先重新连接".into();
        }
        if let Phase::Scheduled(time) = library.phase
            && !library.composing
        {
            ctx.request_repaint_after(time.saturating_duration_since(Instant::now()));
        }
        let settled = matches!(library.phase, Phase::Idle) && library.error.is_empty();
        let choose = modal.inner.1 || (enter && (settled || library.moved));
        if choose && let Some((id, term)) = library.choice() {
            library.close();
            let same = self.chat.state["id"] == id;
            if (same || self.navigate(Action::Open(id))) && !term.is_empty() {
                self.navigation.find(term);
            }
        } else if !self.disconnected
            && let Some(action) = library.request(Instant::now(), enter)
        {
            self.dispatch(action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_titles_and_custom_project_names_are_available_before_disk_search() {
        let dir = tempfile::tempdir().unwrap();
        let mut projects = Projects::load(dir.path().join("projects.json")).unwrap();
        projects.rename("", "Demo 模块").unwrap();
        projects.assign("z", "Demo 模块").unwrap();
        let tasks = json!({"items":[
            {"id":"z","project":"No project","title":"Packaging"},
            {"id":"a","project":"other","title":"Demo thread"},
            {"id":"b","title":"Demo","archived":true},
            {"id":"c","title":"working on DEMO"},
            {"id":"d","title":"An unrelated thread"}
        ]});
        let mut search = Library::default();
        search.begin(&Context::default(), &tasks, &projects);
        assert_eq!(search.items.len(), 4);
        search.query = " dEmO ".into();
        search.changed(&tasks, &projects);
        assert_eq!(
            search.items.iter().map(|hit| hit.id.as_str()).collect::<Vec<_>>(),
            ["b", "a", "c", "z"]
        );
        assert!(search.items[0].archived);
        assert_eq!(search.items[3].project, "Demo 模块");
        assert!(search.choice().unwrap().1.is_empty());
        search.step(true);
        assert_eq!(search.choice().unwrap().0, "z");
        search.step(false);
        assert_eq!(search.choice().unwrap().0, "b");
    }

    #[test]
    fn incoming_results_keep_keyboard_selection_and_drop_replaced_or_closed_queries() {
        let projects = Projects::default();
        let tasks = json!({"items":[{"id":"z","title":"Zeta"},{"id":"a","title":"Alpha"}]});
        let mut search = Library::default();
        search.begin(&Context::default(), &tasks, &projects);
        search.query = "a".into();
        search.changed(&tasks, &projects);
        let stale = search.generation;
        search.query = "ze".into();
        search.changed(&tasks, &projects);
        search.receive(stale, Err("late".into()), &tasks, &projects);
        assert!(search.error.is_empty());
        let reply = json!({"hits":[
            {"id":"new","title":"Ze"},
            {"id":"z","title":"Zeta"},
            {"id":"n","title":"Other","line":"In a zebra herd","archived":true}
        ]});
        search.step(false);
        search.receive(search.generation, Ok(reply.clone()), &tasks, &projects);
        assert_eq!(search.items.len(), 3);
        assert_eq!(search.choice().unwrap().0, "z");
        search.step(false);
        assert_eq!(search.choice(), Some(("n".into(), "ze".into())));
        let last = search.generation;
        search.close();
        search.receive(last, Ok(reply), &tasks, &projects);
        assert!(search.items.is_empty() && search.query.is_empty());
    }

    #[test]
    fn delayed_search_and_enter_do_not_fire_twice_or_show_unrelated_sessions() {
        let projects = Projects::default();
        let mut search = Library::default();
        search.begin(&Context::default(), &Value::Null, &projects);
        search.query = " hello ".into();
        search.changed(&Value::Null, &projects);
        let now = Instant::now();
        assert!(search.request(now, false).is_none());
        let id = search.generation;
        assert!(matches!(search.request(now, true), Some(Action::Search(n, s)) if n == id && s == "hello"));
        assert!(search.request(now + std::time::Duration::from_secs(1), true).is_none());
        search.receive(id, Err("disk offline".into()), &Value::Null, &projects);
        assert_eq!(search.error, "disk offline");
        assert!(search.request(now, true).is_some());
        search.query.clear();
        search.changed(&Value::Null, &projects);
        assert!(search.error.is_empty() && search.choice().is_none());
        assert!(search.request(now, true).is_none());
    }

    #[test]
    fn snippets_hide_markup_unless_the_markup_itself_matched() {
        let markdown = "查询 **状态** 和 [日志](https://local.invalid/info) 中的 `id`。";
        for (term, expected) in [
            ("状态", "查询 状态 和 日志 中的 id。"),
            ("id", "查询 状态 和 日志 中的 id。"),
            ("local.invalid", markdown),
            ("**", markdown),
        ] {
            let pattern = Regex::new(&regex::escape(term)).unwrap();
            assert_eq!(snippet(markdown, Some(&pattern)), expected);
        }
    }

    fn key(k: Key) -> egui::Event {
        egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn frame(ctx: &Context, app: &mut App, events: Vec<egui::Event>) {
        let _ = ctx.run(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(680., 480.))),
                ..Default::default()
            },
            |ctx| app.library_panel(ctx),
        );
    }

    #[test]
    fn committing_a_candidate_with_return_does_not_open_a_different_session() {
        use egui::{Event, ImeEvent};
        let ctx = Context::default();
        let (mut app, requests, _tx, _dir) = super::super::tests::test_app(&ctx);
        app.tasks = json!({"items":[{"id":"first","title":"第一次讨论"},{"id":"second","title":"第二次讨论"}]});
        app.library.begin(&ctx, &app.tasks, &app.projects);
        frame(&ctx, &mut app, vec![]);
        frame(
            &ctx,
            &mut app,
            vec![
                Event::Ime(ImeEvent::Enabled),
                Event::Ime(ImeEvent::Preedit("di".into())),
            ],
        );
        frame(&ctx, &mut app, vec![key(Key::Enter)]);
        assert!(app.library.open && requests.try_recv().is_err());
        frame(
            &ctx,
            &mut app,
            vec![Event::Ime(ImeEvent::Commit("第".into())), key(Key::Enter)],
        );
        assert!(app.library.open);
        assert_eq!(app.library.query, "第");
        assert!(requests.try_recv().is_err());
        frame(&ctx, &mut app, vec![key(Key::Escape)]);
        assert!(!app.library.open);
    }

    #[test]
    fn opening_a_matching_line_uses_the_new_snapshot_and_preserves_the_previous_draft() {
        let ctx = Context::default();
        let (mut app, requests, tx, _dir) = super::super::tests::test_app(&ctx);
        app.chat.state = json!({"id":"first"});
        app.draft.text = "未发送的内容".into();
        app.library.begin(&ctx, &app.tasks, &app.projects);
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![egui::Event::Text("静音".into())]);
        frame(&ctx, &mut app, vec![key(Key::Enter)]);
        let (view, Action::Search(generation, query)) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(query, "静音");
        let hits = json!({"hits":[
            {"id":"a","title":"Archive","line":"静音 A","archived":true},
            {"id":"b","title":"Live","line":"静音 B"}
        ]});
        tx.send((view, Update::Search(generation, Ok(hits)))).unwrap();
        app.updates(&ctx);
        frame(&ctx, &mut app, vec![key(Key::ArrowDown)]);
        frame(&ctx, &mut app, vec![key(Key::Enter)]);
        let (view, Action::Open(id)) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(id, "b");
        let snapshot = json!({"state":{"id":"b"}, "history":[
            {"type":"user","text":"first"},{"type":"assistant","text":"It starts here."},
            {"type":"user","text":"second"},{"type":"assistant","text":"静音 B"}
        ]});
        tx.send((view, Update::Snapshot(snapshot))).unwrap();
        tx.send((view, Update::Overview(json!({"ready":true})))).unwrap();
        app.updates(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.navigation.bar(ctx, &app.chat));
        assert_eq!(app.navigation.search.row(), Some(3));
        assert_eq!(app.navigation.jump, Some(3));
        assert!(app.draft.is_empty());
        assert!(app.navigate(Action::Open("first".into())));
        tx.send((view + 1, Update::Snapshot(json!({"state":{"id":"first"}}))))
            .unwrap();
        tx.send((view + 1, Update::Overview(json!({"ready":true})))).unwrap();
        app.updates(&ctx);
        assert_eq!(app.draft.text, "未发送的内容");
        assert!(app.navigation.search.row().is_none());
    }

    #[test]
    fn late_search_failure_cannot_mark_a_real_send_as_failed() {
        let ctx = Context::default();
        let (mut app, _requests, tx, _dir) = super::super::tests::test_app(&ctx);
        app.library.begin(&ctx, &app.tasks, &app.projects);
        app.library.query = "mod".into();
        app.library.changed(&app.tasks, &app.projects);
        let generation = app.library.generation;
        app.library.close();
        app.draft.text = "Pending send".into();
        app.send(Submit::Steer);
        tx.send((0, Update::Search(generation, Err("cannot open search".into()))))
            .unwrap();
        app.updates(&ctx);
        assert!(app.pending.is_some() && app.error.is_empty());
        assert_eq!(app.draft.text, "Pending send");
    }
}
