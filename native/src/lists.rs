//! On-demand lists report errors where the request was made, including when the menu has been closed.
use super::*;
use crate::api::Reply;

#[derive(Default)]
pub(super) enum List {
    #[default]
    Idle,
    Loading,
    Ready(Vec<Value>),
    Failed(String),
}

impl List {
    pub(super) fn receive(reply: Reply, key: &str) -> Self {
        match reply {
            Ok(mut data) => match data.get_mut(key).map(Value::take) {
                Some(Value::Array(items)) => Self::Ready(items),
                _ => Self::Failed("服务未返回完整的列表".into()),
            },
            Err(message) => Self::Failed(message),
        }
    }

    fn items(&self) -> &[Value] {
        match self {
            Self::Ready(rows) => rows,
            _ => &[],
        }
    }

    pub(super) fn models(&self, ui: &mut Ui, label: &str) -> Option<Action> {
        if matches!(self, Self::Loading) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("正在获取模型列表");
            });
            return None;
        }
        let mut action = None;
        let button = match self {
            Self::Failed(error) => {
                error_label(ui, error);
                "重新获取模型"
            }
            Self::Ready(models) => {
                if models.is_empty() {
                    ui.weak("当前服务没有返回可选模型");
                }
                "刷新模型列表"
            }
            _ => "获取模型列表",
        };
        if ui.button(button).clicked() {
            action = Some(Action::Models);
        }
        if !self.items().is_empty() {
            ui.separator();
            let max = (ui.ctx().content_rect().height() * 0.45).clamp(86., 360.);
            ScrollArea::vertical()
                .min_scrolled_height(120_f32.min(max))
                .max_height(max)
                .show(ui, |ui| {
                    for model in self.items().iter().filter_map(Value::as_str) {
                        let choice = Button::selectable(model == label, model).truncate();
                        if ui.add(choice).on_hover_text(model).clicked() {
                            action = Some(Action::Session("config", json!({"key":"model","value":model})));
                            ui.close();
                        }
                    }
                });
        }
        action
    }
}

fn error_label(ui: &mut Ui, error: &str) {
    ui.add(egui::Label::new(RichText::new(error).color(ui.visuals().error_fg_color)).truncate())
        .on_hover_text(error);
}

#[derive(Default)]
pub(super) struct Archive {
    pub open: bool,
    pub list: List,
    query: String,
    filtered: Vec<usize>,
}

impl Archive {
    pub(super) fn begin(&mut self) -> bool {
        self.open = true;
        self.query.clear();
        if matches!(self.list, List::Loading) {
            return false;
        }
        self.list = List::Loading;
        true
    }

    pub(super) fn receive(&mut self, reply: Reply) {
        self.list = List::receive(reply, "hits");
        self.query.clear();
        self.filtered.clear();
    }

    pub(super) fn items(&self) -> &[Value] {
        self.list.items()
    }

    fn content(&mut self, ui: &mut Ui, state: &Value) -> Option<Action> {
        match &self.list {
            List::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("正在读取归档");
                });
                return None;
            }
            List::Failed(error) => {
                error_label(ui, error);
                if ui.button("重新读取归档").clicked() {
                    self.begin();
                    return Some(Action::Archived);
                }
                return None;
            }
            _ if self.items().is_empty() => {
                ui.weak("暂无归档会话");
                return None;
            }
            _ => {}
        }
        ui.weak("打开后可从右上角「•••」菜单移出归档。");
        let mut changed = false;
        if self.items().len() > 8 {
            changed = ui
                .add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text("筛选归档标题")
                        .char_limit(256)
                        .desired_width(f32::INFINITY),
                )
                .changed();
            if changed {
                let term = self.query.trim().to_lowercase();
                self.filtered.clear();
                if !term.is_empty() {
                    self.filtered.extend(
                        self.list
                            .items()
                            .iter()
                            .enumerate()
                            .filter_map(|(i, row)| session_title(row).to_lowercase().contains(&term).then_some(i)),
                    );
                }
            }
        }
        let all = self.query.trim().is_empty();
        let count = if all { self.items().len() } else { self.filtered.len() };
        // The modal remembers the spinner's height. Reserve a stable viewport across filters
        // so both the search field and the first result stay within reach.
        let row_height = 30. + ui.spacing().item_spacing.y;
        let height = (self.items().len() as f32 * row_height).min(ui.ctx().content_rect().height() * 0.52);
        if count == 0 {
            ui.add_sized(
                vec2(ui.available_width(), height),
                egui::Label::new("没有匹配的归档会话"),
            );
            return None;
        }
        let mut action = None;
        let mut scroll = ScrollArea::vertical()
            .id_salt("archived-sessions")
            .auto_shrink([false, false])
            .min_scrolled_height(height)
            .max_height(height);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show_rows(ui, 30., count, |ui, visible| {
            for index in visible {
                let index = if all { index } else { self.filtered[index] };
                let row = &self.items()[index];
                if session_row(ui, row, state) {
                    action = Some(Action::Open(text(&row["id"]).into()));
                }
            }
        });
        action
    }
}

impl App {
    pub(super) fn archive_panel(&mut self, ctx: &Context) {
        if !self.archive.open {
            return;
        }
        let mut action = None;
        let close = ripple::dialog(ctx, "inbox", "已归档会话", 470., |ui| {
            action = self.archive.content(ui, &self.chat.state);
        });
        if close {
            self.archive.open = false;
        }
        match action {
            Some(Action::Archived) => {
                self.dispatch(Action::Archived);
            }
            Some(action) => {
                self.navigate(action);
            }
            None => {}
        }
    }
}
