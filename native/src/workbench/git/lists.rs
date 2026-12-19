//! Keep the filtered indices stable between frames. The service refreshes the snapshot on each visit.
use super::{ActionUi, GitPanel, Page, Write, conflict, eligible, git, rows, text};
use eframe::egui::{self, Button, ScrollArea, TextEdit, Ui, vec2};
use serde_json::{Value, json};

pub(super) const ACTIONS: [(&str, &str); 3] = [
    ("stage", "暂存"),
    ("unstage", "取消暂存"),
    ("discard", "丢弃未暂存修改"),
];

#[derive(Default)]
struct Matches {
    query: String,
    indices: Vec<usize>,
    top: bool,
    focus: bool,
}

impl Matches {
    fn edit(&mut self, ui: &mut Ui, hint: &str, width: f32) -> bool {
        let response = ui.add(
            TextEdit::singleline(&mut self.query)
                .id_salt(hint)
                .hint_text(hint)
                .char_limit(512)
                .desired_width(width),
        );
        if std::mem::take(&mut self.focus) {
            response.request_focus();
        }
        let clear = !self.query.is_empty() && ui.small_button("清除筛选").clicked();
        if clear {
            self.query.clear();
        }
        response.changed() || clear
    }

    fn refresh(&mut self, source: &[Value], predicate: impl Fn(&Value, &str) -> bool) {
        let needle = self.query.trim().to_lowercase();
        self.indices.clear();
        self.indices.extend(
            source
                .iter()
                .enumerate()
                .filter_map(|(i, item)| predicate(item, &needle).then_some(i)),
        );
    }

    fn scroll(&mut self, name: &str) -> ScrollArea {
        let area = ScrollArea::vertical().id_salt(name).min_scrolled_height(32.);
        if std::mem::take(&mut self.top) {
            area.vertical_scroll_offset(0.)
        } else {
            area
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Scope {
    #[default]
    All,
    Working,
    Staged,
    New,
    Conflicts,
}

impl Scope {
    const TABS: [Self; 5] = [Self::All, Self::Working, Self::Staged, Self::New, Self::Conflicts];

    fn name(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Working => "未暂存",
            Self::Staged => "已暂存",
            Self::New => "未跟踪",
            Self::Conflicts => "冲突",
        }
    }

    fn includes(self, file: &Value) -> bool {
        match self {
            Self::All => true,
            Self::Working => eligible(file, "stage"),
            Self::Staged => eligible(file, "commit"),
            Self::New => file["index"] == "?",
            Self::Conflicts => conflict(file),
        }
    }
}

#[derive(Default)]
pub(super) struct Lists {
    files: Matches,
    branches: Matches,
    scope: Scope,
    counts: [usize; Scope::TABS.len()],
    pub selected: [usize; ACTIONS.len()],
}

impl Lists {
    pub fn staged(&self) -> usize {
        self.counts[Scope::Staged as usize]
    }

    pub fn conflicts(&self) -> bool {
        self.counts[Scope::Conflicts as usize] != 0
    }

    fn summary(&self, scope: Scope) -> String {
        format!("{} {}", scope.name(), self.counts[scope as usize])
    }

    fn filter_branches(&mut self, branches: &[Value]) {
        self.branches.refresh(branches, |branch, term| {
            term.is_empty() || text(branch).to_lowercase().contains(term)
        });
    }
}

impl GitPanel {
    pub(in crate::workbench) fn focus_filter(&mut self) {
        match self.tab {
            super::Tab::Changes => {
                self.composing = false;
                self.lists.files.focus = true;
            }
            super::Tab::Branches => self.lists.branches.focus = true,
            _ => (),
        }
    }

    pub(super) fn index_lists(&mut self, data: &Value) {
        let files = rows(&data["files"]);
        self.lists.counts = Scope::TABS.map(|scope| files.iter().filter(|f| scope.includes(f)).count());
        self.lists.filter_branches(rows(&data["branches"]));
        self.filter_files(files);
    }

    fn filter_files(&mut self, files: &[Value]) {
        let scope = self.lists.scope;
        self.lists.files.refresh(files, |f, term| {
            scope.includes(f)
                && (term.is_empty()
                    || ["path", "from"]
                        .iter()
                        .any(|key| text(&f[*key]).to_lowercase().contains(term)))
        });
        // Never carry a checked but now hidden file into a batch action.
        if !self.chosen.is_empty() {
            self.chosen = self
                .lists
                .files
                .indices
                .iter()
                .filter_map(|i| self.chosen.get(text(&files[*i]["path"])).cloned())
                .collect();
        }
        self.count_actions(files);
    }

    fn count_actions(&mut self, files: &[Value]) {
        self.lists.selected = [0; ACTIONS.len()];
        if !self.chosen.is_empty() {
            for i in &self.lists.files.indices {
                let file = &files[*i];
                if self.chosen.contains(text(&file["path"])) {
                    for (count, (op, _)) in self.lists.selected.iter_mut().zip(ACTIONS) {
                        *count += eligible(file, op) as usize;
                    }
                }
            }
        }
    }

    pub(super) fn change_filter(&mut self, ui: &mut Ui, files: &[Value], compact: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            let width = if ui.available_width() < 580. { 114. } else { 195. };
            let mut changed = self.lists.files.edit(ui, "筛选文件路径", width);
            egui::ComboBox::from_id_salt("change-scope")
                .width(102.)
                .selected_text(self.lists.summary(self.lists.scope))
                .show_ui(ui, |ui| {
                    for scope in Scope::TABS {
                        let label = self.lists.summary(scope);
                        changed |= ui.selectable_value(&mut self.lists.scope, scope, label).changed();
                    }
                });
            if changed {
                self.lists.files.top = true;
                self.filter_files(files);
            }
            let matches = &self.lists.files.indices;
            let all = self.chosen.len() == matches.len() && !matches.is_empty();
            let label = if all { "全不选" } else { "全选" };
            if ui
                .add_enabled(!matches.is_empty(), Button::new(label))
                .on_hover_text("只选择当前筛选结果，切换筛选会取消对隐藏项的勾选")
                .clicked()
            {
                self.chosen.clear();
                if !all {
                    self.chosen
                        .extend(matches.iter().map(|i| text(&files[*i]["path"]).to_owned()));
                }
                self.count_actions(files);
            }
            if compact && ui.button("写提交…").clicked() {
                self.composing = true;
            }
            ui.weak(format!(
                "已选 {} / {}",
                self.chosen.len(),
                self.lists.files.indices.len()
            ));
        });
    }

