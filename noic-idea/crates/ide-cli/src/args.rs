//! Command-line arguments of `openidea`.

use crate::{Action, Target};
use std::path::{Path, PathBuf};

pub const USAGE: &str = "\
Usage: openidea [options] [[--line <n>] [--column <n>] path[:line[:column]] ...]
       openidea diff <left> <right> [<base>]
       openidea git-diff [--project <dir>] --base <rev> --file <path> [--line <n>] [--column <n>]
       openidea window list
       openidea action list|describe|run [id] (--project <dir> | --window <label>) [--params <json>] [--timeout-ms <1..180000>]
       openidea settings|window|editor|java|project|build|run|debug|git|vcs|diff|find|navigate|panel|review <operation> (--project <dir> | --window <label>) [--params <json>]
       openidea group create <name> <project-path>... [--json]
       openidea group list [--json]
       openidea group rename <old-name> <new-name> [--json]
       openidea group focus <name> [--json]
       openidea req list [--root <dir>] [--json]
       openidea req open <id-or-name-or-dir> [--root <dir>] [--json]
       openidea req status [--json]
       openidea req base set --repo <dir> --base <rev> [--json]
       openidea req diff [--repo <dir>] [--json]
       openidea req precheck [--json]
       openidea cr context [--json]
       openidea cr list [--json]
       openidea cr queue [--json]
       openidea cr navigate --project <dir> --signature <fqn.method(Types)> [--mode diff|source] [--wait-reveal] [--json]
       openidea cr writeback --item <id> --agent <name> [--task <id>] --note <text> [--files <p1,p2>] [--request-id <id>] [--json]

Noic IDEA Java CLI (enhanced build based on OpenIDEA).
Workbench operations return JSON. Use action list to discover available actions and permissions.
Exit status: 2 invalid input, 3 no target, 4 authorization, 5 unavailable, 6 timeout, 7 failed.
Opens folders as projects and files in the editor of the running Noic IDEA Java,
starting it if needed. Without paths, brings Noic IDEA Java to the front.
Lines and columns start at 1; --line and --column apply to the next path.
With a third file, diff compares left and right against it as their common base.

Options:
  --new-window   Open the files in a window of their own, not in an open project's
  --line <n>     Put the caret on line <n> of the next file
  --column <n>   Put the caret in column <n> of that line
  -h, --help     Show this help
  -v, --version  Show the version
";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Open(Vec<Target>),
    OpenInNewWindow(Vec<Target>),
    Diff(Vec<Target>),
    Action(Action),
}

/// Parses `args` (without the program name); relative paths resolve against `cwd`.
pub fn parse(args: &[String], cwd: &Path) -> Result<Command, String> {
    parse_with(args, cwd, &|p| p.exists())
}

fn parse_with(args: &[String], cwd: &Path, exists: &dyn Fn(&Path) -> bool) -> Result<Command, String> {
    match args.first().map(String::as_str) {
        Some(_) if crate::workbench::is_structured(args) => {
            if matches!(args[1].as_str(), "-h" | "--help") { return Ok(Command::Help); }
            return crate::workbench::parse(args, cwd).map(|call| Command::Action(Action::Workbench { call }));
        }
        Some("diff") => {
            return match parse_paths(&args[1..], cwd, exists)? {
                Command::Open(targets) if matches!(targets.len(), 2 | 3) => Ok(Command::Diff(targets)),
                Command::Help => Ok(Command::Help),
                _ => Err("diff needs two or three files".into()),
            };
        }
        Some("group") => return parse_group(&args[1..], cwd),
        Some("git-diff") => return parse_git_diff(&args[1..], cwd),
        Some("req") => return parse_req(&args[1..], cwd),
        Some("cr") => return parse_cr(&args[1..], cwd),
        _ => {}
    }
    parse_paths(args, cwd, exists)
}

