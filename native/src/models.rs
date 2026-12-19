//! Local draft choices, in-flight session changes and confirmed settings have different lifetimes.
use super::*;
use crate::api::Reply;
use crate::bridge::FirstModel;

#[derive(Default)]
pub(super) struct Models {
    scope: String,
    pub list: List,
    filter: lists::Filter,
    efforts: Value,
    pub first: Option<FirstModel>,
}

pub(super) struct Parked {
    first: FirstModel,
    offered: Value,
}

enum Pick {
    Refresh,
    Choose(&'static str, String),
    Restore,
}

struct Label<'a> {
    name: &'a str,
    effort: &'a str,
    queued: bool,
}

impl Models {
    pub(super) fn selected(&self) -> Option<Parked> {
        let first = self.first.clone()?;
        let offered = self.efforts[&first.model].clone();
        Some(Parked { first, offered })
    }

    pub(super) fn restore(&mut self, parked: Parked) {
        // Restore just one model's controls. The full catalog can have thousands of entries.
        self.scope.clone_from(&parked.first.scope);
        self.efforts = json!({&parked.first.model: parked.offered});
        self.first = Some(parked.first);
    }

    pub(super) fn sync(&mut self, state: &Value) -> bool {
        let scope = text(&state["models_scope"]);
        if scope == self.scope {
            return false;
        }
        let changed = self.first.is_some();
        *self = Self {
            scope: scope.into(),
            ..Default::default()
        };
        changed
    }

    pub(super) fn receive(&mut self, mut reply: Reply) {
        if !matches!(self.list, List::Loading) {
            return;
        }
        if let Ok(data) = &mut reply {
            if text(&data["models_scope"]) != self.scope {
                self.list = List::Failed("连接已更改，请先刷新连接状态".into());
                return;
            }
            if let Some(efforts) = data.get_mut("efforts") {
                self.efforts = efforts.take();
            }
            if let Some(Value::Array(models)) = data.get_mut("models") {
                models.retain(|model| !text(model).trim().is_empty());
            }
        }
        self.filter = Default::default();
        self.list = List::receive(reply, "models");
    }

    fn label<'a>(&'a self, state: &'a Value) -> Label<'a> {
        let queued = &state["pending"];
        let current = text(&state["model"]);
        let name = self
            .first
            .as_ref()
            .map(|choice| choice.model.as_str())
            .or_else(|| queued["model"].as_str())
            .unwrap_or(current);
        let effort = self
            .first
            .as_ref()
            .and_then(|choice| choice.effort.as_deref())
            .or_else(|| queued["reasoning_effort"].as_str())
            .unwrap_or_else(|| {
                if name == current {
                    text(&state["reasoning_effort"])
                } else {
                    "默认"
                }
            });
        Label {
            name,
            effort,
            queued: queued["model"].is_string() || queued["reasoning_effort"].is_string(),
        }
    }

    fn choose(&mut self, state: &Value, key: &str, value: String) {
        let mut choice = self.first.take().unwrap_or_else(|| FirstModel {
            scope: self.scope.clone(),
            model: text(&state["model"]).into(),
            effort: None,
        });
        if key == "model" {
            if choice.model != value {
                choice.effort = None;
            }
            choice.model = value;
        } else {
            choice.effort = Some(value);
        }
        self.first = Some(choice);
    }

