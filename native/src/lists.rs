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

    pub(super) fn items(&self) -> &[Value] {
        match self {
            Self::Ready(rows) => rows,
            _ => &[],
        }
    }
}

#[derive(Default)]
pub(super) struct Filter {
    query: String,
    filtered: Vec<usize>,
}

impl Filter {
    pub(super) fn field(
        &mut self,
        ui: &mut Ui,
        hint: &str,
        items: &[Value],
        label: impl Fn(&Value) -> String,
    ) -> (bool, usize) {
        let changed = items.len() > 8
            && ui
                .add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text(hint)
                        .char_limit(256)
                        .desired_width(f32::INFINITY),
                )
                .changed();
        if changed {
            let term = self.query.trim().to_lowercase();
            self.filtered.clear();
            if !term.is_empty() {
                self.filtered.extend(
                    items
                        .iter()
                        .enumerate()
                        .filter_map(|(i, row)| label(row).to_lowercase().contains(&term).then_some(i)),
                );
            }
        }
        let count = if self.query.trim().is_empty() {
            items.len()
        } else {
            self.filtered.len()
        };
        (changed, count)
    }

    pub(super) fn index(&self, row: usize) -> usize {
        self.filtered.get(row).copied().unwrap_or(row)
    }
}

pub(super) fn error_label(ui: &mut Ui, error: &str) {
    ui.add(egui::Label::new(RichText::new(error).color(ui.visuals().error_fg_color)).truncate())
        .on_hover_text(error);
}

#[path = "removal.rs"]
mod removal;
#[path = "trash.rs"]
mod trash;

#[derive(Default)]
pub(super) struct Archive {
    pub open: bool,
    pub trash: trash::View,
    removals: removal::State,
    pub list: List,
    filter: Filter,
}

impl Archive {
    pub(super) fn begin(&mut self) -> bool {
        self.open = true;
        self.trash.visible = false;
        self.filter = Filter::default();
        if matches!(self.list, List::Loading) {
            return false;
        }
        self.list = List::Loading;
        true
    }

    pub(super) fn receive(&mut self, reply: Reply) {
        self.list = List::receive(reply, "hits");
        self.filter = Filter::default();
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
        let (changed, count) = self.filter.field(ui, "筛选归档标题", self.list.items(), session_title);
        // The modal remembers the spinner's height. Reserve a stable viewport across filters
        // so both the search field and the first result stay within reach.
        let row_height = 30. + ui.spacing().item_spacing.y;
        let height = (self.items().len() as f32 * row_height).min(list_height(ui));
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
                let index = self.filter.index(index);
                let row = &self.items()[index];
                if session_row(ui, row, state) {
                    action = Some(Action::Open(text(&row["id"]).into()));
                }
            }
        });
        action
    }
}

fn list_height(ui: &Ui) -> f32 {
    (ui.ctx().content_rect().height() - 238.).clamp(60., 470.)
}

impl App {
    pub(super) fn archive_panel(&mut self, ctx: &Context) {
        if !self.archive.open || self.removal_dialog(ctx) {
            return;
        }
        let mut action = None;
        let close = ripple::dialog(ctx, "inbox", "会话管理", 510., |ui| {
            ui.horizontal(|ui| {
                let trash = self.archive.trash.visible;
                if ui.selectable_label(!trash, "归档会话").clicked() && trash && self.archive.begin() {
                    action = Some(Action::Archived);
                }
                if ui.selectable_label(trash, "废纸篓").clicked() && !trash {
                    action = self.archive.trash.begin();
                }
            });
            ui.separator();
            let clicked = if self.archive.trash.visible {
                self.archive.trash.content(ui)
            } else {
                self.archive.content(ui, &self.chat.state)
            };
            if clicked.is_some() {
                action = clicked;
            }
        });
        if close {
            self.archive.open = false;
        }
        match action {
            Some(request @ (Action::Archived | Action::Trash(_))) => {
                self.dispatch(request);
            }
            Some(action) => {
                self.navigate(action);
            }
            None => {}
        }
    }
}
