//! Pillar 6: Read-only local runtime evidence viewer (`airecord/environments/<env>/runs/<runId>/`),
//! per-repo current-reviewed-snapshot evidence verification, and read-only multi-repo archive pre-check.
//!
//! Strictly read-only: NEVER queries remote systems, NEVER fakes online status, NEVER archives,
//! NEVER deletes branches, and NEVER mutates remotes or local Git state.

use super::types::*;
use super::workspace::{inspect_local_upstream, run_git_ro};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const REQUIRED_BASELINE_CATEGORIES: &[(&str, &str)] = &[
    ("build", "编译/构建"),
    ("test", "聚焦测试"),
];

const OPTIONAL_EXTRA_CATEGORIES: &[(&str, &str)] = &[
    ("log", "运行日志"),
    ("alert", "配置/告警"),
];

fn format_system_time(meta: &std::fs::Metadata) -> (String, u64) {
    let secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let ts = jiff::Timestamp::from_second(secs as i64)
        .map(|t| t.to_string())
        .unwrap_or_else(|_| secs.to_string());
    (ts, secs)
}

fn categorize_evidence_file(rel_lower: &str) -> &'static str {
    if rel_lower.contains("build")
        || rel_lower.contains("compile")
        || rel_lower.contains("version")
        || rel_lower.contains("deploy")
    {
        "build"
    } else if rel_lower.contains("test")
        || rel_lower.contains("assert")
        || rel_lower.contains("verify")
        || rel_lower.contains("junit")
    {
        "test"
    } else if rel_lower.contains("alarm") || rel_lower.contains("alert") || rel_lower.contains("config") {
        "alert"
    } else if rel_lower.ends_with(".log") || rel_lower.contains("log") || rel_lower.contains("trace") {
        "log"
    } else if rel_lower.ends_with(".png") || rel_lower.ends_with(".jpg") || rel_lower.ends_with(".webp") {
        "screenshot"
    } else {
        "summary"
    }
}

fn read_bounded_preview(path: &Path) -> Option<String> {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    if lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".webp") || lower.ends_with(".pdf") {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let preview: String = text.lines().take(6).collect::<Vec<_>>().join("\n");
    if preview.len() > 400 {
        Some(format!("{}…", &preview[..preview.floor_char_boundary(400)]))
    } else {
        Some(preview)
    }
}

/// Returns true when a working-tree file represents logic/code/config/build changes that invalidate
/// prior HEAD-only compile/test evidence (pure Markdown/text documentation excluded).
pub fn is_logic_or_runtime_file(rel_path: &str) -> bool {
    let lower = rel_path.trim().replace('\\', "/").to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    if matches!(base, "license" | "notice" | "changelog" | "authors") {
        return false;
    }
    if lower.ends_with(".md")
        || lower.ends_with(".markdown")
        || lower.ends_with(".txt")
        || lower.ends_with(".adoc")
        || lower.ends_with(".rst")
    {
        return false;
    }
    true
}

/// Computes a deterministic reviewed snapshot hash for `repo_root` combining `HEAD` with any
/// local staged, unstaged, untracked, or unsaved in-memory logic changes after `HEAD`.
pub fn compute_repo_reviewed_snapshot(
    repo_root: &Path,
    head_oid: Option<&str>,
    open_buffers: &HashMap<PathBuf, String>,
) -> (String, bool) {
    let head = head_oid.unwrap_or("no-head");
    let canon_root = dunce::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let mut dirty_logic: BTreeMap<String, (String, Vec<u8>)> = BTreeMap::new();

    if canon_root.is_dir()
        && let Ok((0, out, _)) = run_git_ro(&canon_root, &["status", "--porcelain=v1", "-z", "-uall"])
    {
        let mut parts = out.split('\0');
        while let Some(entry) = parts.next() {
            if entry.len() < 4 {
                continue;
            }
            let bytes = entry.as_bytes();
            let x = bytes[0] as char;
            let y = bytes[1] as char;
            let rel = entry[3..].to_owned();
            if matches!(x, 'R' | 'C') {
                let _ = parts.next();
            }
            if !is_logic_or_runtime_file(&rel) {
                continue;
            }
            let abs = canon_root.join(&rel);
            let abs_canon = dunce::canonicalize(&abs).unwrap_or_else(|_| abs.clone());
            let content = if let Some(buf) = open_buffers.get(&abs_canon) {
                buf.as_bytes().to_vec()
            } else if abs.is_file() {
                std::fs::read(&abs).unwrap_or_default()
            } else {
                b"<DELETED>".to_vec()
            };
            dirty_logic.insert(rel, (format!("{x}{y}"), content));
        }
    }

    // Also include unsaved open editor buffers inside this repo whose content differs from disk.
    for (buf_path, buf_text) in open_buffers {
        let Ok(rel_os) = buf_path.strip_prefix(&canon_root) else { continue };
        let rel = rel_os.to_string_lossy().replace('\\', "/");
        if rel.starts_with(".git/") || !is_logic_or_runtime_file(&rel) {
            continue;
        }
        let disk = std::fs::read_to_string(buf_path).ok();
        if disk.as_deref() != Some(buf_text.as_str()) {
            dirty_logic.insert(rel, ("BUF".into(), buf_text.as_bytes().to_vec()));
        }
    }

    if dirty_logic.is_empty() {
        return (format!("head:{head}"), false);
    }

    let mut hasher = blake3::Hasher::new();
    hasher.update(head.as_bytes());
    for (rel, (code, content)) in &dirty_logic {
        hasher.update(b"\0");
        hasher.update(rel.as_bytes());
        hasher.update(b":");
        hasher.update(code.as_bytes());
        hasher.update(b":");
        hasher.update(blake3::hash(content).as_bytes());
    }
    let digest = hasher.finalize().to_hex().to_string();
    let short_head = &head[..head.len().min(8)];
    (format!("dirty:{short_head}:{}", &digest[..16]), true)
}

#[derive(Clone, Debug)]
struct ParsedRepoClaim {
    repo_key: String,
    commit_sha: Option<String>,
    snapshot_hash: Option<String>,
    build_version: Option<String>,
    explicit_status: Option<String>,
    compile_passed: Option<bool>,
    test_passed: Option<bool>,
    required_extra: Vec<String>,
    seen_cats: HashSet<String>,
}

