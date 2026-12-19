//! Lossless editing is deliberately restricted to simple Mermaid flows. Richer grammars
//! stay with the general renderer; never round-trip unknown syntax through a smaller AST.
use eframe::egui::{Pos2, Rect, pos2, vec2};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::ops::Range;
use std::sync::LazyLock;

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub nodes: BTreeMap<String, Style>,
    pub straight: bool,
    pub hide_arrows: bool,
    #[serde(default)]
    adaptive_positions: bool,
}

impl Layout {
    // Positions saved before adaptive spacing are absolute and can share a diagram with auto-placed nodes.
    fn legacy_positions(&self) -> bool {
        !self.adaptive_positions && self.nodes.values().any(|style| style.at.is_some())
    }

    pub fn move_node(&mut self, id: &str, point: Pos2) {
        self.adaptive_positions = !self.legacy_positions();
        self.nodes.entry(id.to_owned()).or_default().at = Some([point.x, point.y]);
    }
}

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub at: Option<[f32; 2]>,
    pub color: Option<usize>,
    pub square: bool,
}

pub struct Node {
    pub id: String,
    pub label: String,
    pub diamond: bool,
    span: Range<usize>,
    level: usize,
}

struct Edge {
    from: usize,
    to: usize,
    label: String,
}

impl Edge {
    fn label_width(&self) -> f32 {
        if self.label.is_empty() {
            0.
        } else {
            14. * self.label.chars().count() as f32 + 10.
        }
    }
}

pub struct Graph {
    pub nodes: Vec<Node>,
    edges: Vec<Edge>,
    horizontal: bool,
}

pub struct Scene {
    pub xml: String,
    pub view: Rect,
    pub bounds: Vec<Rect>,
}