fn parse_group(args: &[String], cwd: &Path) -> Result<Command, String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err("group requires a subcommand: create, list, rename, or focus".into());
    };
    if matches!(sub, "-h" | "--help") {
        return Ok(Command::Help);
    }
    let rest = &args[1..];
    if rest.iter().take_while(|a| a.as_str() != "--").any(|a| matches!(a.as_str(), "-h" | "--help")) {
        return Ok(Command::Help);
    }
    let mut json = false;
    let mut end_of_opts = false;
    let mut positional = Vec::new();
    for arg in rest {
        if !end_of_opts && arg == "--" { end_of_opts=true; continue; }
        if !end_of_opts && arg == "--json" { json=true; continue; }
        if !end_of_opts && arg.starts_with('-') { return Err(format!("unknown option for group {sub}: {arg}")); }
        positional.push(arg.as_str());
    }
    match (sub,positional.as_slice()) {
        ("list",[])=>Ok(Command::Action(Action::GroupList { json })),
        ("create",[name, paths @ ..]) if !name.trim().is_empty() && !paths.is_empty() && !paths.contains(&"") => {
            let paths = paths.iter().map(|p| resolve_path(cwd, Path::new(p))).collect();
            Ok(Command::Action(Action::GroupCreate { name: name.trim().to_owned(), paths, json }))
        }
        ("rename",[from,to]) if !from.trim().is_empty() && !to.trim().is_empty()=>
            Ok(Command::Action(Action::GroupRename { from: from.trim().to_owned(), to: to.trim().to_owned(), json })),
        ("focus",[name]) if !name.trim().is_empty()=>Ok(Command::Action(Action::GroupFocus { name:name.trim().to_owned(),json })),
        ("create",_)=>Err("group create requires <name> and at least one <project-path>".into()),
        ("rename",_)=>Err("group rename requires <old-name> <new-name>".into()),
        ("focus",_)=>Err("group focus requires <name>".into()),
        ("list",_)=>Err("group list takes only --json".into()),
        _=>Err(format!("unknown group subcommand: {sub} (expected create, list, rename, or focus)")),
    }
}

fn parse_git_diff(args: &[String], cwd: &Path) -> Result<Command, String> {
    let mut project: Option<PathBuf> = None;
    let mut base: Option<String> = None;
    let mut file: Option<PathBuf> = None;
    let mut line: Option<u32> = None;
    let mut column: Option<u32> = None;
    let mut options = true;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if options && flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        match flag {
            "--" if options => options = false,
            "-h" | "--help" if options => return Ok(Command::Help),
            "--base" if options => {
                let value = inline.or_else(|| iter.next().cloned()).ok_or("--base requires a Git revision")?;
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    return Err("--base must not be empty".into());
                }
                if base.replace(trimmed.to_owned()).is_some() {
                    return Err("--base may only be supplied once".into());
                }
            }
            "--file" if options => {
                let value = inline.or_else(|| iter.next().cloned()).ok_or("--file requires a file path")?;
                if value.is_empty() {
                    return Err("--file must not be empty".into());
                }
                if file.replace(PathBuf::from(value)).is_some() {
                    return Err("--file may only be supplied once".into());
                }
            }
            "--project" if options => {
                let value = inline.or_else(|| iter.next().cloned()).ok_or("--project requires a directory path")?;
                if value.is_empty() {
                    return Err("--project must not be empty".into());
                }
                if project.replace(resolve_path(cwd, Path::new(&value))).is_some() {
                    return Err("--project may only be supplied once".into());
                }
            }
            "--line" | "--column" if options => {
                let value = inline.or_else(|| iter.next().cloned()).ok_or(format!("{flag} needs a number"))?;
                let n = position(&value).ok_or(format!("{flag}: not a number from 1: {value}"))?;
                let slot = if flag == "--line" { &mut line } else { &mut column };
                if slot.replace(n).is_some() {
                    return Err(format!("{flag} may only be supplied once"));
                }
            }
            a if options && a.starts_with('-') => return Err(format!("unknown option for git-diff: {a}")),
            _ => {
                if project.replace(resolve_path(cwd, Path::new(arg))).is_some() {
                    return Err(format!("unexpected argument for git-diff: {arg}"));
                }
            }
        }
    }
    let Some(base) = base else {
        return Err("git-diff requires --base <rev>".into());
    };
    let Some(raw_file) = file else {
        return Err("git-diff requires --file <path>".into());
    };
    let file_base = project.as_deref().unwrap_or(cwd);
    let file = resolve_path(file_base, &raw_file);
    Ok(Command::Action(Action::GitDiff { project, base, file, line, column }))
}

