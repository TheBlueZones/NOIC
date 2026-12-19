use super::{ActionUi, Api, Page, Path, Reply, external, parent, ripple, rows, text};
use eframe::egui::{self, Button, Key, RichText, ScrollArea, TextEdit, Ui, vec2};
use serde_json::Value;

#[derive(Clone, Default)]
pub struct Folder {
    path: String,
    page: u64,
    query: String,
}

impl From<&str> for Folder {
    fn from(path: &str) -> Self {
        Self {
            path: path.into(),
            ..Default::default()
        }
    }
}

impl Folder {
    pub(super) fn load(&self, api: &Api, id: &str) -> Reply {
        api.query(
            "workbench/files",
            &[
                ("session", id),
                ("path", &self.path),
                ("page", &self.page.to_string()),
                ("q", &self.query),
            ],
        )
    }

    fn visit(&self, page: u64, query: &str) -> ActionUi {
        ActionUi::Visit(Page::Folder(Self {
            path: self.path.clone(),
            page,
            query: query.into(),
        }))
    }
}

#[derive(Default)]
pub(super) struct Files {
    location: Folder,
    pub(super) name: String,
    pub(super) focus: bool,
    filter: String,
    matching: Option<Vec<usize>>,
    reset_scroll: bool,
}

pub(super) fn filename(name: &str) -> bool {
    !name.is_empty()
        && !matches!(name, "." | "..")
        && !name.eq_ignore_ascii_case(".git")
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}

