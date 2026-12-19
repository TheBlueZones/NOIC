//! One explicit destination per conversation. Browsing the list never starts a session.
use super::*;
use std::path::Path;

#[derive(Default)]
pub(super) struct Picker {
    copy: bool,
    invalid_path: bool,
    filter: lists::Filter,
}

pub(super) struct DraftCopy {
    body: Draft,
    model: Option<models::Parked>,
}

impl Draft {
    fn copy_ready(&self) -> Option<Self> {
        Some(Self {
            text: self.text.clone(),
            replies: self.replies.clone(),
            attachments: self
                .attachments
                .iter()
                .map(Attachment::copy_ready)
                .collect::<Option<_>>()?,
        })
    }
}

impl Picker {
    fn recent(&mut self, ui: &mut Ui, projects: &[Value], cwd: Option<&str>) -> Option<Action> {
        if projects.is_empty() {
            return None;
        }
        ui.add_space(8.);
        ui.separator();
        ui.weak("最近目录");
        let (changed, count) = self.filter.field(ui, "筛选目录名或路径", projects, |item| {
            format!("{} {}", text(&item["name"]), text(&item["path"]))
        });
        let max = (ui.ctx().content_rect().height() - ui.min_rect().height() - 72.).clamp(40., 302.);
        let height = ((32. + ui.spacing().item_spacing.y) * projects.len() as f32).min(max);
        if count == 0 {
            ui.add_sized(vec2(ui.available_width(), height), egui::Label::new("没有匹配的目录"));
            return None;
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt("recent-folders")
            .auto_shrink([false, false])
            .min_scrolled_height(height)
            .max_height(height);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        let mut picked = None;
        scroll.show_rows(ui, 32., count, |ui, range| {
            for i in range {
                let row = &projects[self.filter.index(i)];
                let path = text(&row["path"]);
                let current = cwd == Some(path);
                let missing = path.is_empty() || row["missing"] == true;
                let hint = if missing {
                    "目录不可用"
                } else if current {
                    "当前目录"
                } else {
                    Path::new(path).parent().and_then(Path::to_str).unwrap_or("")
                };
                let p = ripple::palette(ui);
                let button = Button::new((ripple::icon(ui, "folder", p.muted, 15.), text(&row["name"])))
                    .right_text(RichText::new(hint).small().color(p.muted))
                    .min_size(vec2(ui.available_width(), 32.))
                    .frame_when_inactive(false)
                    .truncate();
                if ui
                    .add_enabled(!missing && !current, button)
                    .on_hover_text(path)
                    .on_disabled_hover_text(path)
                    .clicked()
                {
                    picked = Some(Action::Home(Some(path.into())));
                }
            }
        });
        picked
    }

    fn content(&mut self, ui: &mut Ui, app: &App) -> Option<Action> {
        let cwd = app.cwd.as_deref();
        let current = cwd.or_else(|| app.chat.state["cwd"].as_str()).unwrap_or("独立工作区");
        ui.add(egui::Label::new(RichText::new(current).strong()).truncate())
            .on_hover_text(current);
        let existing = app.chat.state.is_object();
        if existing {
            ui.weak("选择目录将新建对话，当前对话保持不变。");
        }
        if !app.draft.is_empty() {
            let ready = app.draft.attachments.iter().all(|file| file.result.is_some());
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled(ready, egui::Checkbox::new(&mut self.copy, "复制当前草稿"))
                    .on_hover_text("包含正文、引用和附件。目标已有草稿时不会覆盖。")
                    .on_disabled_hover_text("正在准备附件");
                ui.weak("原草稿保留在这里");
            });
        }
        ui.add_space(8.);
        let mut picked = None;
        ui.horizontal_wrapped(|ui| {
            if existing && cwd.is_some() && ui.button("在此目录新建对话").clicked() {
                picked = Some(Action::Home(app.cwd.clone()));
            }
            if ui.add(caption(ui, "folder", "选择文件夹…")).clicked()
                && let Some(path) = rfd::FileDialog::new().pick_folder()
            {
                match path.into_os_string().into_string() {
                    Ok(path) => picked = Some(Action::Home(Some(path))),
                    Err(_) => self.invalid_path = true,
                }
            }
            if (existing || cwd.is_some()) && ui.button("新建独立工作区").clicked() {
                picked = Some(Action::Home(None));
            }
        });
        if self.invalid_path {
            ui.colored_label(ui.visuals().error_fg_color, "目录名无法用 UTF-8 表示，请重新选择。");
        } else if !existing && cwd.is_none() {
            ui.weak("未选目录时，首次发送会创建独立工作区。");
        }
        picked.or_else(|| self.recent(ui, rows(&app.home["projects"]), cwd))
    }
}