fn parse_req(args: &[String], cwd: &Path) -> Result<Command, String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err("req requires a subcommand: list, open, status, base, diff, or precheck".into());
    };
    if matches!(sub, "-h" | "--help") {
        return Ok(Command::Help);
    }
    let rest = &args[1..];
    if rest.iter().take_while(|a| a.as_str() != "--").any(|a| matches!(a.as_str(), "-h" | "--help")) {
        return Ok(Command::Help);
    }
    match sub {
        "list" => {
            let mut root = None;
            let mut json = false;
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--json" => json = true,
                    "--root" => {
                        let v = iter.next().ok_or("--root requires a directory path")?;
                        root = Some(resolve_path(cwd, Path::new(v)));
                    }
                    other => return Err(format!("unknown argument for req list: {other}")),
                }
            }
            Ok(Command::Action(Action::ReqList { root, json }))
        }
        "open" => {
            let mut query: Option<String> = None;
            let mut root = None;
            let mut json = false;
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--json" => json = true,
                    "--root" => {
                        let v = iter.next().ok_or("--root requires a directory path")?;
                        root = Some(resolve_path(cwd, Path::new(v)));
                    }
                    a if a.starts_with('-') => return Err(format!("unknown option for req open: {a}")),
                    val => {
                        if query.replace(val.to_owned()).is_some() {
                            return Err(format!("unexpected extra argument for req open: {val}"));
                        }
                    }
                }
            }
            let query = query.ok_or("req open requires <id-or-name-or-dir>")?;
            Ok(Command::Action(Action::ReqOpen { query, root, json }))
        }
        "status" => {
            let mut json = false;
            for arg in rest {
                match arg.as_str() {
                    "--json" => json = true,
                    other => return Err(format!("unknown argument for req status: {other}")),
                }
            }
            Ok(Command::Action(Action::ReqStatus { json }))
        }
        "base" => {
            if rest.first().map(String::as_str) != Some("set") {
                return Err("req base requires subcommand: set --repo <dir> --base <rev>".into());
            }
            let mut repo = None;
            let mut base = None;
            let mut json = false;
            let mut iter = rest[1..].iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--json" => json = true,
                    "--repo" => {
                        let v = iter.next().ok_or("--repo requires a directory path")?;
                        repo = Some(resolve_path(cwd, Path::new(v)));
                    }
                    "--base" => {
                        let v = iter.next().ok_or("--base requires a Git revision")?;
                        base = Some(v.trim().to_owned());
                    }
                    other => return Err(format!("unknown option for req base set: {other}")),
                }
            }
            let repo = repo.ok_or("req base set requires --repo <dir>")?;
            let base = base.filter(|b| !b.is_empty()).ok_or("req base set requires --base <rev>")?;
            Ok(Command::Action(Action::ReqBaseSet { repo, base, json }))
        }
        "diff" => {
            let mut repo = None;
            let mut json = false;
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--json" => json = true,
                    "--repo" => {
                        let v = iter.next().ok_or("--repo requires a directory path")?;
                        repo = Some(resolve_path(cwd, Path::new(v)));
                    }
                    other => return Err(format!("unknown option for req diff: {other}")),
                }
            }
            Ok(Command::Action(Action::ReqDiff { repo, json }))
        }
        "precheck" => {
            let mut json = false;
            for arg in rest {
                match arg.as_str() {
                    "--json" => json = true,
                    other => return Err(format!("unknown argument for req precheck: {other}")),
                }
            }
            Ok(Command::Action(Action::ReqPrecheck { json }))
        }
        other => Err(format!("unknown req subcommand: {other} (expected list, open, status, base, diff, or precheck)")),
    }
}