fn parse_pass_fail(val: Option<&serde_json::Value>) -> Option<bool> {
    let v = val?;
    if let Some(b) = v.as_bool() {
        return Some(b);
    }
    if let Some(s) = v.as_str() {
        let lower = s.trim().to_ascii_lowercase();
        if matches!(lower.as_str(), "pass" | "passed" | "ok" | "success" | "succeeded" | "green") {
            return Some(true);
        }
        if matches!(lower.as_str(), "fail" | "failed" | "error" | "red" | "aborted") {
            return Some(false);
        }
    }
    if let Some(obj) = v.as_object() {
        if let Some(res) = parse_pass_fail(obj.get("status").or_else(|| obj.get("result")).or_else(|| obj.get("passed"))) {
            return Some(res);
        }
        if let Some(failed) = obj.get("failed").and_then(|x| x.as_u64()) {
            return Some(failed == 0);
        }
    }
    None
}

fn is_failed_status(status: Option<&str>) -> bool {
    let Some(s) = status else { return false };
    let lower = s.trim().to_ascii_lowercase();
    lower.contains("fail") || lower.contains("error") || lower.contains("abort") || lower == "red"
}

fn is_passed_status(status: Option<&str>) -> bool {
    let Some(s) = status else { return false };
    let lower = s.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "pass" | "passed" | "ok" | "success" | "succeeded" | "green")
}

