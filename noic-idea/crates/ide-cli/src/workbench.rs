//! Structured local workbench requests; never a shell, script, URL or raw IPC endpoint.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

const DOMAINS: &[&str] = &[
    "action",
    "settings",
    "window",
    "editor",
    "java",
    "project",
    "build",
    "run",
    "debug",
    "git",
    "find",
    "vcs",
    "navigate",
    "panel",
    "review",
    "bookmarks",
    "templates",
    "layout",
    "maven",
    "gradle",
];

pub fn is_structured(args: &[String]) -> bool {
    let [domain, op, flags @ ..] = args else { return false };
    DOMAINS.contains(&domain.as_str())
        || (domain == "diff"
            && matches!(
                op.as_str(),
                "state"
                    | "next"
                    | "previous"
                    | "open"
                    | "jumpToSource"
                    | "swapSides"
                    | "closeEditor"
                    | "focusOppositePane"
                    | "nextFile"
                    | "prevFile"
                    | "openBlankDiff"
                    | "compareFiles"
                    | "compareWith"
            )
            && flags.iter().any(|a| matches!(a.as_str(), "--window" | "--project")))
}
pub const MAX_TIMEOUT_MS: u64 = 180_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Invocation {
    pub method: String,
    pub window: Option<String>,
    pub project: Option<PathBuf>,
    pub params: Map<String, Value>,
    pub timeout_ms: u64,
}

impl Invocation {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=MAX_TIMEOUT_MS).contains(&self.timeout_ms) {
            return Err(format!("--timeout-ms must be in 1..={MAX_TIMEOUT_MS}"));
        }
        if self.project.as_ref().is_some_and(|p| !p.is_absolute() || !p.is_dir()) {
            return Err("--project must name an existing directory".into());
        }
        if self.window.as_ref().is_some_and(|w| w.is_empty() || w.len() > 128) {
            return Err("invalid --window".into());
        }
        if self.method != "window.list" && self.window.is_none() && self.project.is_none() {
            return Err("select a project window with --window <label> or --project <dir>".into());
        }
        if self.method == "window.list" && !self.params.is_empty() {
            return Err("window list does not accept parameters".into());
        }
        Ok(())
    }
}

pub(super) fn parse(args: &[String], cwd: &Path) -> Result<Invocation, String> {
    let [domain, operation, rest @ ..] = args else { return Err("expected a domain and an operation".into()) };
    let mut rest = rest;
    if operation.is_empty() || !operation.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'.') {
        return Err("invalid operation".into());
    }
    let mut call = Invocation {
        method: format!("{domain}.{operation}"),
        window: None,
        project: None,
        params: Map::new(),
        timeout_ms: 30_000,
    };
    let action = if matches!(call.method.as_str(), "action.run" | "action.describe") {
        let Some((id, tail)) = rest.split_first().filter(|(id, _)| !id.is_empty() && !id.starts_with('-')) else {
            return Err("expected an action id".into());
        };
        rest = tail;
        Some(id.clone())
    } else {
        None
    };
    let mut seen = std::collections::HashSet::new();
    while let Some((flag, tail)) = rest.split_first() {
        if !seen.insert(flag.as_str()) {
            return Err(format!("duplicate option {flag}"));
        }
        rest = tail;
        if flag == "--json" {
            continue;
        }
        let Some((value, tail)) = rest.split_first().filter(|(s, _)| !s.starts_with("--")) else {
            return Err(format!("missing value for {flag}"));
        };
        rest = tail;
        match flag.as_str() {
            "--project" if !value.is_empty() => call.project = Some(cwd.join(value)),
            "--window" => call.window = Some(value.clone()),
            "--timeout-ms" => call.timeout_ms = value.parse().map_err(|_| "invalid --timeout-ms")?,
            "--params" => call.params = serde_json::from_str(value).map_err(|_| "--params must be a JSON object")?,
            _ => return Err(format!("unrecognized option {flag}")),
        }
    }
    if let Some(id) = action
        && call.params.insert("id".into(), Value::String(id)).is_some()
    {
        return Err("specify the action id only once".into());
    }
    call.validate()?;
    Ok(call)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn invoke(args: &[&str]) -> Result<Invocation, String> {
        let args: Vec<_> = args.iter().map(|s| s.to_string()).collect();
        parse(&args, &std::env::current_dir().unwrap())
    }

    #[test]
    fn targets_actions_and_json_are_unambiguous() {
        let call = invoke(&[
            "action",
            "run",
            "editor.open",
            "--project",
            ".",
            "--window",
            "main",
            "--params",
            r#"{"path":"a b.java","line":3}"#,
            "--json",
        ])
        .unwrap();
        assert_eq!(call.method, "action.run");
        assert!(call.project.unwrap().is_absolute());
        assert_eq!(call.params["id"], "editor.open");
        assert_eq!(call.params["line"], 3);
        assert_eq!(invoke(&["window", "list"]).unwrap().method, "window.list");
        assert_eq!(invoke(&["layout", "restoreCurrent", "--window", "main"]).unwrap().method, "layout.restoreCurrent");
        assert!(!is_structured(&["diff".into(), "next".into(), "old.java".into()]));
        assert!(is_structured(&["diff".into(), "open".into(), "--project".into(), ".".into()]));
        assert!(!is_structured(&["diff".into(), "open".into(), "a.txt".into()]));
        assert!(is_structured(&["diff".into(), "state".into(), "--window".into(), "main".into()]));
        for args in [
            &["action", "run", "--window", "main"][..],
            &["action", "run", "editor.open", "--window", "main", "--params", r#"{"id":"other"}"#],
            &["editor", "status"],
            &["editor", "status", "--window", "a", "--window", "b"],
            &["editor", "status", "--window", "a", "--params", "[]"],
            &["window", "list", "--timeout-ms", "0"],
            &["window", "list", "--timeout-ms", "180001"],
            &["window", "list", "--confirm", "yes"],
            &["window", "list", "--project", ""],
        ] {
            assert!(invoke(args).is_err(), "{args:?}");
        }
    }
}
