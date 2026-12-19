use super::{Card, CopyState, bar, palette, ripple, tool};
use crate::{
    drawings::Drawings,
    flow::{self, Graph},
};
use eframe::egui::{self, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

pub fn grid(ui: &Ui, rect: Rect) {
    let p = palette(ui);
    let paint = ui.painter_at(rect);
    let clip = rect.intersect(paint.clip_rect());
    if !clip.is_positive() {
        return;
    }
    let shade = p.border.gamma_multiply(0.53);
    let mut x = rect.left() + 13.;
    while x < rect.right() - 4. {
        let mut y = rect.top() + 11.;
        while y < rect.bottom() - 4. {
            if clip.contains(pos2(x, y)) {
                paint.circle_filled(pos2(x, y), 0.73, shade);
            }
            y += 19.;
        }
        x += 19.;
    }
}

struct Drag {
    id: String,
    start: Pos2,
    origin: Pos2,
    scale: f32,
}

pub(super) struct Canvas {
    zoom: f32,
    offset: Vec2,
    selected: Option<String>,
    label: String,
    drag: Option<Drag>,
    from: Option<String>,
    properties: bool,
}
impl Default for Canvas {
    fn default() -> Self {
        Self {
            zoom: 1.,
            offset: Vec2::ZERO,
            selected: None,
            label: String::new(),
            drag: None,
            from: None,
            properties: false,
        }
    }
}

impl Canvas {
    fn select(&mut self, node: &flow::Node) {
        self.label = node.label.clone();
        self.selected = Some(node.id.clone());
    }

    fn properties(&mut self, ui: &mut Ui, graph: &Graph, card: &mut Card, next: &mut CopyState) {
        let Some(index) = graph.nodes.iter().position(|n| Some(&n.id) == self.selected.as_ref()) else {
            return;
        };
        let node = &graph.nodes[index];
        let p = palette(ui);
        ui.spacing_mut().item_spacing.y = 12.;
        ui.horizontal(|ui| {
            ui.strong("节点属性");
            super::right(ui, |ui| {
                if tool(ui, "close", "收起属性") {
                    self.properties = false;
                }
            });
        });
        ui.separator();
        let name = ui.small("文字");
        let response = ui
            .add(egui::TextEdit::singleline(&mut self.label).desired_width(f32::INFINITY))
            .labelled_by(name.id);
        if response.changed() {
            match graph.rename(index, &self.label, &mut next.source) {
                Ok(()) => card.error.clear(),
                Err(message) => card.error = message,
            }
        } else if !response.has_focus() && self.label != node.label {
            self.label = node.label.clone();
        }
        ui.small("形状");
        let mut style = next.layout.nodes.get(&node.id).cloned().unwrap_or_default();
        if node.diamond {
            ui.label("判断菱形");
        } else {
            egui::ComboBox::from_id_salt("shape")
                .selected_text(if style.square { "矩形" } else { "圆角矩形" })
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut style.square, false, "圆角矩形");
                    ui.selectable_value(&mut style.square, true, "矩形");
                });
        }
        ui.small("配色");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            for (i, hex) in flow::colors(ui.visuals().dark_mode).iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(26., 28.), Sense::click());
                let color = ripple::rgb(u32::from_str_radix(&hex[1..], 16).unwrap());
                ui.painter().circle_filled(rect.center(), 10., color);
                let selected = style.color == Some(i);
                r.widget_info(|| {
                    let label = ["蓝色", "青色", "紫色", "红色", "金色", "灰色"][i];
                    egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, label)
                });
                if selected || r.hovered() || r.has_focus() {
                    ui.painter()
                        .circle_stroke(rect.center(), 12., Stroke::new(1_f32, color));
                }
                if r.clicked() {
                    style.color = Some(i);
                }
            }
        });
        if ui.small_button("恢复节点样式").clicked() {
            style = flow::Style::default();
        }
        if style == flow::Style::default() {
            next.layout.nodes.remove(&node.id);
        } else {
            next.layout.nodes.insert(node.id.clone(), style);
        }
        ui.separator();
        ui.strong("连线");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut next.layout.straight, false, "曲线");
            ui.selectable_value(&mut next.layout.straight, true, "直线");
        });
        ui.checkbox(&mut next.layout.hide_arrows, "隐藏箭头");
        ui.separator();
        if ui
            .add(ripple::caption(ui, "refresh", "自动布局").fill(p.tint))
            .clicked()
        {
            for style in next.layout.nodes.values_mut() {
                style.at = None;
            }
            self.fit();
        }
        ui.small("文字与源码同步。布局和颜色保存在本地副本中。");
    }

    fn fit(&mut self) {
        self.zoom = 1.;
        self.offset = Vec2::ZERO;
    }

    fn toolbar(&mut self, ui: &mut Ui, graph: Option<&Graph>, next: &mut CopyState) {
        let p = palette(ui);
        bar(ui, p.base, |ui| {
            if let Some(graph) = graph {
                if tool(ui, "pointer", "选择节点") {
                    self.from = None;
                }
                if tool(ui, "plus", "新增节点") {
                    let name = (1..)
                        .map(|i| format!("N{i}"))
                        .find(|id| !graph.nodes.iter().any(|n| n.id == *id))
                        .unwrap();
                    let line = format!("\n    {name}[新节点]\n");
                    if Graph::parse(&format!("{}{line}", next.source)).is_some() {
                        next.source.push_str(&line);
                        self.selected = Some(name);
                        self.properties = true;
                        self.label = "新节点".into();
                        self.fit();
                    }
                }
                if tool(ui, "connect", "从选中节点连到另一节点") {
                    self.from = if self.from.is_some() {
                        None
                    } else {
                        self.selected.clone()
                    };
                }
                if self.from.is_some() {
                    ui.small("点选终点");
                } else if tool(ui, "gear", "节点属性") {
                    self.properties = !self.properties;
                }
            } else if ui.available_width() > 370. {
                ui.small("拖动画布 · 修改源码后预览");
            }
            super::right(ui, |ui| {
                if tool(ui, "expand", "适应画布") {
                    self.fit();
                }
                if tool(ui, "plus", "放大") {
                    self.zoom = (self.zoom * 1.2).min(5.);
                }
                ui.monospace(format!("{:3.0}%", self.zoom * 100.));
                if tool(ui, "minus", "缩小") {
                    self.zoom = (self.zoom / 1.2).max(0.15);
                }
            });
        });
    }

    fn interact(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        graph: &Graph,
        target: Rect,
        card: &mut Card,
        next: &mut CopyState,
    ) {
        let p = palette(ui);
        let scene = graph.scene(&card.copy.layout, ui.visuals().dark_mode);
        let to_screen = egui::emath::RectTransform::from_to(scene.view, target);
        let painter = ui.painter_at(rect);
        for (node, bounds) in graph.nodes.iter().zip(scene.bounds) {
            let box_rect = to_screen.transform_rect(bounds);
            let hit = rect.intersect(box_rect);
            if !hit.is_positive() {
                continue;
            }
            let r = ui
                .interact(hit, ui.id().with(("node", &node.id)), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::Grab);
            r.widget_info(|| {
                let label = format!("节点 {}，{}", node.id, node.label);
                egui::WidgetInfo::selected(
                    egui::WidgetType::Button,
                    true,
                    self.selected.as_ref() == Some(&node.id),
                    label,
                )
            });
            if r.clicked() || r.drag_started() {
                if let Some(start) = self.from.take()
                    && start != node.id
                {
                    let line = format!("\n    {start} --> {}\n", node.id);
                    if Graph::parse(&format!("{}{line}", next.source)).is_some() {
                        next.source.push_str(&line);
                    } else {
                        card.error = "当前可视化布局不支持环路，可在源码中连接".into();
                    }
                }
                self.select(node);
                // Enter, Space and assistive activation have no double-click equivalent.
                if r.double_clicked() || (r.clicked() && !r.clicked_by(egui::PointerButton::Primary)) {
                    self.properties = true;
                }
            }
            if r.drag_started() {
                self.drag = Some(Drag {
                    id: node.id.clone(),
                    start: bounds.center(),
                    origin: ui.input(|i| i.pointer.press_origin()).unwrap_or(box_rect.center()),
                    scale: target.width() / scene.view.width(),
                });
            }
            let mut highlight = box_rect;
            if let Some(drag) = self.drag.as_ref()
                && drag.id == node.id
            {
                // drag_delta omits motion below the drag threshold and on the release frame.
                let delta = ui.input(|i| i.pointer.interact_pos()).unwrap_or(drag.origin) - drag.origin;
                highlight = highlight.translate(delta);
                if r.drag_stopped() {
                    let pos = drag.start + delta / drag.scale;
                    next.layout.move_node(&node.id, pos);
                    self.drag = None;
                }
            }
            if r.hovered() || r.has_focus() || self.selected.as_ref() == Some(&node.id) {
                let selected = highlight.expand(4.);
                painter.rect_stroke(selected, 4, Stroke::new(1_f32, p.accent), egui::StrokeKind::Outside);
                for point in [selected.min, selected.max, selected.left_bottom(), selected.right_top()] {
                    painter.circle_filled(point, 2.8, p.accent);
                }
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        card: &mut Card,
        drawings: &mut Drawings,
        next: &mut CopyState,
        height: f32,
        full: bool,
    ) {
        let p = palette(ui);
        let graph = card.graph();
        if let Some(g) = &graph
            && !g.nodes.iter().any(|n| Some(&n.id) == self.selected.as_ref())
        {
            self.select(&g.nodes[0]);
            self.from = None;
        }
        let w = ui.available_width();
        let (area, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
        let mut region = ui.new_child(egui::UiBuilder::new().max_rect(area));
        region.set_clip_rect(area.intersect(ui.clip_rect()));
        if let Some(g) = graph.as_ref()
            && (self.properties || (full && self.selected.is_some()))
        {
            if full
                && !self.properties
                && region.data(|m| m.get_temp::<bool>(region.id().with("seen"))) != Some(true)
            {
                self.properties = true;
                region.data_mut(|m| m.insert_temp(region.id().with("seen"), true));
            }
            if self.properties {
                let wf = if w < 650. { w } else { 262. };
                egui::SidePanel::right("node-style")
                    .exact_width(wf)
                    .resizable(false)
                    .frame(egui::Frame::new().fill(p.base).inner_margin(19))
                    .show_inside(&mut region, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| self.properties(ui, g, card, next));
                    });
                if w < 650. {
                    return;
                }
            }
        }
        let rect = region.available_rect_before_wrap();
        if rect.height() < 60. {
            return;
        }
        let mut toolbar = region.new_child(
            egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(rect.left(), rect.bottom() - 44.), rect.max)),
        );
        self.toolbar(&mut toolbar, graph.as_ref(), next);
        let rect = Rect::from_min_max(rect.min, rect.max - vec2(0., 44.));
        region.painter().rect_filled(rect, 0, p.grid);
        grid(&region, rect);
        let drag = region.interact(rect, region.id().with("pan"), Sense::drag());
        if drag.dragged() {
            self.offset += drag.drag_delta();
        }
        if drag.hovered() {
            self.zoom = (self.zoom * region.input(|i| i.zoom_delta())).clamp(0.15, 5.);
        }
        let drawing = card.drawing(ui.visuals().dark_mode).unwrap();
        if let Some(target) = card.paint(&mut region, rect, drawings, &drawing, self.zoom, self.offset)
            && let Some(g) = graph.as_ref()
        {
            self.interact(&mut region, rect, g, target, card, next);
        }
    }
}