impl App {
    pub(super) fn open_folders(&mut self) {
        if !self.loading && self.pending.is_none() && !self.disconnected && !self.cards.editing() {
            self.drawer = false;
            self.folders = Some(Picker::default());
        }
    }

    pub(super) fn folder_button(&mut self, ui: &mut Ui) {
        let cwd = self.cwd.as_deref();
        let name = cwd
            .map(|path| {
                rows(&self.home["projects"])
                    .iter()
                    .find(|row| row["path"] == path)
                    .and_then(|row| row["name"].as_str())
                    .filter(|s| !s.is_empty())
                    .or_else(|| Path::new(path).file_name().and_then(|s| s.to_str()))
                    .unwrap_or(path)
            })
            .unwrap_or("独立工作区");
        let icon = ripple::icon(ui, "folder", self.palette.muted, 15.);
        let width = (ui.available_width() - 266.).clamp(28., 153.);
        let button = if width < 94. {
            Button::image(icon.alt_text(format!("工作目录，{name}"))).frame_when_inactive(false)
        } else {
            Button::new((icon, RichText::new(name).size(12.5).color(self.palette.soft)))
                .frame_when_inactive(false)
                .truncate()
        };
        let hint = cwd.unwrap_or("独立工作区");
        let enabled = !self.loading && self.pending.is_none() && !self.disconnected;
        if ui
            .allocate_ui_with_layout(
                vec2(width, 28.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| ui.add_enabled(enabled, button.min_size(vec2(26., 26.))),
            )
            .inner
            .on_hover_text(format!("工作目录 · {hint}"))
            .clicked()
        {
            self.open_folders();
        }
    }

    pub(super) fn folder_panel(&mut self, ctx: &Context) {
        let Some(mut picker) = self.folders.take() else { return };
        let mut destination = None;
        let close = ripple::dialog(ctx, "folder", "工作目录", 506., |ui| {
            destination = picker.content(ui, self);
        });
        if let Some(Action::Home(path)) = destination {
            if self.chat.state.is_null() && path == self.cwd {
                self.focus_chat();
                return;
            }
            let copy = if picker.copy {
                let Some(body) = self.draft.copy_ready() else {
                    self.folders = Some(picker);
                    return;
                };
                Some(DraftCopy {
                    body,
                    model: self.models.selected(),
                })
            } else {
                None
            };
            if self.navigate(Action::Home(path)) {
                self.linked = None;
                if let Some(opening) = &mut self.opening {
                    opening.copy = copy;
                }
            }
        } else if close || self.disconnected {
            self.focus_chat();
        } else {
            self.folders = Some(picker);
        }
    }

    pub(super) fn accept_draft_copy(&mut self, draft: DraftCopy) {
        if self.draft.is_empty() {
            self.draft = draft.body;
            if let Some(model) = draft.model {
                self.models.restore(model);
            }
            self.local.flush(&self.draft.text);
        } else {
            self.error = "目标目录已有草稿，未覆盖。原草稿仍在原位置。".into();
        }
    }
}
