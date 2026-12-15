use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};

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
}

impl Engine {
    pub fn label(self) -> &'static str {
        match self {
            Self::PlantUml => "PlantUML",
            Self::D2 => "D2",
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
}

pub fn split(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut offset = 0;
    for (event, range) in Parser::new(text).into_offset_iter() {
        let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) = event else {
            continue;
        };
        let engine = match info.trim().to_ascii_lowercase().as_str() {
            "plantuml" | "puml" => Engine::PlantUml,
            "d2" => Engine::D2,
            _ => continue,
        };
        // CommonMark also closes a fence at EOF. Don't run a half-streamed or truncated diagram.
        let block = text[range.clone()].trim_end();
        let Some((first, rest)) = block.split_once('\n') else {
            continue;
        };
        let Some((source, last)) = rest.rsplit_once('\n') else {
            continue;
        };
        let fence = first.as_bytes()[0];
        let width = first.bytes().take_while(|b| *b == fence).count();
        if last.trim().len() < width || !last.trim().bytes().all(|b| b == fence) {
            continue;
        }
        let before = &text[offset..range.start];
        if !before.trim().is_empty() {
            parts.push(Part::Markdown(before.to_owned()));
        }
        parts.push(Part::Drawing(Drawing {
            engine,
            source: format!("{}\n", source.trim_end()),
        }));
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
        assert!(matches!(&parts[0],Part::Markdown(md) if md.contains("let a = 0;")));
        assert!(
            matches!(&parts[1],Part::Drawing(Drawing{engine: Engine::PlantUml,source}) if source.contains("A -> B"))
        );
        assert!(matches!(&parts[2],Part::Drawing(Drawing{engine: Engine::D2,source}) if source=="a -> b\n"));
        assert!(matches!(&parts[3],Part::Markdown(md) if md.contains("未写完")));
        assert_eq!(parts.len(), 4);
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
            assert_eq!(split(input), vec![Part::Markdown(input.into())]);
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