fn parse_required_extra(val: &serde_json::Value) -> Vec<String> {
    val.get("requiredExtra")
        .or_else(|| val.get("requiredCategories"))
        .or_else(|| val.get("required_extra"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_ascii_lowercase()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn parse_claim_from_obj(
    repo_key: String,
    obj: &serde_json::Value,
    inherited_cats: &HashSet<&'static str>,
) -> ParsedRepoClaim {
    let mut seen_cats: HashSet<String> = inherited_cats.iter().map(|s| (*s).to_owned()).collect();
    let build_version = obj
        .get("buildVersion")
        .or_else(|| obj.get("build_version"))
        .or_else(|| obj.get("version"))
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let commit_sha = obj
        .get("commit")
        .or_else(|| obj.get("commitSha"))
        .or_else(|| obj.get("head"))
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let snapshot_hash = obj
        .get("snapshotHash")
        .or_else(|| obj.get("snapshot_hash"))
        .or_else(|| obj.get("reviewedSnapshotHash"))
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let explicit_status = obj
        .get("status")
        .or_else(|| obj.get("result"))
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let compile_passed = parse_pass_fail(
        obj.get("compile")
            .or_else(|| obj.get("build"))
            .or_else(|| obj.get("compileStatus"))
            .or_else(|| obj.get("buildStatus")),
    );
    let test_passed = parse_pass_fail(
        obj.get("tests")
            .or_else(|| obj.get("test"))
            .or_else(|| obj.get("testStatus"))
            .or_else(|| obj.get("assertions")),
    );

    if build_version.is_some() || compile_passed == Some(true) {
        seen_cats.insert("build".into());
    }
    if obj.get("tests").is_some() || obj.get("test").is_some() || obj.get("assertions").is_some() || test_passed == Some(true) {
        seen_cats.insert("test".into());
    }
    if obj.get("logs").is_some() || obj.get("log").is_some() {
        seen_cats.insert("log".into());
    }
    if obj.get("alerts").is_some() || obj.get("alarms").is_some() || obj.get("config").is_some() {
        seen_cats.insert("alert".into());
    }

    ParsedRepoClaim {
        repo_key,
        commit_sha,
        snapshot_hash,
        build_version,
        explicit_status,
        compile_passed,
        test_passed,
        required_extra: parse_required_extra(obj),
        seen_cats,
    }
}

fn sha_matches(evidence_sha: &str, head_oid: &str) -> bool {
    let a = evidence_sha.trim().to_ascii_lowercase();
    let b = head_oid.trim().to_ascii_lowercase();
    if a.len() < 7 || b.len() < 7 {
        return false;
    }
    a.starts_with(&b) || b.starts_with(&a)
}

fn repo_key_matches(claim_key: &str, repo_name: &str, repo_root: &str) -> bool {
    let k = claim_key.trim();
    if k.is_empty() {
        return false;
    }
    if k == repo_name {
        return true;
    }
    let canon_claim = dunce::canonicalize(Path::new(k))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| k.to_owned());
    let canon_root = dunce::canonicalize(Path::new(repo_root))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| repo_root.to_owned());
    canon_claim == canon_root
}

fn category_label(cat: &str) -> String {
    match cat {
        "build" | "compile" => "编译/构建".into(),
        "test" | "tests" => "聚焦测试".into(),
        "log" | "logs" => "运行日志".into(),
        "alert" | "alarm" | "config" => "配置/告警".into(),
        other => other.to_owned(),
    }
}

struct RepoRuntimeMeta {
    repo_name: String,
    repo_root: String,
    head_oid: Option<String>,
    head_ts: u64,
    reviewed_snapshot_hash: String,
    has_local_logic_changes_after_head: bool,
    has_cr_items: bool,
}

/// Scans `<req_dir>/airecord/environments/<env>/runs/<runId>/` strictly read-only and evaluates
/// per-repository verification against each repository's current reviewed snapshot.
pub fn scan_runtime_evidence(
    req_dir: &Path,
    worktrees: &[WorktreeRuntimeStatus],
    diffs: &[RepoPersonalDiff],
    open_buffers: &HashMap<PathBuf, String>,
) -> RuntimeEvidenceOverview {
    let env_dir = req_dir.join("airecord").join("environments");
    let env_dir_str = env_dir.to_string_lossy().into_owned();
    let offline_notice = "纯本地只读证据视图（按仓库与当前审查快照核验编译/聚焦测试；不访问在线平台，不假报在线状态）".to_owned();

    // Build per-repo snapshot metadata combining worktrees & diffs.
    let mut repo_metas: Vec<RepoRuntimeMeta> = Vec::new();
    let mut seen_roots = HashSet::new();
    let cr_roots: HashSet<String> = diffs
        .iter()
        .filter(|d| !d.files.is_empty())
        .map(|d| d.base_info.repo_root.clone())
        .collect();

    for wt in worktrees {
        let canon = dunce::canonicalize(Path::new(&wt.worktree_path))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| wt.worktree_path.clone());
        if !seen_roots.insert(canon.clone()) {
            continue;
        }
        let head_ts = run_git_ro(Path::new(&canon), &["show", "-s", "--format=%ct", "HEAD"])
            .ok()
            .filter(|(c, _, _)| *c == 0)
            .and_then(|(_, out, _)| out.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let (snap_hash, has_local_logic) =
            compute_repo_reviewed_snapshot(Path::new(&canon), wt.head_oid.as_deref(), open_buffers);
        let has_cr = cr_roots.contains(&canon) || cr_roots.contains(&wt.worktree_path);
        repo_metas.push(RepoRuntimeMeta {
            repo_name: wt.repo_name.clone(),
            repo_root: canon,
            head_oid: wt.head_oid.clone(),
            head_ts,
            reviewed_snapshot_hash: snap_hash,
            has_local_logic_changes_after_head: has_local_logic,
            has_cr_items: has_cr,
        });
    }
    for d in diffs {
        let canon = dunce::canonicalize(Path::new(&d.base_info.repo_root))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| d.base_info.repo_root.clone());
        if !seen_roots.insert(canon.clone()) {
            continue;
        }
        let head_ts = run_git_ro(Path::new(&canon), &["show", "-s", "--format=%ct", "HEAD"])
            .ok()
            .filter(|(c, _, _)| *c == 0)
            .and_then(|(_, out, _)| out.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let (snap_hash, has_local_logic) =
            compute_repo_reviewed_snapshot(Path::new(&canon), d.base_info.head_oid.as_deref(), open_buffers);
        repo_metas.push(RepoRuntimeMeta {
            repo_name: d.base_info.repo_name.clone(),
            repo_root: canon,
            head_oid: d.base_info.head_oid.clone(),
            head_ts,
            reviewed_snapshot_hash: snap_hash,
            has_local_logic_changes_after_head: has_local_logic,
            has_cr_items: !d.files.is_empty(),
        });
    }

    let make_missing_statuses = |reason: &str| -> Vec<RepoEvidenceStatus> {
        repo_metas
            .iter()
            .map(|r| RepoEvidenceStatus {
                repo_name: r.repo_name.clone(),
                repo_root: r.repo_root.clone(),
                head_oid: r.head_oid.clone(),
                reviewed_snapshot_hash: r.reviewed_snapshot_hash.clone(),
                has_local_logic_changes_after_head: r.has_local_logic_changes_after_head,
                has_cr_items: r.has_cr_items,
                verdict: RepoEvidenceVerdict::Missing,
                can_approve_new: !r.has_cr_items,
                status_label: if r.has_cr_items { "缺失证据（待补）".into() } else { "无变更项".into() },
                reason: if r.has_cr_items {
                    format!("仓库 {} {reason}", r.repo_name)
                } else {
                    "本仓当前无待审个人变更".into()
                },
                matched_run_ids: Vec::new(),
                optional_notes: Vec::new(),
            })
            .collect()
    };

    if !env_dir.is_dir() {
        return RuntimeEvidenceOverview {
            environments_dir: env_dir_str,
            runs: Vec::new(),
            repo_statuses: make_missing_statuses("尚无本地编译/聚焦测试证据（airecord/environments/ 不存在），不可新签通过"),
            missing_notice: Some("本地尚无 airecord/environments/ 目录及运行证据".into()),
            offline_only_notice: offline_notice,
        };
    }

    let Ok(env_entries) = std::fs::read_dir(&env_dir) else {
        return RuntimeEvidenceOverview {
            environments_dir: env_dir_str,
            runs: Vec::new(),
            repo_statuses: make_missing_statuses("无法读取本地 environments 目录，不可新签通过"),
            missing_notice: Some("无法读取本地 environments 目录".into()),
            offline_only_notice: offline_notice,
        };
    };

    let mut envs: Vec<PathBuf> = env_entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    envs.sort();

    struct ScannedRun {
        run_key: String,
        newest_mtime: u64,
        claims: Vec<ParsedRepoClaim>,
        unattributed: bool,
        optional_missing: Vec<String>,
        ev: EnvironmentRunEvidence,
    }
    let mut scanned_runs: Vec<ScannedRun> = Vec::new();
    let mut any_unattributed_run = false;

    for env_path in envs {
        let env_name = env_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "unknown".into());
        let runs_dir = env_path.join("runs");
        let Ok(run_entries) = std::fs::read_dir(&runs_dir) else { continue };
        let mut run_paths: Vec<PathBuf> = run_entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        run_paths.sort();
        run_paths.reverse();

        for run_path in run_paths {
            let run_id = run_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "run".into());
            let run_key = format!("{env_name}/{run_id}");
            let mut files = Vec::new();
            let mut seen_cats: HashSet<&'static str> = HashSet::new();
            let mut newest_mtime = 0u64;
            let mut build_version: Option<String> = None;
            let mut commit_sha: Option<String> = None;
            let mut snapshot_hash: Option<String> = None;
            let mut recorded_time: Option<String> = None;
            let mut explicit_status: Option<String> = None;
            let mut parsed_jsons: Vec<serde_json::Value> = Vec::new();

            let mut stack = vec![run_path.clone()];
            while let Some(d) = stack.pop() {
                let Ok(ents) = std::fs::read_dir(&d) else { continue };
                for e in ents.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        stack.push(p);
                        continue;
                    }
                    let Ok(meta) = std::fs::metadata(&p) else { continue };
                    let (mtime_str, mtime_secs) = format_system_time(&meta);
                    newest_mtime = newest_mtime.max(mtime_secs);
                    let rel = p
                        .strip_prefix(&run_path)
                        .map(|r| r.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_else(|_| p.file_name().unwrap_or_default().to_string_lossy().into_owned());
                    let rel_lower = rel.to_ascii_lowercase();
                    let cat = categorize_evidence_file(&rel_lower);
                    seen_cats.insert(cat);

                    if rel_lower.ends_with(".json")
                        && meta.len() < 512 * 1024
                        && let Ok(raw) = std::fs::read_to_string(&p)
                        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
                    {
                        if build_version.is_none() {
                            build_version = val
                                .get("buildVersion")
                                .or_else(|| val.get("build_version"))
                                .or_else(|| val.get("version"))
                                .and_then(|v| v.as_str())
                                .map(str::to_owned);
                        }
                        if commit_sha.is_none() {
                            commit_sha = val
                                .get("commit")
                                .or_else(|| val.get("commitSha"))
                                .or_else(|| val.get("head"))
                                .and_then(|v| v.as_str())
                                .map(str::to_owned);
                        }
                        if snapshot_hash.is_none() {
                            snapshot_hash = val
                                .get("snapshotHash")
                                .or_else(|| val.get("snapshot_hash"))
                                .or_else(|| val.get("reviewedSnapshotHash"))
                                .and_then(|v| v.as_str())
                                .map(str::to_owned);
                        }
                        if recorded_time.is_none() {
                            recorded_time = val
                                .get("timestamp")
                                .or_else(|| val.get("recordedAt"))
                                .and_then(|v| v.as_str())
                                .map(str::to_owned);
                        }
                        if explicit_status.is_none() {
                            explicit_status = val
                                .get("status")
                                .or_else(|| val.get("result"))
                                .and_then(|v| v.as_str())
                                .map(str::to_owned);
                        }
                        if val.get("buildVersion").is_some()
                            || val.get("build_version").is_some()
                            || val.get("version").is_some()
                            || parse_pass_fail(val.get("compile").or_else(|| val.get("build"))) == Some(true)
                        {
                            seen_cats.insert("build");
                        }
                        if val.get("tests").is_some()
                            || val.get("test").is_some()
                            || val.get("assertions").is_some()
                        {
                            seen_cats.insert("test");
                        }
                        if val.get("logs").is_some() || val.get("log").is_some() {
                            seen_cats.insert("log");
                        }
                        if val.get("alerts").is_some() || val.get("alarms").is_some() || val.get("config").is_some() {
                            seen_cats.insert("alert");
                        }
                        parsed_jsons.push(val);
                    }

                    files.push(EvidenceFileEntry {
                        rel_path: rel,
                        abs_path: p.to_string_lossy().into_owned(),
                        category: cat.to_owned(),
                        size_bytes: meta.len(),
                        modified_at: mtime_str,
                        preview: read_bounded_preview(&p),
                    });
                }
            }
            files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));

            // Extract explicit repo claims from parsed JSON metadata.
            let mut claims: Vec<ParsedRepoClaim> = Vec::new();
            let mut required_extra_run: Vec<String> = Vec::new();
            for val in &parsed_jsons {
                required_extra_run.extend(parse_required_extra(val));
                if let Some(repos_obj) = val.get("repos").and_then(|v| v.as_object()) {
                    for (rk, rv) in repos_obj {
                        let mut c = parse_claim_from_obj(rk.clone(), rv, &seen_cats);
                        if c.commit_sha.is_none() {
                            c.commit_sha = commit_sha.clone();
                        }
                        if c.snapshot_hash.is_none() {
                            c.snapshot_hash = snapshot_hash.clone();
                        }
                        if c.explicit_status.is_none() {
                            c.explicit_status = explicit_status.clone();
                        }
                        claims.push(c);
                    }
                } else if let Some(repos_arr) = val.get("repos").and_then(|v| v.as_array()) {
                    for rv in repos_arr {
                        if let Some(rk) = rv
                            .get("repo")
                            .or_else(|| rv.get("repoName"))
                            .or_else(|| rv.get("repoRoot"))
                            .and_then(|x| x.as_str())
                        {
                            let mut c = parse_claim_from_obj(rk.to_owned(), rv, &seen_cats);
                            if c.commit_sha.is_none() {
                                c.commit_sha = commit_sha.clone();
                            }
                            if c.snapshot_hash.is_none() {
                                c.snapshot_hash = snapshot_hash.clone();
                            }
                            if c.explicit_status.is_none() {
                                c.explicit_status = explicit_status.clone();
                            }
                            claims.push(c);
                        }
                    }
                } else if let Some(rk) = val
                    .get("repo")
                    .or_else(|| val.get("repoName"))
                    .or_else(|| val.get("repository"))
                    .or_else(|| val.get("repoRoot"))
                    .and_then(|x| x.as_str())
                {
                    let mut c = parse_claim_from_obj(rk.to_owned(), val, &seen_cats);
                    if c.commit_sha.is_none() {
                        c.commit_sha = commit_sha.clone();
                    }
                    if c.snapshot_hash.is_none() {
                        c.snapshot_hash = snapshot_hash.clone();
                    }
                    if c.explicit_status.is_none() {
                        c.explicit_status = explicit_status.clone();
                    }
                    claims.push(c);
                }
            }

            // Single-repo workspace fallback when commit matches the sole repository.
            if claims.is_empty()
                && repo_metas.len() == 1
                && let Some(ref sha) = commit_sha
                && repo_metas[0].head_oid.as_deref().is_some_and(|h| sha_matches(sha, h))
            {
                let mut c = ParsedRepoClaim {
                    repo_key: repo_metas[0].repo_name.clone(),
                    commit_sha: commit_sha.clone(),
                    snapshot_hash: snapshot_hash.clone(),
                    build_version: build_version.clone(),
                    explicit_status: explicit_status.clone(),
                    compile_passed: None,
                    test_passed: None,
                    required_extra: required_extra_run.clone(),
                    seen_cats: seen_cats.iter().map(|s| (*s).to_owned()).collect(),
                };
                if let Some(first_json) = parsed_jsons.first() {
                    c.compile_passed = parse_pass_fail(first_json.get("compile").or_else(|| first_json.get("build")));
                    c.test_passed = parse_pass_fail(first_json.get("tests").or_else(|| first_json.get("test")));
                }
                claims.push(c);
            }

            // Map claims to workspace repos.
            let mut attributed_repos: Vec<String> = Vec::new();
            for c in &claims {
                for r in &repo_metas {
                    if repo_key_matches(&c.repo_key, &r.repo_name, &r.repo_root)
                        && !attributed_repos.contains(&r.repo_name)
                    {
                        attributed_repos.push(r.repo_name.clone());
                    }
                }
            }
            let unattributed = attributed_repos.is_empty();
            if unattributed {
                any_unattributed_run = true;
            }

            let mut missing_categories: Vec<String> = REQUIRED_BASELINE_CATEGORIES
                .iter()
                .filter(|(k, _)| !seen_cats.contains(k))
                .map(|(_, label)| (*label).to_owned())
                .collect();
            for extra in &required_extra_run {
                if !seen_cats.contains(extra.as_str()) {
                    let lbl = category_label(extra);
                    if !missing_categories.contains(&lbl) {
                        missing_categories.push(lbl);
                    }
                }
            }
            let optional_missing_categories: Vec<String> = OPTIONAL_EXTRA_CATEGORIES
                .iter()
                .filter(|(k, _)| !seen_cats.contains(k) && !required_extra_run.iter().any(|e| e == k))
                .map(|(_, label)| (*label).to_owned())
                .collect();

            if recorded_time.is_none() && newest_mtime > 0 {
                recorded_time = jiff::Timestamp::from_second(newest_mtime as i64)
                    .ok()
                    .map(|t| t.to_string());
            }

            // Compute run-level historical validity/staleness summary for display.
            let (stale, stale_reason, status_label) = if unattributed {
                (
                    true,
                    Some("未声明可匹配的仓库归属（多仓环境须在证据中标明 repo/repos；历史仅展示，不可作为签字依据）".into()),
                    "无法归属仓库（待补）".into(),
                )
            } else {
                let mut any_valid_repo = false;
                let mut reasons: Vec<String> = Vec::new();
                for r in &repo_metas {
                    if !attributed_repos.contains(&r.repo_name) {
                        continue;
                    }
                    for c in &claims {
                        if !repo_key_matches(&c.repo_key, &r.repo_name, &r.repo_root) {
                            continue;
                        }
                        let (verdict, msg) = evaluate_claim_for_repo(c, r, newest_mtime);
                        if verdict == RepoEvidenceVerdict::Verified {
                            any_valid_repo = true;
                        } else if !reasons.contains(&msg) {
                            reasons.push(msg);
                        }
                    }
                }
                if any_valid_repo {
                    let base_lbl = explicit_status.as_deref().unwrap_or("本地证据有效");
                    let lbl = if !optional_missing_categories.is_empty() {
                        format!("{base_lbl}（可选未提供：{}，不阻塞）", optional_missing_categories.join("/"))
                    } else {
                        base_lbl.to_owned()
                    };
                    (false, None, lbl)
                } else {
                    let reason = if reasons.is_empty() {
                        "证据已落后于当前审查快照（已过期）".into()
                    } else {
                        reasons.join("；")
                    };
                    (true, Some(reason), "历史参考/待补当前快照验证".into())
                }
            };

            let ev = EnvironmentRunEvidence {
                environment: env_name.clone(),
                run_id,
                dir_path: run_path.to_string_lossy().into_owned(),
                recorded_time,
                build_version,
                commit_sha,
                snapshot_hash,
                attributed_repos,
                unattributed,
                status_label,
                stale,
                stale_reason,
                missing_categories,
                optional_missing_categories: optional_missing_categories.clone(),
                files,
            };
            scanned_runs.push(ScannedRun {
                run_key,
                newest_mtime,
                claims,
                unattributed,
                optional_missing: optional_missing_categories,
                ev,
            });
        }
    }

    // Evaluate per-repository current-snapshot verdict across all scanned runs.
    let mut repo_statuses: Vec<RepoEvidenceStatus> = Vec::with_capacity(repo_metas.len());
    for r in &repo_metas {
        let mut matched_run_ids = Vec::new();
        let mut optional_notes = Vec::new();
        let mut best_verdict: Option<(RepoEvidenceVerdict, String)> = None;

        for sr in &scanned_runs {
            if sr.unattributed {
                continue;
            }
            for c in &sr.claims {
                if !repo_key_matches(&c.repo_key, &r.repo_name, &r.repo_root) {
                    continue;
                }
                if !matched_run_ids.contains(&sr.run_key) {
                    matched_run_ids.push(sr.run_key.clone());
                }
                let (v, reason) = evaluate_claim_for_repo(c, r, sr.newest_mtime);
                if v == RepoEvidenceVerdict::Verified && !sr.optional_missing.is_empty() {
                    let note = format!(
                        "{} 可选证据未提供（{}，不阻塞签字）",
                        sr.run_key,
                        sr.optional_missing.join("/")
                    );
                    if !optional_notes.contains(&note) {
                        optional_notes.push(note);
                    }
                }
                let rank = verdict_priority(v);
                if best_verdict.as_ref().is_none_or(|(bv, _)| rank > verdict_priority(*bv)) {
                    best_verdict = Some((v, reason));
                }
            }
        }

        let (verdict, reason) = match best_verdict {
            Some(pair) => pair,
            None if any_unattributed_run && r.has_cr_items => (
                RepoEvidenceVerdict::Unattributed,
                format!(
                    "本地存在未标注仓库归属的历史证据，无法归属至仓库 {}，待补明确归属当前快照的编译/聚焦测试证据",
                    r.repo_name
                ),
            ),
            None if r.has_cr_items => (
                RepoEvidenceVerdict::Missing,
                format!("仓库 {} 缺少当前审查快照的编译/聚焦测试证据，待补验证后才可新签通过", r.repo_name),
            ),
            None => (RepoEvidenceVerdict::Missing, "本仓当前无待审个人变更".into()),
        };

        let can_approve_new = verdict == RepoEvidenceVerdict::Verified || !r.has_cr_items;
        let status_label = match verdict {
            RepoEvidenceVerdict::Verified => "当前快照已验（可签字）".into(),
            RepoEvidenceVerdict::Missing if !r.has_cr_items => "无变更项".into(),
            RepoEvidenceVerdict::Missing => "缺失证据（待补）".into(),
            RepoEvidenceVerdict::Unattributed => "无法归属（待补）".into(),
            RepoEvidenceVerdict::StaleCommit => "提交已过期（待补）".into(),
            RepoEvidenceVerdict::StaleLocalChanges => "同 HEAD 后本地变动（待补）".into(),
            RepoEvidenceVerdict::FailedOrIncomplete => "编译/测试未通过或不全（待补）".into(),
        };

        repo_statuses.push(RepoEvidenceStatus {
            repo_name: r.repo_name.clone(),
            repo_root: r.repo_root.clone(),
            head_oid: r.head_oid.clone(),
            reviewed_snapshot_hash: r.reviewed_snapshot_hash.clone(),
            has_local_logic_changes_after_head: r.has_local_logic_changes_after_head,
            has_cr_items: r.has_cr_items,
            verdict,
            can_approve_new,
            status_label,
            reason,
            matched_run_ids,
            optional_notes,
        });
    }

    let runs: Vec<EnvironmentRunEvidence> = scanned_runs.into_iter().map(|s| s.ev).collect();
    let missing_notice = runs.is_empty().then(|| "airecord/environments/ 下未发现任何 runs/<runId> 记录".into());
    RuntimeEvidenceOverview {
        environments_dir: env_dir_str,
        runs,
        repo_statuses,
        missing_notice,
        offline_only_notice: offline_notice,
    }
}