fn parse_cr(args: &[String], cwd: &Path) -> Result<Command, String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err("cr requires a subcommand: context, list, queue, navigate, or writeback".into());
    };
    if matches!(sub, "-h" | "--help") {
        return Ok(Command::Help);
    }
    let rest = &args[1..];
    if rest.iter().take_while(|a| a.as_str() != "--").any(|a| matches!(a.as_str(), "-h" | "--help")) {
        return Ok(Command::Help);
    }
    match sub {
        "context" => {
            let mut json = false;
            for arg in rest {
                match arg.as_str() {
                    "--json" => json = true,
                    other => return Err(format!("unknown argument for cr context: {other}")),
                }
            }
            Ok(Command::Action(Action::CrContext { json }))
        }
        "list" => {
            let mut json = false;
            for arg in rest {
                match arg.as_str() {
                    "--json" => json = true,
                    other => return Err(format!("unknown argument for cr list: {other}")),
                }
            }
            Ok(Command::Action(Action::CrList { json }))
        }
        "queue" => {
            let mut json = false;
            for arg in rest {
                match arg.as_str() {
                    "--json" => json = true,
                    other => return Err(format!("unknown argument for cr queue: {other}")),
                }
            }
            Ok(Command::Action(Action::CrQueue { json }))
        }
        "navigate" => {
            let mut project = None;
            let mut signature = None;
            let mut mode = "diff".to_owned();
            let mut wait_reveal = false;
            let mut json = false;
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--json" => json = true,
                    "--wait-reveal" => wait_reveal = true,
                    "--project" => {
                        let v = iter.next().ok_or("--project requires a directory path")?;
                        project = Some(resolve_path(cwd, Path::new(v)));
                    }
                    "--signature" => {
                        let v = iter.next().ok_or("--signature requires a full method signature")?;
                        signature = Some(v.trim().to_owned());
                    }
                    "--mode" => {
                        let v = iter.next().ok_or("--mode requires diff or source")?;
                        if !matches!(v.as_str(), "diff" | "source") {
                            return Err(format!("invalid --mode: {v} (expected diff or source)"));
                        }
                        mode = v.clone();
                    }
                    other => return Err(format!("unknown option for cr navigate: {other}")),
                }
            }
            let project = project.ok_or("cr navigate requires --project <dir>")?;
            let signature = signature.filter(|s| !s.is_empty()).ok_or("cr navigate requires --signature <sig>")?;
            Ok(Command::Action(Action::CrNavigate { project, signature, mode, wait_reveal, json }))
        }
        "writeback" => {
            let mut item = None;
            let mut agent = None;
            let mut task = None;
            let mut note = None;
            let mut files = Vec::new();
            let mut request_id = None;
            let mut status = None;
            let mut json = false;
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--json" => json = true,
                    "--item" => item = Some(iter.next().ok_or("--item requires an item id")?.clone()),
                    "--agent" => agent = Some(iter.next().ok_or("--agent requires an agent name")?.clone()),
                    "--task" => task = Some(iter.next().ok_or("--task requires a task id")?.clone()),
                    "--note" => note = Some(iter.next().ok_or("--note requires text")?.clone()),
                    "--request-id" => request_id = Some(iter.next().ok_or("--request-id requires an id")?.clone()),
                    "--status" => status = Some(iter.next().ok_or("--status requires a value")?.clone()),
                    "--files" => {
                        let v = iter.next().ok_or("--files requires comma-separated paths")?;
                        for part in v.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                            files.push(part.to_owned());
                        }
                    }
                    other => return Err(format!("unknown option for cr writeback: {other}")),
                }
            }
            let item = item.filter(|s| !s.trim().is_empty()).ok_or("cr writeback requires --item <id>")?;
            let agent = agent.filter(|s| !s.trim().is_empty()).ok_or("cr writeback requires --agent <name>")?;
            let note = note.ok_or("cr writeback requires --note <text>")?;
            Ok(Command::Action(Action::CrWriteback { item, agent, task, note, files, request_id, status, json }))
        }
        other => Err(format!("unknown cr subcommand: {other} (expected context, list, queue, navigate, or writeback)")),
    }
}

