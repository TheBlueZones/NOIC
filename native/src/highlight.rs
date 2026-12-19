//! Draw only the selected find result. Reuse the actual label galley so highlighting never
//! changes where the original text wraps or what is selected, copied or quoted.
use eframe::egui::{self, Rect, Ui, WidgetText};
use regex::Regex;
use std::ops::Range;

#[derive(Clone, Copy)]
pub struct Spot<'a> {
    pub pattern: &'a Regex,
    pub start: usize,
    pub end: usize,
    pub reveal: bool,
}

impl Spot<'_> {
    pub fn paint(&self, ui: &Ui, galley: &egui::Galley, origin: egui::Pos2) -> Option<Rect> {
        let text = galley.text();
        let lo = text.get(..self.start)?.chars().count();
        let hi = lo + text.get(self.start..self.end)?.chars().count();
        let mut index = 0;
        let mut first = None;
        let ink = crate::ripple::palette(ui).accent;
        for row in &galley.rows {
            let from = lo.saturating_sub(index);
            let to = hi.saturating_sub(index).min(row.char_count_excluding_newline());
            if from < to {
                let rect = Rect::from_x_y_ranges(row.x_offset(from)..=row.x_offset(to), row.min_y()..=row.max_y())
                    .translate(origin.to_vec2());
                ui.painter().rect_filled(rect.expand(1.), 2, ink.gamma_multiply(0.25));
                ui.painter()
                    .hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1_f32, ink));
                first.get_or_insert(rect);
            }
            index += row.char_count_including_newline();
            if index >= hi {
                break;
            }
        }
        first
    }

    pub fn label(&self, ui: &mut Ui, text: impl Into<WidgetText>, wrap: egui::TextWrapMode) -> Option<Rect> {
        let galley = text
            .into()
            .into_galley(ui, Some(wrap), ui.available_width(), egui::TextStyle::Body);
        let response = ui.add(egui::Label::new(galley.clone()).selectable(true));
        self.paint(ui, &galley, response.rect.min)
    }
}

// Markdown markers disappear during rendering. Locate the same occurrence in the rendered
// paragraph, or in the right label when a table or block quote spans several labels.
#[derive(Default)]
pub struct Block<'a> {
    spot: Option<Spot<'a>>,
    skip: usize,
    pub rect: Option<Rect>,
}

impl<'a> Block<'a> {
    pub fn new(spot: Option<Spot<'a>>, text: &str, span: &Range<usize>) -> Self {
        let spot = spot.filter(|s| span.contains(&s.start));
        let skip = spot.map_or(0, |s| s.pattern.find_iter(&text[span.start..s.start]).count());
        Self { spot, skip, rect: None }
    }

    pub fn label(
        &mut self,
        ui: &mut Ui,
        text: egui::text::LayoutJob,
        wrap: egui::TextWrapMode,
    ) -> (std::sync::Arc<egui::Galley>, egui::Response) {
        let galley =
            WidgetText::from(text).into_galley(ui, Some(wrap), ui.available_width(), egui::TextStyle::Body);
        let response = ui.add(egui::Label::new(galley.clone()).selectable(true));
        if let Some(spot) = self.spot
            && self.rect.is_none()
        {
            for hit in spot.pattern.find_iter(galley.text()) {
                if self.skip == 0 {
                    let precise = Spot {
                        start: hit.start(),
                        end: hit.end(),
                        ..spot
                    };
                    self.rect = precise.paint(ui, &galley, response.rect.min);
                    break;
                }
                self.skip -= 1;
            }
        }
        (galley, response)
    }

    pub fn target(&self, bounds: Rect) -> Option<Rect> {
        self.spot.map(|_| self.rect.unwrap_or(bounds))
    }
}
