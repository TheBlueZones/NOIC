//! Keyboard submission for plain text fields and the composer.
use eframe::egui::{self, Context, Key};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    Plain,
    Command,
}

pub fn enter(ctx: &Context, input: egui::Id, focused: bool) -> Option<Enter> {
    take_enter(ctx, input, focused, egui::Popup::is_any_open(ctx))
}

pub fn enter_in_menu(ctx: &Context, input: egui::Id) -> bool {
    take_enter(ctx, input, ctx.memory(|m| m.has_focus(input)), false) == Some(Enter::Plain)
}

fn take_enter(ctx: &Context, input: egui::Id, focused: bool, popup_blocks: bool) -> Option<Enter> {
    use egui::{Event, ImeEvent, Modifiers};
    let ime = input.with("preedit");
    if !focused {
        ctx.data_mut(|d| d.remove::<bool>(ime));
        return None;
    }
    // The Enter that commits a candidate can arrive with the commit or one frame earlier.
    let mut composing = ctx.data(|d| d.get_temp::<bool>(ime)).unwrap_or(false);
    let mut blocked = composing || popup_blocks || ctx.memory(|m| m.top_modal_layer().is_some());
    let mut submit = None;
    ctx.input_mut(|i| {
        i.events.retain(|event| {
            match event {
                Event::Ime(event) => {
                    composing = matches!(event, ImeEvent::Preedit(mark) if !mark.is_empty());
                    blocked |= composing || matches!(event, ImeEvent::Commit(_));
                }
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } if modifiers.matches_exact(Modifiers::NONE) || modifiers.matches_exact(Modifiers::COMMAND) => {
                    if !repeat {
                        submit = Some(if modifiers.command {
                            Enter::Command
                        } else {
                            Enter::Plain
                        });
                    }
                    return false;
                }
                _ => {}
            }
            true
        });
    });
    ctx.data_mut(|d| d.insert_temp(ime, composing));
    submit.filter(|_| !blocked)
}
