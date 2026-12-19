//! Show only one output at a time. Following the active call and reviewing a previous one are distinct.
use super::{Outcome, Step, short};
use crate::ripple;
use eframe::egui::{self, Button, Id, RichText, ScrollArea, Ui, vec2};

#[derive(Clone, Copy, Default)]
struct Review {
    issues: bool,
    pinned: Option<usize>,
}

impl Step {
    fn issue(&self) -> bool {
        matches!(self.outcome, Outcome::Failed | Outcome::Unconfirmed)
    }

    fn heading(&self, ui: &Ui, index: usize) -> RichText {
        let p = ripple::palette(ui);
        let (state, color) = match self.outcome {
            Outcome::Done => ("已执行", p.soft),
            Outcome::Failed => ("失败", ui.visuals().error_fg_color),
            Outcome::Unconfirmed => ("无结果", ui.visuals().warn_fg_color),
            Outcome::Running => ("执行中", p.accent),
        };
        let label = format!("{} · {state}  {}  {}", index + 1, short(&self.title), self.status);
        RichText::new(label).size(12.5).color(color)
    }
}

pub(super) fn show(ui: &mut Ui, id: Id, steps: &[Step]) {
    if steps.is_empty() {
        return;
    }
    ui.set_width(ui.available_width());
    ui.spacing_mut().item_spacing.y = 4.;
    let key = id.with("review");
    let mut review: Review = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut reset = false;
    let issues: Vec<_> = steps
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.issue().then_some(i))
        .collect();
    if issues.is_empty() {
        review.issues = false;
    }
    review.pinned = review
        .pinned
        .filter(|&i| steps.get(i).is_some_and(|s| !review.issues || s.issue()));
    if steps.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding = vec2(7., 3.);
            let all = RichText::new(format!("全部 {}", steps.len())).size(12.5);
            if ui.selectable_label(!review.issues, all).clicked() {
                review = Review::default();
                reset = true;
            }
            if !issues.is_empty() {
                let failed = RichText::new(format!("异常 {}", issues.len())).size(12.5);
                if ui
                    .selectable_label(review.issues, failed)
                    .on_hover_text("失败或未收到结果的步骤")
                    .clicked()
                {
                    review = Review {
                        issues: true,
                        pinned: None,
                    };
                    reset = true;
                }
            }
            let again = Button::new(RichText::new("回到最新").size(12.5)).frame_when_inactive(false);
            if (review.pinned.is_some() || review.issues) && ui.add(again).clicked() {
                review = Review::default();
                reset = true;
            }
        });
    }
    let count = if review.issues { issues.len() } else { steps.len() };
    let index = |row: usize| if review.issues { issues[row] } else { row };
    let latest = index(count - 1);
    let mut current = review.pinned.unwrap_or(latest);
    if steps.len() > 1 {
        let compact = ui.ctx().content_rect().height() < 540.;
        let rows = if compact { 2. } else { 4. };
        let height = ui.spacing().interact_size.y.max(24.);
        let stride = height + ui.spacing().item_spacing.y;
        let viewport = stride * (count as f32).min(rows) - ui.spacing().item_spacing.y;
        let mut list = ScrollArea::vertical()
            .id_salt(("calls", review.issues))
            .max_height(viewport)
            .min_scrolled_height(viewport)
            .auto_shrink([false, true])
            .animated(false)
            .stick_to_bottom(review.pinned.is_none());
        if reset {
            list = list.vertical_scroll_offset(stride * (count as f32 - rows).max(0.));
        }
        list.show_rows(ui, height, count, |ui, range| {
            ui.spacing_mut().button_padding = vec2(7., 2.);
            for row in range {
                let i = index(row);
                let step = &steps[i];
                let button = Button::selectable(i == current, step.heading(ui, i))
                    .min_size(vec2(ui.available_width(), height))
                    .truncate();
                if ui.add(button).on_hover_text(&step.title).clicked() {
                    current = i;
                    review.pinned = Some(i);
                }
            }
        });
        ui.separator();
    }
    ui.data_mut(|d| d.insert_temp(key, review));
    output(ui, current, &steps[current], steps.len() == 1);
}

fn output(ui: &mut Ui, current: usize, step: &Step, single: bool) {
    ui.horizontal(|ui| {
        let label = if single {
            step.heading(ui, current)
        } else {
            let label = if !step.output.is_empty() {
                "输出"
            } else if step.outcome == Outcome::Running {
                " · 等待输出…"
            } else {
                " · 没有文本输出"
            };
            RichText::new(format!("第 {} 步{label}", current + 1)).size(12.5).weak()
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !step.output.is_empty() && ripple::tool(ui, "copy", "复制本步输出") {
                ui.ctx().copy_text(step.output.clone());
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(label).truncate()).on_hover_text(&step.title);
            });
        });
    });
    if !step.output.is_empty() {
        ScrollArea::vertical()
            .id_salt(("output", current))
            .max_height(if single { 208. } else { 140. })
            .auto_shrink([false, true])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(RichText::new(&step.output).monospace().size(12.))
                        .wrap()
                        .selectable(true),
                );
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Activity;
    use egui::{Event, Modifiers, OutputCommand, PointerButton, Pos2, RawInput, Rect};
    use serde_json::json;

    #[test]
    fn rows_fit_the_viewport_and_copy_stays_in_bounds_even_for_a_long_title() {
        for (n, height) in [(1, 520.), (100, 520.), (100, 810.)] {
            let ctx = egui::Context::default();
            ripple::style(&ctx, true);
            let mut group = Activity::default();
            for i in 1..=n {
                group.start(&json!({
                    "type":"tool","args":{"description":"检查所有项目，包括跨目录引用和待合并的更改".repeat(3)},
                    "done":true, "ok":true, "output":format!("step {i}\nfinished")
                }));
            }
            let view = Rect::from_min_size(Pos2::ZERO, vec2(316., height));
            let frame = |events| {
                let input = RawInput {
                    events,
                    screen_rect: Some(view),
                    ..Default::default()
                };
                ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(ui, Id::new("test"), &group.steps);
                    });
                })
            };
            for _ in 0..3 {
                frame(vec![]);
            }
            let out = frame(vec![]);
            let mut copy = None;
            let mut rows = 0;
            for shape in &out.shapes {
                if let egui::Shape::Text(line) = &shape.shape {
                    if line.galley.text().contains(" · 已执行")
                        && shape.clip_rect.contains_rect(line.visual_bounding_rect())
                    {
                        rows += 1;
                    }
                } else if shape.shape.texture_id() != egui::TextureId::default() {
                    let rect = shape.shape.visual_bounding_rect();
                    assert!(view.contains_rect(rect), "{rect:?} outside {view:?}");
                    copy = Some(rect.center());
                }
            }
            assert_eq!(
                rows,
                if n == 1 {
                    1
                } else if height < 540. {
                    2
                } else {
                    4
                }
            );
            let pos = copy.expect("copy icon");
            let click = |pressed| Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            frame(vec![Event::PointerMoved(pos), click(true)]);
            let out = frame(vec![click(false)]);
            let expected = format!("step {n}\nfinished");
            assert!(
                out.platform_output
                    .commands
                    .iter()
                    .any(|c| { matches!(c, OutputCommand::CopyText(text) if text == &expected) })
            );
        }
    }
}
