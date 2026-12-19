use crate::{highlight::Spot, ripple};
use eframe::egui::{self, Context, Event, Id, ImeEvent, Key, Modifiers, TextEdit, Ui};
use regex::{Regex, RegexBuilder};
use std::ops::Range;

const STEP: usize = 128;

#[derive(Default)]
pub(super) struct Find {
    open: bool,
    readonly: bool,
    focus: bool,
    composing: bool,
    query: String,
    pattern: Option<Regex>,
    anchors: Vec<usize>,
    count: usize,
    position: usize,
    range: Range<usize>,
    reveal: bool,
    changed: bool,
}

fn select(ctx: &Context, id: Id, range: Range<usize>) {
    use egui::text::{CCursor, CCursorRange};
    if let Some(mut state) = TextEdit::load_state(ctx, id) {
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(range.start),
            CCursor::new(range.end),
        )));
        state.store(ctx, id);
    }
}

impl Find {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn readonly() -> Self {
        Self {
            readonly: true,
            ..Default::default()
        }
    }

    pub(super) fn dismiss(&mut self, ctx: &Context, id: Id) {
        self.open = false;
        self.composing = false;
        ctx.memory_mut(|m| m.surrender_focus(id.with("find")));
    }

    pub(super) fn begin(&mut self, ctx: &Context, id: Id, body: &str) {
        if !self.readonly
            && ctx.memory(|m| m.has_focus(id))
            && let Some(cursor) = TextEdit::load_state(ctx, id).and_then(|s| s.cursor.char_range())
        {
            let selection = cursor.as_sorted_char_range();
            if (1..=256).contains(&selection.len()) {
                let part: String = body.chars().skip(selection.start).take(selection.len()).collect();
                if !part.contains(['\n', '\r']) {
                    self.query = part;
                }
            }
        }
        self.open = true;
        self.focus = true;
        self.reveal = true;
        self.changed = true;
    }

    pub(super) fn invalidate(&mut self) {
        self.changed = true;
    }

    fn sync(&mut self, body: &str) {
        self.changed = false;
        self.pattern = if self.query.is_empty() {
            None
        } else {
            RegexBuilder::new(&regex::escape(&self.query))
                .case_insensitive(true)
                .build()
                .ok()
        };
        self.count = 0;
        self.anchors.clear();
        if let Some(re) = &self.pattern {
            // A short search can match every character in a 2 MB file. Index blocks of matches.
            for hit in re.find_iter(body) {
                if self.count.is_multiple_of(STEP) {
                    self.anchors.push(hit.start());
                }
                self.count += 1;
            }
        }
        self.position = self.position.min(self.count.saturating_sub(1));
        self.locate(body);
    }

    fn locate(&mut self, body: &str) {
        self.range = 0..0;
        if let Some(pattern) = &self.pattern
            && let Some(&offset) = self.anchors.get(self.position / STEP)
            && let Some(hit) = pattern.find_iter(&body[offset..]).nth(self.position % STEP)
        {
            self.range = (hit.start() + offset)..(hit.end() + offset);
        }
    }

    fn move_by(&mut self, body: &str, backward: bool) {
        if self.count > 0 {
            self.position = if backward {
                (self.position + self.count - 1) % self.count
            } else {
                (self.position + 1) % self.count
            };
            self.locate(body);
            self.reveal = true;
        }
    }

    fn close(&mut self, ctx: &Context, id: Id, body: &str) {
        if self.readonly {
            self.dismiss(ctx, id);
            return;
        }
        if !self.changed && !self.range.is_empty() && !ctx.memory(|m| m.has_focus(id)) {
            let start = body[..self.range.start].chars().count();
            let len = body[self.range.clone()].chars().count();
            select(ctx, id, start..start + len);
        }
        self.open = false;
        self.composing = false;
        ctx.memory_mut(|m| m.request_focus(id));
    }

    pub(super) fn keys(&mut self, ctx: &Context, id: Id, body: &str) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.begin(ctx, id, body);
        }
        if !self.open {
            return;
        }
        let focused = ctx.memory(|m| m.has_focus(id.with("find")));
        self.composing &= focused;
        let mut blocked = self.composing;
        if focused {
            ctx.input(|input| {
                for event in &input.events {
                    if let Event::Ime(ime) = event {
                        self.composing = matches!(ime, ImeEvent::Preedit(s) if !s.is_empty());
                        blocked |= self.composing || matches!(ime, ImeEvent::Commit(_));
                    }
                }
            });
        }
        let (escape, prev, next) = ctx.input_mut(|i| {
            let prev = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::G)
                || (focused && i.consume_key(Modifiers::SHIFT, Key::Enter));
            let next = i.consume_key(Modifiers::COMMAND, Key::G)
                || (focused && i.consume_key(Modifiers::NONE, Key::Enter));
            (i.consume_key(Modifiers::NONE, Key::Escape), prev, next)
        });
        if blocked {
            return;
        }
        if self.changed {
            self.sync(body);
        }
        if escape {
            self.close(ctx, id, body);
        } else if next || prev {
            self.move_by(body, prev);
        }
    }

    pub(super) fn bar(&mut self, ui: &mut Ui, id: Id, body: &str) {
        if !self.open {
            return;
        }
        ui.horizontal(|ui| {
            let query = id.with("find");
            let response = ui.add(
                TextEdit::singleline(&mut self.query)
                    .id(query)
                    .char_limit(256)
                    .hint_text(if self.readonly {
                        "查找此页"
                    } else {
                        "查找当前文件"
                    })
                    .desired_width((ui.available_width() - 223.).max(95.)),
            );
            if std::mem::take(&mut self.focus) {
                response.request_focus();
                select(ui.ctx(), query, 0..self.query.chars().count());
            }
            if response.changed() {
                self.position = 0;
                self.changed = true;
                self.reveal = true;
            }
            if self.changed {
                self.sync(body);
            }
            let number = if self.count == 0 { 0 } else { self.position + 1 };
            ui.small(format!("{number} / {}", self.count));
            let prev = ripple::tool(ui, "up", "上一个  Shift+Enter");
            if ripple::tool(ui, "down", "下一个  Enter") || prev {
                self.move_by(body, prev);
                response.request_focus();
                ui.ctx().request_repaint();
            }
            if ripple::tool(ui, "close", "结束查找  Esc") {
                self.close(ui.ctx(), id, body);
            }
        });
    }

    pub(super) fn spot(&mut self) -> Option<Spot<'_>> {
        (self.open && !self.range.is_empty()).then_some(Spot {
            pattern: self.pattern.as_ref()?,
            start: self.range.start,
            end: self.range.end,
            reveal: std::mem::take(&mut self.reveal),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_search_steps_in_both_directions_and_reindexes_after_edits() {
        let body = format!("{}\n结果.*a", "🙂结果.*A ".repeat(1300));
        let mut find = Find {
            query: "结果.*A".into(),
            ..Default::default()
        };
        find.sync(&body);
        assert_eq!(find.count, 1301);
        assert_eq!(find.anchors.len(), 11);
        find.move_by(&body, true);
        assert_eq!(&body[find.range.clone()], "结果.*a");
        find.move_by(&body, false);
        assert_eq!(&body[find.range.clone()], "结果.*A");
        find.sync("结果abcA");
        assert_eq!(find.count, 0);
        assert!(find.range.is_empty());
    }
}
