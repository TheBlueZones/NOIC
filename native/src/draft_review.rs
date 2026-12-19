//! A conflict belongs to one local draft. Nothing here sends, queues or edits the attached files and quotes.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Version {
    Here,
    Disk,
    Merged,
}

pub(super) struct Review {
    path: PathBuf,
    here: String,
    disk: String,
    merged: Option<String>,
    version: Version,
    error: Option<&'static str>,
}

impl Review {
    fn selected(&self) -> &str {
        match self.version {
            Version::Here => &self.here,
            Version::Disk => &self.disk,
            Version::Merged => self.merged.as_deref().unwrap_or(&self.here),
        }
    }

    fn action(&self) -> &'static str {
        if self.here == self.disk {
            return "确认一致";
        }
        match self.version {
            Version::Here if self.here.is_empty() => "清除已存正文",
            Version::Here => "用本窗口覆盖",
            Version::Disk if self.disk.is_empty() => "清空本窗口正文",
            Version::Disk => "载入已存正文",
            Version::Merged => "合并并保存",
        }
    }

    fn show(&mut self, ui: &mut Ui) -> (bool, bool) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.version, Version::Here, "本窗口");
            ui.selectable_value(&mut self.version, Version::Disk, "本机已存");
            if self.merged.is_some() {
                ui.selectable_value(&mut self.version, Version::Merged, "合并预览");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if tool(ui, "copy", "复制所选版本全文") {
                    ui.ctx().copy_text(self.selected().to_owned());
                }
            });
        });
        ui.separator();
        let text = self.selected();
        let height = (ui.ctx().content_rect().height() - 238.).clamp(72., 360.);
        ScrollArea::vertical()
            .id_salt(("review", &self.path, self.version))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if text.is_empty() {
                    ui.weak("（空正文）");
                } else {
                    let end = text.char_indices().nth(4800).map_or(text.len(), |(end, _)| end);
                    ui.add(egui::Label::new(&text[..end]).selectable(true).wrap());
                    if end < text.len() {
                        ui.weak("预览到此为止，复制和保存均使用全文。");
                    }
                }
            });
        ui.separator();
        if let Some(error) = self.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        } else if text.len() as u64 > MAX_BYTES {
            ui.colored_label(ui.visuals().warn_fg_color, TOO_LARGE);
        } else {
            ui.weak("仅替换正文，保留当前引用和附件。取消可稍后处理。");
        }
        ripple::confirm_row(ui, self.action(), text.len() as u64 <= MAX_BYTES)
    }
}

impl Drafts {
    fn compare(&self, text: &str) -> Result<Review, &'static str> {
        if !self.enabled {
            return Err(DISABLED);
        }
        enabled(&self.folder)?;
        let entry = self.current.as_ref().ok_or(UNAVAILABLE)?;
        let disk = read(&entry.path)?;
        let merged = (!text.is_empty() && !disk.is_empty() && text != disk).then(|| format!("{disk}\n\n{text}"));
        Ok(Review {
            path: entry.path.clone(),
            here: text.to_owned(),
            disk,
            merged,
            version: Version::Here,
            error: None,
        })
    }

    fn resolve(&mut self, text: &mut String, reviewed: &Review) -> Result<(), &'static str> {
        let entry = self.current.as_mut().ok_or(UNAVAILABLE)?;
        if !self.enabled || reviewed.path != entry.path {
            return Err(UNAVAILABLE);
        }
        if *text != reviewed.here {
            return Err(CONFLICT);
        }
        let target = reviewed.selected();
        replace(&self.folder, &entry.path, &reviewed.disk, target)?;
        entry.saved = Some(target.to_owned());
        self.restored = reviewed.version == Version::Disk;
        self.warning = None;
        self.pending = None;
        if *text != target {
            *text = target.to_owned();
        }
        Ok(())
    }

    pub(in crate::app) fn conflict_link(&mut self, ui: &mut Ui, text: &str, editable: bool) -> bool {
        if self.warning != Some(CONFLICT) {
            return false;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(CONFLICT).size(12.).color(ui.visuals().warn_fg_color));
            if ui.add_enabled(editable, egui::Link::new("查看两个版本")).clicked() {
                match self.compare(text) {
                    Ok(review) => self.review = Some(review),
                    Err(reason) => self.warning = Some(reason),
                }
            }
        });
        true
    }
}

