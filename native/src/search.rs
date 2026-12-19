//! A literal index over the current transcript. Keep one count per matching section, even when
//! a pasted document contains the same word thousands of times.
use super::*;
use crate::highlight::Spot;
use regex::{Regex, RegexBuilder};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Field {
    Body,
    Quote(usize),
    Comment(usize),
    Part(usize),
}

fn sections(message: &Message, mut visit: impl FnMut(Field, &str)) {
    match message {
        Message::User(user) => {
            for (i, part) in user.annotations.iter().enumerate() {
                visit(Field::Quote(i), &part.text);
                if let Some(note) = &part.annotation {
                    visit(Field::Comment(i), note);
                }
            }
            visit(Field::Body, clean_prompt(&user.text));
        }
        Message::Assistant(raw, parts) if parts.is_empty() => visit(Field::Body, raw),
        Message::Assistant(_, parts) => {
            for (i, part) in parts.iter().enumerate() {
                let value = match part {
                    Part::Markdown(text) | Part::Code { source: text, .. } => text,
                    Part::Drawing(drawing) => &drawing.source,
                };
                visit(Field::Part(i), value);
            }
        }
        Message::Note(note) => visit(Field::Body, note),
        Message::Tools(_) => {}
    }
}

struct Group {
    row: usize,
    field: Field,
    end: usize,
}

struct Hit {
    row: usize,
    field: Field,
    start: usize,
    end: usize,
    preview: String,
}

#[derive(Default)]
pub(super) struct Search {
    term: String,
    re: Option<Regex>,
    stamp: Option<(u64, u64)>,
    fixed: usize,
    groups: Vec<Group>,
    selected: Option<Hit>,
    cursor: usize,
}

pub(super) fn snippet(line: &str, matcher: Option<&Regex>) -> String {
    use pulldown_cmark::{Event, Parser};
    if line.is_empty() {
        return String::new();
    }
    let mut plain = String::new();
    for event in Parser::new(line) {
        if let Event::Text(value) | Event::Code(value) = event {
            plain.push_str(&value);
        }
    }
    // An exact search for a URL, code delimiter or markup must still have a visible match.
    if matcher.is_some_and(|pattern| pattern.is_match(&plain)) {
        plain
    } else {
        line.into()
    }
}

fn excerpt(text: &str, range: std::ops::Range<usize>) -> String {
    let before = &text[..range.start];
    let start = before.char_indices().rev().nth(23).map_or(0, |(i, _)| i);
    let end = text[range.end..]
        .char_indices()
        .nth(38)
        .map_or(text.len(), |(i, _)| i + range.end);
    let left = if start > 0 { "…" } else { "" };
    let right = if end < text.len() { "…" } else { "" };
    format!("{left}{}{right}", text[start..end].replace(['\n', '\r', '\t'], " "))
}

impl Search {
    pub(super) fn count(&self) -> usize {
        self.groups.last().map_or(0, |g| g.end)
    }

    pub(super) fn current(&self) -> usize {
        self.selected.as_ref().map_or(0, |_| self.cursor + 1)
    }

    pub(super) fn row(&self) -> Option<usize> {
        self.selected.as_ref().map(|s| s.row)
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn spot(&self, row: usize, field: Field, reveal: bool) -> Option<Spot<'_>> {
        let selected = self.selected.as_ref()?;
        (selected.row == row && selected.field == field).then_some(Spot {
            pattern: self.re.as_ref()?,
            start: selected.start,
            end: selected.end,
            reveal,
        })
    }

    pub(super) fn preview(&self, ui: &mut Ui, chat: &Conversation) {
        if let Some(hit) = &self.selected {
            let turn = chat.turns.partition_point(|t| t.start <= hit.row);
            let side = match &chat.messages[hit.row] {
                Message::User(_) => "提问",
                Message::Note(_) => "记录",
                _ => "回复",
            };
            let prefix = if turn == 0 {
                side.to_owned()
            } else {
                format!("第 {turn} 轮 · {side}")
            };
            let line = RichText::new(format!("{prefix}　{}", hit.preview)).size(12.5).weak();
            ui.add(egui::Label::new(line).truncate()).on_hover_text(&hit.preview);
        }
    }

    // Return true when a new search first gets a result. Later streamed text can add results but
    // cannot move someone away from the text they are reading.
    pub(super) fn sync(&mut self, chat: &Conversation, term: &str) -> bool {
        let term = term.trim();
        let stamp = (chat.generation, chat.revision);
        if self.term == term && self.stamp == Some(stamp) {
            return false;
        }
        if self.term != term || self.stamp.is_some_and(|(v, _)| v != chat.generation) {
            self.clear();
            self.term = term.to_owned();
            self.re = (!term.is_empty())
                .then(|| {
                    RegexBuilder::new(&regex::escape(term))
                        .case_insensitive(true)
                        .build()
                        .ok()
                })
                .flatten();
        }
        self.stamp = Some(stamp);
        let Some(pattern) = &self.re else { return false };
        let reselect = self.selected.as_ref().is_none_or(|s| s.row >= self.fixed);
        while self.groups.last().is_some_and(|g| g.row >= self.fixed) {
            self.groups.pop();
        }
        let mut end = self.count();
        for (row, message) in chat.messages.iter().enumerate().skip(self.fixed) {
            sections(message, |field, text| {
                let hits = pattern.find_iter(text).count();
                if hits > 0 {
                    end += hits;
                    self.groups.push(Group { row, field, end });
                }
            });
        }
        self.fixed = chat.settled_len();
        let first = self.selected.is_none() && end > 0;
        if self.cursor >= end || reselect {
            self.choose(chat, self.cursor.min(end.saturating_sub(1)));
        }
        first
    }

