//! Inspect local draft files without loading their contents or changing the active chat.
use super::*;
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::SystemTime;

type List = Result<Vec<Item>, &'static str>;
const STALE: &str = "草稿已变化，未删除。请返回列表刷新后再查看。";

struct Item {
    path: PathBuf,
    modified: SystemTime,
    title: String,
}

struct Selection {
    path: PathBuf,
    body: String,
    confirming: bool,
}

#[derive(Default)]
pub(super) struct Shelf {
    loading: Option<mpsc::Receiver<List>>,
    items: Vec<Item>,
    selection: Option<Selection>,
    error: Option<&'static str>,
}

fn list(folder: &Path, titles: Vec<(String, String)>) -> List {
    enabled(folder)?;
    let files = match fs::read_dir(folder) {
        Ok(files) => files,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(UNAVAILABLE),
    };
    let mut items = Vec::new();
    for entry in files {
        let entry = entry.map_err(|_| UNAVAILABLE)?;
        let path = entry.path();
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.extension().is_none_or(|s| s != "txt")
            || name.len() != 64
            || !name.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_file() && (1..=MAX_BYTES).contains(&meta.len()) {
            items.push(Item {
                path,
                modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                title: String::new(),
            });
        }
    }
    if !items.is_empty() {
        items.sort_unstable_by_key(|item| std::cmp::Reverse(item.modified));
        let names: HashMap<_, _> = titles
            .into_iter()
            .map(|(key, title)| (draft_path(folder, &key), title))
            .collect();
        for (i, item) in items.iter_mut().enumerate() {
            item.title = names
                .get(&item.path)
                .cloned()
                .unwrap_or_else(|| format!("本机草稿 {}", i + 1));
        }
    }
    Ok(items)
}

impl Shelf {
    fn load(&mut self, ctx: &Context, app: &App) {
        let mut titles: Vec<_> = rows(&app.tasks["items"])
            .iter()
            .chain(app.archive.items())
            .filter_map(|r| Some((r["id"].as_str()?.to_owned(), session_title(r))))
            .collect();
        if app.chat.state.is_null() {
            titles.push((app.draft_key(), "新对话".into()));
        }
        let (tx, rx) = mpsc::channel();
        self.error = None;
        self.loading = Some(rx);
        let ctx = ctx.clone();
        let folder = app.local.folder.clone();
        std::thread::spawn(move || {
            if tx.send(list(&folder, titles)).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    fn browse(&mut self, ui: &mut Ui, app: &mut App, height: f32) {
        if let Some(rx) = self.loading.take() {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    self.loading = Some(rx);
                    ui.spinner();
                    return;
                }
                Ok(Ok(items)) => self.items = items,
                _ => self.error = Some(UNAVAILABLE),
            }
        }
        ui.horizontal(|ui| {
            ui.weak(format!("已保存 {} 份 · 选择后查看正文", self.items.len()));
            if ui
                .small_button("完整副本")
                .on_hover_text("手动保存和取回附件、引用或工作台文件副本")
                .clicked()
            {
                app.open_copies(ui.ctx());
            }
            if ui.small_button("刷新").clicked() {
                self.load(ui.ctx(), app);
            }
        });
        if self.items.is_empty() {
            ui.add_space(16.);
            ui.weak("没有已保存的文字草稿。");
        }
        ScrollArea::vertical()
            .id_salt("saved-drafts")
            .max_height((height - 44.).max(56.))
            .auto_shrink([false, false])
            .show_rows(ui, 30., self.items.len(), |ui, range| {
                for i in range {
                    let item = &self.items[i];
                    let current = app.local.current.as_ref().is_some_and(|b| b.path == item.path);
                    let minutes = item.modified.elapsed().unwrap_or_default().as_secs() / 60;
                    let age = if current {
                        "当前".to_owned()
                    } else {
                        sidebar::age_minutes(minutes)
                    };
                    let label = (
                        item.title.as_str(),
                        egui::Atom::grow(),
                        RichText::new(age).size(12.).weak(),
                    );
                    let row = Button::new(label).frame_when_inactive(false).truncate();
                    if ui
                        .add_sized([ui.available_width(), 30.], row)
                        .on_hover_text(&item.title)
                        .clicked()
                    {
                        match enabled(&app.local.folder).and_then(|()| read(&item.path)) {
                            Ok(body) if !body.is_empty() => {
                                self.error = None;
                                self.selection = Some(Selection {
                                    path: item.path.clone(),
                                    body,
                                    confirming: false,
                                });
                            }
                            Ok(_) => self.error = Some("草稿已移除，请刷新列表。"),
                            Err(e) => self.error = Some(e),
                        }
                    }
                }
            });
    }

    fn inspect(&mut self, ui: &mut Ui, app: &mut App, height: f32) {
        let Some(file) = &mut self.selection else { return };
        let (mut back, mut delete) = (false, false);
        ui.horizontal(|ui| {
            if file.confirming {
                let current = app.local.current.as_ref().is_some_and(|b| b.path == file.path);
                ui.label(if current {
                    "删除草稿并清空当前正文？"
                } else {
                    "删除这份草稿？引用和附件保留。"
                });
                back = ui.button("取消").clicked();
                delete = ui.button("确认删除").clicked();
            } else {
                back = ui.button("返回列表").clicked();
                if ui.button("复制全文").clicked() {
                    ui.ctx().copy_text(file.body.clone());
                }
                if ui
                    .add_enabled(app.pending.is_none() && !app.loading, Button::new("删除…"))
                    .clicked()
                {
                    file.confirming = true;
                }
            }
        });
        ScrollArea::vertical()
            .id_salt(("saved-preview", &file.path))
            .auto_shrink([false, false])
            .max_height((height - 44.).max(56.))
            .show(ui, |ui| review::preview(ui, &file.body));
        if delete {
            match app.remove_saved(ui.ctx(), file) {
                Ok(()) => {
                    self.items.retain(|item| item.path != file.path);
                    self.selection = None;
                    self.error = None;
                }
                Err(error) => {
                    file.confirming = false;
                    self.error = Some(error);
                }
            }
        } else if back {
            if file.confirming {
                file.confirming = false;
            } else {
                self.selection = None;
                self.error = None;
            }
        }
    }
}

impl App {
    fn remove_saved(&mut self, ctx: &Context, file: &Selection) -> Result<(), &'static str> {
        if self.pending.is_some() || self.loading || !self.local.enabled {
            return Err(STALE);
        }
        let current = self.local.current.as_mut().filter(|b| b.path == file.path);
        if current.is_some() && self.draft.text != file.body {
            return Err("当前正文与已存版本不同，请先在对话中处理冲突。");
        }
        replace(&self.local.folder, &file.path, &file.body, "")
            .map_err(|e| if e == CONFLICT { STALE } else { e })?;
        if let Some(binding) = current {
            self.draft.text.clear();
            draft_editor::reset_history(ctx, 0);
            binding.saved = Some(String::new());
            self.local.pending = None;
            self.local.warning = None;
            self.local.restored = false;
        }
        // A cached copy may still own attachments. Never resurrect its removed text on the next visit.
        for (key, held) in &mut self.drafts {
            if held.draft.text == file.body && draft_path(&self.local.folder, key) == file.path {
                held.draft.text.clear();
                held.unsaved = false;
            }
        }
        Ok(())
    }