    pub(super) fn change_rows(&mut self, ui: &mut Ui, files: &[Value], height: f32) -> Option<ActionUi> {
        let mut next = None;
        let results = &mut self.lists.files;
        let mut changed = false;
        if results.indices.is_empty() {
            ui.weak("没有匹配的改动");
            return None;
        }
        results
            .scroll("status")
            .max_height(height)
            .show_rows(ui, 27., results.indices.len(), |ui, visible| {
                for i in visible {
                    let file = &files[results.indices[i]];
                    let path = text(&file["path"]);
                    ui.push_id(path, |ui| {
                        ui.horizontal(|ui| {
                            let mut checked = self.chosen.contains(path);
                            if ui.checkbox(&mut checked, "").changed() {
                                changed = true;
                                if checked {
                                    self.chosen.insert(path.to_owned());
                                } else {
                                    self.chosen.remove(path);
                                }
                            }
                            let code = format!("{}{}", text(&file["index"]), text(&file["worktree"]));
                            ui.add_sized(
                                vec2(23., 27.),
                                egui::Label::new(egui::RichText::new(code).monospace().weak()),
                            );
                            let visit = |staged| {
                                ActionUi::Visit(Page::Diff {
                                    path: path.into(),
                                    staged,
                                    untracked: file["index"] == "?",
                                })
                            };
                            let name = match file["from"].as_str() {
                                Some(old) => format!("{old} → {path}"),
                                None => path.into(),
                            };
                            let button = Button::new((name.as_str(), egui::Atom::grow()))
                                .frame_when_inactive(false)
                                .truncate();
                            if ui
                                .add_sized(vec2((ui.available_width() - 126.).max(64.), 27.), button)
                                .on_hover_text(&name)
                                .clicked()
                            {
                                next = Some(visit(!eligible(file, "stage")));
                            }
                            ui.allocate_ui_with_layout(
                                ui.available_size().min(vec2(126., 27.)),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    for (staged, label) in [(false, "工作区"), (true, "暂存区")] {
                                        if eligible(file, if staged { "commit" } else { "stage" })
                                            && ui.small_button(label).clicked()
                                        {
                                            next = Some(visit(staged));
                                        }
                                    }
                                },
                            );
                        })
                    });
                }
            });
        if changed {
            self.count_actions(files);
        }
        next
    }

    pub(super) fn branches(&mut self, ui: &mut Ui, data: &Value) -> Option<Write> {
        let mut next = self.new_branch(ui, data, false);
        let branches = rows(&data["branches"]);
        ui.horizontal(|ui| {
            if self.lists.branches.edit(ui, "筛选本地分支", 195.) {
                self.lists.branches.top = true;
                self.lists.filter_branches(branches);
            }
            ui.weak(format!("{} / {}", self.lists.branches.indices.len(), branches.len()));
        });
        let results = &mut self.lists.branches;
        if results.indices.is_empty() {
            ui.weak(if branches.is_empty() {
                "暂无本地分支"
            } else {
                "没有匹配的分支"
            });
        }
        results
            .scroll("local-branches")
            .show_rows(ui, 28., results.indices.len(), |ui, visible| {
                for i in visible {
                    let branch = text(&branches[results.indices[i]]);
                    ui.push_id(branch, |ui| {
                        ui.horizontal(|ui| {
                            let current = data["branch"] == branch;
                            let name = if current {
                                egui::RichText::new(branch).strong()
                            } else {
                                branch.into()
                            };
                            let width = (ui.available_width() - 145.).max(80.);
                            ui.allocate_ui(vec2(width, 28.), |ui| {
                                ui.set_min_width(width);
                                ui.add(egui::Label::new(name).truncate()).on_hover_text(branch);
                            });
                            if current {
                                ui.weak("当前分支");
                                return;
                            }
                            let confirm = |op, label| {
                                git(data, op, label, json!({"branch":branch}), format!("目标分支：{branch}"))
                            };
                            if ui.small_button("切换").clicked() {
                                next = Some(confirm("switch", "切换"));
                            }
                            ui.menu_button("操作", |ui| {
                                for (op, label) in
                                    [("merge", "合并到当前分支"), ("branch-delete", "删除已合并分支")]
                                {
                                    if ui.button(label).clicked() {
                                        next = Some(confirm(op, label));
                                        ui.close();
                                    }
                                }
                            });
                        })
                    });
                }
            });
        next
    }
}
