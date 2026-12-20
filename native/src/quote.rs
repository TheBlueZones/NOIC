//! Select the visible words in a reply, not Markdown delimiters or text from the system clipboard.
use crate::ripple;
use eframe::egui::{self, Context, Pos2, Rect, Ui, Vec2, vec2};

const BUTTON: Vec2 = vec2(72., 32.);

// egui checks for a double click before a triple click. If several releases arrive in one
// frame it reports both, so even Copy selects a word instead of the line. Advance its own
// click counter through the earlier taps without replaying any action in a later frame.
pub(super) fn separate_clicks(ctx: &Context, input: &mut egui::RawInput) {
    use egui::{Event, InputState, PointerButton::Primary};
    if input.events.len() < 3 || !input.focused {
        return;
    }
    let mut position = None;
    let mut last_pressed = None;
    let mut split = 0;
    let mut releases = 0;
    for (i, event) in input.events.iter().enumerate() {
        let pos = match event {
            Event::PointerMoved(p) => p,
            Event::PointerButton {
                pos,
                button: Primary,
                pressed,
                modifiers,
            } if modifiers.is_none() => {
                if last_pressed.replace(*pressed) == Some(*pressed) {
                    return;
                }
                if *pressed {
                    split = i;
                } else {
                    releases += 1;
                }
                pos
            }
            _ => return,
        };
        // Leave drags, distinct targets and mixed input in their original order.
        if position.replace(*pos).is_some_and(|p| p != *pos) {
            return;
        }
    }
    if releases < 2 || split == 0 || last_pressed != Some(false) {
        return;
    }
    let options = ctx.options(|o| o.input_options);
    ctx.input_mut(|previous| {
        if previous.pointer.any_down()
            && (!previous.pointer.could_any_button_be_click() || previous.pointer.press_origin() != position)
        {
            return;
        }
        let mut state = InputState::default();
        state.pointer = previous.pointer.clone();
        let mut taps = egui::RawInput {
            time: Some(input.time.unwrap_or(previous.time + f64::from(input.predicted_dt))),
            predicted_dt: input.predicted_dt,
            events: input.events.clone(),
            ..Default::default()
        };
        let preview = state.clone().begin_pass(taps.clone(), false, 1., options);
        if preview.pointer.button_double_clicked(Primary) && preview.pointer.button_triple_clicked(Primary) {
            taps.events.truncate(split);
            previous.pointer = state.begin_pass(taps, false, 1., options).pointer;
            input.events.drain(..split);
        }
    });
}

#[derive(Default)]
pub(super) struct Picker {
    start: Option<(usize, Vec2)>,
    choice: Option<(Pos2, String)>,
    picked_at: u64,
}

