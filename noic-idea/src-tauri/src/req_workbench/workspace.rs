//! Pillar 1: Multi-repo requirement workspace discovery, Markdown parsing, path sanitization,
//! worktree/branch pre-open validation, duplicate-ID conflict detection, and archived read-only enforcement.

use super::types::*;
use ide_core::{IdeError, IdeResult};
use regex::Regex;
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

static REQ_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:[-*]\s*)?\*\*Requirement[:：]?\*\*[:：]?\s*(.+)$|^\s*(?:[-*]\s*)?Requirement[:：]\s*(.+)$").unwrap()
});
static META_FIELD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:[-*]\s*)?\*\*([A-Za-z0-9 _-]+)[:：]\*\*\s*(.*)$").unwrap()
});
static MD_LINK_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\(([^)]+)\)").unwrap());
static TODO_LINE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[-*]\s+\[([ xX])\]\s+(.+)$").unwrap());
static PREFIXED_URL_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:/|=)([A-Z][A-Z0-9_]{1,15}-\d{2,10})(?:[/?#&]|$)").unwrap());
static PREFIXED_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b([A-Z][A-Z0-9_]{1,15}-\d{2,10})\b").unwrap());
static NUMERIC_URL_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:/|=)(\d{3,10})(?:[/?#&]|$)").unwrap());
static NUMERIC_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\d{4,10})\b").unwrap());

/// Expands a leading `~/` using `dirs::home_dir()` and strips surrounding Markdown backticks.
pub fn expand_markdown_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_matches('`').trim();
    if trimmed.is_empty() || trimmed == "—" || trimmed == "-" || trimmed == "N/A" {
        return None;
    }
    if trimmed.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = dirs::home_dir()?;
        Some(home.join(rest))
    } else if trimmed == "~" {
        dirs::home_dir()
    } else {
        Some(PathBuf::from(trimmed))
    }
}

/// Validates that `candidate` does not escape `allowed_root` via `..` or symlinks.
pub fn resolve_safe_local_path(base_dir: &Path, allowed_root: &Path, raw_target: &str) -> Result<PathBuf, String> {
    let clean = raw_target.split('#').next().unwrap_or("").split('?').next().unwrap_or("").trim();
    if clean.is_empty() {
        return Err("空路径".into());
    }
    if clean.contains('\0') {
        return Err("包含非法空字符".into());
    }
    let path = if clean.starts_with("~/") {
        expand_markdown_path(clean).ok_or_else(|| "无法解析 ~ 目录".to_owned())?
    } else {
        let p = PathBuf::from(clean);
        if p.is_absolute() { p } else { base_dir.join(p) }
    };
    let canonical_root = dunce::canonicalize(allowed_root).unwrap_or_else(|_| allowed_root.to_path_buf());
    if path.exists() {
        let canonical = dunce::canonicalize(&path).map_err(|e| format!("无法规范化路径: {e}"))?;
        if !canonical.starts_with(&canonical_root) {
            return Err(format!("路径越界（超出记录根目录）: {}", clean));
        }
        Ok(canonical)
    } else {
        // Lexically normalize to detect `..` traversal even when target does not exist yet.
        let mut norm = PathBuf::new();
        for comp in path.components() {
            match comp {
                Component::ParentDir => {
                    if !norm.pop() {
                        return Err(format!("路径穿越拦截: {}", clean));
                    }
                }
                Component::CurDir => {}
                other => norm.push(other),
            }
        }
        let norm_check = if let Some(parent) = norm.parent().filter(|p| p.exists()) {
            dunce::canonicalize(parent)
                .map(|p| p.join(norm.file_name().unwrap_or_default()))
                .unwrap_or(norm)
        } else {
            norm
        };
        if !norm_check.starts_with(&canonical_root) {
            return Err(format!("路径越界（超出记录根目录）: {}", clean));
        }
        Ok(norm_check)
    }
}

/// Classifies a Markdown link target safely: local file within records_root, read-only http(s) URL,
/// or blocked unsafe scheme (`javascript:`, `file:`, shell-like schemes, traversal).
pub fn classify_link(
    label: &str,
    raw_target: &str,
    source_file: &str,
    req_dir: &Path,
    records_root: &Path,
) -> RequirementLink {
    let target = raw_target.trim().trim_matches('<').trim_matches('>').trim();
    let lower = target.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return RequirementLink {
            label: label.trim().to_owned(),
            target: target.to_owned(),
            source_file: source_file.to_owned(),
            kind: LinkKind::ExternalUrl,
            resolved_path: None,
            warning: None,
        };
    }
    if lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("shell:")
        || lower.starts_with("file:")
        || target.contains("$(")
        || target.contains('`')
    {
        return RequirementLink {
            label: label.trim().to_owned(),
            target: target.to_owned(),
            source_file: source_file.to_owned(),
            kind: LinkKind::BlockedUnsafe,
            resolved_path: None,
            warning: Some("已拦截不安全链接协议或可疑语法".into()),
        };
    }
    match resolve_safe_local_path(req_dir, records_root, target) {
        Ok(resolved) => RequirementLink {
            label: label.trim().to_owned(),
            target: target.to_owned(),
            source_file: source_file.to_owned(),
            kind: LinkKind::LocalFile,
            resolved_path: Some(resolved.to_string_lossy().into_owned()),
            warning: (!resolved.exists()).then(|| "本地文件暂不存在".into()),
        },
        Err(reason) => RequirementLink {
            label: label.trim().to_owned(),
            target: target.to_owned(),
            source_file: source_file.to_owned(),
            kind: LinkKind::BlockedUnsafe,
            resolved_path: None,
            warning: Some(reason),
        },
    }
}

