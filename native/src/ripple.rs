//! Native controls and theme colors matching the Freehand web UI in src/freehand/web/app.css.
use eframe::egui::{self, Align, Align2, Button, Color32, FontId, Frame, Layout, RichText, Stroke, Ui, vec2};

pub fn rgb(hex: u32) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub base: Color32,
    pub side: Color32,
    pub surface: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub tint: Color32,
    pub ink: Color32,
    pub soft: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub hover: Color32,
    pub code: Color32,
    pub grid: Color32,
    pub tile: Color32,
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        // Flatten translucent hover and press colors over the sidebar for opaque egui frames.
        let color = |light, night| rgb(if dark { night } else { light });
        Self {
            base: color(0xffffff, 0x0f0f11),
            side: color(0xf7f7f8, 0x141417),
            surface: color(0xffffff, 0x18181c),
            border: color(0xe4e4e7, 0x27272d),
            accent: color(0x6b3ff2, 0xa48bff),
            tint: color(0xe3e3e4, 0x2c2c2e),
            ink: color(0x18181b, 0xededef),
            soft: color(0x3f3f46, 0xc9c9cf),
            muted: color(0x63636d, 0x9b9ba4),
            faint: color(0xa1a1aa, 0x6b6b75),
            hover: color(0xececed, 0x222225),
            code: color(0xf6f6f7, 0x151518),
            grid: color(0xfafafa, 0x101012),
            tile: color(0xf7f7f8, 0x18181c),
        }
    }
}

pub fn palette(ui: &Ui) -> Palette {
    Palette::new(ui.visuals().dark_mode)
}

pub fn style(ctx: &egui::Context, dark: bool) -> Palette {
    ctx.plugin_or_default::<crate::dialog_access::Scope>();
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    let p = Palette::new(dark);
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = p.base;
    v.window_fill = p.tile;
    v.extreme_bg_color = p.code;
    v.faint_bg_color = p.surface;
    v.selection.bg_fill = p.base.lerp_to_gamma(p.accent, if dark { 0.22 } else { 0.14 });
    v.selection.stroke = Stroke::new(1_f32, p.accent);
    v.hyperlink_color = rgb(if dark { 0x00abc4 } else { 0x006a7d });
    v.warn_fg_color = rgb(if dark { 0xf3b765 } else { 0x8a4c14 });
    v.error_fg_color = rgb(if dark { 0xf87171 } else { 0xb42323 });
    v.weak_text_color = Some(p.muted);
    v.code_bg_color = p.code;
    let border = Stroke::new(1_f32, p.border);
    v.window_stroke = border;
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 5],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 62 } else { 24 }),
    };
    v.window_shadow = v.popup_shadow;
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = border;
    w.noninteractive.fg_stroke = Stroke::new(1_f32, p.ink);
    w.inactive.weak_bg_fill = p.surface;
    w.inactive.bg_fill = if dark { p.base } else { p.surface };
    w.inactive.fg_stroke = Stroke::new(1_f32, p.ink);
    // Keep unchecked checkboxes and framed controls distinct against modal surfaces.
    w.inactive.bg_stroke = Stroke::new(1_f32, if dark { rgb(0x525663) } else { rgb(0xc2c8d3) });
    w.hovered.weak_bg_fill = p.hover;
    w.hovered.bg_stroke = border;
    w.active.bg_stroke = Stroke::new(1_f32, p.muted);
    w.open.weak_bg_fill = p.tint;
    w.open.bg_stroke = border;
    w.active.weak_bg_fill = p.tint;
    for widget in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        widget.corner_radius = 7.into();
        widget.expansion = 0.;
    }
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(7., 7.);
        s.spacing.button_padding = vec2(9., 5.);
        s.spacing.interact_size = vec2(28., 28.);
        s.visuals.window_corner_radius = 14.into();
        for (key, size) in [
            (egui::TextStyle::Body, 15.),
            (egui::TextStyle::Button, 13.),
            (egui::TextStyle::Small, 12.),
            (egui::TextStyle::Heading, 18.),
        ] {
            s.text_styles.insert(key, FontId::proportional(size));
        }
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(13.));
    });
    p
}

pub fn sheet_frame(ctx: &egui::Context) -> Frame {
    let p = Palette::new(ctx.style().visuals.dark_mode);
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1_f32, p.border))
        .corner_radius(14)
        .shadow(ctx.style().visuals.popup_shadow)
        .inner_margin(22)
}

