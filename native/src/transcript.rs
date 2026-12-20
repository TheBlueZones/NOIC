//! Keep the reading position in a variable-height transcript. Only nearby rows need egui widgets.
use super::*;

// egui keeps a pixel offset by scroll area. Switches and full reloads lose the measured
// heights above that point, so keep a small in-memory anchor instead of any message text.
#[derive(Clone, Copy)]
struct Position {
    turn: Option<u64>,
    in_turn: usize,
    row: usize,
    offset: f32,
    passage: Option<Passage>,
}

// Track the source position within a tall answer. A pixel offset alone can skip
// several screens when a sidebar or a resize changes the wrapping above it.
#[derive(Clone, Copy)]
struct Passage {
    part: usize,
    start: usize,
    top: f32,
    cursor: Option<egui::text::CCursor>,
}

fn reading_id(chat: &Conversation) -> Option<egui::Id> {
    Some(egui::Id::new(("transcript-position", chat.state["id"].as_str()?)))
}

#[derive(Default)]
pub(super) struct Layout {
    // Cumulative heights allow a jump to any message without laying out its predecessors.
    ends: Vec<f32>,
    generation: u64,
    passage: Option<(usize, Passage)>,
}

impl Layout {
    pub(super) fn sync(&mut self, ctx: &Context, chat: &Conversation) -> Option<(usize, f32)> {
        let reset = self.generation != chat.generation || self.ends.is_empty();
        if reset {
            self.generation = chat.generation;
            self.passage = None;
            self.ends.clear();
        }
        self.ends.truncate(chat.messages.len());
        for message in &chat.messages[self.ends.len()..] {
            // Estimates only affect the scroll thumb. Every visible row is measured on every pass.
            let height = match message {
                Message::User(_) => 88.,
                Message::Assistant(..) => 144.,
                Message::Tools(_) => 72.,
                Message::Note(_) => 36.,
            };
            self.ends.push(self.height() + height);
        }
        if !reset {
            return None;
        }
        let id = reading_id(chat)?;
        let saved = ctx.data(|d| d.get_temp::<Position>(id))?;
        let row = if let Some(n) = saved.turn {
            let turn = chat.turns.iter().position(|t| t.number == Some(n))?;
            (chat.turns[turn].start + saved.in_turn).min(chat.end(turn).saturating_sub(1))
        } else {
            saved.row
        };
        self.passage = saved.passage.map(|p| (row, p));
        (row < self.ends.len()).then(|| (row, (self.top(row) + saved.offset).max(0.)))
    }

    pub(super) fn remember(&self, ctx: &Context, chat: &Conversation, y: f32, away: bool) {
        let Some(id) = reading_id(chat) else { return };
        let row = self.at(y + 20.);
        if !away || row >= self.ends.len() {
            ctx.data_mut(|data| data.remove::<Position>(id));
            return;
        }
        let index = chat.turns.partition_point(|t| t.start <= row);
        let turn = index.checked_sub(1).map(|i| &chat.turns[i]);
        let saved = Position {
            turn: turn.and_then(|t| t.number),
            in_turn: turn.map_or(0, |t| row - t.start),
            row,
            offset: y - self.top(row),
            passage: self.passage_at(row),
        };
        ctx.data_mut(|data| data.insert_temp(id, saved));
    }

    fn passage_at(&self, row: usize) -> Option<Passage> {
        self.passage.filter(|(i, _)| *i == row).map(|(_, p)| p)
    }

    pub(super) fn height(&self) -> f32 {
        self.ends.last().copied().unwrap_or(0.)
    }

    fn top(&self, index: usize) -> f32 {
        if index == 0 { 0. } else { self.ends[index - 1] }
    }

    pub(super) fn at(&self, y: f32) -> usize {
        self.ends.partition_point(|bottom| *bottom <= y)
    }

    pub(super) fn jump(&self, index: usize) -> f32 {
        (self.top(index) - 8.).max(0.)
    }