/// Parses `**Requirement:**` value supporting bare URL, Markdown link, or plain ID.
pub fn parse_requirement_value(raw: &str) -> (Option<String>, Option<String>, Option<String>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "—" || trimmed == "-" {
        return (None, None, None);
    }
    if let Some(cap) = MD_LINK_RE.captures(trimmed) {
        let label = cap.get(1).map(|m| m.as_str().trim().to_owned()).unwrap_or_default();
        let url = cap.get(2).map(|m| m.as_str().trim().to_owned()).unwrap_or_default();
        // Prefer prefixed ID in URL (e.g. `/requirement/TICKET-12345`), then prefixed ID in label
        // (e.g. `[REQ-9001 ...]`), then numeric ID in URL, avoiding false hits on years in labels.
        let id = extract_prefixed_url_id(&url)
            .or_else(|| extract_prefixed_token(&label))
            .or_else(|| extract_numeric_url_id(&url))
            .or_else(|| extract_numeric_token(&label));
        let safe_url = (url.starts_with("http://") || url.starts_with("https://")).then_some(url);
        return (id, safe_url, (!label.is_empty()).then_some(label));
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let url = trimmed.split_whitespace().next().unwrap_or(trimmed).to_owned();
        let id = extract_prefixed_url_id(&url).or_else(|| extract_numeric_url_id(&url));
        return (id, Some(url), None);
    }
    let id = extract_prefixed_token(trimmed)
        .or_else(|| extract_numeric_token(trimmed))
        .or_else(|| Some(trimmed.trim_matches('`').to_owned()));
    (id, None, Some(trimmed.trim_matches('`').to_owned()))
}

fn extract_prefixed_url_id(url: &str) -> Option<String> {
    PREFIXED_URL_ID_RE.captures(url).and_then(|c| c.get(1)).map(|m| m.as_str().to_owned())
}

fn extract_prefixed_token(text: &str) -> Option<String> {
    PREFIXED_TOKEN_RE.captures(text).and_then(|c| c.get(1)).map(|m| m.as_str().to_owned())
}

fn extract_numeric_url_id(url: &str) -> Option<String> {
    NUMERIC_URL_ID_RE.captures(url).and_then(|c| c.get(1)).map(|m| m.as_str().to_owned())
}

fn extract_numeric_token(text: &str) -> Option<String> {
    NUMERIC_TOKEN_RE.captures(text).and_then(|c| c.get(1)).map(|m| m.as_str().to_owned())
}

#[derive(Default)]
pub struct ParsedStateMd {
    pub req_id: Option<String>,
    pub req_url: Option<String>,
    pub req_label: Option<String>,
    pub status: Option<String>,
    pub last_activity: Option<String>,
    pub completed_at: Option<String>,
    pub completion_mode: Option<String>,
    pub todos: Vec<RequirementTodoItem>,
    pub links: Vec<RequirementLink>,
    pub verification_notes: Vec<String>,
}

pub fn parse_state_md(content: &str, req_dir: &Path, records_root: &Path) -> ParsedStateMd {
    let mut out = ParsedStateMd::default();
    let mut in_verification = false;
    for (idx, line) in content.lines().enumerate() {
        let line_no = (idx + 1) as u32;
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            let lower = trimmed.to_ascii_lowercase();
            in_verification = trimmed.contains("验证")
                || trimmed.contains("验收")
                || lower.contains("verification")
                || lower.contains("delivery");
        }
        if let Some(cap) = REQ_LINE_RE.captures(line) {
            let raw = cap.get(1).or_else(|| cap.get(2)).map(|m| m.as_str()).unwrap_or("");
            let (id, url, label) = parse_requirement_value(raw);
            if id.is_some() {
                out.req_id = id;
            }
            if url.is_some() {
                out.req_url = url;
            }
            if label.is_some() {
                out.req_label = label;
            }
            if let Some(ref u) = out.req_url {
                out.links.push(classify_link(
                    out.req_label.as_deref().unwrap_or("主需求链接"),
                    u,
                    "STATE.md",
                    req_dir,
                    records_root,
                ));
            }
            continue;
        }
        if let Some(cap) = META_FIELD_RE.captures(line) {
            let key = cap.get(1).map(|m| m.as_str().trim().to_ascii_lowercase()).unwrap_or_default();
            let val = cap.get(2).map(|m| m.as_str().trim().to_owned()).unwrap_or_default();
            if !val.is_empty() && val != "—" {
                match key.as_str() {
                    "status" => out.status = Some(val),
                    "last activity" => out.last_activity = Some(val),
                    "completed at" => out.completed_at = Some(val),
                    "completion mode" => out.completion_mode = Some(val),
                    _ => {}
                }
            }
        }
        if let Some(cap) = TODO_LINE_RE.captures(line) {
            let done = cap.get(1).is_some_and(|m| m.as_str().eq_ignore_ascii_case("x"));
            let text = cap.get(2).map(|m| m.as_str().trim().to_owned()).unwrap_or_default();
            if !text.is_empty() {
                out.todos.push(RequirementTodoItem {
                    text,
                    done,
                    source_file: "STATE.md".into(),
                    line: line_no,
                });
            }
        } else if in_verification && (trimmed.starts_with('-') || trimmed.starts_with('*')) {
            let note = trimmed.trim_start_matches(['-', '*', ' ']).trim();
            if !note.is_empty() {
                out.verification_notes.push(note.to_owned());
            }
        }
        for cap in MD_LINK_RE.captures_iter(line) {
            let label = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            let target = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            if !target.is_empty() {
                out.links.push(classify_link(label, target, "STATE.md", req_dir, records_root));
            }
        }
    }
    dedup_links(&mut out.links);
    out
}

