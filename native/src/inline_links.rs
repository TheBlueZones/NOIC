//! Links share the label's selectable galley. A drag must keep its text selection across link boundaries.
use eframe::egui::{self, Galley, Key, Modifiers, Rect, Response, Sense, Ui};
use std::ops::Range;

pub(super) struct Link<'a> {
    pub span: Range<usize>,
    pub url: &'a str,
}

pub(super) fn interact(ui: &mut Ui, galley: &Galley, label: Response, links: Vec<Link<'_>>) {
    let text = galley.text();
    let origin = label.rect.min;
    let mut pieces = Vec::new();
    let mut byte = 0;
    let mut character = 0;
    let (mut index, mut start) = (0, 0);
    for link in links {
        // Parser ranges are bytes; layout uses character positions. Walk ordered ranges and rows only once.
        let name = &text[link.span.clone()];
        let from = character + text[byte..link.span.start].chars().count();
        let end = from + name.chars().count();
        byte = link.span.end;
        character = end;
        pieces.clear();
        while let Some(row) = galley.rows.get(index) {
            let left = from.saturating_sub(start);
            let right = end.saturating_sub(start).min(row.char_count_excluding_newline());
            if left < right {
                let rect =
                    Rect::from_x_y_ranges(row.x_offset(left)..=row.x_offset(right), row.min_y()..=row.max_y());
                pieces.push(rect.translate(origin.to_vec2()));
            }
            if end < start + row.char_count_including_newline() {
                break;
            }
            start += row.char_count_including_newline();
            index += 1;
        }
        let Some(&first) = pieces.first() else { continue };
        let id = label.id.with(("link", link.span.start, link.url));
        let focus = ui.interact(first, id, Sense::focusable_noninteractive());
        focus.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, ui.is_enabled(), name));
        if focus.gained_focus() {
            focus.scroll_to_me(None);
        }
        let over = label
            .hover_pos()
            .is_some_and(|pos| pieces.iter().any(|rect| rect.contains(pos) && pos.x < rect.right()));
        if over || focus.has_focus() {
            for rect in &pieces {
                ui.painter().hline(
                    rect.x_range(),
                    rect.bottom() - 2.,
                    egui::Stroke::new(1_f32, ui.visuals().hyperlink_color),
                );
            }
        }
        if over {
            label
                .clone()
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(link.url);
        }
        let activate = focus.has_focus()
            && ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Space)
            });
        // The link shares its pointer target with selectable text. Expose its own action to
        // assistive technology without putting an extra pointer-sensitive widget over the label.
        let assist = focus.enabled()
            && ui
                .ctx()
                .accesskit_node_builder(id, |node| {
                    node.add_action(egui::accesskit::Action::Click);
                })
                .is_some()
            && ui.input(|i| i.has_accesskit_action_request(id, egui::accesskit::Action::Click))
            && ui.memory(|m| m.allows_interaction(ui.layer_id()));
        if activate || assist || over && (label.clicked() || label.clicked_with_open_in_background()) {
            // The workbench resolves local paths and blocks unsupported schemes after drawing the reply.
            ui.ctx().open_url(egui::OpenUrl::new_tab(link.url));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, FullOutput, OutputCommand, PointerButton, Pos2, RawInput, vec2};

    fn frame(ctx: &Context, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(196., 400.))),
            ..Default::default()
        };
        let text = "前言 [A short **heading** for a longer linked section about Z](one.md) 完 [B](two.md).";
        ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                super::super::markdown(ui, &mut Default::default(), text, None, |_, _, _| {})
            });
        })
    }

    fn destinations(output: FullOutput) -> Vec<String> {
        output
            .platform_output
            .commands
            .into_iter()
            .filter_map(|command| match command {
                OutputCommand::OpenUrl(url) => Some(url.url),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_wrapped_link_takes_clicks_on_each_line_but_never_a_drag_or_adjacent_text() {
        let ctx = Context::default();
        let output = frame(&ctx, vec![]);
        let shape = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().starts_with("前言") => Some(t),
                _ => None,
            })
            .unwrap();
        let point = |c| {
            for row in &shape.galley.rows {
                if let Some(glyph) = row.glyphs.iter().find(|g| g.chr == c) {
                    return shape.pos + row.pos.to_vec2() + glyph.logical_rect().center().to_vec2();
                }
            }
            panic!("missing {c}")
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let press = |pos| {
            frame(&ctx, vec![Event::PointerMoved(pos), button(pos, true)]);
        };
        let release = |pos| destinations(frame(&ctx, vec![button(pos, false)]));
        let click = |c| {
            let pos = point(c);
            press(pos);
            release(pos)
        };
        assert!(point('Z').y > point('A').y);
        assert_eq!(click('A'), ["one.md"]);
        assert_eq!(click('Z'), ["one.md"]);
        assert_eq!(click('B'), ["two.md"]);
        assert!(click('完').is_empty() && click('.').is_empty());
        press(point('A'));
        frame(&ctx, vec![Event::PointerMoved(point('Z'))]);
        assert!(release(point('Z')).is_empty());
        assert!(
            ctx.plugin::<egui::text_selection::LabelSelectionState>()
                .lock()
                .has_selection()
        );
    }

    #[test]
    fn assistive_activation_can_choose_an_inline_link_without_clicking_its_paragraph() {
        use egui::accesskit::{Action, ActionRequest, Role};
        let ctx = Context::default();
        ctx.enable_accesskit();
        let tree = frame(&ctx, vec![]).platform_output.accesskit_update.unwrap();
        let (target, link) = tree
            .nodes
            .into_iter()
            .find(|(_, n)| n.role() == Role::Link && n.label() == Some("B"))
            .unwrap();
        assert!(link.supports_action(Action::Click));
        let request = Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target,
            data: None,
        });
        assert_eq!(destinations(frame(&ctx, vec![request])), ["two.md"]);
        assert!(destinations(frame(&ctx, vec![])).is_empty());
    }

    #[test]
    fn tab_selects_the_link_in_text_order_and_enter_opens_only_the_focused_link() {
        let ctx = Context::default();
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, vec![]);
        for address in ["one.md", "two.md"] {
            frame(&ctx, vec![key(Key::Tab)]);
            frame(&ctx, vec![]);
            assert_eq!(destinations(frame(&ctx, vec![key(Key::Enter)])), [address]);
        }
    }
}
