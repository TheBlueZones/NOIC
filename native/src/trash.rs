//! Restore one reviewed entry at a time. Opening it is a separate navigation decision.
use super::*;
use crate::bridge::Trash;
use std::collections::HashSet;
use std::time::SystemTime;

#[derive(Default)]
pub(in crate::app) struct View {
    pub(super) visible: bool,
    list: List,
    filter: Filter,
    pending: Option<Trash>,
    restored: HashSet<String>,
    error: String,
}

fn name(entry: &Value) -> &str {
    let title = conversation_name::display_name(entry).trim();
    if title.is_empty() { text(&entry["id"]) } else { title }
}

fn details(entry: &Value, restored: bool) -> String {
    let status = if restored {
        if entry["archived"] == true {
            "已恢复到归档"
        } else {
            "已恢复"
        }
        .to_owned()
    } else if let Some(time) = entry["deleted_at"].as_f64().filter(|t| *t > 0.) {
        let now = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs_f64();
        let age = sidebar::age_minutes(((now - time) / 60.) as u64);
        if age == "刚刚" {
            "刚刚移入".into()
        } else {
            format!("{age} 前移入")
        }
    } else {
        "移入时间未知".into()
    };
    let folder = match entry.get("project") {
        Some(Value::Null) => "独立工作区",
        _ => {
            let path = entry["project"].as_str().unwrap_or_else(|| text(&entry["cwd"]));
            std::path::Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(path)
        }
    };
    if folder.is_empty() {
        status
    } else {
        format!("{status} · {folder}")
    }
}

impl View {
    pub(in crate::app) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn begin(&mut self) -> Option<Action> {
        self.visible = true;
        if self.busy() {
            return None;
        }
        self.error.clear();
        self.list = List::Loading;
        self.pending = Some(Trash::List);
        Some(Action::Trash(Trash::List))
    }

    pub(in crate::app) fn receive(&mut self, op: Trash, reply: Reply) -> bool {
        if self.pending.as_ref() != Some(&op) {
            return false;
        }
        self.pending = None;
        match op {
            Trash::Preview(..) | Trash::Move(..) | Trash::Undo(..) => return false,
            Trash::List => {
                self.list = List::receive(reply, "items");
                self.filter = Filter::default();
                self.restored.clear();
            }
            Trash::Restore(id, _) => match reply {
                Ok(done) if done["id"] == id => {
                    self.restored.insert(id);
                    return true;
                }
                Ok(_) => self.error = "恢复结果未确认，请刷新列表。".into(),
                Err(message) => self.error = message,
            },
        }
        false
    }

    pub(super) fn content(&mut self, ui: &mut Ui) -> Option<Action> {
        let refresh = ui.horizontal(|ui| {
            let refresh = ui.add_enabled(!self.busy(), Button::new("刷新列表")).clicked();
            if self.busy() {
                ui.spinner();
            }
            ui.weak("恢复记录和附件，项目文件保持原样。");
            refresh
        });
        if refresh.inner {
            return self.begin();
        }
        if let List::Failed(error) = &self.list {
            error_label(ui, error);
            return None;
        }
        if !self.error.is_empty() {
            error_label(ui, &self.error);
        }
        let items = self.list.items();
        if items.is_empty() {
            ui.weak(if self.busy() {
                "正在读取废纸篓…"
            } else {
                "废纸篓是空的"
            });
            return None;
        }
        let (changed, count) = self.filter.field(ui, "筛选标题或路径", items, |entry| {
            format!(
                "{} {} {} {}",
                name(entry),
                text(&entry["cwd"]),
                text(&entry["project"]),
                text(&entry["id"])
            )
        });
        let gap = ui.spacing().item_spacing.y;
        let rows = ((list_height(ui) + gap) / (46. + gap))
            .floor()
            .clamp(1., items.len() as f32);
        let height = rows * (46. + gap) - gap;
        if count == 0 {
            ui.add_sized(vec2(ui.available_width(), height), egui::Label::new("没有匹配的会话"));
            return None;
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt("trash-sessions")
            .auto_shrink([false, false])
            .min_scrolled_height(height)
            .max_height(height);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        let mut choice = None;
        scroll.show_rows(ui, 46., count, |ui, visible| {
            for index in visible {
                let entry = &items[self.filter.index(index)];
                let id = text(&entry["id"]);
                let revision = text(&entry["revision"]);
                let opened = self.restored.contains(id);
                let waiting = matches!(&self.pending, Some(Trash::Restore(key, _)) if key == id);
                let label = if opened {
                    "打开"
                } else if waiting {
                    "恢复中…"
                } else {
                    "恢复"
                };
                let title = name(entry);
                ui.push_id((id, revision), |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(46.);
                        let width = (ui.available_width() - 88.).max(36.);
                        ui.allocate_ui_with_layout(
                            vec2(width, 46.),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(width);
                                ui.spacing_mut().item_spacing.y = 1.;
                                ui.add(egui::Label::new(title).truncate())
                                    .on_hover_text(format!("{title}\n{id}"));
                                let detail = details(entry, opened);
                                ui.add(egui::Label::new(RichText::new(&detail).size(12.).weak()).truncate())
                                    .on_hover_text(format!("{detail}\n{}", text(&entry["cwd"])));
                            },
                        );
                        let valid = !id.is_empty() && !revision.is_empty();
                        let button = Button::new(label).min_size(vec2(70., 28.));
                        let r = ui.add_enabled(valid && !self.busy(), button);
                        ui.ctx()
                            .accesskit_node_builder(r.id, |node| node.set_label(format!("{label} {title}")));
                        if !valid {
                            r.on_disabled_hover_text("请先在设置中切换到本版服务，再刷新列表。");
                        } else if r.clicked() {
                            choice = Some(if opened {
                                Action::Open(id.into())
                            } else {
                                Action::Trash(Trash::Restore(id.into(), revision.into()))
                            });
                        }
                    });
                });
            }
        });
        if let Some(Action::Trash(op)) = &choice {
            self.error.clear();
            self.pending = Some(op.clone());
        }
        choice
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_distinguish_managed_workspaces_from_project_paths_without_exposing_home() {
        let standalone = json!({"id":"a","project":null,"cwd":"/Users/member/.noic/workspaces/a"});
        let project = json!({"project":"/Users/member/项目/图书管理","cwd":"/Users/member/项目/图书管理"});
        assert_eq!(details(&standalone, true), "已恢复 · 独立工作区");
        assert_eq!(details(&project, true), "已恢复 · 图书管理");
    }

    #[test]
    fn an_unconfirmed_restore_keeps_the_row_and_refresh_discards_outdated_feedback() {
        let mut view = View::default();
        view.begin();
        let entry = json!({"id":"a","revision":"before"});
        view.receive(Trash::List, Ok(json!({"items":[entry]})));
        let op = Trash::Restore("a".into(), "before".into());
        view.pending = Some(op.clone());
        assert!(!view.receive(op, Ok(json!({"id":"different"}))));
        assert_eq!(view.list.items(), &[entry]);
        assert!(view.restored.is_empty() && !view.error.is_empty());
        assert!(matches!(view.begin(), Some(Action::Trash(Trash::List))));
        assert!(view.error.is_empty() && view.begin().is_none());
    }
}