// A release followed by the next press in one frame belongs to an earlier tap.
// Keep the current selection anchored until the button is actually up.
fn selection_finished(input: &egui::InputState) -> bool {
    input.pointer.primary_released() && !input.pointer.primary_down()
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
        if ui.input(selection_finished)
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
                    self.picked_at = ui.ctx().cumulative_frame_nr();
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    pub(super) fn show(&mut self, ctx: &Context) -> Option<String> {
        if ctx.input(selection_finished) {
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
        // Under load, press and release can reach us together. That click created the selection
        // and cannot also activate or dismiss its newly displayed action.
        if self.picked_at == ctx.cumulative_frame_nr() {
            return None;
        }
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
    if a.0 == b.0
        && let Some(id) = ui.ctx().interaction_snapshot(|s| s.clicked)
        && let Some(label) = ui.ctx().read_response(id)
        && (label.double_clicked() || label.triple_clicked())
        && label.rect.contains(to)
    {
        // Ask egui for the very same word/line boundaries used to paint its highlight. A double
        // click has no drag distance, and a second guess at the rules breaks punctuation and CJK.
        let (origin, galley) = &runs[b.0];
        if !egui::Rect::from_min_size(*origin, galley.size()).contains(to) {
            return None;
        }
        let mut state = egui::text_selection::TextCursorState::default();
        state.pointer_interaction(ui, &label, galley.cursor_from_pos(to - *origin), galley, false);
        let text = state.char_range()?.slice_str(galley).trim();
        return (!text.is_empty()).then(|| text.to_owned());
    }
    let ((first, start), (last, end)) = (a.min(b), a.max(b));
    let mut text = String::new();
    for i in first..=last {
        let (pos, galley) = &runs[i];
        if i > first {
            let (prev, run) = &runs[i - 1];
            if pos.y >= prev.y + run.size().y - 1. {
                if !text.ends_with('\n') {
                    text.push('\n');
                }
            } else if pos.x - (prev.x + run.size().x) > 4. {
                // Keep separate table cells distinct. Adjacent inline styles have no such gap.
                text.push('\t');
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
    fn adjacent_table_cells_do_not_run_together_in_a_quote() {
        let ctx = Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let cells =
                    |ui: &mut Ui, a: &str, b: &str| ui.horizontal(|ui| (ui.label(a).rect, ui.label(b).rect)).inner;
                let (first, second) = cells(ui, "名称", "数量");
                let (third, last) = cells(ui, "入库", "56");
                let table = [first, second, third, last];
                for (start, end) in [
                    (first.left_center(), last.right_center()),
                    (last.right_center(), first.left_center()),
                ] {
                    assert_eq!(
                        selected_text(ui, &table, start, end).as_deref(),
                        Some("名称\t数量\n入库\t56")
                    );
                }
            });
        });
    }

    #[test]
    fn multi_click_quotes_the_same_word_or_line_that_egui_selected() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let ctx = Context::default();
        let sample = "同步 shipment 核对\n另一行";
        let mut picker = Picker::default();
        let frame = |events: Vec<Event>, picker: &mut Picker| {
            let mut rect = Rect::NOTHING;
            let out = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        rect = ui.add(egui::Label::new(sample).selectable(true)).rect;
                        picker.observe(ui, 0, rect, &[rect], rect.left());
                    });
                },
            );
            let copied = out
                .platform_output
                .commands
                .into_iter()
                .find_map(|command| match command {
                    egui::OutputCommand::CopyText(s) => Some(s),
                    _ => None,
                });
            (rect, copied)
        };
        let (rect, _) = frame(vec![], &mut picker);
        let pos = rect.center_top() + vec2(0., rect.height() / 4.);
        for selection in [None, Some("shipment"), Some("同步 shipment 核对")] {
            for pressed in [true, false] {
                let click = Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                };
                let (_, copied) = frame(vec![Event::PointerMoved(pos), click], &mut picker);
                assert!(copied.is_none());
            }
            if selection.is_some() {
                let (_, copied) = frame(vec![Event::Copy], &mut picker);
                assert_eq!(copied.as_deref().map(str::trim), selection);
            }
            assert_eq!(picker.choice.take().as_ref().map(|(_, s)| s.as_str()), selection);
        }
    }

    #[test]
    fn a_fast_double_or_triple_click_leaves_the_quote_action_for_the_next_click() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let ctx = Context::default();
        let mut picker = Picker::default();
        let frame = |picker: &mut Picker, pos: Option<Pos2>| {
            let mut rect = Rect::NOTHING;
            let mut input = RawInput::default();
            if let Some(pos) = pos {
                input.events.push(Event::PointerMoved(pos));
                for pressed in [true, false] {
                    input.events.push(Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    });
                }
            }
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.add_space(100.);
                    rect = ui.add(egui::Label::new("同步 shipment 核对").selectable(true)).rect;
                    picker.observe(ui, 0, rect, &[rect], rect.left());
                });
                assert_eq!(picker.show(ctx), None);
            });
            rect
        };
        let pos = frame(&mut picker, None).center();
        for expected in [None, Some("shipment"), Some("同步 shipment 核对")] {
            frame(&mut picker, Some(pos));
            frame(&mut picker, None);
            assert_eq!(picker.choice.as_ref().map(|(_, s)| s.as_str()), expected);
        }
        frame(&mut picker, Some(pos + vec2(100., 80.)));
        assert!(picker.choice.is_none());
    }

    #[test]
    fn coalesced_triple_click_keeps_punctuation_in_both_copy_and_quote() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let line = "再核对一遍补发记录。";
        // Any of the five gaps between three presses and releases can be a frame boundary.
        for mask in 0..32 {
            let ctx = Context::default();
            let mut picker = Picker::default();
            let mut frame = |events| {
                let mut rect = Rect::NOTHING;
                let mut input = RawInput {
                    events,
                    ..Default::default()
                };
                separate_clicks(&ctx, &mut input);
                let out = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add_space(100.);
                        rect = ui.add(egui::Label::new(line).selectable(true)).rect;
                        picker.observe(ui, 0, rect, &[rect], rect.left());
                    });
                    assert_eq!(picker.show(ctx), None);
                });
                (rect, out.platform_output.commands)
            };
            let pos = frame(vec![]).0.center();
            let mut batch = vec![Event::PointerMoved(pos)];
            for step in 0..6 {
                batch.push(Event::PointerButton {
                    pos,
                    pressed: step % 2 == 0,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                });
                if step == 5 || mask & (1 << step) != 0 {
                    batch.push(Event::PointerMoved(pos));
                    frame(std::mem::take(&mut batch));
                }
            }
            let (_, commands) = frame(vec![Event::Copy]);
            let copied = commands.iter().find_map(|command| match command {
                egui::OutputCommand::CopyText(s) => Some(s.trim()),
                _ => None,
            });
            assert_eq!(copied, Some(line), "frame boundaries {mask:05b}");
            let quote = picker.choice.as_ref().map(|(_, s)| s.as_str());
            assert_eq!(quote, copied, "frame boundaries {mask:05b}");
        }
    }

    #[test]
    fn repeated_clicks_keep_mixed_gestures_and_distinct_targets_intact() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let ctx = Context::default();
        let pos = egui::pos2(80., 40.);
        let tap = |p, pressed| Event::PointerButton {
            pos: p,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let mut input = RawInput::default();
        for event in [
            Event::PointerMoved(pos + vec2(20., 10.)),
            Event::Copy,
            Event::PointerGone,
            tap(pos + vec2(1., 0.), true),
        ] {
            input.events = vec![
                tap(pos, true),
                tap(pos, false),
                event,
                tap(pos, false),
                tap(pos, true),
                tap(pos, false),
            ];
            let original = input.events.clone();
            separate_clicks(&ctx, &mut input);
            assert_eq!(input.events, original);
        }
        input.events = vec![tap(pos, true), tap(pos, false), tap(pos, true), tap(pos, false)];
        let original = input.events.clone();
        separate_clicks(&ctx, &mut input);
        assert_eq!(input.events, original);
    }

    #[test]
    fn a_batch_of_three_clicks_never_repeats_a_button_action_on_a_later_frame() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let ctx = Context::default();
        let (mut app, _rx, _tx, _dir) = crate::app::tests::test_app(&ctx);
        let mut frame = |events| {
            let mut rect = Rect::NOTHING;
            let mut activated = false;
            let mut input = RawInput {
                events,
                ..Default::default()
            };
            eframe::App::raw_input_hook(&mut app, &ctx, &mut input);
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let action = ui.button("编辑");
                    rect = action.rect;
                    activated |= action.clicked();
                });
            });
            (rect, activated)
        };
        let pos = frame(vec![]).0.center();
        let events = [true, false]
            .into_iter()
            .cycle()
            .take(6)
            .map(|pressed| Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            })
            .collect();
        assert!(frame(events).1);
        for _ in 0..3 {
            assert!(!frame(vec![]).1);
        }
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