impl App {
    pub(in crate::app) fn draft_review_panel(&mut self, ctx: &Context) {
        let Some(mut review) = self.local.review.take() else {
            return;
        };
        let mut action = (false, false);
        let close = ripple::dialog(ctx, "file", "草稿冲突", 606., |ui| action = review.show(ui));
        if close || action.1 {
            self.refocus_chat = true;
            ctx.request_repaint();
            return;
        }
        if action.0 {
            match self.local.resolve(&mut self.draft.text, &review) {
                Ok(()) => {
                    if self.draft.text != review.here {
                        draft_editor::reset_history(ctx, 0);
                    }
                    self.refocus_chat = true;
                    ctx.request_repaint();
                    return;
                }
                Err(CONFLICT) => match self.local.compare(&self.draft.text) {
                    Ok(mut fresh) => {
                        if review.version != Version::Merged || fresh.merged.is_some() {
                            fresh.version = review.version;
                        }
                        fresh.error = Some("内容又有变化，已刷新预览，请重新确认。");
                        review = fresh;
                    }
                    Err(error) => review.error = Some(error),
                },
                Err(error) => review.error = Some(error),
            }
        }
        self.local.review = Some(review);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(home: &Path) -> (Drafts, String) {
        let mut local = Drafts::new(home);
        let mut draft = Draft::default();
        local.bind("one".into(), &mut draft);
        (local, draft.text)
    }

    #[test]
    fn explicit_choice_rechecks_the_body_the_file_and_the_opt_out_marker() {
        let home = tempfile::tempdir().unwrap();
        let (mut a, _) = window(home.path());
        a.flush("first");
        let (mut b, _) = window(home.path());
        b.flush("second");
        let mut here = "mine".to_owned();
        a.flush(&here);
        let mut r = a.compare(&here).unwrap();
        r.version = Version::Disk;
        here.push_str(" and extra");
        assert_eq!(a.resolve(&mut here, &r), Err(CONFLICT));
        assert_eq!(here, "mine and extra");
        let mut r = a.compare(&here).unwrap();
        r.version = Version::Merged;
        b.set_enabled(false).unwrap();
        assert_eq!(a.resolve(&mut here, &r), Err(DISABLED));
        assert_eq!(here, "mine and extra");
        b.set_enabled(true).unwrap();
        b.flush("third");
        assert_eq!(a.resolve(&mut here, &r), Err(CONFLICT));
        assert_eq!(window(home.path()).1, "third");
        let mut r = a.compare(&here).unwrap();
        r.version = Version::Disk;
        a.resolve(&mut here, &r).unwrap();
        assert_eq!(here, "third");
        a.flush("after");
        assert_eq!(window(home.path()).1, "after");
    }

    #[test]
    fn an_unsaved_copy_reopened_from_memory_cannot_overwrite_or_clear_another_window_without_review() {
        let home = tempfile::tempdir().unwrap();
        let (mut b, _) = window(home.path());
        b.flush("other");
        let mut draft = Draft {
            text: "in memory".into(),
            ..Default::default()
        };
        let mut a = Drafts::new(home.path());
        a.bind("one".into(), &mut draft);
        assert_eq!(a.warning, Some(CONFLICT));
        a.flush("mine");
        a.flush("");
        assert_eq!(window(home.path()).1, "other");
        let r = a.compare(&draft.text).unwrap();
        a.resolve(&mut draft.text, &r).unwrap();
        assert_eq!(window(home.path()).1, "in memory");
        assert_eq!(a.warning, None);
        b.flush("");
        assert_eq!(b.warning, Some(CONFLICT));
        let mut empty = String::new();
        let r = b.compare(&empty).unwrap();
        assert!(r.merged.is_none());
        assert_eq!(r.action(), "清除已存正文");
        b.resolve(&mut empty, &r).unwrap();
        assert!(window(home.path()).1.is_empty());
    }

    #[test]
    fn external_edits_and_privacy_changes_are_noticed_before_typing_without_overwriting_either_side() {
        let home = tempfile::tempdir().unwrap();
        let (mut a, _) = window(home.path());
        a.flush("message");
        let (mut b, body) = window(home.path());
        a.flush("external");
        b.refresh(&body);
        assert_eq!(b.warning, Some(CONFLICT));
        b.review = Some(b.compare(&body).unwrap());
        a.set_enabled(false).unwrap();
        b.refresh(&body);
        assert!(b.review.is_none());
        assert!(!b.enabled);
        assert!(b.current.is_none());
        assert_eq!(body, "message");
        b.flush("ignored");
        a.set_enabled(true).unwrap();
        assert_eq!(window(home.path()).1, "external");
    }
}
