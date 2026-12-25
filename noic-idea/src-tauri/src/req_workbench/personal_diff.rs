//! Pillar 2: Per-repository personal diff base resolution, strict health/staleness/attribution checks,
//! and combined read-only diff computation (commits + staged + unstaged + untracked + deleted + renamed + unsaved).

use super::java_ast;
use super::types::*;
use super::workspace::run_git_ro;
use ide_core::{IdeError, IdeResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedPersonalBase {
    pub repo_root: String,
    pub branch: String,
    pub base_ref: String,
    pub confirmed_base_oid: String,
    pub confirmed_head_oid: String,
    pub confirmed_at: String,
}

pub fn base_key(repo_root: &Path, branch: Option<&str>) -> String {
    let canon = dunce::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    format!("{}::{}", canon.to_string_lossy(), branch.unwrap_or("(detached)"))
}

pub fn current_branch_and_head(repo_root: &Path) -> (Option<String>, Option<String>) {
    let branch = run_git_ro(repo_root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .ok()
        .filter(|(c, _, _)| *c == 0)
        .map(|(_, out, _)| out.trim().to_owned())
        .filter(|s| !s.is_empty());
    let head = run_git_ro(repo_root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
        .ok()
        .filter(|(c, _, _)| *c == 0)
        .map(|(_, out, _)| out.trim().to_owned())
        .filter(|s| !s.is_empty());
    (branch, head)
}

pub fn resolve_commit_oid(repo_root: &Path, rev: &str) -> Option<String> {
    let trimmed = rev.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }
    run_git_ro(repo_root, &["rev-parse", "--verify", "--quiet", &format!("{trimmed}^{{commit}}")])
        .ok()
        .filter(|(c, _, _)| *c == 0)
        .map(|(_, out, _)| out.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn list_candidate_bases(repo_root: &Path, branch: Option<&str>) -> Vec<BaseCandidate> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    // 1. Local _tmp/my-diff-base/* refs first.
    if let Ok((0, text, _)) = run_git_ro(
        repo_root,
        &["for-each-ref", "--format=%(refname:short)\t%(objectname)", "refs/heads/_tmp/my-diff-base/"],
    ) {
        let expected_tmp = branch.map(|b| format!("_tmp/my-diff-base/{b}"));
        for line in text.lines() {
            let Some((name, oid)) = line.split_once('\t') else { continue };
            if seen.insert(name.to_owned()) {
                let is_cur = expected_tmp.as_deref() == Some(name);
                out.push(BaseCandidate {
                    ref_name: name.to_owned(),
                    oid: oid.to_owned(),
                    kind: "tmp-my-diff-base".into(),
                    is_shared_baseline: false,
                    note: if is_cur {
                        "当前分支对应的纯个人临时基准（推荐）".into()
                    } else {
                        "其他分支生成的 _tmp/my-diff-base 基准".into()
                    },
                });
            }
        }
    }

    // 2. Git config branch.<cur>.myDiffBase.
    if let Some(b) = branch
        && let Ok((0, cfg_val, _)) = run_git_ro(repo_root, &["config", "--get", &format!("branch.{b}.myDiffBase")])
    {
        let ref_name = cfg_val.trim();
        if !ref_name.is_empty()
            && seen.insert(ref_name.to_owned())
            && let Some(oid) = resolve_commit_oid(repo_root, ref_name)
        {
            out.push(BaseCandidate {
                ref_name: ref_name.to_owned(),
                oid,
                kind: "git-config".into(),
                is_shared_baseline: false,
                note: format!("来自 git config branch.{b}.myDiffBase"),
            });
        }
    }

    // 3. Common local/remote refs explicitly labeled as shared baselines (requiring explicit user choice).
    for shared in ["origin/master", "origin/main", "master", "main"] {
        if seen.contains(shared) {
            continue;
        }
        if let Some(oid) = resolve_commit_oid(repo_root, shared) {
            seen.insert(shared.to_owned());
            out.push(BaseCandidate {
                ref_name: shared.to_owned(),
                oid,
                kind: "shared-baseline".into(),
                is_shared_baseline: true,
                note: "共享主干基线（共用分支可能含他人提交，需人工显式确认）".into(),
            });
        }
    }

    // 4. Other local heads (bounded).
    if let Ok((0, text, _)) = run_git_ro(
        repo_root,
        &["for-each-ref", "--format=%(refname:short)\t%(objectname)", "refs/heads/"],
    ) {
        for line in text.lines() {
            let Some((name, oid)) = line.split_once('\t') else { continue };
            if branch == Some(name) || seen.contains(name) {
                continue;
            }
            if out.len() >= 20 {
                break;
            }
            seen.insert(name.to_owned());
            out.push(BaseCandidate {
                ref_name: name.to_owned(),
                oid: oid.to_owned(),
                kind: "local-branch".into(),
                is_shared_baseline: true,
                note: "本地分支（需人工显式确认是否为个人基准）".into(),
            });
        }
    }
    out
}

fn has_conflict_markers(text: &str) -> bool {
    let mut saw_start = false;
    let mut saw_mid = false;
    for line in text.lines() {
        if line.starts_with("<<<<<<< ") || line == "<<<<<<<" {
            saw_start = true;
        } else if saw_start && line == "=======" {
            saw_mid = true;
        } else if saw_mid && (line.starts_with(">>>>>>> ") || line == ">>>>>>>") {
            return true;
        }
    }
    false
}

/// Resolves and strictly classifies the personal diff base for a repository/worktree.
/// NEVER silently falls back to `origin/master` or `git log --author`.
pub fn resolve_personal_base(
    repo_root: &Path,
    repo_name: &str,
    remembered: &BTreeMap<String, RememberedPersonalBase>,
) -> PersonalBaseInfo {
    let canon = dunce::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let repo_root_str = canon.to_string_lossy().into_owned();
    let (branch, head_oid) = current_branch_and_head(&canon);
    let candidates = list_candidate_bases(&canon, branch.as_deref());
    let key = base_key(&canon, branch.as_deref());

    // Priority: 1. Explicit remembered base for (worktree, branch)
    //           2. git config branch.<branch>.myDiffBase
    //           3. existing local _tmp/my-diff-base/<branch>
    let (source, base_ref, remembered_entry) = if let Some(rec) = remembered.get(&key) {
        (BaseSourceKind::UserConfirmed, Some(rec.base_ref.clone()), Some(rec.clone()))
    } else if let Some(ref b) = branch
        && let Ok((0, cfg_val, _)) = run_git_ro(&canon, &["config", "--get", &format!("branch.{b}.myDiffBase")])
        && !cfg_val.trim().is_empty()
    {
        (BaseSourceKind::GitConfigMyDiffBase, Some(cfg_val.trim().to_owned()), None)
    } else if let Some(ref b) = branch
        && let tmp_ref = format!("_tmp/my-diff-base/{b}")
        && resolve_commit_oid(&canon, &tmp_ref).is_some()
    {
        (BaseSourceKind::TmpMyDiffBase, Some(tmp_ref), None)
    } else {
        (BaseSourceKind::None, None, None)
    };

    let Some(ref ref_name) = base_ref else {
        return PersonalBaseInfo {
            repo_root: repo_root_str,
            repo_name: repo_name.to_owned(),
            branch,
            head_oid,
            source,
            status: BaseHealthStatus::Unconfigured,
            status_message: "未配置个人基准（拒绝拿 origin/master 或作者过滤冒充本人净改动；请显式选择并确认基准）"
                .into(),
            effective_base_ref: None,
            effective_base_oid: None,
            confirmed_head_oid: None,
            scope_description: "未选定有效个人基准".into(),
            attribution_warnings: Vec::new(),
            candidates,
        };
    };

    let Some(base_oid) = resolve_commit_oid(&canon, ref_name) else {
        return PersonalBaseInfo {
            repo_root: repo_root_str,
            repo_name: repo_name.to_owned(),
            branch,
            head_oid,
            source,
            status: BaseHealthStatus::MissingRef,
            status_message: format!("已记住的个人基准 `{ref_name}` 在当前仓库中不存在，请重新选择基准"),
            effective_base_ref: Some(ref_name.clone()),
            effective_base_oid: None,
            confirmed_head_oid: remembered_entry.as_ref().map(|r| r.confirmed_head_oid.clone()),
            scope_description: format!("基准 `{ref_name}` 缺失"),
            attribution_warnings: Vec::new(),
            candidates,
        };
    };

    // Check unmerged conflicts in index or conflict markers in worktree.
    let unmerged_files: Vec<String> = run_git_ro(&canon, &["diff", "--name-only", "--diff-filter=U"])
        .ok()
        .filter(|(c, _, _)| *c == 0)
        .map(|(_, out, _)| out.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect())
        .unwrap_or_default();

    let mut attribution_warnings = Vec::new();
    let is_tmp_my_diff_base = ref_name.starts_with("_tmp/my-diff-base/")
        || ref_name.starts_with("refs/heads/_tmp/my-diff-base/");

    // Inspect staleness vs HEAD & remembered snapshot.
    let mut stale_reasons = Vec::new();
    if let Some(ref cur_head) = head_oid {
        if is_tmp_my_diff_base {
            // `git-my-diff-base` creates a synthetic commit with current HEAD as its parent.
            let parent1 = resolve_commit_oid(&canon, &format!("{base_oid}^1"));
            if parent1.as_deref() != Some(cur_head.as_str()) {
                let p_short = parent1.as_deref().map(|s| &s[..s.len().min(8)]).unwrap_or("none");
                let h_short = &cur_head[..cur_head.len().min(8)];
                stale_reasons.push(format!(
                    "临时基准 `{ref_name}` 的父提交 ({p_short}) 与当前 HEAD ({h_short}) 不一致，说明分支已有新提交，请刷新基准"
                ));
            }
        }
        if let Some(ref rec) = remembered_entry {
            if rec.confirmed_head_oid != *cur_head {
                let old_h = &rec.confirmed_head_oid[..rec.confirmed_head_oid.len().min(8)];
                let new_h = &cur_head[..cur_head.len().min(8)];
                stale_reasons.push(format!(
                    "确认基准后 HEAD 已变化（{old_h} → {new_h}），请核对范围或重新确认个人基准"
                ));
            }
            if rec.confirmed_base_oid != base_oid {
                let old_b = &rec.confirmed_base_oid[..rec.confirmed_base_oid.len().min(8)];
                let new_b = &base_oid[..base_oid.len().min(8)];
                stale_reasons.push(format!(
                    "基准引用 `{ref_name}` 指向已变化（{old_b} → {new_b}），请核对后重新确认"
                ));
            }
        }
        if !is_tmp_my_diff_base {
            let is_anc = run_git_ro(&canon, &["merge-base", "--is-ancestor", &base_oid, cur_head])
                .map(|(c, _, _)| c == 0)
                .unwrap_or(false);
            if !is_anc {
                stale_reasons.push(format!(
                    "基准 `{ref_name}` ({}) 不是当前 HEAD ({}) 的祖先提交，分支可能已分叉或变基",
                    &base_oid[..base_oid.len().min(8)],
                    &cur_head[..cur_head.len().min(8)]
                ));
            }
        }
    }

    // Inspect commit range `base..HEAD` for merge commits & multi-author attribution ambiguity.
    let mut commit_count = 0usize;
    let mut merge_commits = Vec::new();
    let mut other_authors: BTreeMap<String, usize> = BTreeMap::new();
    let my_email = run_git_ro(&canon, &["config", "--get", "user.email"])
        .ok()
        .filter(|(c, _, _)| *c == 0)
        .map(|(_, out, _)| out.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    if let Some(ref cur_head) = head_oid
        && !is_tmp_my_diff_base
        && let Ok((0, log_out, _)) = run_git_ro(
            &canon,
            &["log", "--format=%H%x09%P%x09%ae%x09%s", &format!("{base_oid}..{cur_head}")],
        )
    {
        for line in log_out.lines() {
            let cols: Vec<&str> = line.splitn(4, '\t').collect();
            if cols.len() < 4 {
                continue;
            }
            commit_count += 1;
            let sha = cols[0];
            let parents: Vec<&str> = cols[1].split_whitespace().collect();
            let author = cols[2].trim().to_ascii_lowercase();
            let subject = cols[3].trim();
            if parents.len() > 1 {
                merge_commits.push(format!("{} ({})", &sha[..sha.len().min(8)], subject));
            }
            if let Some(ref me) = my_email
                && !author.is_empty()
                && author != *me
            {
                *other_authors.entry(author).or_insert(0) += 1;
            }
        }
    }

    if !merge_commits.is_empty() {
        attribution_warnings.push(format!(
            "基线至 HEAD 之间存在 {} 个合并提交（{}），解冲突手工改动归属可能不明",
            merge_commits.len(),
            merge_commits.iter().take(3).cloned().collect::<Vec<_>>().join("、")
        ));
    }
    if !other_authors.is_empty() {
        let summary: Vec<String> = other_authors.iter().map(|(k, v)| format!("{k}({v}条)")).collect();
        attribution_warnings.push(format!(
            "基线至 HEAD 之间包含非当前作者提交（{}），共用分支请先确认或使用 _tmp/my-diff-base 剔除他人提交",
            summary.join("、")
        ));
    }

    // Check conflict markers in tracked modified files or synthetic base commit.
    let mut marker_files = Vec::new();
    if let Ok((0, diff_files, _)) = run_git_ro(
        &canon,
        &["diff", "--no-ext-diff", "--no-textconv", "--name-only", "-z", &base_oid],
    ) {
        for rel in diff_files.split('\0').filter(|s| !s.is_empty()).take(200) {
            let abs = canon.join(rel);
            if let Ok(text) = std::fs::read_to_string(&abs)
                && has_conflict_markers(&text)
            {
                marker_files.push(rel.to_owned());
            }
        }
    }

    let (status, status_message) = if !unmerged_files.is_empty() || !marker_files.is_empty() {
        let mut details = Vec::new();
        if !unmerged_files.is_empty() {
            details.push(format!("未解决合并路径: {}", unmerged_files.join(", ")));
        }
        if !marker_files.is_empty() {
            details.push(format!("检测到冲突标记: {}", marker_files.join(", ")));
        }
        (BaseHealthStatus::Conflict, format!("存在冲突：{}", details.join("；")))
    } else if !stale_reasons.is_empty() {
        (BaseHealthStatus::Stale, stale_reasons.join("；"))
    } else if !merge_commits.is_empty() || !other_authors.is_empty() {
        (
            BaseHealthStatus::AmbiguousMergeAttribution,
            attribution_warnings.join("；"),
        )
    } else {
        (
            BaseHealthStatus::Valid,
            format!(
                "有效个人基准 `{ref_name}` ({})",
                &base_oid[..base_oid.len().min(8)]
            ),
        )
    };

    let scope_description = if is_tmp_my_diff_base {
        format!(
            "纯个人临时基准 `{ref_name}` ({}) ↔ 当前工作区（含暂存/未暂存/未跟踪）",
            &base_oid[..base_oid.len().min(8)]
        )
    } else {
        format!(
            "`{ref_name}` ({}) ↔ 当前工作区（含 {} 条提交 + 暂存/未暂存/未跟踪）",
            &base_oid[..base_oid.len().min(8)],
            commit_count
        )
    };

    PersonalBaseInfo {
        repo_root: repo_root_str,
        repo_name: repo_name.to_owned(),
        branch,
        head_oid,
        source,
        status,
        status_message,
        effective_base_ref: Some(ref_name.clone()),
        effective_base_oid: Some(base_oid),
        confirmed_head_oid: remembered_entry.map(|r| r.confirmed_head_oid),
        scope_description,
        attribution_warnings,
        candidates,
    }
}

/// Validates and constructs a remembered personal base record without modifying Git.
pub fn build_remembered_base(repo_root: &Path, base_ref: &str) -> IdeResult<RememberedPersonalBase> {
    let canon = dunce::canonicalize(repo_root)
        .map_err(|e| IdeError::not_found(format!("仓库路径不存在: {}: {e}", repo_root.display())))?;
    let trimmed = base_ref.trim();
    let Some(base_oid) = resolve_commit_oid(&canon, trimmed) else {
        return Err(IdeError::not_found(format!(
            "基准引用 `{trimmed}` 在仓库 {} 中无法解析为有效提交",
            canon.display()
        )));
    };
    let (branch, head_oid) = current_branch_and_head(&canon);
    let head = head_oid.ok_or_else(|| IdeError::invalid("仓库尚无有效 HEAD 提交"))?;
    Ok(RememberedPersonalBase {
        repo_root: canon.to_string_lossy().into_owned(),
        branch: branch.unwrap_or_else(|| "(detached)".into()),
        base_ref: trimmed.to_owned(),
        confirmed_base_oid: base_oid,
        confirmed_head_oid: head,
        confirmed_at: jiff::Timestamp::now().to_string(),
    })
}

pub fn git_show_text(repo_root: &Path, rev: &str, rel_path: &str) -> Option<String> {
    let spec = format!("{rev}:{rel_path}");
    let (code, out, _) = run_git_ro(repo_root, &["show", &spec]).ok()?;
    (code == 0).then_some(out)
}

pub fn blake3_hex(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// Computes the combined personal diff (`effective_base_oid` vs current tree + unsaved editor buffers)
/// for a single repo without modifying Git, working tree, or staging area.
pub fn compute_repo_personal_diff(
    repo_root: &Path,
    repo_name: &str,
    remembered: &BTreeMap<String, RememberedPersonalBase>,
    open_buffers: &HashMap<PathBuf, String>,
    attribution_resolver: &dyn Fn(&Path, Option<&str>) -> ChangeAttribution,
) -> RepoPersonalDiff {
    let canon = dunce::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let base_info = resolve_personal_base(&canon, repo_name, remembered);

    let Some(ref base_oid) = base_info.effective_base_oid else {
        return RepoPersonalDiff {
            base_info,
            files: Vec::new(),
            total_added: 0,
            total_removed: 0,
            committed_count: 0,
            staged_count: 0,
            unstaged_count: 0,
            untracked_count: 0,
            deleted_count: 0,
            renamed_count: 0,
            unsaved_count: 0,
        };
    };

    // 1. Committed changes in `base_oid..HEAD`.
    let committed_set: HashSet<String> = run_git_ro(
        &canon,
        &["diff", "--no-ext-diff", "--no-textconv", "--name-only", "-z", base_oid, "HEAD"],
    )
    .ok()
    .filter(|(c, _, _)| *c == 0)
    .map(|(_, out, _)| out.split('\0').filter(|s| !s.is_empty()).map(str::to_owned).collect())
    .unwrap_or_default();

    // 2. Porcelain status for staged / unstaged / untracked / conflicted flags.
    let mut porcelain_flags: HashMap<String, (bool, bool, bool, bool)> = HashMap::new();
    if let Ok((0, out, _)) = run_git_ro(&canon, &["status", "--porcelain=v1", "-z"]) {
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
            let untracked = x == '?' && y == '?';
            let conflicted = x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D');
            let staged = !untracked && !conflicted && x != ' ';
            let unstaged = !untracked && !conflicted && y != ' ';
            porcelain_flags.insert(rel, (staged, unstaged, untracked, conflicted));
        }
    }

    // 3. Combined diff `base_oid` vs working tree with rename detection (`-M`).
    struct RawEntry {
        rel_path: String,
        old_rel_path: Option<String>,
        status: DiffChangeStatus,
    }
    let mut raw_entries: Vec<RawEntry> = Vec::new();
    let mut seen_rel: HashSet<String> = HashSet::new();

    if let Ok((0, out, _)) = run_git_ro(
        &canon,
        &["diff", "--no-ext-diff", "--no-textconv", "--name-status", "-z", "-M", base_oid],
    ) {
        let mut parts = out.split('\0').peekable();
        while let Some(code) = parts.next() {
            if code.is_empty() {
                continue;
            }
            let first = code.chars().next().unwrap_or('M');
            match first {
                'R' | 'C' => {
                    let Some(old_rel) = parts.next() else { break };
                    let Some(new_rel) = parts.next() else { break };
                    seen_rel.insert(new_rel.to_owned());
                    raw_entries.push(RawEntry {
                        rel_path: new_rel.to_owned(),
                        old_rel_path: Some(old_rel.to_owned()),
                        status: DiffChangeStatus::Renamed,
                    });
                }
                'D' => {
                    let Some(rel) = parts.next() else { break };
                    seen_rel.insert(rel.to_owned());
                    raw_entries.push(RawEntry {
                        rel_path: rel.to_owned(),
                        old_rel_path: Some(rel.to_owned()),
                        status: DiffChangeStatus::Deleted,
                    });
                }
                'A' => {
                    let Some(rel) = parts.next() else { break };
                    seen_rel.insert(rel.to_owned());
                    raw_entries.push(RawEntry {
                        rel_path: rel.to_owned(),
                        old_rel_path: None,
                        status: DiffChangeStatus::Added,
                    });
                }
                'U' => {
                    let Some(rel) = parts.next() else { break };
                    seen_rel.insert(rel.to_owned());
                    raw_entries.push(RawEntry {
                        rel_path: rel.to_owned(),
                        old_rel_path: None,
                        status: DiffChangeStatus::Conflicted,
                    });
                }
                _ => {
                    let Some(rel) = parts.next() else { break };
                    seen_rel.insert(rel.to_owned());
                    raw_entries.push(RawEntry {
                        rel_path: rel.to_owned(),
                        old_rel_path: None,
                        status: DiffChangeStatus::Modified,
                    });
                }
            }
        }
    }

    // 4. Untracked files (NEVER silently omitted!).
    if let Ok((0, out, _)) = run_git_ro(&canon, &["ls-files", "--others", "--exclude-standard", "-z"]) {
        for rel in out.split('\0').filter(|s| !s.is_empty()) {
            if seen_rel.insert(rel.to_owned()) {
                raw_entries.push(RawEntry {
                    rel_path: rel.to_owned(),
                    old_rel_path: None,
                    status: DiffChangeStatus::Untracked,
                });
            }
        }
    }

    // 5. Unsaved in-memory buffers inside this repo that might not differ on disk yet.
    for (buf_path, buf_text) in open_buffers {
        let canon_buf = dunce::canonicalize(buf_path).unwrap_or_else(|_| buf_path.clone());
        let Ok(rel_pb) = canon_buf.strip_prefix(&canon) else { continue };
        let rel = rel_pb.to_string_lossy().replace('\\', "/");
        if seen_rel.contains(&rel) {
            continue;
        }
        let base_text = git_show_text(&canon, base_oid, &rel);
        if base_text.as_deref() != Some(buf_text.as_str()) {
            seen_rel.insert(rel.clone());
            raw_entries.push(RawEntry {
                rel_path: rel,
                old_rel_path: None,
                status: if base_text.is_some() { DiffChangeStatus::Modified } else { DiffChangeStatus::Untracked },
            });
        }
    }

    raw_entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));

    let mut files = Vec::new();
    let (mut total_added, mut total_removed) = (0u32, 0u32);
    let (mut committed_count, mut staged_count, mut unstaged_count) = (0u32, 0u32, 0u32);
    let (mut untracked_count, mut deleted_count, mut renamed_count, mut unsaved_count) = (0u32, 0u32, 0u32, 0u32);

    for raw in raw_entries {
        let abs_path = canon.join(&raw.rel_path);
        let old_abs_path = raw.old_rel_path.as_ref().map(|p| canon.join(p));

        let old_text = match raw.status {
            DiffChangeStatus::Added | DiffChangeStatus::Untracked => String::new(),
            DiffChangeStatus::Renamed | DiffChangeStatus::Deleted => {
                let lookup = raw.old_rel_path.as_deref().unwrap_or(&raw.rel_path);
                git_show_text(&canon, base_oid, lookup).unwrap_or_default()
            }
            DiffChangeStatus::Modified | DiffChangeStatus::Conflicted => {
                git_show_text(&canon, base_oid, &raw.rel_path).unwrap_or_default()
            }
        };

        let disk_text = if raw.status == DiffChangeStatus::Deleted {
            None
        } else {
            std::fs::read_to_string(&abs_path).ok()
        };

        let buf_text = open_buffers.get(&abs_path).or_else(|| {
            dunce::canonicalize(&abs_path).ok().and_then(|c| open_buffers.get(&c))
        });
        let in_unsaved_buffer = buf_text.is_some_and(|b| disk_text.as_deref() != Some(b.as_str()));

        let new_text = if raw.status == DiffChangeStatus::Deleted {
            String::new()
        } else if let Some(b) = buf_text {
            b.clone()
        } else {
            disk_text.clone().unwrap_or_default()
        };

        let line_hunks = ide_vcs::diff_hunks(&old_text, &new_text);
        let hunks: Vec<DiffHunkRange> = line_hunks
            .iter()
            .map(|h| DiffHunkRange {
                kind: format!("{:?}", h.kind).to_ascii_lowercase(),
                old_start: h.old_start + 1,
                old_lines: h.old_lines,
                new_start: h.start + 1,
                new_lines: h.lines,
            })
            .collect();

        let added_lines: u32 = line_hunks.iter().map(|h| h.lines).sum();
        let removed_lines: u32 = line_hunks.iter().map(|h| h.old_lines).sum();
        total_added += added_lines;
        total_removed += removed_lines;

        let (mut in_staged, mut in_unstaged, mut in_untracked, in_conflicted) =
            porcelain_flags.get(&raw.rel_path).copied().unwrap_or((false, false, false, false));
        if raw.status == DiffChangeStatus::Untracked {
            in_untracked = true;
        }
        let in_commits = committed_set.contains(&raw.rel_path)
            || raw.old_rel_path.as_deref().is_some_and(|o| committed_set.contains(o));
        let status = if in_conflicted { DiffChangeStatus::Conflicted } else { raw.status };
        if status == DiffChangeStatus::Deleted && !in_commits && !in_staged {
            in_unstaged = true;
        }
        if status == DiffChangeStatus::Added && !in_commits && !in_untracked {
            in_staged = true;
        }

        if in_commits {
            committed_count += 1;
        }
        if in_staged {
            staged_count += 1;
        }
        if in_unstaged {
            unstaged_count += 1;
        }
        if in_untracked {
            untracked_count += 1;
        }
        if status == DiffChangeStatus::Deleted {
            deleted_count += 1;
        }
        if status == DiffChangeStatus::Renamed {
            renamed_count += 1;
        }
        if in_unsaved_buffer {
            unsaved_count += 1;
        }

        let (first_target_side, first_target_line) = if status == DiffChangeStatus::Deleted {
            ("left".to_owned(), hunks.first().map(|h| h.old_start.max(1)).unwrap_or(1))
        } else if let Some(first) = hunks.first() {
            if first.new_lines > 0 {
                ("right".to_owned(), first.new_start.max(1))
            } else {
                ("left".to_owned(), first.old_start.max(1))
            }
        } else {
            ("right".to_owned(), 1)
        };

        let functions = java_ast::map_hunks_to_changed_symbols(
            &raw.rel_path,
            &old_text,
            &new_text,
            &hunks,
            status,
        );
        let cur_hash = (status != DiffChangeStatus::Deleted).then(|| blake3_hex(&new_text));
        let attribution = attribution_resolver(&abs_path, cur_hash.as_deref());

        files.push(PersonalDiffFile {
            repo_root: canon.to_string_lossy().into_owned(),
            rel_path: raw.rel_path,
            abs_path: abs_path.to_string_lossy().into_owned(),
            old_rel_path: raw.old_rel_path,
            old_abs_path: old_abs_path.map(|p| p.to_string_lossy().into_owned()),
            status,
            in_commits,
            in_staged,
            in_unstaged,
            in_untracked,
            in_unsaved_buffer,
            added_lines,
            removed_lines,
            first_target_side,
            first_target_line,
            hunks,
            functions,
            attribution,
        });
    }

    RepoPersonalDiff {
        base_info,
        files,
        total_added,
        total_removed,
        committed_count,
        staged_count,
        unstaged_count,
        untracked_count,
        deleted_count,
        renamed_count,
        unsaved_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Tester")
            .env("GIT_AUTHOR_EMAIL", "me@example.invalid")
            .env("GIT_COMMITTER_NAME", "Tester")
            .env("GIT_COMMITTER_EMAIL", "me@example.invalid")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[test]
    fn unconfigured_never_falls_back_to_origin_master_and_combined_diff_keeps_all_file_kinds() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("demo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-b", "feat/demo"]);
        git(&repo, &["config", "user.email", "me@example.invalid"]);
        git(&repo, &["config", "user.name", "Me"]);
        std::fs::write(repo.join("keep.txt"), "line1\nline2\n").unwrap();
        std::fs::write(repo.join("to_delete.txt"), "bye\n").unwrap();
        std::fs::write(repo.join("old_name.txt"), "rename me\nline2\nline3\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-m", "base"]);
        let base_sha = git(&repo, &["rev-parse", "HEAD"]);
        // Create origin/master ref to verify we NEVER silently use it when unconfigured!
        git(&repo, &["update-ref", "refs/remotes/origin/master", &base_sha]);

        let remembered = BTreeMap::new();
        let unconf = resolve_personal_base(&repo, "demo", &remembered);
        assert_eq!(unconf.status, BaseHealthStatus::Unconfigured);
        assert_eq!(unconf.effective_base_oid, None);
        assert!(unconf.candidates.iter().any(|c| c.ref_name == "origin/master" && c.is_shared_baseline));

        // Now make: 1 committed change, 1 rename, 1 delete, 1 staged edit, 1 unstaged edit, 1 untracked file.
        std::fs::write(repo.join("keep.txt"), "line1-committed\nline2\n").unwrap();
        std::fs::remove_file(repo.join("to_delete.txt")).unwrap();
        git(&repo, &["mv", "old_name.txt", "new_name.txt"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-m", "my commit"]);
        std::fs::write(repo.join("staged_new.txt"), "staged\n").unwrap();
        git(&repo, &["add", "staged_new.txt"]);
        std::fs::write(repo.join("keep.txt"), "line1-committed\nline2-unstaged\n").unwrap();
        std::fs::write(repo.join("untracked.txt"), "brand new\n").unwrap();

        let rec = build_remembered_base(&repo, &base_sha).unwrap();
        let mut remembered = BTreeMap::new();
        remembered.insert(base_key(&repo, Some("feat/demo")), rec);
        let diff = compute_repo_personal_diff(&repo, "demo", &remembered, &HashMap::new(), &|_, _| ChangeAttribution {
            source: AttributionSource::LocalUnknown,
            label: "本地变更 / 归属未知".into(),
            agent_id: None,
            task_id: None,
            recorded_at: None,
            current_hash: None,
            recorded_hash: None,
        });
        assert_eq!(diff.base_info.status, BaseHealthStatus::Valid);
        let by_rel: HashMap<&str, &PersonalDiffFile> = diff.files.iter().map(|f| (f.rel_path.as_str(), f)).collect();
        assert!(by_rel.get("keep.txt").is_some_and(|f| f.in_commits && f.in_unstaged));
        assert!(by_rel.get("staged_new.txt").is_some_and(|f| f.in_staged && f.status == DiffChangeStatus::Added));
        assert!(by_rel.get("untracked.txt").is_some_and(|f| f.in_untracked && f.status == DiffChangeStatus::Untracked));
        assert!(by_rel.get("to_delete.txt").is_some_and(|f| f.status == DiffChangeStatus::Deleted && f.first_target_side == "left"));
        assert!(by_rel.get("new_name.txt").is_some_and(|f| f.status == DiffChangeStatus::Renamed && f.old_rel_path.as_deref() == Some("old_name.txt")));
    }
}