pub fn sheet_header(ui: &mut Ui, symbol: &str, title: &str) -> bool {
    let p = palette(ui);
    let close = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.;
            ui.add(icon(ui, symbol, p.muted, 18.));
            ui.label(RichText::new(title).size(16.).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| tool(ui, "close", "关闭"))
                .inner
        })
        .inner;
    ui.add_space(8.);
    close
}

/// Returns true on dismissal. The caller owns the draft and decides what can be discarded.
pub fn dialog(ctx: &egui::Context, symbol: &str, title: &str, width: f32, content: impl FnOnce(&mut Ui)) -> bool {
    let id = egui::Id::new(("ripple-dialog", title));
    let modal = egui::Modal::new(id)
        .area(egui::Modal::default_area(id).fade_in(false))
        .backdrop_color(Color32::from_black_alpha(if ctx.style().visuals.dark_mode {
            122
        } else {
            55
        }))
        .frame(sheet_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(width.min((ctx.content_rect().width() - 80.).max(1.)));
            let close = sheet_header(ui, symbol, title);
            content(ui);
            close
        });
    crate::dialog_access::mark(ctx, id, title);
    modal.inner || modal.should_close()
}

pub fn primary(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    let p = palette(ui);
    let (fill, ink) = if enabled { (p.ink, p.base) } else { (p.border, p.muted) };
    let button = Button::new(RichText::new(label).color(ink).strong())
        .min_size(vec2(76., 35.))
        .corner_radius(10)
        .fill(fill)
        .stroke(Stroke::NONE);
    ui.add_enabled(enabled, button)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub fn confirm_row(ui: &mut Ui, label: &str, enabled: bool) -> (bool, bool) {
    ui.add_space(12.);
    // A full-height row would retain the area's previous height even after the workspace shrinks.
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 35.),
        Layout::right_to_left(Align::Center),
        |ui| {
            let yes = primary(ui, label, enabled);
            let cancel = ui
                .add(Button::new("取消").min_size(vec2(66., 35.)).frame_when_inactive(false))
                .clicked();
            (yes, cancel)
        },
    )
    .inner
}

pub fn centered(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.vertical_centered(|ui| {
        let width = width.min(ui.available_width()).max(1.);
        ui.allocate_ui_with_layout(vec2(width, 0.), Layout::top_down(Align::Min), |ui| {
            ui.set_width(width);
            add(ui);
        });
    });
}

pub fn bar(ui: &mut Ui, fill: Color32, draw: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.spacing_mut().button_padding = vec2(6., 4.);
                ui.set_min_height(28.);
                draw(ui);
            });
        });
}

pub fn icon(ui: &Ui, name: &str, color: Color32, size: f32) -> egui::Image<'static> {
    let id = egui::Id::new(("ripple-glyph", name));
    let texture = ui
        .ctx()
        .data(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let path = glyph(name);
            let weight = if name == "more" { 3.5 } else { 1.6 };
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
                <path d="{path}" fill="none" stroke="white" stroke-width="{weight}"
                stroke-linecap="round" stroke-linejoin="round"/></svg>"#
            );
            let pixels = crate::kroki::svg(svg.as_bytes(), 2., None).expect("embedded icon");
            let texture = ui.ctx().load_texture(name, pixels, Default::default());
            ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
    egui::Image::new((texture.id(), vec2(size, size))).tint(color)
}

// Give symbol buttons and fields a stable spoken name even when their hint is no longer visible.
pub fn name_control(control: &egui::Response, label: &str) {
    control
        .ctx
        .accesskit_node_builder(control.id, |node| node.set_label(label));
}

pub fn tool(ui: &mut Ui, name: &str, title: &str) -> bool {
    let image = icon(ui, name, palette(ui).muted, 16.).alt_text(title);
    ui.add(Button::image(image).frame_when_inactive(false).min_size(vec2(28., 28.)))
        .on_hover_text(title)
        .clicked()
}

pub fn caption(ui: &Ui, name: &str, text: &str) -> Button<'static> {
    Button::image_and_text(icon(ui, name, palette(ui).ink, 15.), RichText::new(text).size(13.)).corner_radius(7)
}

