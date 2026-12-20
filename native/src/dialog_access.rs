//! Keep system accessibility actions and focus inside the visible modal, like pointer input.
use eframe::egui::{
    self,
    accesskit::{NodeId, Role},
};
use std::collections::{HashMap, HashSet};

pub fn mark(ctx: &egui::Context, id: egui::Id, title: &str) {
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(egui::accesskit::Role::Dialog);
        node.set_label(title);
        node.set_modal();
    });
}

#[derive(Default)]
pub struct Scope {
    visible: Option<HashSet<NodeId>>,
    disabled_buttons: HashSet<NodeId>,
}

impl egui::Plugin for Scope {
    fn debug_name(&self) -> &'static str {
        "NOIC dialog accessibility"
    }

    fn input_hook(&mut self, input: &mut egui::RawInput) {
        input.events.retain(|event| match event {
            egui::Event::AccessKitActionRequest(req) => {
                !self.disabled_buttons.contains(&req.target)
                    && self.visible.as_ref().is_none_or(|nodes| nodes.contains(&req.target))
            }
            _ => true,
        });
    }

    fn output_hook(&mut self, output: &mut egui::FullOutput) {
        self.visible = None;
        let Some(tree) = &mut output.platform_output.accesskit_update else {
            return;
        };
        // egui sets the disabled flag but still offers focus and click. A queued action from a
        // disabled button must not fire when the next frame enables it.
        self.disabled_buttons.clear();
        for (id, node) in &mut tree.nodes {
            if node.role() == Role::Button && node.is_disabled() {
                self.disabled_buttons.insert(*id);
                node.clear_actions();
                // This version of the Linux AT-SPI adapter reports disabled buttons as enabled.
                #[cfg(target_os = "linux")]
                if let Some(label) = node.label() {
                    node.set_label(format!("{label}，不可用"));
                }
            }
        }
        let Some(root) = tree.tree.as_ref().map(|t| t.root) else {
            return;
        };
        // A field can disappear between a focus request and layout. AccessKit rejects an
        // entire window update if the focus points outside egui's complete tree.
        if tree.focus != root && !tree.nodes.iter().any(|(id, _)| *id == tree.focus) {
            tree.focus = root;
        }
        if !tree.nodes.iter().any(|(_, node)| node.is_modal()) {
            return;
        }
        // Retain the top dialog and any menus it opened above it, without sending
        // hidden transcripts to a screen reader.
        let nodes: HashMap<_, _> = tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
        let Some(window) = nodes.get(&root) else { return };
        let Some(first) = window
            .children()
            .iter()
            .rposition(|id| nodes.get(id).is_some_and(|n| n.is_modal()))
        else {
            return;
        };
        // The workbench window is drawn after settings, but remains underneath its backdrop.
        let children: Vec<_> = window.children()[first..]
            .iter()
            .copied()
            .filter(|id| {
                nodes
                    .get(id)
                    .is_some_and(|node| node.is_modal() || node.role() != Role::Window)
            })
            .collect();
        let mut pending = children.clone();
        let mut visible = HashSet::from([root]);
        while let Some(id) = pending.pop() {
            if visible.insert(id)
                && let Some(node) = nodes.get(&id)
            {
                pending.extend(node.children());
            }
        }
        if tree.focus == root || !visible.contains(&tree.focus) {
            tree.focus = children[0];
        }
        tree.nodes.retain_mut(|(id, node)| {
            if *id == root {
                node.set_children(children.clone());
            }
            visible.contains(id)
        });
        self.visible = Some(visible);
    }
}
