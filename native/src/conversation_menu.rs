//! Keep conversation actions reachable when a short window or extra magnification limits the menu height.
use super::*;

impl App {
    fn workspace_actions(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(self.can_attach(), caption(ui, "paperclip", "添加图片或文件"))
            .clicked()
        {
            ui.close();
            self.choose_files();
        }
        if ui.button("工作目录…").clicked() {
            ui.close();
            self.open_folders();
        }
        self.draft_settings(ui);
        if self.home["ready"] == false {
            login_command(ui, text(&self.home["login_method"]));
        }
        if ui.add(caption(ui, "flow", "离线画布")).clicked() {
            self.cards.open_studio(0);
            ui.close();
        }
        ui.small("普通消息会附加「先复述再执行」偏好").on_hover_text(RESTATE);
    }

    pub(super) fn conversation_menu(&mut self, ui: &mut Ui) {
        let compact = ui.ctx().content_rect().height() < 590.;
        ui.style_mut().visuals.button_frame = true;
        if compact {
            ui.set_width(212.);
            ui.spacing_mut().item_spacing.y = 5.;
        } else {
            ui.set_max_width(265.);
        }
        if ui.button("刷新").clicked() {
            self.dispatch(Action::Refresh);
            ui.close();
        }
        ui.separator();
        if compact {
            ui.menu_button("工作区与输入", |ui| {
                ui.set_max_width(242.);
                self.workspace_actions(ui);
            });
        } else {
            self.workspace_actions(ui);
        }
        ui.menu_button("模型与思考", |ui| self.models_menu(ui));
        if !self.chat.state["id"].is_string() {
            if ui.add(caption(ui, "check", "测试核对示例")).clicked() {
                ui.close();
                self.example = Some(Default::default());
            }
            return;
        }
        ui.separator();
        if compact {
            ui.menu_button("重命名…", |ui| {
                ui.set_width(232.);
                self.rename_field(ui);
            });
        } else {
            self.rename_field(ui);
        }
        self.export_menu(ui);
        let id = text(&self.chat.state["id"]);
        if let Some(line) = crate::api::cli_line(Some(id))
            && ui.button("复制 CLI 实时接续命令").on_hover_text(&line).clicked()
        {
            ui.ctx().copy_text(line);
            ui.close();
        }
        let pinned = self.chat.state["pinned"] == true;
        if ui.button(if pinned { "取消置顶" } else { "置顶" }).clicked() {
            self.dispatch(Action::Session("flag", json!({"name":"pinned","on":!pinned})));
            ui.close();
        }
        let archived = self.chat.state["archived"] == true;
        if ui.button(if archived { "移出归档" } else { "归档" }).clicked() {
            self.dispatch(Action::Session("flag", json!({"name":"archived","on":!archived})));
            ui.close();
        }
    }
}
