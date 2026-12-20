//! Selectable Markdown in a reply. Complex blocks fall back to the full CommonMark renderer.
use crate::highlight::{Block, Spot};
use crate::ripple::palette;
use eframe::egui::{self, Frame, RichText, Stroke, Ui, vec2};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::sync::Arc;

// A reply can refer to a local picture or an external site. Leave loading to an explicit
// click and keep the original source untouched for selection, quoting and search.
fn image_links(source: &str) -> std::borrow::Cow<'_, str> {
    if !source.contains("![") {
        return source.into();
    }
    let mut result = String::new();
    let mut cursor = 0;
    let mut linked = false;
    for (event, range) in Parser::new_ext(source, Options::ENABLE_TABLES).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { .. }) => linked = true,
            Event::End(TagEnd::Link) => linked = false,
            Event::Start(Tag::Image { .. }) if range.start >= cursor => {
                result.push_str(&source[cursor..range.start]);
                let raw = &source[range.clone()];
                if linked {
                    let alt = raw.strip_prefix("![").and_then(|s| s.split_once(']')).map(|(s, _)| s);
                    result.push_str(alt.filter(|alt| !alt.trim().is_empty()).unwrap_or("查看图片"));
                } else if let Some(rest) = raw.strip_prefix("![]") {
                    result.push_str("[查看图片]");
                    result.push_str(rest);
                } else {
                    result.push_str(raw.strip_prefix('!').unwrap_or(raw));
                }
                cursor = range.end;
            }
            _ => {}
        }
    }
    if cursor == 0 {
        return source.into();
    }
    result.push_str(&source[cursor..]);
    result.into()
}

// Keep each paragraph in a single selectable label. Splitting inline styles into separate widgets
// would lose the line height on wraps and break a selection across bold and code runs.
pub fn markdown(
    ui: &mut Ui,
    cache: &mut CommonMarkCache,
    source: &str,
    spot: Option<Spot<'_>>,
    mut observe: impl FnMut(usize, f32, Option<&egui::Galley>),
) -> Option<egui::Rect> {
    let mut location = None;
    let common = |ui: &mut Ui, cache: &mut CommonMarkCache, text: &str| {
        CommonMarkViewer::new()
            .explicit_image_uri_scheme(true)
            .show(ui, cache, &image_links(text));
    };
    let options = Options::ENABLE_GFM
        | Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_DEFINITION_LIST
        | Options::ENABLE_FOOTNOTES;
    let parser = Parser::new_ext(source, options);
    // Reference links and footnotes can be defined outside the block being drawn.
    if parser.reference_definitions().iter().next().is_some() || source.contains("[^") {
        common(ui, cache, source);
        return None;
    }
    ui.spacing_mut().item_spacing.y = 10.;
    let mut block = Vec::new();
    let mut depth = 0;
    let mut span = 0..0;
    for (event, range) in parser.into_offset_iter() {
        // The first event spans the whole block, including standalone elements such as rules.
        if depth == 0 {
            span = range;
        }
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        block.push(event);
        if depth == 0 {
            let mut selection = Block::new(spot, source, &span);
            let mut lines = None;
            let area = ui.push_id(span.start, |ui| {
                let mut draw = |ui: &mut Ui| {
                    if prose(ui, &block, &mut selection, &mut lines).is_none() {
                        // Preserve native link/image handling, lists, alerts and nested Markdown.
                        common(ui, cache, &source[span.clone()]);
                    }
                    selection.rect
                };
                if matches!(block[0], Event::Start(Tag::Table(_))) {
                    // The table scrolls independently even when it contains interactive elements.
                    egui::ScrollArea::horizontal().animated(false).show(ui, |ui| {
                        if let Some(rect) = draw(ui)
                            && spot.is_some_and(|s| s.reveal)
                        {
                            ui.scroll_to_rect(rect, Some(egui::Align::Center));
                        }
                    });
                } else {
                    if span.start > 0 && matches!(block[0], Event::Start(Tag::Heading { .. })) {
                        ui.add_space(10.);
                    }
                    draw(ui);
                }
            });
            observe(span.start, area.response.rect.top(), lines.as_deref());
            if let Some(rect) = selection.target(area.response.rect) {
                location = Some(rect);
            }
            block.clear();
        }
    }
    location
}

#[path = "inline_links.rs"]
mod links;

#[derive(Default)]
struct Paragraph<'a> {
    job: egui::text::LayoutJob,
    task: Option<bool>,
    links: Vec<links::Link<'a>>,
}