fn verdict_priority(v: RepoEvidenceVerdict) -> u8 {
    match v {
        RepoEvidenceVerdict::Verified => 6,
        RepoEvidenceVerdict::StaleLocalChanges => 5,
        RepoEvidenceVerdict::FailedOrIncomplete => 4,
        RepoEvidenceVerdict::StaleCommit => 3,
        RepoEvidenceVerdict::Unattributed => 2,
        RepoEvidenceVerdict::Missing => 1,
    }
}

fn evaluate_claim_for_repo(
    claim: &ParsedRepoClaim,
    repo: &RepoRuntimeMeta,
    newest_mtime: u64,
) -> (RepoEvidenceVerdict, String) {
    // 1. Check compile / focused test / explicit required extra pass status.
    if is_failed_status(claim.explicit_status.as_deref())
        || claim.compile_passed == Some(false)
        || claim.test_passed == Some(false)
    {
        return (
            RepoEvidenceVerdict::FailedOrIncomplete,
            format!("仓库 {} 的编译或聚焦测试证据状态为失败，不可签字通过", repo.repo_name),
        );
    }
    let has_compile = claim.compile_passed == Some(true)
        || claim.seen_cats.contains("build")
        || claim.build_version.is_some();
    let has_test = claim.test_passed == Some(true) || claim.seen_cats.contains("test");
    let mut missing_req = Vec::new();
    if !has_compile {
        missing_req.push("编译/构建".to_owned());
    }
    if !has_test {
        missing_req.push("聚焦测试".to_owned());
    }
    for extra in &claim.required_extra {
        if !claim.seen_cats.contains(extra) {
            missing_req.push(category_label(extra));
        }
    }
    if !missing_req.is_empty() {
        return (
            RepoEvidenceVerdict::FailedOrIncomplete,
            format!(
                "仓库 {} 缺少必需证据（{}），不可签字通过",
                repo.repo_name,
                missing_req.join("、")
            ),
        );
    }
    if claim.explicit_status.is_some()
        && !is_passed_status(claim.explicit_status.as_deref())
        && claim.compile_passed != Some(true)
        && claim.test_passed != Some(true)
    {
        return (
            RepoEvidenceVerdict::FailedOrIncomplete,
            format!(
                "仓库 {} 证据状态为 `{}`（未确认通过），待补通过结论",
                repo.repo_name,
                claim.explicit_status.as_deref().unwrap_or("")
            ),
        );
    }

    // 2. Check commit SHA matches current HEAD.
    let Some(ref head_oid) = repo.head_oid else {
        return (
            RepoEvidenceVerdict::StaleCommit,
            format!("仓库 {} 无法读取当前 HEAD，无法核验证据新鲜度", repo.repo_name),
        );
    };
    let Some(ref ev_sha) = claim.commit_sha else {
        return (
            RepoEvidenceVerdict::StaleCommit,
            format!("仓库 {} 的证据缺少提交 SHA，无法核对是否覆盖当前 HEAD", repo.repo_name),
        );
    };
    if !sha_matches(ev_sha, head_oid) {
        return (
            RepoEvidenceVerdict::StaleCommit,
            format!(
                "仓库 {} 证据提交 `{}` 与当前 HEAD `{}` 不一致（已过期，待补）",
                repo.repo_name,
                &ev_sha[..ev_sha.len().min(8)],
                &head_oid[..head_oid.len().min(8)]
            ),
        );
    }

    // 3. Check local post-HEAD logic changes against current reviewed snapshot hash.
    if repo.has_local_logic_changes_after_head {
        match claim.snapshot_hash.as_deref() {
            Some(sh) if sh == repo.reviewed_snapshot_hash => {}
            Some(sh) => {
                return (
                    RepoEvidenceVerdict::StaleLocalChanges,
                    format!(
                        "仓库 {} 同 HEAD 后本地逻辑已变动（证据快照 `{sh}` ≠ 当前 `{}`），历史证据仅展示，待补当前快照编译/聚焦测试",
                        repo.repo_name, repo.reviewed_snapshot_hash
                    ),
                );
            }
            None => {
                return (
                    RepoEvidenceVerdict::StaleLocalChanges,
                    format!(
                        "仓库 {} 同 HEAD 后存在未验证的暂存/未暂存/未跟踪逻辑改动（当前快照 `{}`），原 HEAD 证据仅保留历史展示，待补验证后才可新签通过",
                        repo.repo_name, repo.reviewed_snapshot_hash
                    ),
                );
            }
        }
    } else if let Some(ref sh) = claim.snapshot_hash
        && sh != &repo.reviewed_snapshot_hash
        && !sha_matches(sh, head_oid)
    {
        return (
            RepoEvidenceVerdict::StaleLocalChanges,
            format!(
                "仓库 {} 证据快照 `{sh}` 与当前干净 HEAD 快照 `{}` 不一致，待补当前快照验证",
                repo.repo_name, repo.reviewed_snapshot_hash
            ),
        );
    }

    // Also guard timestamp skew when no snapshotHash was given on a clean HEAD.
    if claim.snapshot_hash.is_none() && repo.head_ts > 0 && newest_mtime > 0 && newest_mtime + 2 < repo.head_ts {
        return (
            RepoEvidenceVerdict::StaleCommit,
            format!("仓库 {} 本地证据时间早于当前 HEAD 提交时间（已过期，待补）", repo.repo_name),
        );
    }

    (
        RepoEvidenceVerdict::Verified,
        format!(
            "仓库 {} 已覆盖当前审查快照 `{}`（编译与聚焦测试通过）",
            repo.repo_name, repo.reviewed_snapshot_hash
        ),
    )
}

