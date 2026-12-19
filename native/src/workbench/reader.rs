//! An immutable text view shared by project previews and patches. Large files only draw
//! the visible rows. Search, hunk navigation and copy still refer to the complete response.
use super::{Page, find::Find, ripple, rows, text};
use crate::snippet::Coloring;
use eframe::egui::{self, Id, ScrollArea, Ui};
use serde_json::Value;
use std::path::Path;

pub(super) struct Reader {
    id: Id,
    body: String,
    language: String,
    starts: Vec<usize>,
    hunks: Vec<usize>,
    position: usize,
    jump: Option<usize>,
    linked: Option<super::links::Lines>,
    width: f32,
    find: Find,
    colors: Coloring,
    fresh: bool,
}

impl Reader {
    pub fn load(page: &Page, data: &mut Value) -> Option<Self> {
        let (body, language) = match page {
            Page::Preview(path) | Page::Extracted(path) => {
                if data["rows"].is_array() {
                    let table = rows(&data["rows"])
                        .iter()
                        .map(|row| rows(row).iter().map(text).collect::<Vec<_>>().join("  |  "))
                        .collect::<Vec<_>>()
                        .join("\n");
                    (table, "")
                } else {
                    let Value::String(source) = data.get_mut("text")?.take() else {
                        return None;
                    };
                    (
                        source,
                        Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or(""),
                    )
                }
            }
            Page::Folder(_) | Page::Document(_) | Page::Revision(_) | Page::Git => return None,
            _ => {
                let Value::String(patch) = data.get_mut("patch")?.take() else {
                    return None;
                };
                if patch.is_empty() {
                    return None;
                }
                (patch, "diff")
            }
        };
        Some(Self::new("project-preview", body, language))
    }

    pub fn new(key: &str, body: String, language: &str) -> Self {
        let mut starts = Vec::new();
        let mut hunks = Vec::new();
        let mut pos = 0;
        for line in body.split_inclusive('\n') {
            if matches!(language, "diff" | "patch") && line.starts_with("@@ ") {
                hunks.push(starts.len());
            }
            starts.push(pos);
            pos += line.len();
        }
        Self {
            id: Id::new(key),
            body,
            language: language.into(),
            starts,
            hunks,
            position: 0,
            jump: None,
            linked: None,
            width: 0.,
            find: Find::readonly(),
            colors: Coloring::default(),
            fresh: true,
        }
    }

    pub fn locate(&mut self, lines: super::links::Lines) {
        self.jump = Some(lines.start.saturating_sub(1).min(self.starts.len().saturating_sub(1)));
        self.linked = Some(lines);
    }

    pub fn searching(&self) -> bool {
        self.find.is_open()
    }

    pub fn keys(&mut self, ctx: &egui::Context) {
        self.find.keys(ctx, self.id, &self.body);
    }

    pub fn tools(&mut self, ui: &mut Ui) {
        if ripple::tool(ui, "search", "查找此页") {
            self.find.begin(ui.ctx(), self.id, &self.body);
        }
        if ripple::tool(ui, "copy", "复制此页全文") {
            ui.ctx().copy_text(self.body.clone());
        }
        if let Some(lines) = self.linked {
            let label = lines.label();
            if lines.end > self.starts.len() {
                ui.weak(format!("{label} 超出范围"));
            } else if ui.button(label).on_hover_text("回到链接位置").clicked() {
                self.locate(lines);
                self.find.dismiss(ui.ctx(), self.id);
            }
        }
        let n = self.hunks.len();
        if n > 1 {
            let back = ui.button("上一处").clicked();
            if ui.button("下一处").clicked() || back {
                self.position = (self.position + if back { n - 1 } else { 1 }) % n;
                self.jump = Some(self.hunks[self.position]);
                self.find.dismiss(ui.ctx(), self.id);
            }
            ui.weak(format!("差异 {} / {n}", self.position + 1));
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let first = std::mem::take(&mut self.fresh);
        if first {
            ui.ctx()
                .data_mut(|d| d.remove::<egui::text_edit::TextEditState>(self.id.with("find")));
        }
        self.find.bar(ui, self.id, &self.body);
        if self.body.is_empty() {
            ui.weak("空文件");
            return;
        }
        let p = ripple::palette(ui);
        egui::Frame::new()
            .fill(p.code)
            .stroke(egui::Stroke::new(1_f32, p.border))
            .corner_radius(10)
            .inner_margin(9)
            .show(ui, |ui| self.source(ui, first));
    }

    fn source(&mut self, ui: &mut Ui, first: bool) {
        let height = crate::snippet::line_height(ui);
        let area = ui.available_size();
        let mut scroll = ScrollArea::both()
            .id_salt(self.id)
            .min_scrolled_height(28.)
            .auto_shrink([false, false])
            .animated(false);
        let mut target = self.jump.take();
        let hit = self.find.spot();
        if let Some(spot) = hit.filter(|s| s.reveal) {
            let line = self.starts.partition_point(|b| *b <= spot.start).saturating_sub(1);
            self.position = self.hunks.partition_point(|h| *h <= line).saturating_sub(1);
            target = Some(line);
        }
        if first || target.is_some() {
            let y = (target.unwrap_or_default() as f32 * height - area.y / 3.).max(0.);
            scroll = scroll.scroll_offset(egui::vec2(0., y));
        }
        let many = self.starts.len() > 320 || self.body.len() > 128 * 1024;
        let patch = matches!(self.language.as_str(), "diff" | "patch");
        let at = |i| self.starts.get(i).copied().unwrap_or(self.body.len());
        let mut render = |ui: &mut Ui, lines: std::ops::Range<usize>| {
            let (start, end) = (at(lines.start), at(lines.end));
            let source = &self.body[start..end];
            let lang = if many && !patch {
                // Parsing only a window of code would give wrong results inside long comments and strings.
                ""
            } else {
                &self.language
            };
            let job = self
                .colors
                .layout(ui, source.strip_suffix('\n').unwrap_or(source), lang);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            self.width = self.width.max(galley.size().x);
            let response = ui
                .horizontal_top(|ui| {
                    if !patch {
                        crate::snippet::numbers(ui, lines.start, lines.end, self.starts.len());
                    }
                    ui.set_min_width(self.width);
                    ui.add(egui::Label::new(galley.clone()).selectable(true).extend())
                })
                .inner;
            if let Some(range) = self.linked {
                let from = lines.start.max(range.start.saturating_sub(1));
                let until = lines.end.min(range.end);
                if from < until {
                    let y = |line: usize| response.rect.top() + (line - lines.start) as f32 * height;
                    let stripe = egui::Rect::from_x_y_ranges(ui.clip_rect().x_range(), y(from)..=y(until));
                    ui.painter()
                        .rect_filled(stripe, 2, ripple::palette(ui).accent.gamma_multiply(0.13));
                }
            }
            if let Some(mut spot) = hit.filter(|s| start <= s.start && s.end <= end) {
                spot.start -= start;
                spot.end -= start;
                if let Some(rect) = spot.paint(ui, &galley, response.rect.min)
                    && spot.reveal
                {
                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                }
            }
        };
        if many {
            ui.spacing_mut().item_spacing.y = 0.;
            scroll.show_rows(ui, height, self.starts.len(), render);
        } else {
            scroll.show(ui, |ui| render(ui, 0..self.starts.len()));
        }
    }
}