fn resolve_path(base: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() { path.to_path_buf() } else { base.join(path) }
}

fn parse_paths(args: &[String], cwd: &Path, exists: &dyn Fn(&Path) -> bool) -> Result<Command, String> {
    let mut targets = Vec::new();
    let mut options = true;
    let mut new_window = false;
    let (mut line, mut column) = (None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if options && flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        match flag {
            "--" if options => options = false,
            "-h" | "--help" if options => return Ok(Command::Help),
            "-v" | "--version" if options => return Ok(Command::Version),
            "--new-window" if options => new_window = true,
            "--line" | "--column" if options => {
                let value = inline.or_else(|| args.next().cloned()).ok_or(format!("{flag} needs a number"))?;
                let n = position(&value).ok_or(format!("{flag}: not a number from 1: {value}"))?;
                *if flag == "--line" { &mut line } else { &mut column } = Some(n);
            }
            a if options && a.starts_with('-') && a != "-" => return Err(format!("unknown option: {a}")),
            _ => {
                let mut target = target(arg, cwd, exists)?;
                if line.is_some() || column.is_some() {
                    target.line = line.take().or(target.line).or(Some(1));
                    target.column = column.take();
                }
                targets.push(target);
            }
        }
    }
    if line.is_some() || column.is_some() {
        return Err("--line and --column need a file after them".into());
    }
    Ok(if new_window { Command::OpenInNewWindow(targets) } else { Command::Open(targets) })
}

/// `arg` as a path, else as `path:line[:column]` when `path` exists.
fn target(arg: &str, cwd: &Path, exists: &dyn Fn(&Path) -> bool) -> Result<Target, String> {
    let path = cwd.join(arg);
    if exists(&path) {
        return Ok(Target { path, line: None, column: None });
    }
    for (base, line, column) in split_position(arg) {
        let path = cwd.join(base);
        if exists(&path) {
            return Ok(Target { path, line: Some(line), column });
        }
    }
    Err(format!("{arg}: no such file or directory"))
}

/// The readings of `arg` as `path:line:column`, then as `path:line`.
fn split_position(arg: &str) -> Vec<(&str, u32, Option<u32>)> {
    let Some((rest, last)) = arg.rsplit_once(':') else { return Vec::new() };
    let Some(last) = position(last) else { return Vec::new() };
    let mut readings = Vec::new();
    if let Some((base, line)) = rest.rsplit_once(':')
        && let Some(line) = position(line)
        && !base.is_empty()
    {
        readings.push((base, line, Some(last)));
    }
    if !rest.is_empty() {
        readings.push((rest, last, None));
    }
    readings
}

