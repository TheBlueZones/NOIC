//! Native preferences. Opening this sheet makes no credential, network or provider requests.
use super::*;
use egui::{Align, Layout, Modifiers};

#[path = "storage.rs"]
mod storage;

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
enum Tab {
    #[default]
    General,
    Drafts,
    Storage,
    Connection,
    Shortcuts,
}

#[derive(Default)]
pub(super) struct Preferences {
    pub(super) open: bool,
    pub(super) retained: bool,
    checked_service: bool,
    tab: Tab,
    focus: Option<egui::Id>,
    refresh: Option<&'static str>,
    pub(super) picker: connection_picker::Picker,
    pub(super) check: chatgpt_check::Check,
    pub(super) storage: storage::Scan,
}

const REFRESHING: &str = "刷新中…";

impl Preferences {
    pub(super) fn show(&mut self, ctx: &Context, shortcuts: bool) {
        if !self.open {
            self.focus = ctx.memory(|m| m.focused());
        }
        self.open = true;
        self.checked_service = false;
        self.check.cancel();
        self.picker.dismiss();
        self.refresh = None;
        self.tab = if shortcuts { Tab::Shortcuts } else { Tab::General };
    }

    pub(super) fn show_drafts(&mut self, ctx: &Context) {
        self.show(ctx, false);
        self.tab = Tab::Drafts;
    }

    pub(super) fn refreshed(&mut self, success: bool) {
        if self.refresh == Some(REFRESHING) {
            self.refresh = Some(if success {
                "已刷新"
            } else {
                "刷新失败，请检查本机服务"
            });
        }
    }
}

fn note(ui: &mut Ui, message: &str) {
    let color = ripple::palette(ui).muted;
    ui.label(RichText::new(message).color(color).size(13.));
}

fn field(ui: &mut Ui, name: &str, value: &str) {
    if !value.is_empty() {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(84., 24.), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(84.);
                ui.weak(name);
            });
            ui.add(egui::Label::new(value).truncate()).on_hover_text(value);
        });
    }
}

fn shortcuts(ui: &mut Ui) {
    let mac = cfg!(target_os = "macos");
    let cmd = if mac { "⌘" } else { "Ctrl+" };
    for (label, key) in [
        ("新建对话", "N"),
        ("选择工作目录", "O"),
        ("切换侧栏", "B"),
        ("搜索所有对话", "K"),
        ("在当前对话中查找", "F"),
        ("打开侧栏中带编号的会话", "1–9"),
        ("发送或补充要求", "Enter"),
        ("换行", "Shift+Enter"),
        ("任务进行中排队发送", "↵"),
        ("粘贴文字、图片或文件", "V"),
        ("筛选目录或查找当前文件", "F"),
        ("文件中的下一处匹配", "G"),
        ("保存工作台中的文件", "S"),
        ("放大界面", "+"),
        ("缩小界面", "-"),
        ("还原界面缩放", "0"),
        ("打开设置", ","),
        ("查看快捷键", "/"),
    ] {
        let key = match key {
            "Enter" | "Shift+Enter" => key.to_owned(),
            "↵" => format!("{cmd}Enter"),
            "V" if !mac => continue,
            _ => format!("{cmd}{key}"),
        };
        ui.horizontal(|ui| {
            ui.label(label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(15.);
                ui.label(RichText::new(key).color(ripple::palette(ui).soft).size(13.).code());
            });
        });
    }
}

impl App {
    pub(super) fn has_other_connection(&self) -> bool {
        let active = text(&self.home["connection"]);
        rows(&self.home["connection_choices"])
            .iter()
            .any(|row| text(&row["id"]) != active)
    }

    pub(super) fn switcher(&mut self, ctx: &Context) {
        self.preferences.show(ctx, false);
        self.preferences.tab = Tab::Connection;
        self.preferences.picker.begin();
    }

    pub(super) fn apply_appearance(&mut self, ctx: &Context) {
        let dark = match text(&self.home["theme"]) {
            "light" => false,
            "system" => ctx.system_theme() != Some(egui::Theme::Light),
            _ => true,
        };
        if self.dark != dark {
            self.dark = dark;
            self.palette = style(ctx, dark);
        }
    }