impl Paragraph<'_> {
    fn show(self, ui: &mut Ui, selection: &mut Block<'_>, wrap: egui::TextWrapMode) -> Arc<egui::Galley> {
        let (galley, label) = selection.label(ui, self.job, wrap);
        if !self.links.is_empty() {
            links::interact(ui, &galley, label, self.links);
        }
        galley
    }
}

fn task_marker(ui: &Ui, response: &egui::Response, done: bool, text: &str) {
    let p = palette(ui);
    let center = response.rect.right_center() - vec2(7., 0.);
    let rect = egui::Rect::from_center_size(center, vec2(14., 14.));
    let (fill, edge) = if done { (p.accent, p.accent) } else { (p.base, p.muted) };
    ui.painter()
        .rect(rect, 4, fill, Stroke::new(1_f32, edge), egui::StrokeKind::Inside);
    if done {
        ui.painter().add(egui::Shape::line(
            vec![
                center + vec2(-3.5, 0.),
                center + vec2(-1., 2.5),
                center + vec2(3.5, -2.5),
            ],
            Stroke::new(1.7_f32, p.base),
        ));
    }
    // This is part of an immutable reply. Give it a readable state without advertising an action.
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, false, done, text));
}

fn prose(
    ui: &mut Ui,
    events: &[Event<'_>],
    selection: &mut Block<'_>,
    lines: &mut Option<Arc<egui::Galley>>,
) -> Option<()> {
    let p = palette(ui);
    let [Event::Start(tag), content @ .., Event::End(_)] = events else {
        return None;
    };
    let (size, height, color) = match tag {
        Tag::Heading { level, .. } => {
            let size = [19., 17., 15.5, 14.5, 14.5, 14.5][*level as usize - 1];
            (size, size * 1.35, p.ink)
        }
        Tag::Paragraph | Tag::List(_) => (14.5, 24., p.ink),
        Tag::BlockQuote(None) => (14.5, 24., p.muted),
        Tag::Table(columns) if !columns.is_empty() => (13.5, 21., p.ink),
        _ => return None,
    };
    let mut cells = Vec::new();
    let mut paragraph = Paragraph::default();
    let mut link = None;
    let (mut strong, mut italics, mut strike, mut header) = (0, 0, 0, false);
    for event in content {
        let text = match event {
            Event::Text(text) | Event::Code(text) => text.as_ref(),
            Event::SoftBreak => " ",
            Event::HardBreak => "\n",
            _ => {
                match event {
                    // Nested or multi-paragraph items need the full block renderer.
                    Event::Start(Tag::Paragraph) if matches!(tag, Tag::List(_)) => {
                        if !paragraph.job.text.is_empty() {
                            return None;
                        }
                    }
                    Event::End(TagEnd::Paragraph) if matches!(tag, Tag::List(_)) => {}
                    Event::TaskListMarker(done) if matches!(tag, Tag::List(_)) => paragraph.task = Some(*done),
                    Event::Start(Tag::Item) if matches!(tag, Tag::List(_)) => {}
                    Event::End(TagEnd::Item) if matches!(tag, Tag::List(_)) => {
                        cells.push(std::mem::take(&mut paragraph))
                    }
                    Event::Start(Tag::Paragraph | Tag::TableRow | Tag::TableCell)
                    | Event::End(TagEnd::TableRow) => {}
                    Event::End(TagEnd::Paragraph | TagEnd::TableCell) => cells.push(std::mem::take(&mut paragraph)),
                    Event::Start(Tag::Link {
                        link_type: pulldown_cmark::LinkType::Email,
                        ..
                    }) => return None,
                    Event::Start(Tag::Link { dest_url, .. }) => {
                        link = Some((paragraph.job.text.len(), dest_url.as_ref()));
                    }
                    Event::End(TagEnd::Link) => {
                        let (start, url) = link.take()?;
                        let end = paragraph.job.text.len();
                        if start < end && !url.is_empty() {
                            paragraph.links.push(links::Link { span: start..end, url });
                        }
                    }
                    Event::Start(Tag::Strong) => strong += 1,
                    Event::End(TagEnd::Strong) => strong -= 1,
                    Event::Start(Tag::Emphasis) => italics += 1,
                    Event::End(TagEnd::Emphasis) => italics -= 1,
                    Event::Start(Tag::Strikethrough) => strike += 1,
                    Event::End(TagEnd::Strikethrough) => strike -= 1,
                    Event::Start(Tag::TableHead) => header = true,
                    Event::End(TagEnd::TableHead) => header = false,
                    _ => return None,
                }
                continue;
            }
        };
        let mut run = RichText::new(text)
            .size(if header { 12.5 } else { size })
            .color(if link.is_some() {
                ui.visuals().hyperlink_color
            } else if header {
                p.muted
            } else if strong > 0 {
                ui.visuals().strong_text_color()
            } else {
                color
            })
            .line_height(Some(height));
        if matches!(event, Event::Code(_)) {
            run = run.monospace().size(12.5).background_color(p.hover);
        } else if strong > 0 || header || matches!(tag, Tag::Heading { .. }) {
            run = crate::typography::strong(ui, run);
        }
        if italics > 0 {
            run = run.italics();
        }
        if strike > 0 {
            run = run.strikethrough();
        }
        run.append_to(
            &mut paragraph.job,
            ui.style(),
            egui::FontSelection::Default,
            egui::Align::Center,
        );
    }
    match tag {
        Tag::List(first) => {
            let numbered = first.map_or(0., |n| {
                let last = n.saturating_add(cells.len().saturating_sub(1) as u64);
                (last.to_string().len() as f32 + 1.) * 9.
            });
            let tasks = cells.iter().any(|item| item.task.is_some());
            let gutter = if tasks { numbered + 18. } else { numbered.max(12.) };
            ui.spacing_mut().item_spacing.y = 4.;
            for (i, item) in cells.into_iter().enumerate() {
                ui.horizontal_top(|ui| {
                    let (r, marker) = ui.allocate_exact_size(vec2(gutter, 24.), egui::Sense::hover());
                    if let Some(n) = first {
                        ui.painter().text(
                            r.left_center() + vec2(numbered, 0.),
                            egui::Align2::RIGHT_CENTER,
                            format!("{}.", n.saturating_add(i as u64)),
                            egui::FontId::proportional(14.5),
                            p.ink,
                        );
                    }
                    if let Some(done) = item.task {
                        task_marker(ui, &marker, done, &item.job.text);
                    } else if first.is_none() {
                        ui.painter().circle_filled(r.center(), 2., p.soft);
                    }
                    item.show(ui, selection, egui::TextWrapMode::Wrap);
                });
            }
        }
        Tag::BlockQuote(_) => {
            let frame = Frame::new().inner_margin(egui::Margin {
                left: 16,
                ..Default::default()
            });
            let rect = frame
                .show(ui, |ui| {
                    for paragraph in cells {
                        paragraph.show(ui, selection, egui::TextWrapMode::Wrap);
                    }
                })
                .response
                .rect;
            ui.painter()
                .vline(rect.left() + 1., rect.y_range(), Stroke::new(2_f32, p.border));
        }
        Tag::Table(columns) => {
            let mut lines = Vec::new();
            let grid = egui::Grid::new("table")
                .striped(false)
                .min_row_height(21.)
                .spacing(vec2(16., 12.));
            let rect = grid
                .show(ui, |ui| {
                    for (i, cell) in cells.into_iter().enumerate() {
                        cell.show(ui, selection, egui::TextWrapMode::Extend);
                        if (i + 1) % columns.len() == 0 {
                            ui.end_row();
                            lines.push(ui.cursor().top() - 6.);
                        }
                    }
                })
                .response
                .rect;
            for y in lines {
                ui.painter().hline(rect.x_range(), y, Stroke::new(1_f32, p.border));
            }
            ui.add_space(7.);
        }
        _ => {
            *lines = Some(paragraph.show(ui, selection, egui::TextWrapMode::Wrap));
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ripple;

    #[test]
    fn only_rendered_images_become_explicit_links_and_code_is_not_rewritten() {
        let source = "![图一](a.png) ![](b.jpg) `![c](c.png)`";
        assert_eq!(image_links(source), "[图一](a.png) [查看图片](b.jpg) `![c](c.png)`");
        let nested = "[![说明](info.png)](notes.md)";
        assert_eq!(image_links(nested), "[说明](notes.md)");
        let escaped = r"\![字面量](data.png)";
        assert_eq!(image_links(escaped), escaped);
        let reference = "![说明][flow]\n\n[flow]: docs/image.png";
        assert_eq!(image_links(reference), "[说明][flow]\n\n[flow]: docs/image.png");
    }

    #[test]
    fn markdown_keeps_nested_blocks_and_standalone_rules_between_paragraphs() {
        let ctx = egui::Context::default();
        let mut cache = CommonMarkCache::default();
        let source = "Before\n\n---\n\n- First\n- [Second](https://example.com)\n\n---\n\nAfter";
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| markdown(ui, &mut cache, source, None, |_, _, _| {}));
        });
        let rows = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if !t.galley.text().trim().is_empty() => Some(t.galley.text()),
                egui::Shape::LineSegment { points, .. } if points[0].y == points[1].y => Some("rule"),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(rows, ["Before", "rule", "First", "Second", "rule", "After"]);
    }

    #[test]
    fn markdown_keeps_wide_tables_in_the_reading_column_and_preserves_selectable_text() {
        let source = format!(
            "## Results\n\n> **status**: `ok`\n\nField | Value\n---|---\nID | {}\n\n\
             A | B\n---|---\nLink | [details](https://example.com)\n\nAfter",
            "x".repeat(80)
        );
        for dark in [false, true] {
            let ctx = egui::Context::default();
            let p = ripple::style(&ctx, dark);
            let mut cache = CommonMarkCache::default();
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ripple::centered(ui, 300., |ui| {
                        assert_eq!(ui.available_width(), 300.);
                        let reply = ui.scope(|ui| markdown(ui, &mut cache, &source, None, |_, _, _| {}));
                        assert!(reply.response.rect.width() <= 301.);
                    });
                });
            });
            let text = |label: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => Some(t),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing label {label}"))
            };
            assert_eq!(text("Results").galley.job.sections[0].format.font_id.size, 17.);
            assert_eq!(text("Field").galley.job.sections[0].format.color, p.muted);
            assert_eq!(text("status: ok").pos.x, text("After").pos.x + 16.);
            assert!(text("details").pos.y < text("After").pos.y);
        }
    }

    #[test]
    fn links_preserve_the_surrounding_selectable_runs_quotes_checklists_and_table() {
        let source = concat!(
            "先读 [**重试** 计划](steps.md#L8) 和 [概览](https://example.invalid)。\n\n",
            "> 见 [`v1`](notes.md) 的约定。\n\n",
            "- [x] 复核 [发布记录](ship.md)。\n\n",
            "对象 | 位置\n---|---\n目录 | 跳到 [文档](readme.md)",
        );
        let ctx = egui::Context::default();
        let p = ripple::style(&ctx, true);
        let mut cache = CommonMarkCache::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| markdown(ui, &mut cache, source, None, |_, _, _| {}));
        });
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| markdown(ui, &mut cache, source, None, |_, _, _| {}));
        });
        let lines: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| {
                if let egui::Shape::Text(t) = &s.shape {
                    Some(&t.galley)
                } else {
                    None
                }
            })
            .collect();
        let labels: Vec<_> = lines.iter().map(|line| line.text()).collect();
        assert_eq!(
            labels,
            [
                "先读 重试 计划 和 概览。",
                "见 v1 的约定。",
                "复核 发布记录。",
                "对象",
                "位置",
                "目录",
                "跳到 文档"
            ]
        );
        for i in [0, 1, 2, 6] {
            let parts = &lines[i].job.sections;
            assert!(
                parts
                    .iter()
                    .any(|s| s.format.color == ctx.style().visuals.hyperlink_color)
            );
            assert_eq!(parts[0].format.color, if i == 1 { p.muted } else { p.ink });
        }
    }

    #[test]
    fn lists_keep_one_marker_and_a_single_selectable_line_per_task() {
        for gap in ["\n", "\n\n"] {
            let source = ["- [x] **Ready**: `release`", "- [ ] Later", "- Normal"].join(gap);
            let ctx = egui::Context::default();
            let mut cache = CommonMarkCache::default();
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| markdown(ui, &mut cache, &source, None, |_, _, _| {}));
            });
            let mut labels = Vec::new();
            let mut bullets = 0;
            let mut boxes = 0;
            for item in &output.shapes {
                match &item.shape {
                    egui::Shape::Text(t) if !t.galley.text().is_empty() => labels.push(t.galley.text()),
                    egui::Shape::Circle(_) => bullets += 1,
                    egui::Shape::Rect(r) if r.rect.size() == vec2(14., 14.) => boxes += 1,
                    _ => {}
                }
            }
            assert_eq!(labels, ["Ready: release", "Later", "Normal"]);
            assert_eq!((boxes, bullets), (2, 1));
        }
    }
}
