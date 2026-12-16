use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};

// Shown in the composer before sending. Selection belongs to the agent, not a keyword classifier.
pub const GUIDE: &str = concat!(
    "请根据任务自行选择最能说明问题的图。仅在需要画图时，输出完整的 ```plantuml 或 ```d2 代码块，",
    "由 NOIC 本地渲染，不使用外部资源。可按过程、职责、调用先后、状态、数据关系、层级或工期选用",
    "流程/泳道、时序、状态、ER、思维导图或甘特图（PlantUML，带对应的 @start 和 @end 标记）；",
    "架构或依赖也可用 D2。无需图时直接回答。"
);

pub fn compose(text: &str, diagrams: bool) -> String {
    if diagrams && !text.trim_start().starts_with('/') {
        format!("{text}\n\n{GUIDE}")
    } else {
        text.to_owned()
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, Hash)]
pub enum Engine {
    PlantUml,
    D2,
    Mermaid,
    Kroki(&'static str),
    // Only generated locally by the visual editor. Never accept raw SVG from a message.
    Canvas,
}

pub const KROKI: &[&str] = &[
    "actdiag",
    "blockdiag",
    "bpmn",
    "bytefield",
    "c4plantuml",
    "dbml",
    "diagramsnet",
    "ditaa",
    "erd",
    "excalidraw",
    "graphviz",
    "lini",
    "nomnoml",
    "nwdiag",
    "packetdiag",
    "pikchr",
    "rackdiag",
    "seqdiag",
    "structurizr",
    "svgbob",
    "symbolator",
    "tikz",
    "umlet",
    "vega",
    "vegalite",
    "wavedrom",
    "wireviz",
    "goat",
];

impl Engine {
    pub fn parse(tag: &str) -> Option<Self> {
        let name = match tag {
            "plantuml" | "puml" => return Some(Self::PlantUml),
            "d2" => return Some(Self::D2),
            "mermaid" | "mmd" => return Some(Self::Mermaid),
            "dot" => "graphviz",
            "c4" => "c4plantuml",
            "diagrams.net" | "drawio" => "diagramsnet",
            "vega-lite" => "vegalite",
            _ => tag,
        };
        KROKI.iter().find(|&&item| item == name).map(|item| Self::Kroki(item))
    }

    pub fn kroki_path(self) -> Option<&'static str> {
        match self {
            Self::PlantUml => Some("plantuml/png"),
            Self::D2 => Some("d2/svg"),
            Self::Kroki("structurizr") => Some("structurizr/png"),
            Self::Kroki("c4plantuml") => Some("c4plantuml/png"),
            Self::Kroki("ditaa") => Some("ditaa/png"),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PlantUml => "PlantUML",
            Self::D2 => "D2",
            Self::Mermaid | Self::Canvas => "Mermaid",
            Self::Kroki(lang) => lang,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Hash)]
pub struct Drawing {
    pub engine: Engine,
    pub source: String,
}

#[derive(Debug, PartialEq)]
pub enum Part {
    Markdown(String),
    Drawing(Drawing),
    Code { language: String, source: String },
}

pub fn split(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut offset = 0;
    let mut iter = Parser::new(text).into_offset_iter();
    while let Some((event, range)) = iter.next() {
        let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) = event else {
            continue;
        };
        let mut content = String::new();
        for (inner, _) in iter.by_ref() {
            match inner {
                Event::Text(chunk) => content.push_str(&chunk),
                Event::End(TagEnd::CodeBlock) => break,
                _ => {}
            }
        }
        // CommonMark also closes a fence at EOF. Don't run a half-streamed or truncated diagram.
        let block = text[range.clone()].trim_end();
        let Some((first, rest)) = block.split_once('\n') else {
            continue;
        };
        let last = rest.rsplit_once('\n').map_or(rest, |(_, tail)| tail);
        let fence = first.as_bytes()[0];
        let width = first.bytes().take_while(|b| *b == fence).count();
        let closing = last.trim_start_matches([' ', '\t', '>']).trim_end();
        if closing.len() < width || !closing.bytes().all(|b| b == fence) {
            continue;
        }
        let before = &text[offset..range.start];
        if !before.trim().is_empty() {
            parts.push(Part::Markdown(before.to_owned()));
        }
        let token = info.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        let source = if content.ends_with('\n') || content.is_empty() {
            content
        } else {
            format!("{content}\n")
        };
        if let Some(engine) = Engine::parse(&token) {
            parts.push(Part::Drawing(Drawing { engine, source }));
        } else {
            let language = if token.is_empty() {
                "text".into()
            } else {
                token.chars().take(40).collect()
            };
            parts.push(Part::Code { language, source });
        }
        offset = range.end;
    }
    if !text[offset..].trim().is_empty() {
        parts.push(Part::Markdown(text[offset..].to_owned()));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_explicit_diagram_fences_are_rendered() {
        let text = "这不是图：`a -> b`\n\n```rust\nlet a = 0;\n```\n\n```PuMl\n@startuml\nA -> B\n@enduml\n```\n";
        let input = format!("{text}\n~~~d2\na -> b\n~~~\n尾声\n```plantuml\n未写完");
        let parts = split(&input);
        assert!(matches!(&parts[0], Part::Markdown(md) if md.contains("这不是图")));
        assert!(matches!(&parts[1], Part::Code { source, .. } if source.contains("let a = 0;")));
        assert!(
            matches!(&parts[2],Part::Drawing(Drawing{engine: Engine::PlantUml,source}) if source.contains("A -> B"))
        );
        assert!(matches!(&parts[3],Part::Drawing(Drawing{engine: Engine::D2,source}) if source=="a -> b\n"));
        assert!(matches!(&parts[4],Part::Markdown(md) if md.contains("未写完")));
        assert_eq!(parts.len(), 5);
    }

    #[test]
    fn ordinary_fences_cannot_start_a_renderer() {
        for input in [
            "```d2\na -> b\n",
            "```plantuml\n@startuml\n@enduml\n``",
            "```sh\ndate\n```",
            "````text\n```d2\na -> b\n```\n````",
            "```d2\na -> b\n``` trailing",
        ] {
            assert!(split(input).iter().all(|p| !matches!(p, Part::Drawing(_))));
        }
    }

    #[test]
    fn user_selects_the_drawing_contract_not_a_diagram_type() {
        assert_eq!(compose("解释这段代码", false), "解释这段代码");
        assert_eq!(compose("/review", true), "/review");
        let s = compose("画出状态转移", true);
        assert!(s.starts_with("画出状态转移") && s.contains("plantuml") && s.contains("d2"));
        assert!(s.contains("状态") && s.contains("时序") && s.contains("甘特"));
    }
}

#[cfg(test)]
mod ripple_tests {
    use super::*;