#[cfg(feature = "window-test")]
impl Canvas {
    pub(super) fn probe_select(&mut self) {
        self.selected = Some("C".into());
        self.label = "原路退款".into();
        self.properties = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, PointerButton, RawInput};

    #[test]
    fn assistive_controls_select_a_node_and_change_its_color_without_modifying_source() {
        use egui::accesskit::{Action, ActionRequest, Role};
        let ctx = Context::default();
        ctx.enable_accesskit();
        let dir = tempfile::tempdir().unwrap();
        let source = "flowchart LR\nA[申请] --> B[审核] --> C[完成]";
        let key = super::super::Key::new("chat", 0, 0, "mermaid", source);
        let mut card = Card::load(dir.path(), key, "mermaid", source);
        let mut next = card.copy.clone();
        let graph = card.graph().unwrap();
        let mut canvas = Canvas::default();
        let mut render = |events| {
            let input = RawInput {
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let target = Rect::from_min_size(pos2(10., 10.), vec2(610., 150.));
                    canvas.interact(ui, target, &graph, target, &mut card, &mut next);
                    ui.add_space(165.);
                    if canvas.properties {
                        canvas.properties(ui, &graph, &mut card, &mut next);
                    }
                });
            })
            .platform_output
            .accesskit_update
            .unwrap()
        };
        let click = |tree: &egui::accesskit::TreeUpdate, name: &str| {
            let &(target, _) = tree
                .nodes
                .iter()
                .find(|(_, n)| {
                    n.role() == Role::Button && n.label() == Some(name) && n.supports_action(Action::Click)
                })
                .unwrap_or_else(|| panic!("missing {name}"));
            Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target,
                data: None,
            })
        };
        let tree = render(vec![]);
        let node = render(vec![click(&tree, "节点 B，审核")]);
        render(vec![click(&node, "紫色")]);
        assert_eq!(canvas.selected.as_deref(), Some("B"));
        assert_eq!(next.layout.nodes["B"].color, Some(2));
        assert_eq!(next.source, source);
    }

    #[test]
    fn dragging_a_node_tracks_the_pointer_at_zoom_and_does_not_change_source() {
        let root = tempfile::tempdir().unwrap();
        let source = "flowchart LR\nA[申请] --> B[审核] --> C[完成]";
        let key = super::super::Key::new("chat", 0, 0, "mermaid", source);
        let mut card = Card::load(root.path(), key, "mermaid", source);
        let mut next = card.copy.clone();
        let graph = card.graph().unwrap();
        let scene = graph.scene(&next.layout, true);
        let center = scene.bounds[1].center();
        let size = scene.view.size() * 1.5;
        let target = Rect::from_min_size(pos2(20., 20.), size);
        let start = egui::emath::RectTransform::from_to(scene.view, target) * center;
        let end = start + vec2(60., 30.);
        let ctx = Context::default();
        let mut canvas = Canvas::default();
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for events in [
            vec![],
            vec![Event::PointerMoved(start), button(start, true)],
            vec![Event::PointerMoved(start + vec2(2., 1.))],
            vec![Event::PointerMoved(start + vec2(30., 20.))],
            vec![Event::PointerMoved(end), button(end, false)],
        ] {
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.interact(target, ui.id().with("pan"), Sense::drag());
                        canvas.interact(ui, target, &graph, target, &mut card, &mut next);
                    });
                },
            );
        }
        assert_eq!(next.source, source);
        assert_eq!(next.layout.nodes.len(), 1);
        assert_eq!(next.layout.nodes["B"].at, Some([center.x + 40., center.y + 20.]));
        assert!(canvas.drag.is_none());
        let saved = serde_json::to_string(&next.layout).unwrap();
        let loaded = serde_json::from_str(&saved).unwrap();
        let moved = graph.scene(&loaded, true);
        assert_eq!(moved.bounds[2], scene.bounds[2]);
    }
}