pub fn nav(ui: &mut Ui, name: &str, title: &str, hint: &str, selected: bool) -> bool {
    let p = palette(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 36.), egui::Sense::click());
    let active = selected || r.hovered() || r.has_focus();
    if active {
        ui.painter()
            .rect_filled(rect, 8, if selected { p.tint } else { p.hover });
    }
    let left = rect.left_center();
    icon(ui, name, p.muted, 16.).paint_at(ui, egui::Rect::from_center_size(left + vec2(18., 0.), vec2(16., 16.)));
    ui.painter().text(
        left + vec2(36., 0.),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(13.5),
        if active { p.ink } else { p.soft },
    );
    ui.painter().text(
        rect.right_center() - vec2(10., 0.),
        Align2::RIGHT_CENTER,
        hint,
        FontId::proportional(11.5),
        p.muted,
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

pub fn glyph(name: &str) -> &'static str {
    match name {
        "git" => "M6 4v10M6 20a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM18 5v4q0 5-11 7",
        "new" | "plus" | "attach" => "M12 5v14M5 12h14",
        "chevron" => "M7 10l5 5 5-5",
        "more" => "M5 12h.01M12 12h.01M19 12h.01",
        "send" => "M12 20V4M5.75 10.25 12 4l6.25 6.25",
        "close" => "M6 6l12 12M18 6L6 18",
        "check" => "M5 12.5l4.5 4.5L19 7.5",
        "tune" => "M4 7h9M17 7h3M4 17h3M11 17h9M15 5a2 2 0 1 0 0 4 2 2 0 0 0 0-4M9 15a2 2 0 1 0 0 4 2 2 0 0 0 0-4",
        "search" => "M17.5 11a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0zM20 20l-4.4-4.4",
        "up" => "M7 14l5-5 5 5",
        "down" => "M7 10l5 5 5-5",
        "right" => "M10 7l5 5-5 5",
        "back" => "M15 6l-6 6 6 6",
        "external" => "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6",
        "sun" => {
            "M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM12 2.5v2M12 19.5v2M4.6 4.6L6 6M18 18l1.4 1.4M2.5,\
                 12h2M19.5 12h2M4.6 19.4L6 18M18 6l1.4-1.4"
        }
        "moon" => "M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z",
        "trash" => "M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3",
        "pencil" => "M4 20l4.5-1 10-10a2.1 2.1 0 0 0-3-3l-10 10L4 20zM14 7l3 3",
        "copy" => "M11 8h8q2 0 2 2v9q0 2-2 2h-8q-2 0-2-2v-9q0-2 2-2ZM5 16q-2 0-2-2V5q0-2 2-2h9q2 0 2 2",
        "download" => "M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5",
        "side" => "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2ZM9 4v16",
        "file" => "M7 3h7l4 4v14H7zM14 3v4h4",
        "folder" => "M3 18V6q0-2 2-2h4l2.5 3H19q2 0 2 2v9q0 2-2 2H5q-2 0-2-2Z",
        "refresh" => "M20 5v5h-5M20 10a8 8 0 1 0-1 7",
        "panel" => "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2ZM15 4v16",
        "code" => "M6.5 7 2 12l4.5 5M17.5 7l4.5 5-4.5 5M14 4l-4 16",
        "gear" => {
            "M10.2 5.3L10.6 2.9h2.8l.4 2.4L15.5 6l1.9-1.4 2 2L18 8.5l.7 1.7 2.4.4v2.8l-2.4.4-.7 1\
                .7 1.4 1.9-2 2L15.5 18l-1.7.7-.4 2.4h-2.8l-.4-2.4L8.5 18l-1.9 1.4-2-2L6 15.5l-.7-1.7\
                -2.4-.4v-2.8l2.4-.4.7-1.7-1.4-1.9 2-2L8.5 6zM15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0z"
        }
        "inbox" => "M4 13h4.5l1.5 2.5h4l1.5-2.5H20M4 13l2.5-8h11L20 13v6H4z",
        "wrap" => "M4 6h16M4 12h12.5a3 3 0 0 1 0 6H13M15 16l-2 2 2 2M4 18h5",
        "checkCircle" => "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM8.5 12.5l2.5 2.5 4.5-5",
        "flow" => "M9 3h6v5H9zM3 16h6v5H3zM15 16h6v5h-6zM12 8v4M6 16v-4h12v4",
        "expand" => "M4 10V4h6M14 4h6v6M20 14v6h-6M10 20H4v-6",
        "shrink" => "M4 10h6V4M14 4v6h6M20 14h-6v6M10 20v-6H4",
        "chat" => "M20.5 11.5A8.5 8.5 0 0 1 8.1 19l-5 1.6 1.6-5A8.5 8.5 0 1 1 20.5 11.5Z",
        "minus" => "M5 12h14",
        "pointer" => "M4 3l15 9-7 1.6L9.5 21Z",
        "connect" => "M5 6h9a5 5 0 0 1 5 5v7M15 15l4 4 4-4M2 3h5v5H2Z",
        "undo" => "M4 10h11a5.5 5.5 0 0 1 0 11h-4M10 4l-6 6 6 6",
        "redo" => "M20 10H9a5.5 5.5 0 0 0 0 11h4M14 4l6 6-6 6",
        "layers" => "m3 8 9-5 9 5-9 5ZM3 12l9 5 9-5M3 16l9 5 9-5",
        "keyboard" => {
            "M3 5h18v14H3zM6 9h.2M10 9h.2M14 9h.2M18 9h.2M6 12h.2M10 12h.2M14 12h.2M18 12h.2M9 15\
                h6"
        }
        "paperclip" => "M20 11 11 20A5.6 5.6 0 0 1 3 12L13 2a4 4 0 0 1 6 6L9 18a2.2 2.2 0 0 1-3-3l9-9",
        "receipt" => "M5 21V3l3.5 2L12 3l3.5 2L19 3v18l-3.5-2-3.5 2-3.5-2ZM9 10h6M9 14h4",
        "card" => "M4 5h16q1 0 1 2v10q0 2-2 2H5q-2 0-2-2V7q0-2 1-2ZM3 10h18M7 15h3",
        _ => "M5 5h14v14H5z",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel_delta(a: Color32, b: Color32) -> i32 {
        (i32::from(a.r()) - i32::from(b.r())).abs()
            + (i32::from(a.g()) - i32::from(b.g())).abs()
            + (i32::from(a.b()) - i32::from(b.b())).abs()
    }

    #[test]
    fn confirmations_shrink_to_fit_after_a_window_or_zoom_change() {
        let ctx = egui::Context::default();
        style(&ctx, true);
        for size in [vec2(1180., 900.), vec2(533., 353.), vec2(1000., 750.)] {
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            for _ in 0..4 {
                let input = egui::RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    dialog(ctx, "file", "Check", 606., |ui| {
                        ui.add_space((size.y - 252.).clamp(62., 400.));
                        ui.label("Check both versions");
                        confirm_row(ui, "Apply", true);
                    });
                });
            }
            let bounds = ctx.memory(|m| m.area_rect(m.top_modal_layer().unwrap().id)).unwrap();
            assert!(viewport.contains_rect(bounds), "{bounds:?} outside {viewport:?}");
            assert!(viewport.center().distance(bounds.center()) < 2.);
        }
    }

    #[test]
    fn status_text_and_links_remain_legible_on_panels_and_selected_rows() {
        let luminance = |color: Color32| {
            let c = egui::Rgba::from(color);
            0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b()
        };
        for dark in [true, false] {
            let ctx = egui::Context::default();
            let p = style(&ctx, dark);
            let v = &ctx.style().visuals;
            for bg in [p.base, p.side, p.surface, p.code, p.hover, p.tint, v.selection.bg_fill] {
                for fg in [
                    p.ink,
                    p.soft,
                    p.muted,
                    p.accent,
                    v.warn_fg_color,
                    v.error_fg_color,
                    v.hyperlink_color,
                ] {
                    let (a, b) = (luminance(fg), luminance(bg));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(ratio >= 4.5, "{fg:?} on {bg:?} has {ratio:.2}:1 contrast");
                }
            }
        }
    }

    #[test]
    fn inactive_checkbox_border_is_visible_on_modal_surfaces_in_both_themes() {
        for dark in [true, false] {
            let ctx = egui::Context::default();
            let p = style(&ctx, dark);
            let stroke = ctx.style().visuals.widgets.inactive.bg_stroke;
            assert!(stroke.width >= 1., "dark={dark} missing inactive border");
            assert!(
                channel_delta(stroke.color, p.surface) >= 60,
                "dark={dark} low checkbox border contrast: {:?} on {:?}",
                stroke.color,
                p.surface
            );
        }
    }
}
