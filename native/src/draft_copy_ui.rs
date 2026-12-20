//! Disk and image work runs off the UI thread. Only the currently open preview can complete a restore.
use super::*;
use std::sync::mpsc;

enum Finished {
    Listed(Vec<Item>),
    Selected(Box<Saved>),
    Checked(String),
    Changed(&'static str),
}

#[derive(Default)]
pub(in crate::app::drafts) struct Panel {
    open: bool,
    job: Option<mpsc::Receiver<Result<Finished>>>,
    writing: bool,
    items: Vec<Item>,
    selected: Option<Box<Saved>>,
    captures: Vec<Capture>,
    deleting: bool,
    error: Option<&'static str>,
    notice: Option<&'static str>,
}

impl Saved {
    fn can_apply(&self, app: &App) -> Result<()> {
        if app.pending.is_some() || app.loading || app.opening.is_some() || !app.local.enabled {
            return Err("请等当前操作完成后再恢复。");
        }
        if let Some(expected) = &self.header.base {
            let (path, body, base) = app.workbench.local_copy().ok_or("请先在工作台打开原文件。")?;
            if digest(path) != self.header.target || digest(base) != *expected || body != base {
                return Err("文件或原稿已变化。请复制正文手动核对。");
            }
        } else {
            if !app.draft.attachments.is_empty()
                || !app.draft.replies.is_empty()
                || (!app.draft.text.is_empty()
                    && (app.draft.text != self.draft.text || digest(app.draft_key()) != self.header.target))
            {
                return Err("输入框已有其他内容，请先保存并清空。");
            }
            if self.draft.images().any(|image| image.bytes.len() > app.image_budget()) {
                return Err("图片超过当前模型的大小限制，请切换模型后再恢复。");
            }
        }
        Ok(())
    }

    fn apply(self, ctx: &Context, app: &mut App) -> Result<()> {
        enabled(&app.local.folder)?;
        self.can_apply(app)?;
        if self.header.base.is_some() {
            let (path, _, base) = app.workbench.local_copy().ok_or(MODIFIED)?;
            let (path, base) = (path.to_owned(), base.to_owned());
            if !app.workbench.restore_copy(ctx, &path, &base, self.draft.text) {
                return Err(MODIFIED);
            }
        } else {
            app.reset_draft_history();
            app.draft = self.draft;
            app.local.edited();
            app.focus_chat();
        }
        app.preferences.open = false;
        ctx.request_repaint();
        Ok(())
    }

    fn preview(&self, ui: &mut Ui, app: &App) {
        ui.strong(&self.header.title);
        if self.header.base.is_some() {
            ui.weak("恢复到工作台，核对后再手动保存文件。");
        } else if digest(app.draft_key()) != self.header.target {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("来自其他对话。确认后填入「{}」，不会发送。", app.draft_title()),
            );
        } else {
            ui.weak("填入输入框后可继续编辑，不会自动发送。");
        }
        review::preview(ui, &self.draft.text);
        for (quoted, answer) in &self.draft.replies {
            ui.separator();
            ui.weak("引用");
            review::preview(ui, quoted);
            ui.weak("回复");
            review::preview(ui, answer);
        }
        for file in &self.draft.attachments {
            ui.separator();
            ui.strong(if file.name.is_empty() { "图片" } else { &file.name });
            match &file.result {
                Some(Ok(Content::Image(photo))) => {
                    ui.image(&photo.thumb);
                }
                Some(Ok(Content::Text(text))) => review::preview(ui, text),
                _ => {}
            }
        }
    }
}

impl Panel {
    fn start(&mut self, ctx: &Context, writing: bool, job: impl FnOnce() -> Result<Finished> + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.writing = writing;
        self.error = None;
        let context = ctx.clone();
        std::thread::spawn(move || {
            let result = job();
            if tx.send(result).is_ok() {
                context.request_repaint();
            }
        });
    }

    fn refresh(&mut self, ctx: &Context, folder: PathBuf) {
        self.selected = None;
        self.items.clear();
        self.start(ctx, false, move || list(&folder).map(Finished::Listed));
    }

