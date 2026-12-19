//! Exports are window-level operations. A receipt can outlive the conversation that started it.
use super::*;
use crate::api::export::{Export, Format};

#[derive(Default)]
pub(super) enum State {
    #[default]
    Idle,
    Saving,
    Saved(PathBuf),
    Failed(String),
}

impl From<Result<PathBuf, String>> for State {
    fn from(result: Result<PathBuf, String>) -> Self {
        match result {
            Ok(path) => Self::Saved(path),
            Err(error) => Self::Failed(error),
        }
    }
}

impl State {
    pub(super) fn saving(&self) -> bool {
        matches!(self, Self::Saving)
    }

    pub(super) fn receipt(&mut self, ui: &mut Ui) {
        if matches!(self, Self::Idle) {
            return;
        }
        ui.horizontal(|ui| {
            match self {
                Self::Saving => {
                    ui.spinner();
                    ui.weak("正在导出会话…");
                    return;
                }
                Self::Saved(path) => {
                    let path = path.as_path();
                    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("会话");
                    let width = (ui.available_width() - 132.).max(32.);
                    ui.add_sized([width, 22.], egui::Label::new(format!("已导出 {name}")).truncate())
                        .on_hover_text(path.display().to_string());
                    if ui.small_button("复制路径").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                    }
                }
                Self::Failed(error) => {
                    let width = (ui.available_width() - 64.).max(32.);
                    let label = RichText::new(error.as_str()).color(ui.visuals().warn_fg_color);
                    ui.add_sized([width, 22.], egui::Label::new(label).truncate())
                        .on_hover_text(error.as_str());
                }
                Self::Idle => return,
            }
            if ui.small_button("收起").clicked() {
                *self = Self::Idle;
            }
        });
    }
}

impl App {
    pub(super) fn export_menu(&mut self, ui: &mut Ui) {
        let enabled = !self.disconnected && !self.export.saving();
        ui.add_enabled_ui(enabled, |ui| {
            ui.menu_button("导出会话", |ui| {
                ui.set_max_width(238.);
                ui.weak("包含已保存的消息和命令输出，分享前请检查内容。");
                if self.chat.busy() {
                    ui.weak("进行中的回复可能还不完整。");
                }
                ui.separator();
                for (choice, format) in [("离线网页…", Format::Html), ("Markdown…", Format::Markdown)] {
                    if ui.button(choice).clicked() {
                        ui.close();
                        let panel = rfd::FileDialog::new()
                            .set_title("导出会话")
                            .set_file_name(format.name(&self.title))
                            .add_filter(format.extension(), &[format.extension()]);
                        if let Some(path) = panel.save_file() {
                            self.export_to(path, format);
                        }
                    }
                }
            });
        });
    }

    fn export_to(&mut self, path: PathBuf, format: Format) {
        if self.export.saving() || self.disconnected {
            return;
        }
        let Some(id) = self.chat.state["id"].as_str() else {
            self.export = State::Failed("请先打开要导出的会话。".into());
            return;
        };
        match Export::new(id, path, format) {
            Ok(target) => {
                self.export = State::Saving;
                self.dispatch(Action::Export(target));
            }
            Err(message) => self.export = State::Failed(message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_export_at_a_time_and_the_saved_path_survives_navigation() {
        let ctx = Context::default();
        let (mut app, requests, tx, dir) = super::super::tests::test_app(&ctx);
        app.chat.state = json!({"id":"first"});
        let target = dir.path().join("记录.html");
        app.export_to(target.clone(), Format::Html);
        app.export_to(dir.path().join("duplicate.html"), Format::Html);
        assert!(matches!(requests.try_recv(), Ok((0, Action::Export(_)))));
        assert!(requests.try_recv().is_err());
        assert!(app.export.saving());
        assert!(app.navigate(Action::Open("second".into())));
        tx.send((u64::MAX, Update::Exported(Ok(target.clone())))).unwrap();
        app.updates(&ctx);
        assert!(matches!(app.export, State::Saved(path) if path == target));
        assert!(app.error.is_empty());
    }

    #[test]
    fn canceled_or_failed_exports_do_not_clear_the_current_draft() {
        let ctx = Context::default();
        let (mut app, requests, tx, dir) = super::super::tests::test_app(&ctx);
        app.chat.state = json!({"id":"first"});
        app.draft.text = "保留这里的内容".into();
        app.export_to(dir.path().join("记录.txt"), Format::Html);
        assert!(matches!(app.export, State::Failed(_)));
        assert!(requests.try_recv().is_err());
        app.export_to(dir.path().join("记录.html"), Format::Html);
        tx.send((u64::MAX, Update::Exported(Err("已被其他窗口修改".into()))))
            .unwrap();
        app.updates(&ctx);
        assert!(matches!(app.export, State::Failed(_)));
        assert_eq!(app.draft.text, "保留这里的内容");
    }
}
