//! Select the visible words in a reply, not Markdown delimiters or text from the system clipboard.
use crate::ripple;
use eframe::egui::{self, Context, Pos2, Rect, Ui, Vec2, vec2};

const BUTTON: Vec2 = vec2(72., 32.);

#[derive(Default)]
pub(super) struct Picker {
    start: Option<(usize, Vec2)>,
    choice: Option<(Pos2, String)>,
}

impl Picker {
    // A reply can span multiple CommonMark labels, including different styles on the same line.
    pub(super) fn observe(&mut self, ui: &Ui, message: usize, body: Rect, regions: &[Rect], header_end: f32) {
        let Some(pos) = ui.ctx().pointer_interact_pos() else {
            return;
        };
        if ui.rect_contains_pointer(body) && ui.input(|i| i.pointer.primary_pressed()) {
            self.start = Some((message, pos - body.min));
        }
        if ui.input(|i| i.pointer.primary_released())
            && let Some((index, offset)) = self.start
            && index == message
        {
            self.start = None;
            if ui
                .ctx()
                .plugin::<egui::text_selection::LabelSelectionState>()
                .lock()
                .has_selection()
            {
                let from = body.min + offset;
                let to = pos.clamp(body.min, body.max);
                if let Some(text) = selected_text(ui, regions, from, to) {
                    let mut above = egui::pos2(to.x, from.y.min(to.y) - 15.);
                    if above.y - BUTTON.y < body.top() {
                        above.x = above.x.max(header_end + BUTTON.x / 2.);
                    }
                    self.choice = Some((above, text));
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    pub(super) fn show(&mut self, ctx: &Context) -> Option<String> {
        if ctx.input(|i| i.pointer.primary_released()) {
            self.start = None;
        }
        let (anchor, _) = self.choice.as_ref()?;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.raw_scroll_delta != Vec2::ZERO)
            || ctx.memory(|m| m.top_modal_layer().is_some())
        {
            self.choice = None;
            return None;
        }
        let button = egui::Area::new(egui::Id::new("quote-selection"))
            .order(egui::Order::Foreground)
            .movable(false)
            .fade_in(false)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(*anchor)
            .constrain_to(ctx.content_rect().shrink(5.))
            .show(ctx, |ui| {
                let p = ripple::palette(ui);
                ui.add(
                    ripple::caption(ui, "chat", "引用")
                        .fill(p.surface)
                        .stroke(egui::Stroke::new(1_f32, p.border))
                        .min_size(BUTTON),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
            })
            .inner;
        if button.clicked() {
            return self.choice.take().map(|(_, text)| text);
        }
        if ctx.input(|i| i.pointer.any_pressed()) && !button.contains_pointer() {
            self.choice = None;
        }
        None
    }
}

// egui exposes label selection as a yes/no flag. Resolve drag endpoints against the rendered
// galleys on release only, using the same character cursors as egui's selection highlight.
fn selected_text(ui: &Ui, regions: &[Rect], from: Pos2, to: Pos2) -> Option<String> {
    let mut runs = Vec::new();
    ui.painter().for_each_shape(|shape| {
        if let egui::Shape::Text(t) = &shape.shape
            && regions.iter().any(|r| r.contains(t.pos))
            && !t.galley.text().is_empty()
        {
            runs.push((t.pos, t.galley.clone()));
        }
    });
    let cursor = |point: Pos2| {
        let (index, (origin, galley)) = runs.iter().enumerate().min_by(|(_, (a, left)), (_, (b, right))| {
            let distance = |p, size| Rect::from_min_size(p, size).distance_sq_to_pos(point);
            distance(*a, left.size()).total_cmp(&distance(*b, right.size()))
        })?;
        Some((index, galley.cursor_from_pos(point - *origin).index))
    };
    let (a, b) = (cursor(from)?, cursor(to)?);
    let ((first, start), (last, end)) = (a.min(b), a.max(b));
    let mut text = String::new();
    for i in first..=last {
        let (pos, galley) = &runs[i];
        if i > first {
            let (prev, run) = &runs[i - 1];
            if pos.y >= prev.y + run.size().y - 1. && !text.ends_with('\n') {
                text.push('\n');
            }
        }
        let lo = if i == first { start } else { 0 };
        let hi = if i == last { end } else { galley.end().index };
        text.extend(galley.text().chars().take(hi).skip(lo));
    }
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_in_either_direction_captures_only_visible_reply_paragraphs() {
        let ctx = Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("NOIC");
                let first = ui.label("第一段内容").rect;
                let _card_chrome = ui.label("编辑").rect;
                let last = ui.label("第二段内容").rect;
                ui.label("下一条消息");
                let regions = [first, last];
                for (from, to) in [
                    (first.left_center(), last.right_center()),
                    (last.right_center(), first.left_center()),
                ] {
                    assert_eq!(
                        selected_text(ui, &regions, from, to).as_deref(),
                        Some("第一段内容\n第二段内容")
                    );
                }
                assert!(selected_text(ui, &regions, first.center(), first.center()).is_none());
            });
        });
    }

    #[test]
    fn releasing_pointer_outside_body_still_offers_quote() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let ctx = Context::default();
        let mut picker = Picker::default();
        let mut rect = Rect::NOTHING;
        let run = |events: Vec<Event>, picker: &mut Picker, rect: &mut Rect| {
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let r = ui.add(egui::Label::new("拖动选择这一段").selectable(true)).rect;
                        *rect = r;
                        picker.observe(ui, 0, r, &[r], r.left());
                    });
                },
            );
        };
        run(vec![], &mut picker, &mut rect);
        let start = rect.left_center() + vec2(2., 0.);
        let outside = rect.right_center() + vec2(45., 0.);
        let btn = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(
            vec![Event::PointerMoved(start), btn(start, true)],
            &mut picker,
            &mut rect,
        );
        run(vec![Event::PointerMoved(outside)], &mut picker, &mut rect);
        run(
            vec![Event::PointerMoved(outside), btn(outside, false)],
            &mut picker,
            &mut rect,
        );
        let (_, text) = picker.choice.as_ref().expect("quote button should appear");
        assert!(text.contains("拖动选择这一段"), "unexpected selection: {text}");
    }
}