    fn poll(&mut self, ctx: &Context, app: &mut App) {
        let Some(receiver) = &self.job else { return };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(UNAVAILABLE),
        };
        self.job = None;
        self.writing = false;
        if !self.open || !app.local.enabled {
            return;
        }
        match result {
            Ok(Finished::Listed(items)) => self.items = items,
            Ok(Finished::Changed(message)) => {
                self.notice = Some(message);
                self.refresh(ctx, app.local.folder.clone());
            }
            Ok(Finished::Selected(saved)) => self.selected = Some(saved),
            Ok(Finished::Checked(destination)) => {
                if destination != app.draft_key() {
                    self.error = Some("当前会话已经切换。请核对填入位置后重新确认。");
                    return;
                }
                let Some(saved) = self.selected.take() else { return };
                if let Err(e) = saved.can_apply(app) {
                    self.error = Some(e);
                    self.selected = Some(saved);
                } else if let Err(e) = saved.apply(ctx, app) {
                    self.error = Some(e);
                } else {
                    self.dismiss();
                }
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn dismiss(&mut self) {
        if self.open {
            // Let an already confirmed write finish, even if the user switches tabs.
            let job = if self.writing { self.job.take() } else { None };
            *self = Self {
                job,
                writing: self.writing,
                ..Default::default()
            };
        }
    }

    fn confirm(&mut self, ui: &mut Ui, folder: PathBuf) {
        ui.strong("保存到本机？");
        let document = self.captures.iter().any(|c| c.header.base.is_some());
        if document {
            ui.label("将未保存的编辑以明文保存在本机，直到手动删除。不会修改原文件。");
        } else {
            ui.label("副本以明文保存在本机，包含下列正文、附件和引用。发送原稿后副本仍会保留，直到手动删除。");
        }
        for capture in &self.captures {
            ui.separator();
            ui.label(&capture.header.title);
            if document {
                ui.weak(format!(
                    "{} 字节 · 可在「设置 → 草稿 → 完整副本」取回",
                    capture.text.len()
                ));
            } else {
                ui.weak(format!(
                    "{} 个附件 · {} 条引用",
                    capture.files.len(),
                    capture.replies.len()
                ));
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("取消").clicked() {
                self.captures.clear();
                // Opening via Close or the editor bypasses the list, so there may be no loaded rows.
                self.refresh(ui.ctx(), folder);
            } else if ripple::primary(ui, "确认保存", true) {
                let copies = std::mem::take(&mut self.captures);
                self.start(ui.ctx(), true, move || {
                    for (index, copy) in copies.into_iter().enumerate() {
                        if let Err(e) = copy.save(&folder) {
                            return Err(if index == 0 {
                                e
                            } else {
                                "部分副本未保存，请刷新后核对。"
                            });
                        }
                    }
                    Ok(Finished::Changed("副本已保存。原稿和文件保持不变。"))
                });
            }
        });
    }

    fn inspect(&mut self, ui: &mut Ui, app: &App) {
        let saved = self.selected.as_ref().unwrap();
        let path = saved.path.clone();
        let folder = app.local.folder.clone();
        if self.deleting {
            ui.label("删除此份本机副本？输入框、工作台和原始文件保持不变。");
            ui.horizontal_wrapped(|ui| {
                if ui.button("取消").clicked() {
                    self.deleting = false;
                } else if ui.button("确认删除").clicked() {
                    self.deleting = false;
                    self.start(ui.ctx(), true, move || {
                        remove(&folder, &path)?;
                        Ok(Finished::Changed("副本已删除。"))
                    });
                }
            });
            return;
        }
        let mut apply = false;
        let mut back = false;
        ui.horizontal_wrapped(|ui| {
            back = ui.button("返回列表").clicked();
            if ui.button("复制正文").clicked() {
                ui.ctx().copy_text(saved.draft.text.clone());
            }
            self.deleting = ui.button("删除副本…").clicked();
            let action = if saved.header.base.is_some() {
                "恢复到编辑器"
            } else {
                "填入输入框"
            };
            apply = ripple::primary(ui, action, true);
        });
        if back {
            self.selected = None;
            self.error = None;
        } else if apply {
            if let Err(e) = saved.can_apply(app) {
                self.error = Some(e);
                return;
            }
            let destination = app.draft_key();
            self.start(ui.ctx(), false, move || {
                verified(&folder, &path)?;
                Ok(Finished::Checked(destination))
            });
        } else {
            saved.preview(ui, app);
        }
    }

    fn browse(&mut self, ui: &mut Ui, app: &App) {
        let mut capture = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("返回文字草稿").clicked() {
                self.dismiss();
                return;
            }
            if ui
                .add_enabled(
                    !app.draft.is_empty() && app.pending.is_none() && !app.loading,
                    Button::new("保存当前草稿…"),
                )
                .clicked()
            {
                capture = Some(Capture::message(&app.draft_key(), &app.draft_title(), &app.draft));
            }
            if let Some((path, body, base)) = app.workbench.local_copy()
                && body != base
                && ui.button("保存文件副本…").clicked()
            {
                capture = Some(Capture::document(path, body, base));
            }
            if ui.small_button("刷新").clicked() {
                self.notice = None;
                self.refresh(ui.ctx(), app.local.folder.clone());
            }
        });
        if let Some(capture) = capture {
            self.error = None;
            self.notice = None;
            match capture {
                Ok(copy) => self.captures.push(copy),
                Err(error) => self.error = Some(error),
            }
        }
        if !self.open || self.job.is_some() {
            return;
        }
        ui.weak("手动保存的副本可在重启后取回。选择一份查看、恢复或删除。");
        if self.items.is_empty() {
            ui.label("还没有手动保存的副本。");
        }
        for item in &self.items {
            let kind = if item.document { "文件" } else { "对话" };
            let age = sidebar::age_minutes(item.modified.elapsed().unwrap_or_default().as_secs() / 60);
            let row = Button::new((
                format!("{kind} · {}", item.title),
                egui::Atom::grow(),
                RichText::new(age).weak(),
            ))
            .truncate()
            .frame_when_inactive(false);
            if ui.add_sized([ui.available_width(), 30.], row).clicked() {
                let folder = app.local.folder.clone();
                let path = item.path.clone();
                let ctx = ui.ctx().clone();
                self.notice = None;
                self.start(ui.ctx(), false, move || {
                    load(&folder, &path, &ctx).map(|saved| Finished::Selected(Box::new(saved)))
                });
                break;
            }
        }
    }

