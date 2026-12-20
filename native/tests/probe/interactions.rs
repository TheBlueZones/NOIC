//! Exercise rendered controls and the messages the client sends to the local service.
use super::{tests::test_app, *};
use egui::{Event, Modifiers, Pos2, RawInput, Rect};

struct View(Vec<(String, Rect)>);

impl View {
    fn get(&self, label: &str) -> Rect {
        self.0
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("missing {label}: {:?}", self.0))
            .1
    }

    fn has(&self, label: &str) -> bool {
        self.0.iter().any(|(s, _)| s.contains(label))
    }
}

fn frame(ctx: &Context, app: &mut App, events: Vec<Event>) -> View {
    frame_at(ctx, app, events, vec2(1180., 1040.))
}

fn frame_at(ctx: &Context, app: &mut App, events: Vec<Event>, size: egui::Vec2) -> View {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        app.updates(ctx);
        app.preference_keys(ctx);
        app.workspace(ctx);
    });
    let textures = ctx.tex_manager();
    let textures = textures.read();
    View(
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
                egui::Shape::Rect(ref r)
                    if r.fill == app.palette.accent.gamma_multiply(0.25) && s.clip_rect.intersects(r.rect) =>
                {
                    Some(("@find-match".into(), r.rect.intersect(s.clip_rect)))
                }
                egui::Shape::Rect(ref r) if r.fill == app.palette.tint && (r.rect.height() - 32.).abs() < 1. => {
                    Some(("@selected-session".into(), r.rect))
                }
                egui::Shape::Rect(ref r) if r.rect.size() == vec2(8., 8.) && r.fill == app.palette.base => {
                    Some(("@stop".into(), r.rect))
                }
                egui::Shape::Mesh(_) | egui::Shape::Rect(_)
                    if s.shape.texture_id() != egui::TextureId::default() =>
                {
                    let tex = textures.meta(s.shape.texture_id())?;
                    Some((format!("@{}", tex.name), s.shape.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect(),
    )
}

fn click(ctx: &Context, app: &mut App, pos: Pos2) -> View {
    click_at(ctx, app, pos, vec2(1180., 1040.))
}

fn click_at(ctx: &Context, app: &mut App, pos: Pos2, size: egui::Vec2) -> View {
    let button = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame_at(ctx, app, vec![Event::PointerMoved(pos), button(true)], size);
    frame_at(ctx, app, vec![button(false)], size);
    frame_at(ctx, app, vec![], size)
}

fn demo(history: Value) -> Value {
    json!({"state":{"id":"s1","busy":false},"history":history})
}

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[path = "accessibility.rs"]
mod accessibility;

#[path = "activity.rs"]
mod activity_log;

#[path = "folders.rs"]
mod folders;

#[path = "interactions/archive_and_trash.rs"]
mod archive_and_trash;

#[path = "interactions/close_and_focus.rs"]
mod close_and_focus;

#[path = "interactions/composer.rs"]
mod composer;

#[path = "interactions/draft_controls.rs"]
mod draft_controls;

#[path = "interactions/files_and_changes.rs"]
mod files_and_changes;

#[path = "interactions/find_in_chat.rs"]
mod find_in_chat;

#[path = "interactions/model_picker.rs"]
mod model_picker;

#[path = "interactions/navigation.rs"]
mod navigation;

#[path = "interactions/preferences_and_login.rs"]
mod preferences_and_login;

#[path = "interactions/reading.rs"]
mod reading;

#[path = "interactions/sending.rs"]
mod sending;

#[path = "interactions/switching_sessions.rs"]
mod switching_sessions;

#[path = "interactions/turn_results.rs"]
mod turn_results;