/// Runs a strictly read-only archive pre-check across all repositories, CR items, TODOs, and evidence.
pub fn run_archive_precheck(
    detail: &RequirementDetail,
    cr: Option<&CrSessionState>,
    evidence: Option<&RuntimeEvidenceOverview>,
) -> ArchivePrecheckReport {
    let mut repos = Vec::new();
    let mut blockers = detail.blocking_errors.clone();
    let mut warnings = Vec::new();

    for wt in &detail.worktrees {
        let wt_path = Path::new(&wt.worktree_path);
        let mut dirty_files = Vec::new();
        let mut untracked_files = Vec::new();
        let mut repo_blockers = Vec::new();
        let mut repo_warnings = Vec::new();

        if let Some(ref msg) = wt.validation_message {
            repo_blockers.push(msg.clone());
        }

        if wt_path.is_dir() {
            if let Ok((0, out, _)) = run_git_ro(wt_path, &["status", "--porcelain=v1", "-z"]) {
                let mut parts = out.split('\0');
                while let Some(entry) = parts.next() {
                    if entry.len() < 4 {
                        continue;
                    }
                    let bytes = entry.as_bytes();
                    let x = bytes[0] as char;
                    let y = bytes[1] as char;
                    let rel = entry[3..].to_owned();
                    if matches!(x, 'R' | 'C') {
                        let _ = parts.next();
                    }
                    if x == '?' && y == '?' {
                        untracked_files.push(rel);
                    } else {
                        dirty_files.push(format!("{x}{y} {rel}"));
                    }
                }
            }
            if !dirty_files.is_empty() || !untracked_files.is_empty() {
                repo_blockers.push(format!(
                    "工作区存在脏改动（已跟踪脏文件 {} 个，未跟踪 {} 个）",
                    dirty_files.len(),
                    untracked_files.len()
                ));
            }

            let (upstream, ahead, behind) = inspect_local_upstream(wt_path);
            let push_status = match (upstream, ahead, behind) {
                (Some(up), Some(0), Some(0)) => format!("已与本地上游 `{up}` 对齐（0 未推）"),
                (Some(up), Some(a), Some(b)) if a > 0 => {
                    let msg = format!("存在 {a} 个本地提交尚未推送至 `{up}`（落后 {b}）");
                    repo_blockers.push(msg.clone());
                    msg
                }
                (Some(up), Some(0), Some(b)) => {
                    let msg = format!("本地无未推送提交，落后 `{up}` {b} 个提交");
                    repo_warnings.push(msg.clone());
                    msg
                }
                _ => {
                    let msg = "推送状态未知（未配置本地上游跟踪分支）".to_owned();
                    repo_warnings.push(msg.clone());
                    msg
                }
            };

            let mut merge_status = "合入状态未知（本地无 origin/master 或 master 基线引用）".to_owned();
            let mut found_main_ref = false;
            for target_ref in ["origin/master", "origin/main", "master", "main"] {
                if let Ok((0, _, _)) = run_git_ro(
                    wt_path,
                    &["rev-parse", "--verify", "--quiet", &format!("{target_ref}^{{commit}}")],
                ) {
                    found_main_ref = true;
                    let is_merged = run_git_ro(wt_path, &["merge-base", "--is-ancestor", "HEAD", target_ref])
                        .map(|(c, _, _)| c == 0)
                        .unwrap_or(false);
                    if is_merged {
                        merge_status = format!("HEAD 已合入本地 `{target_ref}`");
                    } else {
                        let msg = format!("HEAD 尚未合入本地 `{target_ref}`");
                        repo_blockers.push(msg.clone());
                        merge_status = msg;
                    }
                    break;
                }
            }
            if !found_main_ref {
                repo_warnings.push(merge_status.clone());
            }

            let tmp_diff_bases: Vec<String> = run_git_ro(
                wt_path,
                &["for-each-ref", "--format=%(refname:short)", "refs/heads/_tmp/my-diff-base/"],
            )
            .ok()
            .filter(|(c, _, _)| *c == 0)
            .map(|(_, out, _)| out.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect())
            .unwrap_or_default();
            if !tmp_diff_bases.is_empty() {
                repo_warnings.push(format!(
                    "存在临时个人基准分支（归档清理时可手工核对）：{}",
                    tmp_diff_bases.join(", ")
                ));
            }

            for b in &repo_blockers {
                blockers.push(format!("[{}] {b}", wt.repo_name));
            }
            for w in &repo_warnings {
                warnings.push(format!("[{}] {w}", wt.repo_name));
            }

            repos.push(RepoArchiveCheck {
                repo_name: wt.repo_name.clone(),
                repo_root: wt.worktree_path.clone(),
                branch: wt.actual_branch.clone(),
                head_oid: wt.head_oid.clone(),
                dirty_files,
                untracked_files,
                push_status,
                merge_status,
                tmp_diff_bases,
                blockers: repo_blockers,
                warnings: repo_warnings,
            });
        } else {
            repos.push(RepoArchiveCheck {
                repo_name: wt.repo_name.clone(),
                repo_root: wt.worktree_path.clone(),
                branch: wt.actual_branch.clone(),
                head_oid: wt.head_oid.clone(),
                dirty_files,
                untracked_files,
                push_status: "目录缺失（无法检查）".into(),
                merge_status: "目录缺失（无法检查）".into(),
                tmp_diff_bases: Vec::new(),
                blockers: repo_blockers,
                warnings: repo_warnings,
            });
        }
    }

    let incomplete_cr_count = cr
        .map(|c| c.counts.pending + c.counts.modifying + c.counts.modified_pending_review)
        .unwrap_or(0);
    let pending_queue_count = cr
        .map(|c| c.modification_queue.iter().filter(|q| q.status == "queued").count() as u32)
        .unwrap_or(0);
    if incomplete_cr_count > 0 {
        blockers.push(format!("尚有 {incomplete_cr_count} 项 CR 未完成（待审/修改中/已改待复核）"));
    }
    if pending_queue_count > 0 {
        blockers.push(format!("本地异步修改队列仍有 {pending_queue_count} 条未处理请求"));
    }

    let open_todo_count = detail.summary.open_todo_count;
    if open_todo_count > 0 {
        blockers.push(format!("STATE.md 仍有 {open_todo_count} 条未勾选事项"));
    }

    if let Some(ev) = evidence {
        let missing_repos: Vec<String> = ev
            .repo_statuses
            .iter()
            .filter(|r| r.has_cr_items && !r.can_approve_new)
            .map(|r| format!("{}({})", r.repo_name, r.status_label))
            .collect();
        if ev.runs.is_empty() {
            warnings.push("本地 airecord/environments/ 尚无运行验收证据".into());
        } else if !missing_repos.is_empty() {
            warnings.push(format!("以下变更仓缺少当前快照有效证据：{}", missing_repos.join("、")));
        }
    }

    ArchivePrecheckReport {
        req_id: detail.summary.req_id.clone(),
        short_name: detail.summary.short_name.clone(),
        stage: detail.summary.stage,
        ready_to_archive: blockers.is_empty(),
        read_only_notice: "严格只读归档预检：仅汇总风险与阻塞原因，绝不移动目录、绝不删除分支、绝不触碰远端".into(),
        repos,
        incomplete_cr_count,
        pending_queue_count,
        open_todo_count,
        blockers,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_repo_unattributed_run_stays_historical_and_cannot_approve_while_optional_logs_never_block() {
        let tmp = tempfile::tempdir().unwrap();
        let req_dir = tmp.path().join("req");
        let r1 = tmp.path().join("r1");
        let r2 = tmp.path().join("r2");
        for r in [&r1, &r2] {
            std::fs::create_dir_all(r).unwrap();
        }
        let mk_wt = |name: &str, p: &Path, head: &str| WorktreeRuntimeStatus {
            repo_name: name.into(),
            expected_branch: "master".into(),
            actual_branch: Some("master".into()),
            head_oid: Some(head.into()),
            worktree_path: p.to_string_lossy().into_owned(),
            main_repo_path: None,
            purpose: None,
            validation: WorktreeValidationKind::Ok,
            validation_message: None,
            dirty_count: 0,
            staged_count: 0,
            unstaged_count: 0,
            untracked_count: 0,
            conflicted_count: 0,
            upstream: None,
            ahead: None,
            behind: None,
        };
        let mk_diff = |name: &str, p: &Path, head: &str| RepoPersonalDiff {
            base_info: PersonalBaseInfo {
                repo_root: p.to_string_lossy().into_owned(),
                repo_name: name.into(),
                branch: Some("master".into()),
                head_oid: Some(head.into()),
                source: BaseSourceKind::UserConfirmed,
                status: BaseHealthStatus::Valid,
                status_message: "ok".into(),
                effective_base_ref: Some("base".into()),
                effective_base_oid: Some(head.into()),
                confirmed_head_oid: Some(head.into()),
                scope_description: "scope".into(),
                attribution_warnings: vec![],
                candidates: vec![],
            },
            files: vec![PersonalDiffFile {
                repo_root: p.to_string_lossy().into_owned(),
                rel_path: "App.java".into(),
                abs_path: p.join("App.java").to_string_lossy().into_owned(),
                old_rel_path: None,
                old_abs_path: None,
                status: DiffChangeStatus::Modified,
                in_commits: true,
                in_staged: false,
                in_unstaged: false,
                in_untracked: false,
                in_unsaved_buffer: false,
                added_lines: 1,
                removed_lines: 0,
                first_target_side: "right".into(),
                first_target_line: 1,
                hunks: vec![],
                functions: vec![],
                attribution: ChangeAttribution {
                    source: AttributionSource::LocalUnknown,
                    label: "local".into(),
                    agent_id: None,
                    task_id: None,
                    recorded_at: None,
                    current_hash: None,
                    recorded_hash: None,
                },
            }],
            total_added: 1,
            total_removed: 0,
            committed_count: 1,
            staged_count: 0,
            unstaged_count: 0,
            untracked_count: 0,
            deleted_count: 0,
            renamed_count: 0,
            unsaved_count: 0,
        };

        // Run 1: omits `repo`/`repos` in a multi-repo workspace -> unattributed historical display only!
        let run1 = req_dir.join("airecord/environments/staging/runs/run-unattributed");
        std::fs::create_dir_all(&run1).unwrap();
        std::fs::write(
            run1.join("summary.json"),
            r#"{"status":"PASSED","buildVersion":"v1","commit":"1111111111111111","tests":"PASSED"}"#,
        )
        .unwrap();

        // Run 2: attributed to r1 with compile+test PASSED and NO log/alert -> r1 verified!
        // And attributed to r2 with explicit `requiredExtra: ["alert"]` but no alert -> r2 FailedOrIncomplete!
        let run2 = req_dir.join("airecord/environments/staging/runs/run-attributed");
        std::fs::create_dir_all(&run2).unwrap();
        std::fs::write(
            run2.join("summary.json"),
            r#"{
                "status":"PASSED",
                "repos": {
                    "r1": {"commit":"1111111111111111","buildVersion":"r1-1","compile":"PASSED","tests":"PASSED"},
                    "r2": {"commit":"2222222222222222","buildVersion":"r2-1","compile":"PASSED","tests":"PASSED","requiredExtra":["alert"]}
                }
            }"#,
        )
        .unwrap();

        let wts = vec![
            mk_wt("r1", &r1, "1111111111111111"),
            mk_wt("r2", &r2, "2222222222222222"),
        ];
        let diffs = vec![
            mk_diff("r1", &r1, "1111111111111111"),
            mk_diff("r2", &r2, "2222222222222222"),
        ];
        let ov = scan_runtime_evidence(&req_dir, &wts, &diffs, &HashMap::new());
        let unattr = ov.runs.iter().find(|r| r.run_id == "run-unattributed").unwrap();
        assert!(unattr.unattributed && unattr.stale);

        let st1 = ov.repo_statuses.iter().find(|r| r.repo_name == "r1").unwrap();
        assert_eq!(st1.verdict, RepoEvidenceVerdict::Verified);
        assert!(st1.can_approve_new);
        assert!(!st1.optional_notes.is_empty());

        let st2 = ov.repo_statuses.iter().find(|r| r.repo_name == "r2").unwrap();
        assert_eq!(st2.verdict, RepoEvidenceVerdict::FailedOrIncomplete);
        assert!(!st2.can_approve_new);
    }
}