fn size(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1_048_575 => format!("{:.1} KB", bytes as f64 / 1024.),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

fn row(ui: &mut Ui, item: &Value, root: &str) -> Option<ActionUi> {
    let name = text(&item["name"]);
    let path = text(&item["path"]);
    let dir = item["directory"] == true;
    let linked = item["symlink"] == true;
    let mut next = None;
    let p = ripple::palette(ui);
    ui.horizontal(|ui| {
        let icon = ripple::icon(ui, if dir { "folder" } else { "file" }, p.muted, 15.);
        let action = Button::new((icon, name, egui::Atom::grow()))
            .frame_when_inactive(false)
            .truncate();
        let width = (ui.available_width() - 147.).max(80.);
        let file = ui.add_sized(vec2(width, 30.), action).on_hover_text(path);
        if file.clicked() {
            next = Some(ActionUi::Visit(if dir {
                Page::Folder(path.into())
            } else {
                Page::Preview(path.into())
            }));
        }
        file.context_menu(|ui| {
            if let Ok(relative) = Path::new(path).strip_prefix(root)
                && ui.button("复制相对路径").clicked()
            {
                ui.ctx().copy_text(relative.to_string_lossy().into_owned());
                ui.close();
            }
            if ui.button("复制完整路径").clicked() {
                ui.ctx().copy_text(path.into());
                ui.close();
            }
            if let Some(action) = external(ui, path) {
                next = Some(action);
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if linked {
                ui.weak("链接");
            } else if dir {
                ui.add(ripple::icon(ui, "right", p.faint, 14.));
            } else if ui.add(Button::new("编辑").frame_when_inactive(false)).clicked() {
                next = Some(ActionUi::Visit(Page::Document(path.into())));
            }
            if !dir {
                let bytes = item["bytes"].as_u64().unwrap_or(0);
                ui.label(RichText::new(size(bytes)).small().color(p.muted))
                    .on_hover_text(format!("{bytes} 字节"));
            }
        });
    });
    next
}

impl Files {
    pub(super) fn resume(&self, path: String) -> Folder {
        if self.location.path == path {
            self.location.clone()
        } else {
            Folder::from(path.as_str())
        }
    }

    pub(super) fn loaded(&mut self, data: &Value) {
        let folder = text(&data["folder"]);
        let query = text(&data["q"]);
        let page = data["page"].as_u64().unwrap_or(0);
        let different = folder != self.location.path;
        if different {
            self.name.clear();
        }
        if different || query != self.location.query || page != self.location.page {
            self.filter = query.into();
            self.reset_scroll = true;
        }
        self.location = Folder {
            path: folder.into(),
            query: query.into(),
            page,
        };
        self.matching = None;
    }

    fn paths(&self, ui: &mut Ui, root: &str, folder: &str) -> Option<ActionUi> {
        let mut next = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            if folder != root && ui.button("上一级").clicked() {
                next = parent(folder);
            }
            if ripple::tool(ui, "copy", "复制文件夹路径") {
                ui.ctx().copy_text(folder.into());
            }
            if folder != root && ui.button("根目录").on_hover_text(root).clicked() {
                next = Some(ActionUi::Visit(Page::Folder(root.into())));
            }
            let path = Path::new(folder);
            let label = if folder == root {
                path.file_name().and_then(|s| s.to_str()).unwrap_or(folder)
            } else {
                path.strip_prefix(root).ok().and_then(|p| p.to_str()).unwrap_or(folder)
            };
            ui.add(egui::Label::new(RichText::new(label).weak()).truncate())
                .on_hover_text(folder);
        });
        next
    }

    pub(super) fn folder(&mut self, ui: &mut Ui, data: &Value) -> Option<ActionUi> {
        let folder = text(&data["folder"]);
        let root = text(&data["root"]);
        let items = rows(&data["items"]);
        let mut next = self.paths(ui, root, folder);
        let total = data["total"].as_u64().unwrap_or(items.len() as u64);
        let pages = total.div_ceil(data["limit"].as_u64().unwrap_or(2000).max(1));
        let paged = pages > 1 || !self.location.query.is_empty();
        let mut submit = false;
        let narrow = ui.available_width() < 560.;
        ui.horizontal_wrapped(|ui| {
            let filter = ui.add(
                TextEdit::singleline(&mut self.filter)
                    .id_salt(("folder-filter", folder))
                    .hint_text("筛选当前文件夹")
                    .char_limit(256)
                    .desired_width(if narrow { 133. } else { 170. }),
            );
            if std::mem::take(&mut self.focus) {
                filter.request_focus();
            }
            submit = filter.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if filter.changed() {
                self.matching = None;
                self.reset_scroll = true;
            }
            let id = ui.make_persistent_id(("folder-new-file", folder));
            let create = crate::input::enter(ui.ctx(), id, ui.memory(|m| m.has_focus(id)))
                == Some(crate::input::Enter::Plain);
            ui.add(
                TextEdit::singleline(&mut self.name)
                    .id(id)
                    .hint_text("新文件名")
                    .desired_width(if narrow { 102. } else { 145. }),
            );
            let name = self.name.trim();
            let valid = filename(name);
            if ui.add_enabled(valid, Button::new("新建文本")).clicked() || valid && create {
                next = Some(ActionUi::Create(Path::new(folder).join(name).to_string_lossy().into()));
            }
            if let Some(action) = external(ui, folder) {
                next = Some(action);
            }
        });
        let query = self.filter.trim();
        if paged {
            ui.horizontal_wrapped(|ui| {
                let page = self.location.page;
                if query != self.location.query {
                    if ui.button("筛选全部").clicked() || submit {
                        next = Some(self.location.visit(0, query));
                    }
                    ui.weak("当前仅筛选本页，按回车搜索整个文件夹");
                } else if pages > 1 {
                    if ui.add_enabled(page > 0, Button::new("上一页")).clicked() {
                        next = Some(self.location.visit(page.saturating_sub(1), query));
                    }
                    ui.weak(format!("{} / {pages} 页 · {total} 项", page + 1));
                    if ui.add_enabled(page + 1 < pages, Button::new("下一页")).clicked() {
                        next = Some(self.location.visit(page + 1, query));
                    }
                }
                if !self.location.query.is_empty() && ui.button("显示全部").clicked() {
                    next = Some(self.location.visit(0, ""));
                }
            });
        } else if data["cut"] == true {
            ui.weak("当前服务仅显示前 2000 项");
        }
        if !query.is_empty() && self.matching.is_none() {
            let lower = query.to_lowercase();
            self.matching = Some(
                items
                    .iter()
                    .enumerate()
                    .filter_map(|(i, item)| text(&item["name"]).to_lowercase().contains(&lower).then_some(i))
                    .collect(),
            );
        }
        let count = self.matching.as_ref().map_or(items.len(), Vec::len);
        let at = |i: usize| &items[self.matching.as_ref().map_or(i, |list| list[i])];
        if submit && count == 1 && !query.is_empty() && next.is_none() {
            let item = at(0);
            let path = text(&item["path"]);
            next = Some(ActionUi::Visit(if item["directory"] == true {
                Page::Folder(path.into())
            } else {
                Page::Preview(path.into())
            }));
        }
        if count == 0 {
            ui.weak(if query.is_empty() {
                "文件夹为空"
            } else {
                "没有匹配的文件"
            });
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt(("files", folder))
            .min_scrolled_height(40.)
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.reset_scroll) {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show_rows(ui, 30., count, |ui, visible| {
            for i in visible {
                if let Some(action) = row(ui, at(i), root) {
                    next = Some(action);
                }
            }
        });
        next
    }
}