    pub(super) fn begin(&self, ui: &mut Ui, viewport: egui::Rect, target: Option<usize>) -> Window {
        // Overscan above the first visible row, so scrolling upwards into an as yet unmeasured
        // paragraph reveals its end first. Retain the old top to compensate when its height changes.
        let bottom = (self.height() - viewport.height()).max(0.);
        // On restore a single tall answer may be much larger than the whole estimated history.
        // Measure the requested row before clamping an explicit offset inside that answer.
        let y = if target.is_some() {
            viewport.min.y.max(0.)
        } else {
            viewport.min.y.clamp(0., bottom)
        };
        let anchor = target.unwrap_or_else(|| self.at(y));
        let first = self.at(y - 180.).min(anchor);
        let origin = ui.next_widget_position().y;
        ui.add_space(self.top(first));
        ui.skip_ahead_auto_ids(first);
        Window {
            first,
            origin,
            anchor,
            anchor_top: self.top(anchor),
            previous: self
                .passage_at(anchor)
                .filter(|_| target.is_none() || y > self.top(anchor)),
            reading_line: y - self.top(anchor) + 40.,
            passage: None,
            reflow: 0.,
            limit: y + viewport.height() + 180.,
            tail: y >= bottom && target.is_none(),
            shift: 0.,
            suffix: first,
            delta: 0.,
        }
    }
}

pub(super) struct Window {
    pub(super) first: usize,
    origin: f32,
    anchor: usize,
    anchor_top: f32,
    previous: Option<Passage>,
    reading_line: f32,
    passage: Option<Passage>,
    reflow: f32,
    limit: f32,
    tail: bool,
    shift: f32,
    suffix: usize,
    delta: f32,
}

impl Window {
    pub(super) fn includes(&mut self, ui: &Ui, index: usize) -> bool {
        let y = ui.next_widget_position().y - self.origin;
        if index == self.anchor {
            self.shift = y - self.anchor_top;
        }
        self.tail || index <= self.anchor || y < self.limit + self.shift + self.reflow
    }

    pub(super) fn paragraph(
        &mut self,
        row: usize,
        part: usize,
        start: usize,
        y: f32,
        lines: Option<&egui::Galley>,
    ) {
        if self.tail || row != self.anchor {
            return;
        }
        let top = y - self.origin - self.anchor_top - self.shift;
        // Wrapped lines can move by several screens even in a single paragraph. Keep only a
        // character index from the actual selectable text, never the rendered text or its galley.
        let position = |cursor: Option<egui::text::CCursor>| {
            top + cursor.zip(lines).map_or(0., |(c, g)| g.pos_from_cursor(c).top())
        };
        let previous = self.previous.filter(|p| (p.part, p.start) == (part, start));
        if let Some(old) = previous {
            self.reflow = position(old.cursor) - old.top;
        }
        let line = self.reading_line + self.reflow;
        let cursor = lines
            .filter(|g| g.rows.len() > 1 && (top..top + g.size().y).contains(&line))
            .map(|g| {
                previous
                    .filter(|p| (p.top - self.reading_line).abs() < 24.)
                    .and_then(|p| p.cursor)
                    .unwrap_or_else(|| g.cursor_from_pos(vec2(g.size().x * 0.5, line - top)))
            });
        let top = position(cursor);
        if self.passage.is_none_or(|p| (line - top).abs() < (line - p.top).abs()) {
            self.passage = Some(Passage {
                part,
                start,
                top,
                cursor,
            });
        }
    }

    pub(super) fn measure(&mut self, ui: &Ui, layout: &mut Layout, index: usize) {
        let end = ui.next_widget_position().y - self.origin;
        self.suffix = index + 1;
        self.delta = end - layout.ends[index];
        layout.ends[index] = end;
    }

    pub(super) fn finish(&self, ui: &mut Ui, layout: &mut Layout, revealing: bool) {
        // Shift the untouched suffix once, even if many newly visible rows were measured.
        if self.delta != 0. {
            for next in &mut layout.ends[self.suffix..] {
                *next += self.delta;
            }
        }
        let gap = layout.height() - (ui.next_widget_position().y - self.origin);
        if gap > 0. {
            ui.add_space(gap);
        }
        layout.passage = self.passage.map(|p| (self.anchor, p));
        let correction = self.shift + self.reflow;
        if correction.abs() > 0.1 && !self.tail && !revealing {
            ui.scroll_with_delta(vec2(0., -correction));
            ui.ctx().request_discard("measured messages before reading position");
        }
    }
}
