use super::*;

#[derive(Default)]
pub(super) enum Next {
    #[default]
    None,
    Requested(egui::Id),
    AfterModal(egui::Id),
}

fn input() -> egui::Id {
    egui::Id::new("input-message")
}

impl App {
    pub(super) fn restore_focus(&mut self, id: egui::Id) {
        self.next_focus = Next::Requested(id);
    }

    pub(super) fn focus_chat(&mut self) {
        self.restore_focus(input());
    }

    pub(super) fn focus_after_receipt(&mut self, ctx: &Context) {
        // A slow POST can finish after the user has already started searching or editing elsewhere.
        if self.accepts_drop(ctx) && ctx.memory(|m| m.focused().is_none() || m.has_focus(input())) {
            self.focus_chat();
        }
    }

    pub(super) fn apply_focus(&mut self, ctx: &Context) {
        let request = std::mem::take(&mut self.next_focus);
        let id = match request {
            Next::None => return,
            Next::Requested(id) | Next::AfterModal(id) => id,
        };
        if ctx.memory(|m| m.top_modal_layer().is_some()) {
            // egui remembers the dismissed modal for one frame. If another dialog remains open,
            // leave it in charge instead of continuously repainting the background.
            if matches!(request, Next::Requested(_)) {
                self.next_focus = Next::AfterModal(id);
                ctx.request_repaint();
            }
            return;
        }
        // A click or a keyboard shortcut during the deferred frame takes priority.
        if matches!(request, Next::AfterModal(_)) && ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        if id != input() || (self.accepts_drop(ctx) && !self.library.open) {
            ctx.memory_mut(|m| m.request_focus(id));
        }
    }
}
