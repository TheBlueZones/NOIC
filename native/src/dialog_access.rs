//! Keep system accessibility actions and focus inside the visible modal, like pointer input.
use eframe::egui::{self, accesskit::NodeId};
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
}

impl egui::Plugin for Scope {
    fn debug_name(&self) -> &'static str {
        "NOIC dialog accessibility"
    }

    fn input_hook(&mut self, input: &mut egui::RawInput) {
        if let Some(visible) = &self.visible {
            input.events.retain(|event| {
                !matches!(event, egui::Event::AccessKitActionRequest(req) if !visible.contains(&req.target))
            });
        }
    }

    fn output_hook(&mut self, output: &mut egui::FullOutput) {
        self.visible = None;
        let Some(tree) = &mut output.platform_output.accesskit_update else {
            return;
        };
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
        let children = window.children()[first..].to_vec();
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
