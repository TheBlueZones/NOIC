mod blocks;
mod coloring;
pub use coloring::Coloring;

use crate::ripple::{Palette, rgb};
use eframe::egui::{self, Color32, FontId, TextFormat, Ui, text::LayoutJob};
use std::sync::LazyLock;
use syntect::{easy::HighlightLines, highlighting::ThemeSet, parsing::SyntaxSet};

fn append(job: &mut LayoutJob, text: &str, color: Color32, background: Color32) {
    job.append(
        text,
        0.,
        TextFormat {
            font_id: FontId::monospace(13.),
            color,
            background,
            line_height: Some(21.),
            ..Default::default()
        },
    );
}

fn highlight(src: &str, language: &str, dark: bool) -> LayoutJob {
    let mut job = LayoutJob::default();
    let p = Palette::new(dark);
    let clear = Color32::TRANSPARENT;
    if src.len() > 128 * 1024 || src.lines().any(|line| line.len() > 4096) {
        append(&mut job, src, p.ink, clear);
        return job;
    }
    if matches!(language, "diff" | "patch") {
        for line in src.split_inclusive('\n') {
            let (ink, bg) = match line.as_bytes()[0] {
                b'+' if dark => (rgb(0x8bc7a3), rgb(0x10291a)),
                b'-' if dark => (rgb(0xf87171), rgb(0x33181c)),
                b'+' => (rgb(0x26734d), rgb(0xe6f6ea)),
                b'-' => (rgb(0xb03243), rgb(0xfdeaea)),
                b'@' => (p.accent, p.tint),
                _ => (p.muted, clear),
            };
            append(&mut job, line, ink, bg);
        }
        return job;
    }
    if language.eq_ignore_ascii_case("mermaid") || language == "mmd" {
        for piece in src.split_inclusive([' ', '\n', '|', ']', '}', ')']) {
            let color = match piece.trim() {
                "flowchart" | "graph" | "sequenceDiagram" | "LR" | "TD" | "TB" => {
                    if dark {
                        rgb(0xe5a0cb)
                    } else {
                        rgb(0xa33b75)
                    }
                }
                s if s.contains("--") || s.contains('|') => p.accent,
                _ => p.ink,
            };
            append(&mut job, piece, color, clear);
        }
        return job;
    }
    static SYNTAX: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
    static THEMES: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);
    let Some(syntax) = SYNTAX.find_syntax_by_token(language) else {
        append(&mut job, src, p.ink, clear);
        return job;
    };
    let theme = &THEMES.themes[if dark { "base16-ocean.dark" } else { "InspiredGitHub" }];
    let mut h = HighlightLines::new(syntax, theme);
    for line in src.split_inclusive('\n') {
        match h.highlight_line(line, &SYNTAX) {
            Ok(spans) => {
                for (style, text) in spans {
                    let color = style.foreground;
                    let color = if theme.settings.foreground == Some(color) {
                        p.ink
                    } else {
                        Color32::from_rgb(color.r, color.g, color.b)
                    };
                    append(&mut job, text, color, clear);
                }
            }
            Err(_) => append(&mut job, line, p.ink, clear),
        }
    }
    job
}

#[derive(Default)]
struct Highlighter;
impl egui::util::cache::ComputerMut<(&str, &str, bool), LayoutJob> for Highlighter {
    fn compute(&mut self, (src, lang, dark): (&str, &str, bool)) -> LayoutJob {
        highlight(src, lang, dark)
    }
}

fn job(ui: &Ui, text: &str, lang: &str) -> LayoutJob {
    let dark = ui.visuals().dark_mode;
    ui.ctx().memory_mut(|m| {
        m.caches
            .cache::<egui::util::cache::FrameCache<LayoutJob, Highlighter>>()
            .get((text, lang, dark))
    })
}

pub fn read(ui: &mut Ui, text: &str, lang: &str, wrap: bool) {
    read_marked(ui, text, lang, wrap, None);
}

pub fn read_marked(ui: &mut Ui, text: &str, lang: &str, wrap: bool, spot: Option<crate::highlight::Spot<'_>>) {
    let scroll = if wrap {
        egui::ScrollArea::vertical()
    } else {
        egui::ScrollArea::both()
    };
    scroll
        .animated(false)
        .max_height(390.)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let code = job(ui, text.strip_suffix('\n').unwrap_or(text), lang);
            let mode = if wrap {
                egui::TextWrapMode::Wrap
            } else {
                egui::TextWrapMode::Extend
            };
            if let Some(spot) = spot {
                if let Some(rect) = spot.label(ui, code, mode)
                    && spot.reveal
                {
                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                }
            } else {
                ui.add(egui::Label::new(code).selectable(true).wrap_mode(mode));
            }
        });
}

