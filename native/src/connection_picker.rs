//! Saved services only. Browsing, filtering and selecting are local until “设为默认”.
use super::*;
use crate::bridge::{Activation, Connection};

#[derive(Default)]
pub(super) struct Picker {
    pub open: bool,
    pending: Option<String>,
    feedback: Option<Activation>,
    query: String,
    selected: Option<Connection>,
}

impl Picker {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn dismiss(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = None;
    }

    pub fn begin(&mut self) {
        self.dismiss();
        self.feedback = None;
        self.open = true;
    }

    pub fn complete(&mut self, id: &str, outcome: Activation) -> bool {
        if self.pending.as_deref() != Some(id) {
            return false;
        }
        self.pending = None;
        self.feedback = Some(outcome);
        true
    }

    pub fn offline(&mut self) {
        self.dismiss();
        if self.pending.take().is_some() {
            self.feedback = Some(Err("切换时本机服务断开，请重新连接后核对。"));
        }
    }

    pub fn status(&self, ui: &mut Ui) {
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("正在切换默认连接…");
            });
        } else if let Some(result) = self.feedback {
            match result {
                Ok(()) => {
                    ui.weak("新对话默认连接已更新");
                }
                Err(message) => {
                    ui.colored_label(ui.visuals().error_fg_color, message);
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, home: &Value, height: f32, enabled: bool) -> Option<Connection> {
        let active = text(&home["connection"]);
        let mut choices: Vec<_> = rows(&home["connection_choices"])
            .iter()
            .filter_map(Connection::parse)
            .collect();
        // A refresh can replace a name, model or destination even when the ID is unchanged.
        if self
            .selected
            .as_ref()
            .is_some_and(|s| s.id == active || !choices.contains(s))
        {
            self.selected = None;
        }
        let top = ui.cursor().top();
        let search = choices.len() > 6;
        if !search {
            self.query.clear();
        }
        let mut changed = false;
        let mut apply = false;
        ui.horizontal(|ui| {
            if ui.button("返回").clicked() {
                self.dismiss();
            }
            let width = (ui.available_width() - 96.).max(54.);
            if search {
                if ui
                    .add(
                        TextEdit::singleline(&mut self.query)
                            .hint_text("搜索连接或模型")
                            .char_limit(120)
                            .desired_width(width),
                    )
                    .changed()
                {
                    changed = true;
                    self.selected = None;
                }
            } else {
                ui.add_sized([width, 28.], egui::Label::new("新对话默认连接").truncate());
            }
            apply = ripple::primary(ui, "设为默认", enabled && self.selected.is_some());
        });
        if apply {
            let choice = self.selected.take()?;
            self.pending = Some(choice.id.clone());
            self.dismiss();
            return Some(choice);
        }
        if height > 168. {
            ui.weak("只影响新对话。已有对话继续使用各自的连接。");
        }
        let needle = self.query.trim().to_lowercase();
        choices.retain(|c| {
            c.name.to_lowercase().contains(&needle)
                || c.model.as_deref().unwrap_or("").to_lowercase().contains(&needle)
        });
        choices.sort_by_cached_key(|c| (c.id != active, c.name.to_lowercase()));
        let remaining = (height - (ui.cursor().top() - top)).max(38.);
        if choices.is_empty() {
            ui.weak("没有匹配的连接或模型");
            return None;
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt("connection-picker")
            .auto_shrink([false, false])
            .max_height(remaining);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show_rows(ui, 36., choices.len(), |ui, visible| {
            for choice in &choices[visible] {
                let current = choice.id == active;
                let selected = self.selected.as_ref() == Some(choice);
                let label = choice
                    .model
                    .as_deref()
                    .filter(|_| choice.ready())
                    .unwrap_or("缺少默认模型");
                let detail = if current {
                    format!("{label} · 默认")
                } else {
                    label.to_owned()
                };
                let name = if choices.iter().any(|c| c.id != choice.id && c.name == choice.name) {
                    format!("{} · {}", choice.name, choice.id)
                } else {
                    choice.name.clone()
                };
                let button = Button::new((
                    name.as_str(),
                    egui::Atom::grow(),
                    RichText::new(&detail).size(12.).weak(),
                ))
                .min_size(vec2(ui.available_width(), 36.))
                .frame_when_inactive(false)
                .selected(selected)
                .truncate();
                let button = if current {
                    button.sense(egui::Sense::hover())
                } else {
                    button
                };
                if ui
                    .add_enabled(choice.ready(), button)
                    .on_hover_text(format!("{name}\n{detail}"))
                    .on_disabled_hover_text("请先在网页版设置默认模型")
                    .clicked()
                    && !current
                {
                    self.selected = Some(choice.clone());
                }
            }
        });
        None
    }
}