/// Parses association tables & links from `config.md`.
pub fn parse_config_md_links(content: &str, req_dir: &Path, records_root: &Path) -> Vec<RequirementLink> {
    let mut links = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('|') && trimmed.ends_with('|') {
            let cells = split_md_table_row(trimmed);
            if cells.iter().all(|c| c.chars().all(|ch| ch == '-' || ch == ':' || ch.is_whitespace())) {
                continue;
            }
            let row_label = cells.first().map(|s| s.trim().trim_matches('`')).unwrap_or("关联项");
            for cell in &cells {
                let mut found_md_link = false;
                for cap in MD_LINK_RE.captures_iter(cell) {
                    found_md_link = true;
                    let label = cap.get(1).map(|m| m.as_str()).unwrap_or(row_label);
                    let target = cap.get(2).map(|m| m.as_str()).unwrap_or("");
                    links.push(classify_link(label, target, "config.md", req_dir, records_root));
                }
                if !found_md_link {
                    let clean = cell.trim().trim_matches('`').trim();
                    if clean.starts_with("http://")
                        || clean.starts_with("https://")
                        || clean.starts_with("airecord/")
                        || clean.starts_with("record/")
                        || clean.starts_with("source/")
                        || clean.ends_with(".md")
                        || clean.ends_with(".drawio")
                    {
                        links.push(classify_link(row_label, clean, "config.md", req_dir, records_root));
                    }
                }
            }
            continue;
        }
        for cap in MD_LINK_RE.captures_iter(line) {
            let label = cap.get(1).map(|m| m.as_str()).unwrap_or("关联链接");
            let target = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            links.push(classify_link(label, target, "config.md", req_dir, records_root));
        }
    }
    dedup_links(&mut links);
    links
}

fn dedup_links(links: &mut Vec<RequirementLink>) {
    let mut seen = HashSet::new();
    links.retain(|l| seen.insert((l.target.clone(), l.source_file.clone())));
}

fn split_md_table_row(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut in_code = false;
    let mut chars = inner.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if chars.peek() == Some(&'|') => {
                current.push('|');
                chars.next();
            }
            '`' => {
                in_code = !in_code;
                current.push(ch);
            }
            '|' if !in_code => {
                cells.push(current.trim().to_owned());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    cells.push(current.trim().to_owned());
    cells
}

fn is_separator_row(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells
            .iter()
            .all(|c| !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':' || ch.is_whitespace()))
}

fn normalize_header(raw: &str) -> String {
    raw.trim()
        .trim_matches(['`', '*', '[', ']'])
        .replace(' ', "")
        .to_ascii_lowercase()
}

/// Parses `airecord/WORKTREES.md` by column header names:
/// `仓库 | 主仓路径 | Worktree 路径 | 分支 | [用途] | HEAD | Upstream` (and tolerates optional extra columns).
pub fn parse_worktrees_md(content: &str) -> Vec<WorktreeEntry> {
    let lines: Vec<&str> = content.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if !trimmed.starts_with('|') {
            i += 1;
            continue;
        }
        let header_cells = split_md_table_row(trimmed);
        if i + 1 >= lines.len() {
            break;
        }
        let sep_cells = split_md_table_row(lines[i + 1].trim());
        if !is_separator_row(&sep_cells) {
            i += 1;
            continue;
        }
        let mut col_repo = None;
        let mut col_main = None;
        let mut col_wt = None;
        let mut col_branch = None;
        let mut col_purpose = None;
        let mut col_head = None;
        let mut col_upstream = None;
        for (idx, h) in header_cells.iter().enumerate() {
            let norm = normalize_header(h);
            match norm.as_str() {
                "仓库" | "仓库名" | "repo" | "repository" => col_repo = Some(idx),
                "主仓路径" | "主仓" | "mainrepo" | "mainrepopath" => col_main = Some(idx),
                "worktree路径" | "worktree" | "工作树路径" | "worktreepath" => col_wt = Some(idx),
                "分支" | "branch" => col_branch = Some(idx),
                "用途" | "purpose" | "作用" => col_purpose = Some(idx),
                "head" | "commit" => col_head = Some(idx),
                "upstream" | "上游" | "远端分支" => col_upstream = Some(idx),
                _ => {}
            }
        }
        i += 2;
        if col_wt.is_none() || col_branch.is_none() {
            continue;
        }
        while i < lines.len() {
            let row_line = lines[i].trim();
            if !row_line.starts_with('|') {
                break;
            }
            let cells = split_md_table_row(row_line);
            i += 1;
            if is_separator_row(&cells) {
                continue;
            }
            let cell = |col: Option<usize>| -> String {
                col.and_then(|idx| cells.get(idx))
                    .map(|s| s.trim().to_owned())
                    .unwrap_or_default()
            };
            let wt_raw = cell(col_wt);
            let branch_raw = cell(col_branch).trim_matches('`').trim().to_owned();
            if wt_raw.is_empty() && branch_raw.is_empty() {
                continue;
            }
            let main_raw = cell(col_main);
            let repo_raw = cell(col_repo).trim_matches('`').trim().to_owned();
            let wt_expanded = expand_markdown_path(&wt_raw);
            let main_expanded = expand_markdown_path(&main_raw);
            let repo_name = if !repo_raw.is_empty() {
                repo_raw
            } else {
                wt_expanded
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "unknown-repo".into())
            };
            let clean_opt = |s: String| {
                let v = s.trim().trim_matches('`').trim().to_owned();
                (!v.is_empty() && v != "—" && v != "-").then_some(v)
            };
            out.push(WorktreeEntry {
                repo_name,
                main_repo_raw: main_raw,
                main_repo_path: main_expanded.map(|p| p.to_string_lossy().into_owned()),
                worktree_raw: wt_raw,
                worktree_path: wt_expanded.map(|p| p.to_string_lossy().into_owned()),
                expected_branch: branch_raw,
                purpose: clean_opt(cell(col_purpose)),
                recorded_head: clean_opt(cell(col_head)),
                recorded_upstream: clean_opt(cell(col_upstream)),
            });
        }
    }
    out
}