pub fn colors(dark: bool) -> [&'static str; 6] {
    if dark {
        ["#a9caff", "#96dacb", "#c2b4f4", "#efaca4", "#e1c183", "#a9b0bd"]
    } else {
        ["#3868b4", "#218477", "#7255ac", "#b84c41", "#906412", "#566274"]
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

impl Graph {
    pub fn parse(source: &str) -> Option<Self> {
        static NODE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"^([A-Za-z_][a-zA-Z_0-9]*)(\[[^\[\]]+\]|\{[^\{\}]+\}|\([^()]+\))?"#).unwrap()
        });
        if source.len() > 65536 {
            return None;
        }
        let mut lines = source
            .split(['\n', ';'])
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("%%"));
        let mut head = lines.next()?.split_whitespace();
        if !matches!(head.next()?, "flowchart" | "graph") {
            return None;
        }
        let horizontal = match head.next()? {
            "LR" => true,
            "TB" | "TD" => false,
            _ => return None,
        };
        if head.next().is_some() {
            return None;
        }
        let mut graph = Graph {
            nodes: vec![],
            edges: vec![],
            horizontal,
        };
        for mut rest in lines {
            let mut previous = None;
            loop {
                let captures = NODE.captures(rest)?;
                let id = &captures[1];
                let whole = captures.get(0)?;
                let end = rest.as_ptr() as usize - source.as_ptr() as usize + whole.end();
                let index = if let Some(i) = graph.nodes.iter().position(|n| n.id == id) {
                    i
                } else {
                    graph.nodes.push(Node {
                        id: id.into(),
                        label: id.into(),
                        diamond: false,
                        span: end..end,
                        level: 0,
                    });
                    graph.nodes.len() - 1
                };
                if let Some(m) = captures.get(2) {
                    let node = &mut graph.nodes[index];
                    if !node.span.is_empty() {
                        return None;
                    }
                    node.diamond = m.as_str().starts_with('{');
                    node.span = end - m.len() + 1..end - 1;
                    let label = &source[node.span.clone()];
                    if label.starts_with('"') && label.ends_with('"') && label.len() >= 2 {
                        node.span.start += 1;
                        node.span.end -= 1;
                    }
                    node.label = source[node.span.clone()].into();
                    if node.label.is_empty()
                        || node.label.chars().count() > 36
                        || node.label.contains(['<', '>', '"', '`'])
                    {
                        return None;
                    }
                }
                if let Some((from, label)) = previous.take() {
                    graph.edges.push(Edge { from, to: index, label });
                }
                if graph.nodes.len() > 48 || graph.edges.len() > 72 {
                    return None;
                }
                rest = rest[whole.end()..].trim_start();
                if rest.is_empty() {
                    break;
                }
                rest = rest.strip_prefix("-->")?.trim_start();
                let label = if let Some(tag) = rest.strip_prefix('|') {
                    let (label, tail) = tag.split_once('|')?;
                    rest = tail.trim_start();
                    if label.chars().count() > 10 {
                        return None;
                    }
                    label.into()
                } else {
                    String::new()
                };
                previous = Some((index, label));
            }
        }
        if graph.nodes.is_empty() {
            return None;
        }
        // Longest paths assign columns regardless of statement order. A cycle needs the general renderer.
        for _ in 0..graph.nodes.len() {
            let mut changed = false;
            for edge in &graph.edges {
                let rank = graph.nodes[edge.from].level + 1;
                if graph.nodes[edge.to].level < rank {
                    graph.nodes[edge.to].level = rank;
                    changed = true;
                }
            }
            if !changed {
                return Some(graph);
            }
        }
        None
    }

    pub fn rename(&self, index: usize, label: &str, source: &mut String) -> Result<(), String> {
        let label = label.trim();
        if label.is_empty()
            || label.chars().count() > 36
            || label.contains(['[', ']', '{', '}', '(', ')', '\n', '\r', '"', ';', '<', '>', '`'])
        {
            return Err("请输入 1–36 个字符的纯文本标签".into());
        }
        let n = &self.nodes[index];
        let next = if n.span.is_empty() {
            format!("[{label}]")
        } else {
            label.to_owned()
        };
        source.replace_range(n.span.clone(), &next);
        Ok(())
    }

    fn bounds(&self, layout: &Layout) -> Vec<Rect> {
        let width = self
            .nodes
            .iter()
            .map(|n| n.label.chars().map(|c| if c.is_ascii() { 8 } else { 15 }).sum::<i32>())
            .max()
            .unwrap_or(0)
            .max(78) as f32
            + 54.;
        let (column, row) = if layout.legacy_positions() {
            (width + 94., if self.horizontal { 134. } else { 147. })
        } else {
            let label = self.edges.iter().map(Edge::label_width).fold(0., f32::max);
            let diamond = self.nodes.iter().any(|n| n.diamond);
            let w = width + if diamond { 32. } else { 0. };
            let h = if diamond { 101. } else { 55. };
            if self.horizontal {
                (w + label + 40., h + 40.)
            } else {
                // Labels on the two arms of a fork sit halfway from the parent to each child.
                (
                    (w + 40.).max((label + 12.) * 2.),
                    h + if label > 0. { 62. } else { 40. },
                )
            }
        };
        let mut sizes = vec![0; self.nodes.len()];
        let mut order = sizes.clone();
        for n in &self.nodes {
            sizes[n.level] += 1;
        }
        self.nodes
            .iter()
            .map(|n| {
                let idx = n.level;
                let slot = order[idx] as f32 - (sizes[idx] - 1) as f32 / 2.;
                order[idx] += 1;
                let mut center = if self.horizontal {
                    pos2(idx as f32 * column, slot * row)
                } else {
                    pos2(slot * column, idx as f32 * row)
                };
                if let Some(pt) = layout.nodes.get(&n.id).and_then(|s| s.at) {
                    center = pt.into();
                }
                let size = if n.diamond {
                    vec2(width + 32., 101.)
                } else {
                    vec2(width, 55.)
                };
                Rect::from_center_size(center, size)
            })
            .collect()
    }

    pub fn scene(&self, layout: &Layout, dark: bool) -> Scene {
        let bounds = self.bounds(layout);
        let view = bounds.iter().copied().reduce(Rect::union).unwrap().expand(24.);
        let mut xml = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}">"#,
            view.min.x,
            view.min.y,
            view.width(),
            view.height()
        );
        let bg = if dark { "#17181b" } else { "#fafbfd" };
        let fg = if dark { "#eeeff1" } else { "#212328" };
        let colors = colors(dark);
        let tint = |index: usize| {
            let n = &self.nodes[index];
            let color = layout.nodes.get(&n.id).and_then(|s| s.color).unwrap_or({
                if n.diamond {
                    2
                } else if self
                    .edges
                    .iter()
                    .any(|e| e.to == index && matches!(e.label.as_str(), "否" | "No" | "no"))
                {
                    3
                } else if !self.edges.iter().any(|e| e.from == index) {
                    if index.is_multiple_of(2) { 1 } else { 2 }
                } else {
                    0
                }
            });
            colors[color % colors.len()]
        };
        let port = |i: usize, sign: f32| -> Pos2 {
            let r = bounds[i];
            if self.horizontal {
                r.center() + vec2(sign * r.width() / 2., 0.)
            } else {
                r.center() + vec2(0., sign * r.height() / 2.)
            }
        };
        for e in &self.edges {
            let a = port(e.from, 1.);
            let b = port(e.to, -1.);
            let mid = a.lerp(b, 0.5);
            let color = if e.label.is_empty() { colors[5] } else { tint(e.to) };
            let delta = if self.horizontal {
                vec2(mid.x - a.x, 0.)
            } else {
                vec2(0., mid.y - a.y)
            };
            let (c, d) = if layout.straight {
                (a, b)
            } else {
                (a + delta, b - delta)
            };
            write!(
                xml,
                r#"<path d="M{} {} C{} {} {} {} {} {}" stroke="{color}" stroke-width="1.5" fill="none"/>"#,
                a.x, a.y, c.x, c.y, d.x, d.y, b.x, b.y
            )
            .unwrap();
            if !layout.hide_arrows {
                let v = if layout.straight {
                    (b - a).normalized()
                } else if self.horizontal {
                    vec2(1., 0.)
                } else {
                    vec2(0., 1.)
                };
                let u = b - v * 9. + v.rot90() * 4.;
                let w = b - v * 9. - v.rot90() * 4.;
                write!(
                    xml,
                    r#"<path d="M{} {} L{} {} L{} {}" fill="none" stroke="{color}" stroke-width="1.5"/>"#,
                    u.x, u.y, b.x, b.y, w.x, w.y
                )
                .unwrap();
            }
            if !e.label.is_empty() {
                let w = e.label_width();
                write!(
                    xml,
                    r#"<rect x="{}" y="{}" width="{w}" height="22" rx="5" fill="{bg}"/>"#,
                    mid.x - w / 2.,
                    mid.y - 11.
                )
                .unwrap();
                label(&mut xml, mid, 13., color, &e.label);
            }
        }
        for (i, n) in self.nodes.iter().enumerate() {
            let r = bounds[i];
            let center = r.center();
            let color = tint(i);
            let shape = if n.diamond {
                format!(
                    r#"path d="M{} {} L{} {} L{} {} L{} {}Z""#,
                    center.x,
                    r.top(),
                    r.right(),
                    center.y,
                    center.x,
                    r.bottom(),
                    r.left(),
                    center.y
                )
            } else {
                let radius = if layout.nodes.get(&n.id).is_some_and(|s| s.square) {
                    1
                } else {
                    12
                };
                format!(
                    r#"rect x="{}" y="{}" width="{}" height="{}" rx="{radius}""#,
                    r.left(),
                    r.top(),
                    r.width(),
                    r.height()
                )
            };
            write!(
                xml,
                r#"<{shape} fill="{bg}"/><{shape} fill="{color}" fill-opacity=".1" "#
            )
            .unwrap();
            write!(xml, r#"stroke="{color}" stroke-width="1.1"/>"#).unwrap();
            if !n.diamond {
                let icon = if i == 0 {
                    "receipt"
                } else if !self.edges.iter().any(|e| e.from == i) {
                    "checkCircle"
                } else {
                    "file"
                };
                write!(
                    xml,
                    r#"<g transform="translate({} {}) scale(.78)">"#,
                    r.left() + 12.,
                    center.y - 9.
                )
                .unwrap();
                write!(
                    xml,
                    r#"<path d="{}" stroke="{color}" stroke-width="1.7" fill="none"/></g>"#,
                    crate::ripple::glyph(icon)
                )
                .unwrap();
            }
            label(
                &mut xml,
                center + vec2(if n.diamond { 0. } else { 12. }, 0.),
                15.,
                fg,
                &n.label,
            );
        }
        xml.push_str("</svg>");
        Scene { xml, view, bounds }
    }
}

