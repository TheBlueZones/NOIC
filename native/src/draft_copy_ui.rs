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
    filtered: Vec<usize>,
    query: String,
    editing: u64,
    selected: Option<Box<Saved>>,
    captures: Vec<Capture>,
    checking: Option<usize>,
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
            if digest(path) != self.header.target {
                return Err("工作台打开的是另一个文件。请先打开原文件。");
            }
            if body != base {
                return Err("编辑器里有未保存的修改，请先保存或另存副本。");
            }
            if !app.workbench.original_matches(expected) {
                return Err("原文件内容已变化。请复制正文手动核对。");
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

    fn preview(&self, ui: &mut Ui, app: &App, blocked: Option<&str>) {
        ui.strong(&self.header.title);
        if let Some(reason) = blocked {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        } else if self.header.base.is_some() {
            ui.weak("恢复到工作台，核对后再手动保存文件。");
        } else if digest(app.draft_key()) != self.header.target {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("来自其他对话。确认后填入「{}」，不会发送。", app.draft_title()),
            );
        } else {
            ui.weak("填入输入框后可继续编辑，不会自动发送。");
        }
        let draft = &self.draft;
        preview_contents(
            ui,
            &draft.text,
            &draft.replies,
            draft
                .attachments
                .iter()
                .filter_map(|file| Some((file.name.as_str(), file.result.as_ref()?.as_ref().ok()?))),
        );
    }
}

