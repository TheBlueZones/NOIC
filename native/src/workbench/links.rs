//! Separate user-clicked local references from browser links. The session service remains
//! the only authority for decoding the destination and resolving it to an accessible file.
use eframe::egui::{Context, OutputCommand};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Lines {
    pub start: usize,
    pub end: usize,
}

impl Lines {
    pub fn label(&self) -> String {
        if self.start == self.end {
            format!("第 {} 行", self.start)
        } else {
            format!("第 {}–{} 行", self.start, self.end)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub(super) address: String,
    pub(super) lines: Option<Lines>,
}

fn number(raw: &str) -> Option<usize> {
    raw.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| raw.parse().ok())
        .flatten()
        .filter(|n| *n > 0)
}

fn fragment(raw: &str) -> Option<Lines> {
    let raw = raw.strip_prefix(['L', 'l'])?;
    let (first, last) = raw.split_once('-').unwrap_or((raw, raw));
    let line = |s: &str| match s.split_once(['C', 'c']) {
        Some((n, column)) if number(column).is_some() => number(n),
        _ => number(s),
    };
    let start = line(first)?;
    let end = line(last.strip_prefix(['L', 'l']).unwrap_or(last))?;
    (end >= start).then_some(Lines { start, end })
}

fn location(address: &str) -> (&str, Option<Lines>) {
    if let Some((path, suffix)) = address.rsplit_once('#')
        && let Some(lines) = fragment(suffix)
    {
        return (path, Some(lines));
    }
    if let Some((path, last)) = address.rsplit_once(':')
        && let Some(n) = number(last)
    {
        let (path, start) = path
            .rsplit_once(':')
            .and_then(|(name, line)| number(line).map(|n| (name, n)))
            .unwrap_or((path, n));
        return (path, Some(Lines { start, end: start }));
    }
    (address, None)
}

fn destination(raw: &str) -> Result<Option<Reference>, &'static str> {
    const UNSUPPORTED: &str = "无法打开此类链接";
    let raw = raw.trim();
    if raw.len() > 8192 || raw.chars().any(char::is_control) {
        return Err(UNSUPPORTED);
    }
    if let Ok(url) = reqwest::Url::parse(raw)
        && (matches!(url.scheme(), "http" | "https") && url.host_str().is_some() || url.scheme() == "mailto")
    {
        return Ok(None);
    }
    let (path, lines) = location(raw);
    if path.is_empty() || path.starts_with(['#', '\\']) || path.starts_with("//") {
        return Err(UNSUPPORTED);
    }
    if let Some(rest) = path.strip_prefix("file://") {
        if !rest.starts_with('/') && !rest.starts_with("localhost/") {
            return Err(UNSUPPORTED);
        }
    } else if path.split('/').next().is_some_and(|first| first.contains(':')) {
        return Err(UNSUPPORTED);
    }
    Ok(Some(Reference {
        address: path.into(),
        lines,
    }))
}

pub fn clicked(ctx: &Context, offset: usize) -> Option<Result<Reference, &'static str>> {
    // Limit interception to commands emitted by the reply renderer. In particular the
    // sign-in flow and user-initiated clipboard actions are independent of Markdown.
    ctx.output_mut(|output| {
        let mut found = None;
        let mut index = 0;
        output.commands.retain(|command| {
            index += 1;
            if index <= offset {
                return true;
            }
            let OutputCommand::OpenUrl(url) = command else {
                return true;
            };
            match destination(&url.url) {
                Ok(None) => return true,
                Ok(Some(target)) => found = Some(Ok(target)),
                Err(message) => found = Some(Err(message)),
            }
            false
        });
        found
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    #[test]
    fn source_locations_are_one_based_and_leave_encoded_paths_for_the_session() {
        for (suffix, first, last) in [
            ("#L76", 76, 76),
            ("#L3-5", 3, 5),
            ("#L3C4-L5C9", 3, 5),
            (":42:3", 42, 42),
            (":2", 2, 2),
        ] {
            let address = "file:///Users/me/源%20码%23/a.py";
            let reference = destination(&format!("{address}{suffix}")).unwrap().unwrap();
            assert_eq!(reference.address, address);
            assert_eq!(
                reference.lines,
                Some(Lines {
                    start: first,
                    end: last
                })
            );
        }
        for name in [
            "src/day.py",
            "./notes/中文 #2.md",
            "data%2520.csv",
            "Makefile",
            "../docs/readme",
        ] {
            let reference = destination(name).unwrap().unwrap();
            assert_eq!(reference.address, name);
            assert_eq!(reference.lines, None);
        }
        for name in [
            "//server/share",
            "file://host/file",
            "data:text/html,hi",
            "other-app:open",
            "#L2",
            "\0",
        ] {
            assert!(destination(name).is_err());
        }
        assert!(destination("https://example.invalid:8000/a#L2").unwrap().is_none());
    }

    #[test]
    fn an_unhandled_protocol_is_never_forwarded_to_the_host_and_prior_commands_survive() {
        let ctx = Context::default();
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.open_url(egui::OpenUrl::new_tab("other-app://earlier"));
            let offset = ctx.output(|out| out.commands.len());
            ctx.open_url(egui::OpenUrl::new_tab("test-app://click"));
            ctx.copy_text("ok".into());
            ctx.open_url(egui::OpenUrl::new_tab("https://example.invalid"));
            assert!(matches!(clicked(ctx, offset), Some(Err(_))));
        });
        assert!(matches!(output.platform_output.commands.as_slice(), [
            OutputCommand::OpenUrl(previous), OutputCommand::CopyText(_), OutputCommand::OpenUrl(external)
        ] if previous.url == "other-app://earlier" && external.url == "https://example.invalid"));
    }
}