/// Runs a strictly read-only git command without hooks, fsmonitor, or external filters.
pub fn run_git_ro(repo_dir: &Path, args: &[&str]) -> IdeResult<(i32, String, String)> {
    let output = Command::new("git")
        .current_dir(repo_dir)
        .args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "diff.external="])
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| IdeError::internal(format!("执行只读 git 命令失败: {e}")))?;
    Ok((
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

/// Inspects and strictly validates every worktree row without mutating Git or opening windows.
pub fn validate_worktrees(entries: &[WorktreeEntry]) -> (Vec<WorktreeRuntimeStatus>, Vec<String>) {
    let mut results = Vec::new();
    let mut blockers = Vec::new();
    let mut seen_canon_paths: BTreeMap<PathBuf, String> = BTreeMap::new();

    for entry in entries {
        let Some(ref raw_wt_str) = entry.worktree_path else {
            let msg = format!("仓库 {} 缺少有效 Worktree 路径（原文: {}）", entry.repo_name, entry.worktree_raw);
            blockers.push(msg.clone());
            results.push(WorktreeRuntimeStatus {
                repo_name: entry.repo_name.clone(),
                expected_branch: entry.expected_branch.clone(),
                actual_branch: None,
                head_oid: None,
                worktree_path: entry.worktree_raw.clone(),
                main_repo_path: entry.main_repo_path.clone(),
                purpose: entry.purpose.clone(),
                validation: WorktreeValidationKind::UnsafePath,
                validation_message: Some(msg),
                dirty_count: 0,
                staged_count: 0,
                unstaged_count: 0,
                untracked_count: 0,
                conflicted_count: 0,
                upstream: None,
                ahead: None,
                behind: None,
            });
            continue;
        };
        let wt_path = PathBuf::from(raw_wt_str);
        if !wt_path.is_dir() {
            let msg = format!("仓库 {} 的 Worktree 目录不存在: {}", entry.repo_name, wt_path.display());
            blockers.push(msg.clone());
            results.push(WorktreeRuntimeStatus {
                repo_name: entry.repo_name.clone(),
                expected_branch: entry.expected_branch.clone(),
                actual_branch: None,
                head_oid: None,
                worktree_path: raw_wt_str.clone(),
                main_repo_path: entry.main_repo_path.clone(),
                purpose: entry.purpose.clone(),
                validation: WorktreeValidationKind::MissingPath,
                validation_message: Some(msg),
                dirty_count: 0,
                staged_count: 0,
                unstaged_count: 0,
                untracked_count: 0,
                conflicted_count: 0,
                upstream: None,
                ahead: None,
                behind: None,
            });
            continue;
        }
        let canon_wt = dunce::canonicalize(&wt_path).unwrap_or(wt_path);
        let canon_main = entry
            .main_repo_path
            .as_deref()
            .map(Path::new)
            .filter(|p| p.exists())
            .and_then(|p| dunce::canonicalize(p).ok());

        if let Some(prev_repo) = seen_canon_paths.insert(canon_wt.clone(), entry.repo_name.clone()) {
            let msg = format!(
                "仓库 {} 与 {} 指向同一规范化路径: {}",
                entry.repo_name,
                prev_repo,
                canon_wt.display()
            );
            blockers.push(msg.clone());
            results.push(WorktreeRuntimeStatus {
                repo_name: entry.repo_name.clone(),
                expected_branch: entry.expected_branch.clone(),
                actual_branch: None,
                head_oid: None,
                worktree_path: canon_wt.to_string_lossy().into_owned(),
                main_repo_path: canon_main.map(|p| p.to_string_lossy().into_owned()),
                purpose: entry.purpose.clone(),
                validation: WorktreeValidationKind::DuplicatePath,
                validation_message: Some(msg),
                dirty_count: 0,
                staged_count: 0,
                unstaged_count: 0,
                untracked_count: 0,
                conflicted_count: 0,
                upstream: None,
                ahead: None,
                behind: None,
            });
            continue;
        }

        // Verify exact Git toplevel equals this canonical worktree path.
        let toplevel = run_git_ro(&canon_wt, &["rev-parse", "--show-toplevel"])
            .ok()
            .filter(|(c, _, _)| *c == 0)
            .map(|(_, out, _)| PathBuf::from(out.trim()))
            .and_then(|p| dunce::canonicalize(&p).ok().or(Some(p)));
        let Some(toplevel_path) = toplevel else {
            let msg = format!("仓库 {} 的路径不是有效 Git 仓库: {}", entry.repo_name, canon_wt.display());
            blockers.push(msg.clone());
            results.push(WorktreeRuntimeStatus {
                repo_name: entry.repo_name.clone(),
                expected_branch: entry.expected_branch.clone(),
                actual_branch: None,
                head_oid: None,
                worktree_path: canon_wt.to_string_lossy().into_owned(),
                main_repo_path: canon_main.map(|p| p.to_string_lossy().into_owned()),
                purpose: entry.purpose.clone(),
                validation: WorktreeValidationKind::NotGitRepo,
                validation_message: Some(msg),
                dirty_count: 0,
                staged_count: 0,
                unstaged_count: 0,
                untracked_count: 0,
                conflicted_count: 0,
                upstream: None,
                ahead: None,
                behind: None,
            });
            continue;
        };

        // Guard against symlink/misconfiguration accidentally landing on the main repo instead of the worktree.
        let wt_looks_distinct_from_main = entry.main_repo_path.as_deref().is_some_and(|m| m != raw_wt_str);
        if toplevel_path != canon_wt || (wt_looks_distinct_from_main && canon_main.as_ref() == Some(&canon_wt)) {
            let msg = format!(
                "仓库 {} 的 Worktree 路径异常（解析到主仓或上级仓库 {}，而非独立 Worktree {}）",
                entry.repo_name,
                toplevel_path.display(),
                canon_wt.display()
            );
            blockers.push(msg.clone());
            results.push(WorktreeRuntimeStatus {
                repo_name: entry.repo_name.clone(),
                expected_branch: entry.expected_branch.clone(),
                actual_branch: None,
                head_oid: None,
                worktree_path: canon_wt.to_string_lossy().into_owned(),
                main_repo_path: canon_main.map(|p| p.to_string_lossy().into_owned()),
                purpose: entry.purpose.clone(),
                validation: WorktreeValidationKind::PointsToMainRepo,
                validation_message: Some(msg),
                dirty_count: 0,
                staged_count: 0,
                unstaged_count: 0,
                untracked_count: 0,
                conflicted_count: 0,
                upstream: None,
                ahead: None,
                behind: None,
            });
            continue;
        }

        let head_oid = run_git_ro(&canon_wt, &["rev-parse", "--verify", "--quiet", "HEAD"])
            .ok()
            .filter(|(c, _, _)| *c == 0)
            .map(|(_, out, _)| out.trim().to_owned())
            .filter(|s| !s.is_empty());

        let actual_branch = run_git_ro(&canon_wt, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            .ok()
            .filter(|(c, _, _)| *c == 0)
            .map(|(_, out, _)| out.trim().to_owned())
            .filter(|s| !s.is_empty());

        let (staged_count, unstaged_count, untracked_count, conflicted_count) = inspect_porcelain_counts(&canon_wt);
        let dirty_count = staged_count + unstaged_count + untracked_count + conflicted_count;
        let (upstream, ahead, behind) = inspect_local_upstream(&canon_wt);

        let (validation, validation_message) = if !entry.expected_branch.is_empty()
            && entry.expected_branch != "—"
            && entry.expected_branch != "-"
        {
            match actual_branch.as_deref() {
                Some(actual) if actual == entry.expected_branch => (WorktreeValidationKind::Ok, None),
                Some(actual) => {
                    let msg = format!(
                        "仓库 {} 分支漂移：WORKTREES.md 期望 `{}`，实际为 `{}`（已拦截，未切分支）",
                        entry.repo_name, entry.expected_branch, actual
                    );
                    blockers.push(msg.clone());
                    (WorktreeValidationKind::BranchDrift, Some(msg))
                }
                None => {
                    let short = head_oid.as_deref().map(|s| &s[..s.len().min(8)]).unwrap_or("unknown");
                    let msg = format!(
                        "仓库 {} 分支漂移：WORKTREES.md 期望 `{}`，实际为游离 HEAD ({short})（已拦截，未切分支）",
                        entry.repo_name, entry.expected_branch
                    );
                    blockers.push(msg.clone());
                    (WorktreeValidationKind::BranchDrift, Some(msg))
                }
            }
        } else {
            (WorktreeValidationKind::Ok, None)
        };

        results.push(WorktreeRuntimeStatus {
            repo_name: entry.repo_name.clone(),
            expected_branch: entry.expected_branch.clone(),
            actual_branch,
            head_oid,
            worktree_path: canon_wt.to_string_lossy().into_owned(),
            main_repo_path: canon_main.map(|p| p.to_string_lossy().into_owned()),
            purpose: entry.purpose.clone(),
            validation,
            validation_message,
            dirty_count,
            staged_count,
            unstaged_count,
            untracked_count,
            conflicted_count,
            upstream,
            ahead,
            behind,
        });
    }

    (results, blockers)
}

pub fn inspect_porcelain_counts(repo_dir: &Path) -> (u32, u32, u32, u32) {
    let Ok((0, out, _)) = run_git_ro(repo_dir, &["status", "--porcelain=v1", "-z"]) else {
        return (0, 0, 0, 0);
    };
    let (mut staged, mut unstaged, mut untracked, mut conflicted) = (0u32, 0u32, 0u32, 0u32);
    let mut parts = out.split('\0');
    while let Some(entry) = parts.next() {
        if entry.len() < 3 {
            continue;
        }
        let bytes = entry.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        if matches!(x, 'R' | 'C') {
            let _ = parts.next();
        }
        if x == '?' && y == '?' {
            untracked += 1;
        } else if x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D') {
            conflicted += 1;
        } else {
            if x != ' ' {
                staged += 1;
            }
            if y != ' ' {
                unstaged += 1;
            }
        }
    }
    (staged, unstaged, untracked, conflicted)
}

pub fn inspect_local_upstream(repo_dir: &Path) -> (Option<String>, Option<u32>, Option<u32>) {
    let upstream = run_git_ro(repo_dir, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
        .ok()
        .filter(|(c, _, _)| *c == 0)
        .map(|(_, out, _)| out.trim().to_owned())
        .filter(|s| !s.is_empty());
    let Some(ref up) = upstream else {
        return (None, None, None);
    };
    let counts = run_git_ro(repo_dir, &["rev-list", "--left-right", "--count", &format!("{up}...HEAD")])
        .ok()
        .filter(|(c, _, _)| *c == 0)
        .and_then(|(_, out, _)| {
            let mut split = out.split_whitespace();
            let behind: u32 = split.next()?.parse().ok()?;
            let ahead: u32 = split.next()?.parse().ok()?;
            Some((ahead, behind))
        });
    (upstream, counts.map(|c| c.0), counts.map(|c| c.1))
}

/// Discovers all requirement directories under `records_root/{todo,ing,done}/<short_name>`.
pub fn discover_requirements(records_root: &Path) -> IdeResult<Vec<RequirementSummary>> {
    let canon_root = dunce::canonicalize(records_root)
        .map_err(|e| IdeError::not_found(format!("记录根目录不存在: {}: {e}", records_root.display())))?;
    if !canon_root.is_dir() {
        return Err(IdeError::invalid(format!("记录根目录不是文件夹: {}", canon_root.display())));
    }
    let mut items = Vec::new();
    for (stage_dir, stage) in [
        ("ing", RequirementStage::Ing),
        ("todo", RequirementStage::Todo),
        ("done", RequirementStage::Done),
    ] {
        let dir = canon_root.join(stage_dir);
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut children: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
            .collect();
        children.sort();
        for req_dir in children {
            if let Ok(detail) = load_requirement_summary(&req_dir, stage, &canon_root) {
                items.push(detail);
            }
        }
    }
    Ok(items)
}

fn load_requirement_summary(
    req_dir: &Path,
    stage: RequirementStage,
    records_root: &Path,
) -> IdeResult<RequirementSummary> {
    let canon_dir = dunce::canonicalize(req_dir).unwrap_or_else(|_| req_dir.to_path_buf());
    let short_name = canon_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "unnamed".into());
    let state_text = std::fs::read_to_string(canon_dir.join("STATE.md")).unwrap_or_default();
    let parsed_state = parse_state_md(&state_text, &canon_dir, records_root);
    let wt_text = std::fs::read_to_string(canon_dir.join("airecord").join("WORKTREES.md")).unwrap_or_default();
    let wt_entries = parse_worktrees_md(&wt_text);
    let open_todo_count = parsed_state.todos.iter().filter(|t| !t.done).count() as u32;
    let done_todo_count = parsed_state.todos.iter().filter(|t| t.done).count() as u32;

    Ok(RequirementSummary {
        req_id: parsed_state.req_id,
        req_url: parsed_state.req_url,
        req_label: parsed_state.req_label,
        short_name,
        stage,
        read_only: stage == RequirementStage::Done,
        dir_path: canon_dir.to_string_lossy().into_owned(),
        status: parsed_state.status,
        last_activity: parsed_state.last_activity,
        completed_at: parsed_state.completed_at,
        completion_mode: parsed_state.completion_mode,
        worktree_count: wt_entries.len() as u32,
        open_todo_count,
        done_todo_count,
    })
}

fn normalize_id_match(a: &str, b: &str) -> bool {
    let a = a.trim().to_ascii_uppercase();
    let b = b.trim().to_ascii_uppercase();
    if a == b {
        return true;
    }
    let a_is_digits = !a.is_empty() && a.chars().all(|c| c.is_ascii_digit());
    let b_is_digits = !b.is_empty() && b.chars().all(|c| c.is_ascii_digit());
    if a_is_digits || b_is_digits {
        let a_num = a.rsplit('-').next().unwrap_or(&a);
        let b_num = b.rsplit('-').next().unwrap_or(&b);
        return !a_num.is_empty() && a_num.chars().all(|c| c.is_ascii_digit()) && a_num == b_num;
    }
    false
}

/// Resolves a requirement by ID, short name, or directory path.
/// Explicitly rejects duplicate requirement ID conflicts across `todo/ing/done`.
pub fn resolve_requirement_dir(records_root: &Path, query: &str) -> IdeResult<(PathBuf, RequirementStage)> {
    let canon_root = dunce::canonicalize(records_root)
        .map_err(|e| IdeError::not_found(format!("记录根目录不存在: {}: {e}", records_root.display())))?;
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(IdeError::invalid("需求查询条件不能为空"));
    }

    // 1. Direct directory path match (safe-checked inside records_root).
    let maybe_path = expand_markdown_path(trimmed).unwrap_or_else(|| PathBuf::from(trimmed));
    let candidate_dir = if maybe_path.is_absolute() { maybe_path } else { canon_root.join(&maybe_path) };
    if candidate_dir.is_dir() {
        let canon = dunce::canonicalize(&candidate_dir)
            .map_err(|e| IdeError::invalid(format!("无法规范化需求目录: {e}")))?;
        if !canon.starts_with(&canon_root) {
            return Err(IdeError::invalid(format!("安全拦截：目录不在选定的记录根目录下: {}", trimmed)));
        }
        let stage = infer_stage(&canon, &canon_root)?;
        return Ok((canon, stage));
    }

    let all = discover_requirements(&canon_root)?;

    // 2. Main requirement ID match — check duplicate ID conflicts strictly.
    let id_matches: Vec<&RequirementSummary> = all
        .iter()
        .filter(|r| r.req_id.as_deref().is_some_and(|id| normalize_id_match(id, trimmed)))
        .collect();
    if id_matches.len() > 1 {
        let list: Vec<String> = id_matches
            .iter()
            .map(|r| format!("[{}] {} ({})", r.stage.as_str(), r.short_name, r.dir_path))
            .collect();
        return Err(IdeError::invalid(format!(
            "主需求编号 `{trimmed}` 存在同号冲突（匹配 {} 个目录），已拦截执行：{}",
            id_matches.len(),
            list.join("；")
        )));
    }
    if let Some(only) = id_matches.first() {
        return Ok((PathBuf::from(&only.dir_path), only.stage));
    }

    // 3. Short-name match — also guard duplicate short names across todo/ing/done.
    let name_matches: Vec<&RequirementSummary> = all.iter().filter(|r| r.short_name == trimmed).collect();
    if name_matches.len() > 1 {
        let list: Vec<String> = name_matches
            .iter()
            .map(|r| format!("[{}] {}", r.stage.as_str(), r.dir_path))
            .collect();
        return Err(IdeError::invalid(format!(
            "需求短名 `{trimmed}` 在多个阶段同时存在，请指定精确目录或唯一编号：{}",
            list.join("；")
        )));
    }
    if let Some(only) = name_matches.first() {
        return Ok((PathBuf::from(&only.dir_path), only.stage));
    }

    Err(IdeError::not_found(format!(
        "在记录根目录 {} 下未找到匹配 `{trimmed}` 的需求（支持主需求编号、短名或子目录）",
        canon_root.display()
    )))
}

pub fn infer_stage(req_dir: &Path, records_root: &Path) -> IdeResult<RequirementStage> {
    let rel = req_dir
        .strip_prefix(records_root)
        .map_err(|_| IdeError::invalid("需求目录不在记录根目录下"))?;
    let first = rel
        .components()
        .next()
        .and_then(|c| c.as_os_str().to_str())
        .unwrap_or("");
    match first {
        "todo" => Ok(RequirementStage::Todo),
        "ing" => Ok(RequirementStage::Ing),
        "done" => Ok(RequirementStage::Done),
        _ => Err(IdeError::invalid(format!(
            "需求目录必须位于 todo/、ing/ 或 done/ 下，实际路径: {}",
            req_dir.display()
        ))),
    }
}

/// Loads full requirement detail including parsed links, todos, verification notes, and validated worktrees.
pub fn load_requirement_detail(
    records_root: &Path,
    req_dir: &Path,
    stage: RequirementStage,
    checklist_auto_sync: bool,
) -> IdeResult<RequirementDetail> {
    let canon_root = dunce::canonicalize(records_root)
        .map_err(|e| IdeError::not_found(format!("记录根目录不存在: {e}")))?;
    let canon_dir = dunce::canonicalize(req_dir)
        .map_err(|e| IdeError::not_found(format!("需求目录不存在: {e}")))?;
    if !canon_dir.starts_with(&canon_root) {
        return Err(IdeError::invalid("安全拦截：需求目录超出记录根目录"));
    }

    let state_text = std::fs::read_to_string(canon_dir.join("STATE.md")).unwrap_or_default();
    let parsed_state = parse_state_md(&state_text, &canon_dir, &canon_root);

    let config_text = std::fs::read_to_string(canon_dir.join("config.md")).unwrap_or_default();
    let config_links = parse_config_md_links(&config_text, &canon_dir, &canon_root);

    let wt_path = canon_dir.join("airecord").join("WORKTREES.md");
    let wt_text = std::fs::read_to_string(&wt_path).unwrap_or_default();
    let wt_entries = parse_worktrees_md(&wt_text);
    let (worktrees, mut blocking_errors) = validate_worktrees(&wt_entries);

    // Check duplicate req_id conflict across records_root whenever this requirement has a req_id.
    if let Some(ref req_id) = parsed_state.req_id
        && let Ok(all) = discover_requirements(&canon_root)
    {
        let dupes: Vec<&RequirementSummary> = all
            .iter()
            .filter(|r| r.req_id.as_deref().is_some_and(|id| normalize_id_match(id, req_id)))
            .collect();
        if dupes.len() > 1 {
            let dirs: Vec<String> = dupes.iter().map(|r| format!("[{}] {}", r.stage.as_str(), r.short_name)).collect();
            blocking_errors.push(format!("主需求编号 `{req_id}` 存在同号冲突：{}", dirs.join(" / ")));
        }
    }

    let mut links = parsed_state.links;
    links.extend(config_links);
    // Add direct links to STATE.md, config.md, WORKTREES.md, CR-CHECKLIST.md if present.
    for (label, rel) in [
        ("STATE.md", "STATE.md"),
        ("config.md", "config.md"),
        ("WORKTREES.md", "airecord/WORKTREES.md"),
        ("CR-CHECKLIST.md", "airecord/CR-CHECKLIST.md"),
    ] {
        let f = canon_dir.join(rel);
        if f.is_file() {
            links.push(RequirementLink {
                label: label.into(),
                target: rel.into(),
                source_file: "workspace".into(),
                kind: LinkKind::LocalFile,
                resolved_path: Some(f.to_string_lossy().into_owned()),
                warning: None,
            });
        }
    }
    dedup_links(&mut links);

    let short_name = canon_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "unnamed".into());
    let group_name = match parsed_state.req_id.as_deref() {
        Some(id) => format!("{id} {short_name}"),
        None => short_name.clone(),
    };
    let checklist_file = canon_dir.join("airecord").join("CR-CHECKLIST.md");
    let checklist_exists = checklist_file.is_file();
    let open_todo_count = parsed_state.todos.iter().filter(|t| !t.done).count() as u32;
    let done_todo_count = parsed_state.todos.iter().filter(|t| t.done).count() as u32;

    let summary = RequirementSummary {
        req_id: parsed_state.req_id,
        req_url: parsed_state.req_url,
        req_label: parsed_state.req_label,
        short_name,
        stage,
        read_only: stage == RequirementStage::Done,
        dir_path: canon_dir.to_string_lossy().into_owned(),
        status: parsed_state.status,
        last_activity: parsed_state.last_activity,
        completed_at: parsed_state.completed_at,
        completion_mode: parsed_state.completion_mode,
        worktree_count: worktrees.len() as u32,
        open_todo_count,
        done_todo_count,
    };

    Ok(RequirementDetail {
        summary,
        group_name,
        links,
        todos: parsed_state.todos,
        verification_notes: parsed_state.verification_notes,
        worktrees,
        blocking_errors,
        checklist_path: Some(checklist_file.to_string_lossy().into_owned()),
        checklist_exists,
        checklist_auto_sync: checklist_auto_sync && stage != RequirementStage::Done,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_requirement_bare_url_and_markdown_link() {
        let (id1, url1, _) = parse_requirement_value("https://example.invalid/requirements/900123");
        assert_eq!(id1.as_deref(), Some("900123"));
        assert_eq!(url1.as_deref(), Some("https://example.invalid/requirements/900123"));

        let (id2, url2, lbl2) =
            parse_requirement_value("[REQ-900123 示例需求](https://example.invalid/req/REQ-900123)");
        assert_eq!(id2.as_deref(), Some("REQ-900123"));
        assert_eq!(url2.as_deref(), Some("https://example.invalid/req/REQ-900123"));
        assert_eq!(lbl2.as_deref(), Some("REQ-900123 示例需求"));

        // Bare URL and Markdown link (even with a 4-digit year in label) for `/requirement/TICKET-12345`.
        let (id3, url3, _) = parse_requirement_value("https://example.invalid/requirement/TICKET-12345");
        assert_eq!(id3.as_deref(), Some("TICKET-12345"));
        assert_eq!(url3.as_deref(), Some("https://example.invalid/requirement/TICKET-12345"));

        let (id4, url4, _) = parse_requirement_value(
            "[2026 示例功能优化](https://example.invalid/requirement/TICKET-12345?tab=detail)",
        );
        assert_eq!(id4.as_deref(), Some("TICKET-12345"));
        assert_eq!(
            url4.as_deref(),
            Some("https://example.invalid/requirement/TICKET-12345?tab=detail")
        );

        // Colon outside bold (`**Requirement**: ...`) and direct resolution via `TICKET-12345`.
        let tmp = tempfile::tempdir().unwrap();
        let req_dir = tmp.path().join("ing").join("远程单号样例");
        std::fs::create_dir_all(&req_dir).unwrap();
        std::fs::write(
            req_dir.join("STATE.md"),
            "**Requirement**: https://example.invalid/requirement/TICKET-12345\n",
        )
        .unwrap();
        let (resolved, stage) = resolve_requirement_dir(tmp.path(), "TICKET-12345").unwrap();
        assert_eq!(stage, RequirementStage::Ing);
        assert_eq!(resolved, dunce::canonicalize(&req_dir).unwrap());
        assert!(!normalize_id_match("TICKET-12345", "REQ-12345"));
    }

    #[test]
    fn parses_worktrees_table_with_and_without_purpose_column() {
        let md_with_purpose = r#"
# Worktrees
| 仓库 | 主仓路径 | Worktree 路径 | 分支 | 用途 | HEAD | Upstream |
| --- | --- | --- | --- | --- | --- | --- |
| `order-service` | `/tmp/main/order-service` | `/tmp/wt/示例 联调/order-service` | `feat/req-1001` | 订单主服务 | `abc1234` | `origin/feat/req-1001` |
| `order-api` | `~/fake-main/order-api` | `~/fake wt/示例 联调/order-api` | `feat/req-1001` | 接口契约 | — | — |
"#;
        let entries = parse_worktrees_md(md_with_purpose);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].repo_name, "order-service");
        assert_eq!(entries[0].worktree_path.as_deref(), Some("/tmp/wt/示例 联调/order-service"));
        assert_eq!(entries[0].expected_branch, "feat/req-1001");
        assert_eq!(entries[0].purpose.as_deref(), Some("订单主服务"));
        assert_eq!(entries[0].recorded_head.as_deref(), Some("abc1234"));
        assert!(entries[1].worktree_path.as_deref().unwrap().ends_with("fake wt/示例 联调/order-api"));

        let md_without_purpose = r#"
| 仓库 | 主仓路径 | Worktree 路径 | 分支 | HEAD | Upstream |
| --- | --- | --- | --- | --- | --- |
| `order-core` | `/tmp/main/order-core` | `/tmp/wt/无用途列/order-core` | `feat/ticket-12345` | `def5678` | `origin/feat/ticket-12345` |
"#;
        let entries2 = parse_worktrees_md(md_without_purpose);
        assert_eq!(entries2.len(), 1);
        assert_eq!(entries2[0].repo_name, "order-core");
        assert_eq!(entries2[0].worktree_path.as_deref(), Some("/tmp/wt/无用途列/order-core"));
        assert_eq!(entries2[0].expected_branch, "feat/ticket-12345");
        assert_eq!(entries2[0].purpose, None);
        assert_eq!(entries2[0].recorded_head.as_deref(), Some("def5678"));
        assert_eq!(entries2[0].recorded_upstream.as_deref(), Some("origin/feat/ticket-12345"));
    }

    #[test]
    fn blocks_path_traversal_and_unsafe_links() {
        let tmp = tempfile::tempdir().unwrap();
        let req_dir = tmp.path().join("ing").join("demo");
        std::fs::create_dir_all(&req_dir).unwrap();
        let bad1 = classify_link("escape", "../../../etc/passwd", "STATE.md", &req_dir, tmp.path());
        assert_eq!(bad1.kind, LinkKind::BlockedUnsafe);
        let bad2 = classify_link("xss", "javascript:alert(1)", "STATE.md", &req_dir, tmp.path());
        assert_eq!(bad2.kind, LinkKind::BlockedUnsafe);
        let ok_url = classify_link("doc", "https://example.invalid/spec", "STATE.md", &req_dir, tmp.path());
        assert_eq!(ok_url.kind, LinkKind::ExternalUrl);
    }

    #[test]
    fn intercepts_duplicate_req_id_across_stages() {
        let tmp = tempfile::tempdir().unwrap();
        for (stage, name) in [("ing", "req-a"), ("done", "req-b")] {
            let d = tmp.path().join(stage).join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(
                d.join("STATE.md"),
                "**Requirement:** [REQ-7777 演示](https://example.invalid/7777)\n",
            )
            .unwrap();
        }
        let err = resolve_requirement_dir(tmp.path(), "REQ-7777").unwrap_err();
        assert!(err.message.contains("同号冲突"), "unexpected error: {}", err.message);
    }
}