pub fn numbers(ui: &mut Ui, start: usize, end: usize, total: usize) {
    use std::fmt::Write;
    let width = total.max(100).ilog10() as usize + 1;
    let mut value = String::with_capacity((end - start) * (width + 1));
    for i in start..end {
        if i != start {
            value.push('\n');
        }
        let _ = write!(value, "{:>width$}", i + 1);
    }
    let mut lines = LayoutJob::default();
    append(&mut lines, &value, ui.visuals().weak_text_color(), Color32::TRANSPARENT);
    ui.add(egui::Label::new(lines).selectable(false).extend());
    ui.add_space(9.);
}

pub fn line_height(ui: &Ui) -> f32 {
    let scale = ui.ctx().pixels_per_point();
    (21. * scale).round() / scale
}

impl Coloring {
    pub fn reveal(&mut self, line: usize) {
        self.reveal = Some(line.saturating_sub(1));
    }

    pub fn edit(
        &mut self,
        ui: &mut Ui,
        text: &mut String,
        lang: &str,
        id: egui::Id,
        spot: Option<crate::highlight::Spot<'_>>,
    ) -> bool {
        let mut scroll = egui::ScrollArea::both().id_salt(id);
        if let Some(row) = self.reveal.take() {
            // A link sets a caret rather than selecting the range, so typing cannot erase
            // a multi-line citation. TextEdit stores character indices, not byte offsets.
            let mut cursor = egui::text_edit::TextEditState::default();
            let mut at = 0;
            let mut before = 0;
            for line in text.split_inclusive('\n').take(row) {
                at += line.chars().count();
                before += 1;
            }
            cursor
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
            cursor.store(ui.ctx(), id);
            let y = before as f32 * line_height(ui) - ui.available_height() / 3.;
            scroll = scroll.scroll_offset(egui::vec2(0., y.max(0.)));
        }
        // Keep one visual row per line. A large file must not allocate a second galley of millions of numbers.
        let mut layouter = |ui: &Ui, buffer: &dyn egui::TextBuffer, _width: f32| {
            let mut job = self.layout(ui, buffer.as_str(), lang);
            job.wrap.max_width = f32::INFINITY;
            self.blocks.layout(ui, job)
        };
        let mut changed = false;
        scroll
            .min_scrolled_height(35.)
            .auto_shrink([false, false])
            .animated(false)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    if text.len() <= 128 * 1024 {
                        let count = text.split('\n').count();
                        if count <= 4096 {
                            numbers(ui, 0, count, count);
                        }
                    }
                    let rows = (ui.available_height() / 21.).clamp(2., 100.).floor() as usize;
                    let output = egui::TextEdit::multiline(text)
                        .code_editor()
                        .frame(false)
                        .margin(0)
                        .id(id)
                        .layouter(&mut layouter)
                        .desired_rows(rows)
                        .desired_width(f32::INFINITY)
                        .show(ui);
                    changed = output.response.changed();
                    if !changed
                        && let Some(spot) = spot
                        && let Some(rect) = spot.paint(ui, &output.galley, output.galley_pos)
                        && spot.reveal
                    {
                        ui.scroll_to_rect(rect, Some(egui::Align::Center));
                    }
                });
            });
        changed
    }
}

pub fn changes(original: &str, current: &str) -> String {
    use similar::{ChangeTag, TextDiff};
    if original == current {
        return String::new();
    }
    if original.len() + current.len() > 262144 {
        return "内容较长，请通过「查看原文」对照".into();
    }
    let mut result = String::new();
    let diff = TextDiff::configure()
        .timeout(std::time::Duration::from_millis(40))
        .diff_lines(original, current);
    for change in diff.iter_all_changes() {
        result.push_str(match change.tag() {
            ChangeTag::Equal => continue,
            ChangeTag::Delete => "- ",
            ChangeTag::Insert => "+ ",
        });
        result.push_str(change.value());
        if change.missing_newline() {
            result.push('\n');
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_java_and_diff_without_changing_copied_text() {
        for dark in [false, true] {
            let source = "public void review(Refund refund) { // 审核\n  return;\n}\n";
            let job = highlight(source, "java", dark);
            assert_eq!(job.text, source);
            assert!(
                job.sections
                    .iter()
                    .any(|s| s.format.color != job.sections[0].format.color)
            );
            let diff = highlight("-before\n+after\n", "diff", dark);
            assert_eq!(diff.text, "-before\n+after\n");
            assert_ne!(diff.sections[0].format.background, diff.sections[1].format.background);
        }
        assert_eq!(changes("one\ntwo\n", "one\nthree\n"), "- two\n+ three\n");
    }

    #[test]
    fn code_editor_does_not_wrap_lines_out_of_sync_with_line_numbers() {
        let ctx = egui::Context::default();
        let mut source = format!("let long_line = \"{}\";\nlet second = 2;\n", "x".repeat(160));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(260., 220.));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    Coloring::default().edit(ui, &mut source, "rust", egui::Id::new("gutter-align"), None);
                });
            },
        );
        let code_galley = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().contains("long_line") => Some(&t.galley),
                _ => None,
            })
            .next()
            .expect("editor galley");
        assert_eq!(code_galley.rows.len(), source.split('\n').count());
    }
}