    fn show(&mut self, ui: &mut Ui, app: &mut App, height: f32) {
        if self.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(if self.writing {
                    "正在更新本机副本…"
                } else {
                    "正在读取本机副本…"
                });
            });
            return;
        }
        let page = (self.selected.is_some(), self.deleting, !self.captures.is_empty());
        ScrollArea::vertical()
            .id_salt(("complete-copies", page))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(error) = self.error {
                    ui.colored_label(ui.visuals().warn_fg_color, error);
                } else if let Some(message) = self.notice {
                    ui.weak(message);
                }
                if !self.captures.is_empty() {
                    self.confirm(ui, app.local.folder.clone());
                } else if self.selected.is_some() {
                    self.inspect(ui, app);
                } else {
                    self.browse(ui, app);
                }
            });
    }
}

impl App {
    pub(in crate::app) fn can_save_copies(&self) -> bool {
        self.local.enabled && !self.loading && self.pending.is_none() && !self.saving_copy()
    }

    fn review_copies(&mut self, ctx: &Context, captures: Result<Vec<Capture>>) {
        self.hide_shelf();
        self.preferences.show_drafts(ctx);
        let panel = &mut self.local.copies;
        panel.open = true;
        match captures {
            Ok(items) => panel.captures = items,
            Err(e) => panel.error = Some(e),
        }
        ctx.request_repaint();
    }

    pub(in crate::app) fn review_file_copy(&mut self, ctx: &Context) {
        if !self.local.enabled || self.saving_copy() {
            self.preferences.show_drafts(ctx);
            return;
        }
        if let Some((path, body, base)) = self.workbench.local_copy() {
            self.review_copies(ctx, Capture::document(path, body, base).map(|file| vec![file]));
        }
    }

    pub(in crate::app) fn review_window_copies(&mut self, ctx: &Context) {
        if !self.can_save_copies() {
            return;
        }
        let current = &self.draft;
        let include =
            !current.attachments.is_empty() || !current.replies.is_empty() || self.local.unsaved(&current.text);
        let mut held: Vec<_> = self
            .drafts
            .iter()
            .filter(|(_, entry)| !entry.draft.is_empty())
            .collect();
        held.sort_by_key(|(key, _)| *key);
        let copies = include
            .then(|| Capture::message(&self.draft_key(), &self.draft_title(), current))
            .into_iter()
            .chain(
                held.into_iter()
                    .map(|(key, h)| Capture::message(key, &h.title, &h.draft)),
            )
            .collect();
        self.review_copies(ctx, copies);
    }

    pub(in crate::app) fn poll_copies(&mut self, ctx: &Context) {
        if self.local.copies.job.is_some() {
            let mut copies = std::mem::take(&mut self.local.copies);
            copies.poll(ctx, self);
            self.local.copies = copies;
        }
    }

    pub(in crate::app) fn saving_copy(&self) -> bool {
        self.local.copies.writing
    }

    pub(in crate::app::drafts) fn show_copies(&mut self, ui: &mut Ui, height: f32) -> bool {
        if !self.local.copies.open {
            return false;
        }
        let mut copies = std::mem::take(&mut self.local.copies);
        copies.show(ui, self, height);
        self.local.copies = copies;
        true
    }

    pub(in crate::app::drafts) fn open_copies(&mut self, ctx: &Context) {
        self.local.copies.open = true;
        self.local.copies.refresh(ctx, self.local.folder.clone());
    }

    pub(in crate::app::drafts) fn dismiss_copies(&mut self) {
        self.local.copies.dismiss();
    }
}