    fn catalog(&mut self, ui: &mut Ui, model: &str) -> Option<Pick> {
        let button = match &self.list {
            List::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("正在获取模型列表");
                });
                return None;
            }
            List::Failed(error) => {
                lists::error_label(ui, error);
                "重新获取模型"
            }
            List::Ready(models) => {
                if models.is_empty() {
                    ui.weak("当前服务没有返回可选模型");
                }
                "刷新模型列表"
            }
            List::Idle => "获取模型列表",
        };
        if ui
            .add(caption(ui, "refresh", button).frame_when_inactive(false))
            .clicked()
        {
            return Some(Pick::Refresh);
        }
        let items = self.list.items();
        if items.is_empty() {
            return None;
        }
        let (changed, count) = self.filter.field(ui, "筛选模型", items, |row| text(row).to_owned());
        let max = (ui.ctx().content_rect().height() * 0.39).clamp(72., 315.);
        let height = (items.len() as f32 * (28. + ui.spacing().item_spacing.y)).min(max);
        if count == 0 {
            ui.add_sized(vec2(ui.available_width(), height), egui::Label::new("没有匹配的模型"));
            return None;
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt("model-options")
            .auto_shrink([false, false])
            .min_scrolled_height(height)
            .max_height(height);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        let mut picked = None;
        scroll.show_rows(ui, 28., count, |ui, visible| {
            for i in visible {
                let name = text(&items[self.filter.index(i)]);
                let selected = name == model;
                let color = if selected {
                    ripple::palette(ui).accent
                } else {
                    egui::Color32::TRANSPARENT
                };
                let button = Button::selectable(selected, name)
                    .right_text(ripple::icon(ui, "check", color, 15.))
                    .truncate();
                if ui
                    .add_sized(vec2(ui.available_width(), 28.), button)
                    .on_hover_text(name)
                    .clicked()
                {
                    picked = Some(Pick::Choose("model", name.into()));
                }
            }
        });
        picked
    }

    fn menu(&mut self, ui: &mut Ui, state: &Value, new: bool) -> Option<Pick> {
        let selected = self.label(state);
        let name = selected.name.to_owned();
        let offered = if new && state["model"] != name {
            rows(&self.efforts[&name])
        } else {
            rows(&state["efforts"])
        };
        ui.add(egui::Label::new(RichText::new(&name).strong()).truncate())
            .on_hover_text(&name);
        let mut picked = None;
        if selected.queued {
            let now = format!("本轮 · {}", text(&state["model"]));
            ui.add(egui::Label::new(RichText::new(&now).weak()).truncate())
                .on_hover_text(now);
        } else if state["busy"] == true {
            ui.weak("选择将在下一轮生效");
        } else if new {
            ui.horizontal(|ui| {
                ui.weak("首次发送时应用");
                if self.first.is_some() && ui.small_button("恢复默认").clicked() {
                    picked = Some(Pick::Restore);
                }
            });
        }
        if !offered.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak("思考");
                for effort in offered.iter().filter_map(Value::as_str) {
                    if ui.selectable_label(effort == selected.effort, effort).clicked() {
                        picked = Some(Pick::Choose("reasoning_effort", effort.into()));
                    }
                }
            });
        }
        if !text(&state["cost"]).is_empty() {
            ui.small(text(&state["cost"]));
        }
        ui.separator();
        picked.or_else(|| self.catalog(ui, &name))
    }
}

impl App {
    pub(super) fn model_chip(&mut self, ui: &mut Ui) {
        let scope = if self.chat.state.is_null() {
            &self.home
        } else {
            &self.chat.state
        };
        let selected = self.models.label(scope);
        let name = selected.name;
        if name.is_empty() {
            return;
        }
        let connection = text(&self.home["connection_names"][text(&scope["connection"])]);
        let source = if connection.is_empty() {
            text(&scope["service"])
        } else {
            connection
        };
        let mut label = egui::text::LayoutJob::default();
        let mut append = |value: &str, size, color| {
            RichText::new(value).size(size).color(color).append_to(
                &mut label,
                ui.style(),
                egui::FontSelection::Default,
                egui::Align::Center,
            );
        };
        if selected.queued {
            append("下一轮 · ", 11.5, self.palette.accent);
        }
        append(name, 12.5, self.palette.ink);
        for detail in [source, selected.effort] {
            if !detail.is_empty() {
                append(&format!(" · {detail}"), 11.5, self.palette.muted);
            }
        }
        let button = Button::new((label, ripple::icon(ui, "chevron", self.palette.faint, 14.)))
            .frame_when_inactive(false)
            .truncate();
        MenuButton::from_button(button)
            .config(MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside))
            .ui(ui, |ui| self.models_menu(ui))
            .0
            .on_hover_text("模型与思考");
    }

    pub(super) fn models_menu(&mut self, ui: &mut Ui) {
        ui.set_width((ui.ctx().content_rect().width() - 58.).clamp(180., 285.));
        if self.loading {
            ui.spinner();
            ui.weak("正在连接本机服务");
            return;
        }
        if self.disconnected || self.pending.is_some() {
            ui.weak(if self.disconnected {
                "请先重新连接"
            } else {
                "请等待当前操作完成"
            });
            return;
        }
        let new = self.chat.state.is_null();
        if new && self.has_other_connection() {
            let enabled = !self.signin.busy() && !self.preferences.picker.busy();
            if ui.add_enabled(enabled, Button::new("切换默认连接…")).clicked() {
                ui.close_kind(egui::UiKind::Menu);
                self.switcher(ui.ctx());
                return;
            }
            ui.separator();
        }
        let state = if new { &self.home } else { &self.chat.state };
        if new && state["ready"] != true {
            ui.weak("登录后可选择模型");
            return;
        }
        let Some(pick) = self.models.menu(ui, state, new) else {
            return;
        };
        match pick {
            Pick::Refresh => {
                self.models.list = List::Loading;
                self.dispatch(Action::Models);
                return;
            }
            Pick::Restore => self.models.first = None,
            Pick::Choose(key, value) if new => self.models.choose(state, key, value),
            Pick::Choose(key, value) => {
                self.dispatch(Action::Session("config", json!({"key":key,"value":value})));
            }
        }
        self.models.filter = Default::default();
        ui.close_kind(egui::UiKind::Menu);
        self.focus_chat();
    }
}