    pub(super) fn step(&mut self, chat: &Conversation, backwards: bool) {
        let count = self.count();
        if count > 0 {
            let delta = if backwards { count - 1 } else { 1 };
            self.choose(chat, (self.cursor + delta) % count);
        }
    }

    fn choose(&mut self, chat: &Conversation, cursor: usize) {
        self.cursor = cursor;
        self.selected = None;
        let i = self.groups.partition_point(|g| g.end <= cursor);
        let Some(group) = self.groups.get(i) else { return };
        let within = cursor - if i == 0 { 0 } else { self.groups[i - 1].end };
        let pattern = self.re.as_ref().unwrap();
        sections(&chat.messages[group.row], |field, text| {
            if field == group.field
                && let Some(m) = pattern.find_iter(text).nth(within)
            {
                let preview = excerpt(text, m.range());
                let markdown = match (&chat.messages[group.row], field) {
                    (Message::Assistant(_, parts), Field::Part(i)) => {
                        matches!(parts.get(i), Some(Part::Markdown(_)))
                    }
                    (Message::Assistant(..), Field::Body) => true,
                    _ => false,
                };
                self.selected = Some(Hit {
                    row: group.row,
                    field,
                    start: m.start(),
                    end: m.end(),
                    preview: if markdown {
                        snippet(&preview, Some(pattern))
                    } else {
                        preview
                    },
                });
            }
        });
    }
}

#[derive(Default)]
pub(super) struct Mark<'a> {
    search: Option<&'a Search>,
    row: usize,
    pub reveal: bool,
    pub location: Option<egui::Rect>,
}

impl<'a> Mark<'a> {
    pub fn new(search: &'a Search, row: usize, reveal: bool) -> Self {
        Self {
            search: Some(search),
            row,
            reveal,
            location: None,
        }
    }

    pub fn spot(&self, field: Field) -> Option<Spot<'a>> {
        self.search?.spot(self.row, field, self.reveal)
    }

    pub fn label(&mut self, ui: &mut Ui, field: Field, text: impl Into<egui::WidgetText>) {
        if let Some(spot) = self.spot(field) {
            self.location = spot.label(ui, text, egui::TextWrapMode::Wrap);
        } else {
            ui.add(egui::Label::new(text).wrap());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_matches_are_grouped_and_ignore_hidden_instructions_and_tool_output() {
        let mut chat = Conversation::default();
        let mut search = Search::default();
        let message = format!("{}\n\n{RESTATE}", "test ".repeat(5000));
        chat.apply(&json!({"type":"user","text":message}));
        chat.apply(&json!({"type":"tool","name":"bash","done":true,"ok":true,"output":"test"}));
        chat.apply(&json!({"type":"assistant","text":"last TEST"}));
        assert!(search.sync(&chat, "test"));
        assert_eq!((search.groups.len(), search.count()), (2, 5001));
        search.step(&chat, true);
        assert_eq!(search.row(), Some(2));
        assert_eq!(search.current(), 5001);
        assert!(!search.sync(&chat, "test"));
        chat.apply(&json!({"type":"text","delta":"a test"}));
        assert!(!search.sync(&chat, "test"));
        assert_eq!((search.current(), search.count()), (5001, 5002));
        assert!(!search.sync(&chat, RESTATE));
        assert!(search.row().is_none());
    }

    #[test]
    fn same_length_snapshot_rebuilds_matches_and_targets_the_correct_region() {
        let mut chat = Conversation::default();
        let mut search = Search::default();
        let initial = "First answer";
        let updated = "First\n\n```py\nanswer()\n```\n\nLast answer";
        chat.restore(&json!({"history":[{"type":"assistant","text":initial}]}));
        assert!(search.sync(&chat, "answer"));
        assert_eq!(search.count(), 1);
        chat.restore(&json!({"history":[{"type":"assistant","text":updated}]}));
        assert!(search.sync(&chat, "answer"));
        assert_eq!(search.count(), 2);
        assert!(search.spot(0, Field::Part(1), true).is_some());
        search.step(&chat, false);
        let spot = search.spot(0, Field::Part(2), true).unwrap();
        assert_eq!(spot.end - spot.start, "answer".len());
        assert!(search.spot(0, Field::Part(1), false).is_none());
    }
}