    pub(in crate::app) fn hide_shelf(&mut self) {
        self.local.shelf = None;
        self.dismiss_copies();
    }

    pub(in crate::app) fn draft_shelf(&mut self, ui: &mut Ui, height: f32) {
        if !self.local.enabled {
            self.hide_shelf();
            ui.weak("本机草稿已关闭，当前不读取已存文件。可在「通用」中重新开启。");
            return;
        }
        if self.show_copies(ui, height) {
            return;
        }
        let mut shelf = self.local.shelf.take().unwrap_or_else(|| {
            let mut shelf = Shelf::default();
            shelf.load(ui.ctx(), self);
            shelf
        });
        if shelf.selection.is_some() {
            shelf.inspect(ui, self, height);
        } else {
            shelf.browse(ui, self, height);
        }
        if let Some(error) = shelf.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        self.local.shelf = Some(shelf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;

    #[test]
    fn listing_includes_only_draft_metadata_and_obeys_the_shared_opt_out() {
        let home = tempfile::tempdir().unwrap();
        let mut local = Drafts::new(home.path());
        local.bind("one".into(), &mut Draft::default());
        local.flush("first");
        let folder = local.folder.clone();
        let second = draft_path(&folder, "two");
        fs::write(&second, [0xff]).unwrap();
        fs::write(folder.join("notes.txt"), "unrelated").unwrap();
        fs::write(folder.join(format!("{}.txt", "q".repeat(64))), "not a hash").unwrap();
        fs::create_dir(draft_path(&folder, "not a file")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&second, draft_path(&folder, "link")).unwrap();
        let titles = vec![("one".into(), "Known title".into())];
        let entries = list(&folder, titles).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().any(|e| e.title == "Known title"));
        assert!(entries.iter().any(|e| e.path == second));
        assert_eq!(read(&second), Err(UNAVAILABLE));
        local.set_enabled(false).unwrap();
        assert_eq!(list(&folder, Vec::new()).err(), Some(DISABLED));
    }

    #[test]
    fn deletion_rechecks_both_the_stored_version_and_in_memory_copies_with_quotes() {
        let ctx = Context::default();
        let (mut app, _rx, _tx, _dir) = test_app(&ctx);
        app.chat.state = json!({"id":"one"});
        app.restore_draft();
        app.draft.text = "keep the answer".into();
        app.draft.replies.push(("question".into(), "reply".into()));
        app.local.flush(&app.draft.text);
        let path = app.local.current.as_ref().unwrap().path.clone();
        let file = Selection {
            path: path.clone(),
            body: app.draft.text.clone(),
            confirming: true,
        };
        app.draft.text = "new text".into();
        assert!(app.remove_saved(&ctx, &file).is_err());
        assert_eq!(read(&path).unwrap(), "keep the answer");
        app.draft.text.clone_from(&file.body);
        fs::write(&path, "remote change").unwrap();
        assert_eq!(app.remove_saved(&ctx, &file), Err(STALE));
        assert_eq!(read(&path).unwrap(), "remote change");
        assert_eq!(app.draft.text, file.body);
        fs::write(&path, &file.body).unwrap();
        app.leave_draft();
        app.remove_saved(&ctx, &file).unwrap();
        app.restore_draft();
        assert!(!path.exists());
        assert!(app.draft.text.is_empty());
        assert_eq!(app.draft.replies[0].1, "reply");
    }
}