fn position(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn parse_in(list: &[&str], existing: &[&str]) -> Result<Command, String> {
        let existing: Vec<PathBuf> = existing.iter().map(PathBuf::from).collect();
        parse_with(&args(list), Path::new("/work"), &|p| existing.iter().any(|e| e == p))
    }

    fn at(path: &str, line: Option<u32>, column: Option<u32>) -> Target {
        Target { path: path.into(), line, column }
    }

    #[test]
    fn paths_resolve_against_cwd() {
        assert_eq!(
            parse_in(&["src", "/abs/a.rs"], &["/work/src", "/abs/a.rs"]),
            Ok(Command::Open(vec![at("/work/src", None, None), at("/abs/a.rs", None, None)]))
        );
        assert_eq!(parse_in(&[], &[]), Ok(Command::Open(vec![])));
    }

    #[test]
    fn positions_split_only_when_the_whole_arg_is_missing() {
        let files = ["/work/a.rs"];
        assert_eq!(parse_in(&["a.rs:12"], &files), Ok(Command::Open(vec![at("/work/a.rs", Some(12), None)])));
        assert_eq!(parse_in(&["a.rs:12:5"], &files), Ok(Command::Open(vec![at("/work/a.rs", Some(12), Some(5))])));
        assert!(parse_in(&["a.rs:0"], &files).is_err());
        assert!(parse_in(&["a.rs:x"], &files).is_err());
        assert!(parse_in(&["missing.rs:3"], &files).is_err());
    }

    // Windows file names cannot contain `:`, and `b:2` reads as a path on drive B.
    #[cfg(unix)]
    #[test]
    fn an_existing_name_with_a_colon_wins_over_a_position() {
        let files = ["/work/b:2"];
        assert_eq!(parse_in(&["b:2"], &files), Ok(Command::Open(vec![at("/work/b:2", None, None)])));
        assert_eq!(parse_in(&["b:2:7"], &files), Ok(Command::Open(vec![at("/work/b:2", Some(7), None)])));
    }

    #[test]
    fn windows_drive_colon_is_not_a_position() {
        assert_eq!(split_position(r"C:\a.rs:10"), vec![(r"C:\a.rs", 10, None)]);
        assert_eq!(split_position(r"C:\a.rs:10:2"), vec![(r"C:\a.rs", 10, Some(2)), (r"C:\a.rs:10", 2, None)]);
        assert!(split_position(r"C:\a.rs").is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn windows_absolute_and_unc_targets_keep_spaces_and_unicode() {
        let local = PathBuf::from(r"C:\项目\my file.rs");
        let network = PathBuf::from(r"\\server\share\folder name");
        let command = parse_with(
            &args(&[r"C:\项目\my file.rs:12:5", r"\\server\share\folder name"]),
            Path::new(r"D:\work"),
            &|path| path == local || path == network,
        );
        assert_eq!(
            command,
            Ok(Command::Open(vec![
                Target { path: local, line: Some(12), column: Some(5) },
                Target { path: network, line: None, column: None },
            ]))
        );
    }

    #[test]
    fn new_window_applies_to_every_path() {
        let files = ["/work/a.md", "/work/--new-window"];
        assert_eq!(
            parse_in(&["--new-window", "a.md:3"], &files),
            Ok(Command::OpenInNewWindow(vec![at("/work/a.md", Some(3), None)]))
        );
        assert_eq!(parse_in(&["--new-window"], &files), Ok(Command::OpenInNewWindow(vec![])));
        assert_eq!(
            parse_in(&["--", "--new-window"], &files),
            Ok(Command::Open(vec![at("/work/--new-window", None, None)]))
        );
        assert!(parse_in(&["diff", "--new-window", "a.md", "a.md"], &files).is_err());
    }

    #[test]
    fn line_and_column_flags_apply_to_the_next_path() {
        let files = ["/work/a.rs", "/work/b.rs"];
        assert_eq!(
            parse_in(&["--line", "12", "--column=5", "a.rs", "b.rs"], &files),
            Ok(Command::Open(vec![at("/work/a.rs", Some(12), Some(5)), at("/work/b.rs", None, None)]))
        );
        assert_eq!(
            parse_in(&["--line=3", "a.rs:9:9"], &files),
            Ok(Command::Open(vec![at("/work/a.rs", Some(3), None)]))
        );
        assert!(parse_in(&["--line", "0", "a.rs"], &files).is_err());
        assert!(parse_in(&["--line"], &files).is_err());
        assert!(parse_in(&["a.rs", "--line", "2"], &files).is_err());
    }

    #[test]
    fn options() {
        assert_eq!(parse_in(&["-h"], &[]), Ok(Command::Help));
        assert_eq!(parse_in(&["--version"], &[]), Ok(Command::Version));
        assert!(parse_in(&["--nope"], &[]).is_err());
        assert_eq!(parse_in(&["--", "-h"], &["/work/-h"]), Ok(Command::Open(vec![at("/work/-h", None, None)])));
    }

    #[test]
    fn existing_diff_command_is_supported() {
        let files = ["/work/a.rs", "/work/b.rs"];
        assert_eq!(
            parse_in(&["diff", "a.rs", "b.rs"], &files),
            Ok(Command::Diff(vec![at("/work/a.rs", None, None), at("/work/b.rs", None, None),]))
        );
        assert!(parse_in(&["diff", "a.rs"], &files).is_err());
        let three = ["/work/a.rs", "/work/b.rs", "/work/base.rs"];
        assert_eq!(
            parse_in(&["diff", "a.rs", "b.rs", "base.rs"], &three),
            Ok(Command::Diff(vec![
                at("/work/a.rs", None, None),
                at("/work/b.rs", None, None),
                at("/work/base.rs", None, None)
            ]))
        );
        assert!(parse_in(&["diff", "a.rs", "b.rs", "base.rs", "a.rs"], &three).is_err());
        assert_eq!(
            parse_in(&["diff", "diff", "b.rs"], &["/work/diff", "/work/b.rs"]),
            Ok(Command::Diff(vec![at("/work/diff", None, None), at("/work/b.rs", None, None),]))
        );
        assert_eq!(parse_in(&["--", "diff"], &["/work/diff"]), Ok(Command::Open(vec![at("/work/diff", None, None)])));
        assert_eq!(
            parse_in(&["--column=4", "a.rs", "b.rs"], &files),
            Ok(Command::Open(vec![at("/work/a.rs", Some(1), Some(4)), at("/work/b.rs", None, None),]))
        );
    }

    #[test]
    fn group_commands_parse_unicode_names_and_paths() {
        assert_eq!(
            parse_in(&["group", "create", "核心交易组", "p1", "/abs/p2", "../p3"], &[]),
            Ok(Command::Action(Action::GroupCreate {
                name: "核心交易组".into(), json: false,
                paths: vec![PathBuf::from("/work/p1"), PathBuf::from("/abs/p2"), PathBuf::from("/work/../p3")],
            }))
        );
        assert_eq!(parse_in(&["group", "list"], &[]), Ok(Command::Action(Action::GroupList { json: false })));
        assert_eq!(parse_in(&["group", "list", "--json"], &[]), Ok(Command::Action(Action::GroupList { json: true })));
        assert_eq!(
            parse_in(&["group", "rename", "核心交易组", "支付联调组"], &[]),
            Ok(Command::Action(Action::GroupRename { from: "核心交易组".into(), to: "支付联调组".into(), json: false }))
        );
        assert_eq!(
            parse_in(&["group", "focus", "支付联调组"], &[]),
            Ok(Command::Action(Action::GroupFocus { name: "支付联调组".into(), json: false }))
        );
        assert!(parse_in(&["group"], &[]).is_err());
        assert_eq!(parse_in(&["group", "create", "--json", "组A", "--", "space p", "--json"], &[]),
            Ok(Command::Action(Action::GroupCreate { name: "组A".into(), json: true,
                paths: vec![PathBuf::from("/work/space p"), PathBuf::from("/work/--json")] })));
        assert!(parse_in(&["group", "create", "组A"], &[]).is_err());
        assert!(parse_in(&["group", "create", "   ", "p1"], &[]).is_err());
        assert!(parse_in(&["group", "rename", "only-one"], &[]).is_err());
        assert!(parse_in(&["group", "focus"], &[]).is_err());
        assert!(parse_in(&["group", "unknown"], &[]).is_err());
        assert_eq!(parse_in(&["--", "group"], &["/work/group"]), Ok(Command::Open(vec![at("/work/group", None, None)])));
    }

    #[test]
    fn git_diff_command_parses_base_file_line_and_rejects_invalid_args() {
        assert_eq!(
            parse_in(&["git-diff", "--base", "origin/master", "--file", "src/Main.java", "--line", "42"], &[]),
            Ok(Command::Action(Action::GitDiff {
                project: None,
                base: "origin/master".into(),
                file: PathBuf::from("/work/src/Main.java"),
                line: Some(42),
                column: None,
            }))
        );
        assert_eq!(
            parse_in(&["git-diff", "--project=/repo", "--base=origin/master", "--file=src/A.rs", "--line=12"], &[]),
            Ok(Command::Action(Action::GitDiff {
                project: Some(PathBuf::from("/repo")),
                base: "origin/master".into(),
                file: PathBuf::from("/repo/src/A.rs"),
                line: Some(12),
                column: None,
            }))
        );
        assert!(parse_in(&["git-diff", "--file", "src/A.rs"], &[]).is_err());
        assert!(parse_in(&["git-diff", "--base", "origin/master"], &[]).is_err());
        assert!(parse_in(&["git-diff", "--base", "origin/master", "--file", "a.rs", "--line", "0"], &[]).is_err());
        assert!(parse_in(&["git-diff", "--base", "origin/master", "--file", "a.rs", "--line", "-3"], &[]).is_err());
        assert_eq!(
            parse_in(&["--", "git-diff"], &["/work/git-diff"]),
            Ok(Command::Open(vec![at("/work/git-diff", None, None)]))
        );
    }

    #[test]
    fn req_and_cr_commands_parse_correctly_and_keep_existing_paths_working() {
        assert_eq!(
            parse_in(&["req", "list", "--root", "/records", "--json"], &[]),
            Ok(Command::Action(Action::ReqList { root: Some(PathBuf::from("/records")), json: true }))
        );
        assert_eq!(
            parse_in(&["req", "open", "REQ-2001", "--root", "/records", "--json"], &[]),
            Ok(Command::Action(Action::ReqOpen {
                query: "REQ-2001".into(),
                root: Some(PathBuf::from("/records")),
                json: true,
            }))
        );
        assert_eq!(
            parse_in(&["req", "base", "set", "--repo", "svc", "--base", "_tmp/my-diff-base/feat", "--json"], &[]),
            Ok(Command::Action(Action::ReqBaseSet {
                repo: PathBuf::from("/work/svc"),
                base: "_tmp/my-diff-base/feat".into(),
                json: true,
            }))
        );
        assert_eq!(
            parse_in(
                &[
                    "cr",
                    "navigate",
                    "--project",
                    "/repo",
                    "--signature",
                    "demo.OrderService.submit(Long, String)",
                    "--mode",
                    "diff",
                    "--wait-reveal",
                    "--json",
                ],
                &[],
            ),
            Ok(Command::Action(Action::CrNavigate {
                project: PathBuf::from("/repo"),
                signature: "demo.OrderService.submit(Long, String)".into(),
                mode: "diff".into(),
                wait_reveal: true,
                json: true,
            }))
        );
        assert_eq!(
            parse_in(
                &[
                    "cr",
                    "writeback",
                    "--item",
                    "repo::sig",
                    "--agent",
                    "worker-1",
                    "--task",
                    "t-1",
                    "--note",
                    "fixed null",
                    "--files",
                    "a.java,b.java",
                    "--json",
                ],
                &[],
            ),
            Ok(Command::Action(Action::CrWriteback {
                item: "repo::sig".into(),
                agent: "worker-1".into(),
                task: Some("t-1".into()),
                note: "fixed null".into(),
                files: vec!["a.java".into(), "b.java".into()],
                request_id: None,
                status: None,
                json: true,
            }))
        );
        assert!(parse_in(&["req"], &[]).is_err());
        assert!(parse_in(&["cr", "navigate", "--project", "/repo", "--signature", "a", "--mode", "bad"], &[]).is_err());
        assert_eq!(parse_in(&["--", "req"], &["/work/req"]), Ok(Command::Open(vec![at("/work/req", None, None)])));
        assert_eq!(parse_in(&["--", "cr"], &["/work/cr"]), Ok(Command::Open(vec![at("/work/cr", None, None)])));
    }
}