fn preview_contents<'a>(
    ui: &mut Ui,
    text: &str,
    replies: &[(String, String)],
    files: impl Iterator<Item = (&'a str, &'a Content)>,
) {
    review::preview(ui, text);
    for (index, (quoted, answer)) in replies.iter().enumerate() {
        ui.separator();
        ui.weak(format!("引用 {}", index + 1));
        review::preview(ui, quoted);
        ui.weak("回复");
        review::preview(ui, answer);
    }
    for (name, content) in files {
        ui.separator();
        ui.strong(if name.is_empty() { "图片" } else { name });
        match content {
            Content::Image(photo) => {
                ui.image(&photo.thumb);
            }
            Content::Text(text) => review::preview(ui, text),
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
        self.filtered.clear();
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
            Ok(Finished::Listed(items)) => {
                self.items = items;
                self.filter();
            }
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
                if saved.can_apply(app).is_err() {
                    // The preview reports the live reason. A transient blocker can disappear on the next frame.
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
        // Inspect the frozen copy that will be written. The active chat or file may change in the meantime.
        if let Some(copy) = self.checking.and_then(|i| self.captures.get(i)) {
            if ui.button("返回保存确认").clicked() {
                self.checking = None;
                return;
            }
            let name = copy.name.trim();
            ui.strong(if name.is_empty() { &copy.header.title } else { name });
            let files = copy.files.iter().map(|(name, content)| (name.as_str(), content));
            preview_contents(ui, &copy.text, &copy.replies, files);
            return;
        }
        ui.strong("保存到本机？");
        let document = self.captures.iter().any(|c| c.header.base.is_some());
        if document {
            ui.label("将未保存的编辑以明文保存在本机，直到手动删除。不会修改原文件。");
        } else {
            ui.label("正文、附件和引用将以明文保存在本机。发送原稿后副本仍会保留，直到手动删除。");
        }
        let multiple = self.captures.len() > 1;
        for (index, capture) in self.captures.iter_mut().enumerate() {
            ui.separator();
            ui.horizontal(|ui| {
                let label = ui.label("副本名称");
                ui.add(
                    TextEdit::singleline(&mut capture.name)
                        .id_salt(("copy-name", self.editing, index))
                        .desired_width(f32::INFINITY)
                        .char_limit(100)
                        .hint_text(&capture.header.title),
                )
                .labelled_by(label.id)
                .on_hover_text("留空使用原名。不会更改会话标题或文件名。");
            });
            ui.horizontal_wrapped(|ui| {
                let button = ui.small_button("核对内容");
                if multiple {
                    ripple::name_control(&button, &format!("核对第 {} 份副本内容", index + 1));
                }
                if button.clicked() {
                    self.checking = Some(index);
                }
                if document {
                    ui.weak(format!("{} 个字符 · 恢复后仍需手动保存文件", capture.characters));
                } else {
                    ui.weak(format!(
                        "正文 {} 个字符 · {} 个附件 · {} 条引用",
                        capture.characters,
                        capture.files.len(),
                        capture.replies.len()
                    ));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("取消").clicked() {
                self.captures.clear();
                // Opening via Close or the editor bypasses the list, so there may be no loaded rows.
                self.refresh(ui.ctx(), folder);
            } else if ripple::primary(ui, "确认保存", true) {
                let copies = std::mem::take(&mut self.captures);
                self.query.clear();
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
        let blocked = saved.can_apply(app).err();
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
            apply = ripple::primary(ui, action, blocked.is_none());
        });
        if back {
            self.selected = None;
            self.error = None;
        } else if apply {
            let destination = app.draft_key();
            self.start(ui.ctx(), false, move || {
                verified(&folder, &path)?;
                Ok(Finished::Checked(destination))
            });
        } else {
            saved.preview(ui, app, blocked);
        }
    }

    fn filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.filtered.clear();
        for (i, item) in self.items.iter().enumerate() {
            if query.is_empty() || item.title.to_lowercase().contains(&query) {
                self.filtered.push(i);
            }
        }
    }

    fn browse(&mut self, ui: &mut Ui, app: &App, height: f32) {
        let top = ui.cursor().top();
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
                Ok(copy) => {
                    self.editing = ui.ctx().cumulative_frame_nr();
                    self.captures.push(copy);
                }
                Err(error) => self.error = Some(error),
            }
        }
        if !self.open || self.job.is_some() {
            return;
        }
        if self.items.is_empty() {
            ui.label("还没有手动保存的副本。");
            return;
        }
        ui.horizontal(|ui| {
            let label = ui.weak(format!("筛选 · {} 份", self.filtered.len()));
            let edited = ui
                .add(
                    TextEdit::singleline(&mut self.query)
                        .id_salt(("copy-filter", self.editing))
                        .desired_width((ui.available_width() - 95.).max(80.))
                        .hint_text("按副本名称筛选")
                        .char_limit(100),
                )
                .labelled_by(label.id)
                .changed();
            let clear = !self.query.is_empty() && ui.small_button("清空筛选").clicked();
            if clear {
                self.query.clear();
            }
            if edited || clear {
                self.filter();
            }
        });
        if self.filtered.is_empty() {
            ui.weak("没有匹配的副本。");
            return;
        }
        let mut selected = None;
        let remaining = height - (ui.cursor().top() - top);
        ScrollArea::vertical()
            .id_salt("copy-results")
            .auto_shrink([false, false])
            .max_height(remaining.max(54.))
            .show_rows(ui, 30., self.filtered.len(), |ui, rows| {
                for i in rows {
                    let item = &self.items[self.filtered[i]];
                    let kind = if item.document { "文件" } else { "对话" };
                    let age = sidebar::age_minutes(item.modified.elapsed().unwrap_or_default().as_secs() / 60);
                    let detail = match item.ordinal {
                        Some(n) => format!("第 {n} 份 · {age}"),
                        None => age,
                    };
                    let row = Button::new((
                        format!("{kind} · {}", item.title),
                        egui::Atom::grow(),
                        RichText::new(detail).weak(),
                    ))
                    .truncate()
                    .frame_when_inactive(false);
                    if ui.add_sized([ui.available_width(), 30.], row).clicked() {
                        selected = Some(item.path.clone());
                    }
                }
            });
        if let Some(path) = selected {
            let folder = app.local.folder.clone();
            let ctx = ui.ctx().clone();
            self.notice = None;
            self.start(ui.ctx(), false, move || {
                load(&folder, &path, &ctx).map(|saved| Finished::Selected(Box::new(saved)))
            });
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
        let top = ui.cursor().top();
        if let Some(error) = self.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        } else if let Some(message) = self.notice {
            ui.weak(message);
        }
        let height = height - (ui.cursor().top() - top);
        if self.selected.is_none() && self.captures.is_empty() {
            self.browse(ui, app, height);
            return;
        }
        let page = (self.selected.is_some(), self.deleting, !self.captures.is_empty());
        ScrollArea::vertical()
            .id_salt(("complete-copies", page, self.checking))
            .max_height(height.max(54.))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !self.captures.is_empty() {
                    ui.push_id((self.editing, self.checking), |ui| {
                        self.confirm(ui, app.local.folder.clone());
                    });
                } else if self.selected.is_some() {
                    self.inspect(ui, app);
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
            Ok(items) => {
                panel.editing = ctx.cumulative_frame_nr();
                panel.captures = items;
            }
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
        self.local.copies.editing = ctx.cumulative_frame_nr();
        self.local.copies.refresh(ctx, self.local.folder.clone());
    }

    pub(in crate::app::drafts) fn dismiss_copies(&mut self) {
        self.local.copies.dismiss();
    }
}