    pub(super) fn preference_keys(&mut self, ctx: &Context) {
        self.zoom.keys(ctx);
        if self.preferences.open
            || (ctx.memory(|m| m.top_modal_layer().is_none()) && !egui::Popup::is_any_open(ctx))
        {
            let shortcuts = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Slash));
            if shortcuts || ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) {
                self.preferences.show(ctx, shortcuts);
            }
        }
    }

    pub(super) fn retained_service(&self) -> Option<String> {
        if !self.preferences.retained || self.disconnected {
            return None;
        }
        let version = text(&self.home["version"]);
        let label = if !version.is_empty()
            && version.len() <= 18
            && version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        {
            format!("沿用原服务 {version}")
        } else {
            "沿用原服务".into()
        };
        Some(label)
    }

    fn can_switch_service(&self) -> bool {
        self.preferences.retained
            && !self.disconnected
            && !self.loading
            && !self.recovering
            && self.opening.is_none()
            && self.pending.is_none()
            && !self.chat.busy()
            && !self.signin.busy()
            && !self.export.saving()
            && !self.preferences.picker.busy()
            && !self.preferences.check.busy()
            && !self.workbench.is_open()
            && !matches!(self.models.list, List::Loading)
            && !matches!(self.archive.list, List::Loading)
            && !self.archive.trash.busy()
    }

    fn service_controls(&mut self, ui: &mut Ui) {
        if self.preferences.checked_service && self.disconnected {
            ui.horizontal_wrapped(|ui| {
                note(ui, "本机服务连接中断，草稿已保留。");
                if ui.button("重新连接").clicked() {
                    self.reconnect(ui.ctx());
                }
            });
        } else if self.preferences.checked_service && self.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                note(ui, "正在检查本机服务…");
            });
        } else if let Some(label) = self.retained_service() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(label);
                if ui
                    .add_enabled(self.can_switch_service(), Button::new("切换到本版服务"))
                    .clicked()
                {
                    // The launcher rechecks all windows, terminal processes and logins before switching.
                    self.preferences.checked_service = true;
                    self.reconnect(ui.ctx());
                }
            });
            if self.workbench.is_open() {
                note(ui, "请先保存修改并关闭工作台。");
            } else if self.preferences.checked_service && !self.loading {
                note(ui, "原服务仍在使用中。请等待任务或登录完成，关闭集成终端后再试。");
            } else {
                note(ui, "请等当前操作完成后再切换。切换时会保留当前对话和草稿。");
            }
        } else if self.preferences.checked_service {
            note(ui, "已连接本版服务。");
        } else {
            return;
        }
        ui.add_space(5.);
        ui.separator();
        ui.add_space(5.);
    }

    fn general_preferences(&mut self, ui: &mut Ui) {
        self.service_controls(ui);
        let theme = match text(&self.home["theme"]) {
            "system" => "system",
            "light" => "light",
            _ => "dark",
        };
        ui.horizontal_wrapped(|ui| {
            ui.label("外观");
            ui.add_space(8.);
            ui.add_enabled_ui(!self.disconnected && !self.home.is_null(), |ui| {
                for (value, label) in [("system", "跟随系统"), ("light", "浅色"), ("dark", "深色")] {
                    if ui.selectable_label(theme == value, label).clicked() && value != theme {
                        self.dispatch(Action::Global("settings", json!({"key":"web_theme","value":value})));
                    }
                }
            });
        });
        note(ui, "外观偏好与浏览器版共用。");
        ui.add_space(8.);
        self.zoom.controls(ui);
        note(ui, "点击百分比可还原至 100%。缩放只影响原生应用。");
        ui.add_space(8.);
        ui.separator();
        ui.add_space(8.);
        self.draft_settings(ui);
        note(ui, "未发送的正文会以明文保存在本机。关闭后停止读写，已有文件保留。");
        note(ui, "若需保留附件或引用，请到「草稿 → 完整副本」手动保存。");
    }

    fn connection_preferences(&mut self, ui: &mut Ui) {
        let method = text(&self.home["login_method"]);
        let name = text(&self.home["connection_names"][text(&self.home["connection"])]);
        let service = match method {
            "chatgpt" => "ChatGPT",
            "openai" => "OpenAI API",
            "anthropic" => "Anthropic API",
            "copilot" => "GitHub Copilot",
            "google" => "Google",
            _ => text(&self.home["service"]),
        };
        let status = if self.disconnected {
            "本机服务已断开"
        } else if self.home["ready"] == true {
            "本机已配置"
        } else if self.home.is_null() {
            "正在读取…"
        } else {
            "等待配置"
        };
        let can_switch = !self.disconnected
            && !self.loading
            && self.pending.is_none()
            && !self.signin.busy()
            && !self.preferences.picker.busy()
            && !self.preferences.check.busy()
            && self.preferences.refresh != Some(REFRESHING);
        let more = self.has_other_connection();
        ui.horizontal(|ui| {
            ui.strong("新对话默认连接");
            if more {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(10.);
                    if ui.add_enabled(can_switch, Button::new("切换连接…")).clicked() {
                        self.preferences.check.cancel();
                        self.preferences.picker.begin();
                        self.preferences.refresh = None;
                    }
                });
            }
        });
        field(ui, "连接", if name.is_empty() { service } else { name });
        field(ui, "模型", text(&self.home["model"]));
        field(ui, "思考强度", text(&self.home["reasoning_effort"]));
        field(ui, "状态", status);
        let session = text(&self.chat.state["connection"]);
        if !session.is_empty() && session != text(&self.home["connection"]) {
            let saved = text(&self.home["connection_names"][session]);
            let current = if saved.is_empty() {
                text(&self.chat.state["service"])
            } else {
                saved
            };
            field(ui, "当前对话", current);
        }
        self.preferences.picker.status(ui);
        ui.add_space(2.);
        if !self.disconnected && self.home["ready"] == false {
            note(ui, signin::hint(method));
            login_command(ui, method);
            if matches!(method, "" | "chatgpt") {
                self.signin_button(ui);
            }
        } else {
            note(ui, "刷新只读取本机设置。切换默认连接不影响已有对话。");
        }
        ui.add_space(8.);
        if !self.disconnected {
            self.preferences.check.message(ui);
        }
        ui.horizontal_wrapped(|ui| {
            if self.disconnected {
                if ui.button("重新连接").clicked() {
                    self.reconnect(ui.ctx());
                }
            } else {
                let enabled = self.preferences.refresh != Some(REFRESHING) && !self.preferences.picker.busy();
                if ui.add_enabled(enabled, Button::new("刷新连接状态")).clicked()
                    && self.dispatch(Action::RefreshDefaults)
                {
                    self.preferences.check.cancel();
                    self.preferences.refresh = Some(REFRESHING);
                }
                if let Some(offer) = self.preferences.check.controls(ui, &self.home, can_switch) {
                    self.dispatch(Action::VerifyChatGPT(offer));
                    self.preferences.refresh = None;
                }
                if let Some(message) = self.preferences.refresh {
                    note(ui, message);
                }
            }
        });
    }

    pub(super) fn preferences_panel(&mut self, ctx: &Context) {
        if !self.preferences.open {
            return;
        }
        let close = ripple::dialog(ctx, "gear", "设置", 506., |ui| {
            ui.horizontal(|ui| {
                for (tab, label) in [
                    (Tab::General, "通用"),
                    (Tab::Drafts, "草稿"),
                    (Tab::Storage, "存储"),
                    (Tab::Connection, "连接"),
                    (Tab::Shortcuts, "快捷键"),
                ] {
                    ui.selectable_value(&mut self.preferences.tab, tab, label);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.small(format!("NOIC {}", env!("CARGO_PKG_VERSION")));
                });
            });
            ui.separator();
            let height = (ctx.content_rect().height() - 214.).clamp(96., 327.);
            ui.scope(|ui| {
                // The first pass can contain just a spinner. Reserve the same space on every tab and zoom.
                ui.set_height(height);
                if self.preferences.tab != Tab::Connection {
                    self.preferences.check.cancel();
                    self.preferences.picker.dismiss();
                } else if self.preferences.picker.open {
                    let enabled =
                        !self.loading && !self.disconnected && self.pending.is_none() && !self.signin.busy();
                    if let Some(choice) = self.preferences.picker.show(ui, &self.home, height, enabled) {
                        self.dispatch(Action::Activate(choice));
                    }
                    return;
                }
                let content: fn(&mut Self, &mut Ui) = match self.preferences.tab {
                    Tab::General => Self::general_preferences,
                    Tab::Storage => Self::storage_preferences,
                    Tab::Connection => Self::connection_preferences,
                    Tab::Shortcuts => |_, ui| shortcuts(ui),
                    Tab::Drafts => return self.draft_shelf(ui, height),
                };
                self.hide_shelf();
                ScrollArea::vertical()
                    .id_salt(("settings-tab", self.preferences.tab))
                    .auto_shrink([false, false])
                    .max_height(height)
                    .show(ui, |ui| {
                        ui.add_space(6.);
                        content(self, ui);
                    });
            });
        });
        if close {
            self.hide_shelf();
            self.preferences.picker.dismiss();
            self.preferences.check.cancel();
            self.preferences.open = false;
            if let Some(id) = self.preferences.focus.take() {
                self.restore_focus(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_service_is_local_to_the_connection_and_handoff_waits_for_unfinished_work() {
        let ctx = Context::default();
        let (mut app, rx, tx, _dir) = super::super::tests::test_app(&ctx);
        app.draft.text = "保留这段未发送的文字".into();
        let old = || Update::Overview(json!({"version":"0.2.0","ready":true}));
        tx.send((0, old())).unwrap();
        app.updates(&ctx);
        assert!(app.retained_service().is_none());
        tx.send((u64::MAX, Update::Retained(true))).unwrap();
        tx.send((0, old())).unwrap();
        app.updates(&ctx);
        assert_eq!(app.retained_service().as_deref(), Some("沿用原服务 0.2.0"));
        assert!(app.can_switch_service());
        app.chat.state = json!({"id":"session","busy":true});
        assert!(!app.can_switch_service());
        app.chat.state["busy"] = json!(false);
        app.archive.list = List::Loading;
        assert!(!app.can_switch_service());
        app.archive.list = List::Idle;
        app.home["version"] = json!("private/path?query");
        assert_eq!(app.retained_service().as_deref(), Some("沿用原服务"));
        app.home["version"] = json!(env!("CARGO_PKG_VERSION"));
        assert!(app.retained_service().is_some()); // two builds can use the same version
        assert!(app.can_switch_service());
        assert!(matches!(app.resume_destination(), Action::Open(id) if id == "session"));
        tx.send((u64::MAX, Update::Retained(false))).unwrap();
        app.updates(&ctx);
        assert!(app.retained_service().is_none());
        assert!(!app.can_switch_service());
        assert_eq!(app.draft.text, "保留这段未发送的文字");
        assert!(rx.try_recv().is_err());
    }
}