    #[test]
    fn visual_editor_recognizes_only_finished_explicit_message_blocks() {
        let source = "先审查\n```mermaid\nflowchart LR\n A[申请] --> B{通过?}\n```\n\n```java\nint a = 2;  \n```";
        let parts = split(source);
        assert_eq!(parts.len(), 3);
        assert!(matches!(&parts[1], Part::Drawing(d) if d.engine.label() == "Mermaid"));
        assert!(
            matches!(&parts[2], Part::Code { language, source } if language=="java" && source=="int a = 2;  \n")
        );
        assert!(matches!(
            &split("```mermaid\nflowchart LR\nA-->B")[0],
            Part::Markdown(_)
        ));
    }

    #[test]
    fn kroki_formats_use_a_fixed_allowlist() {
        for name in [
            "bpmn",
            "graphviz",
            "dbml",
            "ditaa",
            "excalidraw",
            "tikz",
            "vega-lite",
            "c4plantuml",
        ] {
            assert!(matches!(
                &split(&format!("```{name}\nsource\n```"))[0],
                Part::Drawing(_)
            ));
        }
        assert!(!matches!(&split("```../../../ext\nsource\n```")[0], Part::Drawing(_)));
    }

    #[test]
    fn blockquote_list_and_fence_metadata_blocks_extract_clean_source() {
        let quoted = "> 架构\n> ```plantuml\n> @startuml\n> A -> B\n> @enduml\n> ```\n";
        let parts = split(quoted);
        assert!(matches!(
            parts.iter().find(|p| matches!(p, Part::Drawing(_))),
            Some(Part::Drawing(Drawing {
                engine: Engine::PlantUml,
                source
            })) if source == "@startuml\nA -> B\n@enduml\n"
        ));

        let listed = "- 示例\n\n  ```python\n  def add(a, b):\n      return a + b\n  ```\n";
        let parts = split(listed);
        assert!(matches!(
            parts.iter().find(|p| matches!(p, Part::Code { .. })),
            Some(Part::Code { language, source })
                if language == "python" && source == "def add(a, b):\n    return a + b\n"
        ));

        let meta = "```mermaid title=\"Refund\"\nflowchart LR\nA --> B\n```\n";
        assert!(matches!(
            split(meta).as_slice(),
            [Part::Drawing(Drawing {
                engine: Engine::Mermaid,
                source
            })] if source == "flowchart LR\nA --> B\n"
        ));
    }
}