fn label(xml: &mut String, center: Pos2, size: f32, color: &str, text: &str) {
    write!(
        xml,
        r#"<text x="{}" y="{}" font-family="Arial, Hiragino Sans GB, sans-serif" "#,
        center.x,
        center.y + size * 0.36
    )
    .unwrap();
    write!(
        xml,
        r#"font-size="{size}" fill="{color}" text-anchor="middle">{}</text>"#,
        escape(text)
    )
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    const FLOW: &str =
        "flowchart LR\n  %% note\n A[申请退款] --> B{审核通过?}\n B -->|是| C[退款]\n B -->|否| D[通知]\n";

    #[test]
    fn short_arrows_keep_simple_chains_readable_and_long_labels_clear_both_shapes() {
        let chain = Graph::parse("flowchart TD\nA --> B --> C --> D").unwrap();
        let scene = chain.scene(&Layout::default(), true);
        assert!(scene.view.height() <= 400.);
        let gap = scene.bounds[1].top() - scene.bounds[0].bottom();
        assert!((32.0..=48.).contains(&gap));
        let labeled = Graph::parse("flowchart LR\nA{复核} -->|超时后重新提交申请| B{重试}").unwrap();
        let scene = labeled.scene(&Layout::default(), false);
        let gap = scene.bounds[1].left() - scene.bounds[0].right();
        assert!(gap >= 9. * 14. + 10. + 32., "edge label obscured by nodes: {gap}");
        let fork = Graph::parse("flowchart TD\nA -->|超时后重新提交申请| B\nA -->|今天完成审核并通知| C").unwrap();
        let scene = fork.scene(&Layout::default(), true);
        assert!((scene.bounds[2].center().x - scene.bounds[1].center().x) / 2. > 9. * 14. + 10.);
    }

    #[test]
    fn old_positioned_nodes_keep_the_original_grid_until_auto_layout() {
        let chain = Graph::parse("flowchart TD\nA --> B --> C").unwrap();
        let old =
            r#"{"nodes":{"B":{"at":[17,151],"color":null,"square":false}},"straight":false,"hide_arrows":false}"#;
        let mut layout: Layout = serde_json::from_str(old).unwrap();
        let scene = chain.scene(&layout, true);
        assert_eq!(scene.bounds[1].center(), pos2(17., 151.));
        assert_eq!(scene.bounds[2].center(), pos2(0., 294.));
        layout.nodes.get_mut("B").unwrap().at = None;
        assert_eq!(
            chain.scene(&layout, true).view,
            chain.scene(&Layout::default(), true).view
        );
    }

    #[test]
    fn only_one_node_definition_changes_and_coordinates_stay_separate() {
        let graph = Graph::parse(FLOW).unwrap();
        let mut layout = Layout::default();
        let mut source = FLOW.to_owned();
        let mut scene = graph.scene(&layout, true);
        assert_eq!(scene.bounds.len(), 4);
        assert!(scene.xml.contains("审核通过?"));
        layout.nodes.entry("B".into()).or_default().at = Some([200., 123.]);
        scene = graph.scene(&layout, true);
        assert_eq!(scene.bounds[1].center(), pos2(200., 123.));
        assert_eq!(source, FLOW);
        graph.rename(1, "复核通过?", &mut source).unwrap();
        assert_eq!(source, FLOW.replace("审核通过?", "复核通过?"));
        assert!(
            Graph::parse(&source)
                .unwrap()
                .scene(&layout, false)
                .xml
                .contains("复核通过?")
        );
        assert!(graph.rename(1, "x] --> X[bad", &mut source).is_err());
    }
    #[test]
    fn excludes_unsupported_syntax_instead_of_dropping_it() {
        for code in [
            "sequenceDiagram\n A ->> B: Hi",
            "graph LR\nA-->B\nclass A red",
            "graph TD\nA-->B-->A",
            "graph LR\nA[one]-->B\nA[two]-->C",
            "flowchart TB\nA -->",
        ] {
            assert!(Graph::parse(code).is_none(), "{code}");
        }
        let source = "flowchart TD\nA[\"first & second\"] --> B --> C";
        let graph = Graph::parse(source).unwrap();
        assert!(graph.scene(&Layout::default(), true).xml.contains("first &amp; second"));
        let mut edited = source.to_string();
        graph.rename(1, "第二步", &mut edited).unwrap();
        assert!(edited.contains("--> B[第二步] -->"));
    }
}
