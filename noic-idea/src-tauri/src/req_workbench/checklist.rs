//! Pillar 3: Existing `airecord/CR-CHECKLIST.md` reader and partitioned `AUTO-STATE`-only writer.
//!
//! Iron rules:
//! - Human sign-offs, checkboxes, remarks, and business rules outside `<!-- AUTO-STATE:BEGIN -->`
//!   .. `<!-- AUTO-STATE:END -->` are strictly READ-ONLY to machines and preserved byte-for-byte.
//! - Machine writes are disabled by default (opt-in only) and ALWAYS forbidden on archived (`done/`)
//!   requirements.
//! - Before writing, an atomic lockfile is acquired and the on-disk file hash is verified against
//!   the last observed hash to prevent concurrent overwrite of human edits.

use super::types::*;
use ide_core::{IdeError, IdeResult};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;

pub const AUTO_STATE_BEGIN: &str = "<!-- AUTO-STATE:BEGIN -->";
pub const AUTO_STATE_END: &str = "<!-- AUTO-STATE:END -->";

static HUMAN_ITEM_HEADER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*-\s+\[([ xX])\]\s+\*\*([0-9]+(?:\.[0-9]+)?)\s+").unwrap());
static FIELD_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*-\s+\*\*([^*:：]+)[:：]?\*\*[:：]?\s*(.+)$").unwrap());
static BUSINESS_RULE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\|\s*(B\d+)\s*\|\s*([^|]+)\|").unwrap());

#[derive(Clone, Debug, Default)]
pub struct ParsedChecklistHumanState {
    pub file_hash: Option<String>,
    pub has_auto_state_block: bool,
    /// Human-signed statuses keyed by full function signature or item title/id.
    pub signed_by_signature: HashMap<String, CrStatus>,
    pub signed_by_item_id: HashMap<String, CrStatus>,
    pub exclude_reasons: HashMap<String, String>,
    pub business_rules: Vec<String>,
    pub human_signed_count: u32,
}

fn strip_auto_state(content: &str) -> (&str, &str, bool) {
    if let Some(begin) = content.find(AUTO_STATE_BEGIN)
        && let Some(rel_end) = content[begin..].find(AUTO_STATE_END)
    {
        let end = begin + rel_end + AUTO_STATE_END.len();
        return (&content[..begin], &content[end..], true);
    }
    (content, "", false)
}

/// Reads an existing `airecord/CR-CHECKLIST.md` without modifying it, extracting human sign-offs
/// and business rules from outside the `AUTO-STATE` block.
pub fn read_checklist(path: &Path) -> ParsedChecklistHumanState {
    let Ok(content) = std::fs::read_to_string(path) else {
        return ParsedChecklistHumanState::default();
    };
    let file_hash = Some(blake3::hash(content.as_bytes()).to_hex().to_string());
    let (prefix, suffix, has_auto_state_block) = strip_auto_state(&content);
    let human_zone = format!("{prefix}\n{suffix}");

    let mut out = ParsedChecklistHumanState {
        file_hash,
        has_auto_state_block,
        ..Default::default()
    };

    let mut cur_item_id: Option<String> = None;
    let mut cur_checked = false;
    let mut cur_status: Option<CrStatus> = None;
    let mut cur_signature: Option<String> = None;
    let mut cur_exclude_reason: Option<String> = None;

    let flush = |out: &mut ParsedChecklistHumanState,
                 item_id: &mut Option<String>,
                 checked: &mut bool,
                 status: &mut Option<CrStatus>,
                 sig: &mut Option<String>,
                 reason: &mut Option<String>| {
        let effective = match (*status, *checked) {
            (Some(CrStatus::Approved), _) | (_, true) => Some(CrStatus::Approved),
            (Some(CrStatus::Excluded), _) => Some(CrStatus::Excluded),
            _ => None,
        };
        if let Some(st) = effective {
            if let Some(id) = item_id.as_ref() {
                out.signed_by_item_id.insert(id.clone(), st);
            }
            if let Some(s) = sig.as_ref() {
                out.signed_by_signature.insert(s.clone(), st);
                if let Some(r) = reason.as_ref() {
                    out.exclude_reasons.insert(s.clone(), r.clone());
                }
            }
            out.human_signed_count += 1;
        }
        *item_id = None;
        *checked = false;
        *status = None;
        *sig = None;
        *reason = None;
    };

    let mut seen_rules = HashSet::new();
    for line in human_zone.lines() {
        if let Some(cap) = BUSINESS_RULE_RE.captures(line) {
            let code = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
            let desc = cap.get(2).map(|m| m.as_str().trim()).unwrap_or("");
            if !code.is_empty() && !desc.is_empty() && !desc.starts_with('<') && seen_rules.insert(code.to_owned()) {
                out.business_rules.push(format!("{code}: {desc}"));
            }
        }
        if let Some(cap) = HUMAN_ITEM_HEADER_RE.captures(line) {
            flush(
                &mut out,
                &mut cur_item_id,
                &mut cur_checked,
                &mut cur_status,
                &mut cur_signature,
                &mut cur_exclude_reason,
            );
            cur_checked = cap.get(1).is_some_and(|m| m.as_str().eq_ignore_ascii_case("x"));
            cur_item_id = cap.get(2).map(|m| m.as_str().trim().to_owned());
            continue;
        }
        if cur_item_id.is_some()
            && let Some(cap) = FIELD_LINE_RE.captures(line)
        {
            let key = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
            let val = cap.get(2).map(|m| m.as_str().trim().trim_matches('`').trim()).unwrap_or("");
            match key {
                "状态" => {
                    if val.contains("已通过") {
                        cur_status = Some(CrStatus::Approved);
                    } else if val.contains("已排除") {
                        cur_status = Some(CrStatus::Excluded);
                    }
                }
                "函数" => {
                    if !val.is_empty() && !val.starts_with('<') {
                        cur_signature = Some(val.to_owned());
                    }
                }
                "排除原因" | "人工备注" => {
                    if !val.is_empty() && val != "（留空）" {
                        cur_exclude_reason = Some(val.to_owned());
                    }
                }
                _ => {}
            }
        }
    }
    flush(
        &mut out,
        &mut cur_item_id,
        &mut cur_checked,
        &mut cur_status,
        &mut cur_signature,
        &mut cur_exclude_reason,
    );
    out
}

/// Renders the machine-owned `AUTO-STATE` markdown block (placed strictly inside `AUTO-STATE:BEGIN..END`).
pub fn render_auto_state_block(
    req_title: &str,
    bases: &[PersonalBaseInfo],
    session: &CrSessionState,
) -> String {
    let mut out = String::new();
    out.push_str(AUTO_STATE_BEGIN);
    out.push('\n');
    out.push_str("## 元信息（机器同步区）\n\n");
    out.push_str("| 字段 | 内容 |\n|---|---|\n");
    out.push_str(&format!("| 需求 | {req_title} |\n"));
    let repo_lines: Vec<String> = bases
        .iter()
        .map(|b| {
            format!(
                "`{}` ({} / 基线 `{}` / HEAD `{}`)",
                b.repo_name,
                b.branch.as_deref().unwrap_or("detached"),
                b.effective_base_ref.as_deref().unwrap_or("未配置"),
                b.head_oid.as_deref().map(|h| &h[..h.len().min(8)]).unwrap_or("-")
            )
        })
        .collect();
    out.push_str(&format!(
        "| 仓库与基线 | {} |\n",
        if repo_lines.is_empty() { "—".into() } else { repo_lines.join("；") }
    ));
    out.push_str(&format!(
        "| CR 进度 | 总计 {}（已通过 {} / 待审 {} / 修改中 {} / 已改待复核 {} / 已排除 {}）|\n",
        session.counts.total,
        session.counts.approved,
        session.counts.pending,
        session.counts.modifying,
        session.counts.modified_pending_review,
        session.counts.excluded
    ));
    out.push_str(&format!(
        "| 同步时间 | {} |\n\n",
        jiff::Timestamp::now()
    ));

    out.push_str("## 证据硬准入 Gate\n\n| 检查项 | 状态 | 说明 |\n|---|---|---|\n");
    for g in &session.gates {
        out.push_str(&format!(
            "| {} | {} | {} |\n",
            g.title.replace('|', "\\|"),
            if g.passed { "通过" } else { "阻塞" },
            g.detail.replace('|', "\\|")
        ));
    }

    out.push_str("\n## 机器状态汇总索引\n\n| 编号 | 车道 | 文件与行号（新/旧） | 机器状态 | 签名与摘要 |\n|---|---|---|---|---|\n");
    for item in &session.items {
        let new_span = match (item.new_start_line, item.new_end_line) {
            (Some(s), Some(e)) => format!("L{s}-L{e}"),
            _ => "无".into(),
        };
        let old_span = match (item.old_start_line, item.old_end_line) {
            (Some(s), Some(e)) => format!("L{s}-L{e}"),
            _ => "无".into(),
        };
        let state_text = match (&item.status, &item.invalidation_reason) {
            (CrStatus::ModifiedPendingReview, Some(reason)) => format!("已改待复核（{reason}）"),
            (st, _) => st.label_zh().to_owned(),
        };
        let reason_short = item.risk_reasons.first().cloned().unwrap_or_else(|| "常规".into());
        out.push_str(&format!(
            "| `{}` | {} | `{}` ({new_span} / {old_span}) | {} | `{}` — {} |\n",
            item.item_id,
            item.lane.label_zh(),
            item.rel_path.replace('|', "\\|"),
            state_text.replace('|', "\\|"),
            item.full_signature.replace('|', "\\|"),
            reason_short.replace('|', "\\|")
        ));
    }
    out.push_str(AUTO_STATE_END);
    out
}

/// Safely writes ONLY the `<!-- AUTO-STATE:BEGIN --> ... <!-- AUTO-STATE:END -->` region.
/// Preserves every single byte outside those two markers untouched and guards against concurrent edits.
pub fn write_auto_state_only(
    checklist_path: &Path,
    expected_file_hash: Option<&str>,
    new_auto_state_block: &str,
    auto_sync_enabled: bool,
    read_only: bool,
) -> IdeResult<String> {
    if read_only {
        return Err(IdeError::invalid("已归档需求（done/）为只读状态，禁止写入 CR-CHECKLIST.md"));
    }
    if !auto_sync_enabled {
        return Err(IdeError::invalid("未显式启用 CR-CHECKLIST.md 自动同步，保持只读"));
    }
    if !new_auto_state_block.starts_with(AUTO_STATE_BEGIN) || !new_auto_state_block.ends_with(AUTO_STATE_END) {
        return Err(IdeError::invalid("内部错误：机器块缺少合法 AUTO-STATE 边界标记"));
    }
    let Some(parent) = checklist_path.parent() else {
        return Err(IdeError::invalid("无效的清单文件路径"));
    };
    if !parent.exists() {
        std::fs::create_dir_all(parent).map_err(|e| IdeError::internal(format!("创建目录失败: {e}")))?;
    }

    // Exclusive lockfile prevents concurrent clobbering across CLI/UI/external tools.
    let lock_path = checklist_path.with_extension("md.noic-lock");
    let _lock = acquire_lockfile(&lock_path)?;

    let updated = if checklist_path.exists() {
        let current = std::fs::read_to_string(checklist_path)
            .map_err(|e| IdeError::internal(format!("读取 CR-CHECKLIST.md 失败: {e}")))?;
        let current_hash = blake3::hash(current.as_bytes()).to_hex().to_string();
        if let Some(expected) = expected_file_hash
            && current_hash != expected
        {
            return Err(IdeError::invalid(
                "并发写入保护拦截：CR-CHECKLIST.md 已被人工或外部进程修改，请先刷新再同步（未覆盖人工区）",
            ));
        }
        let Some(begin) = current.find(AUTO_STATE_BEGIN) else {
            return Err(IdeError::invalid(
                "现有 CR-CHECKLIST.md 缺少 <!-- AUTO-STATE:BEGIN --> 区块；为保护人工内容，拒绝自动改写",
            ));
        };
        let Some(rel_end) = current[begin..].find(AUTO_STATE_END) else {
            return Err(IdeError::invalid(
                "现有 CR-CHECKLIST.md 缺少闭合的 <!-- AUTO-STATE:END --> 标记；已中止写入",
            ));
        };
        let end = begin + rel_end + AUTO_STATE_END.len();
        // Also ensure there is strictly ONE AUTO-STATE block.
        if current[end..].contains(AUTO_STATE_BEGIN) {
            return Err(IdeError::invalid(
                "CR-CHECKLIST.md 存在多个 AUTO-STATE 区块；已中止写入以避免误改",
            ));
        }
        let mut next = String::with_capacity(current.len() + new_auto_state_block.len());
        next.push_str(&current[..begin]);
        next.push_str(new_auto_state_block);
        next.push_str(&current[end..]);
        next
    } else {
        format!(
            "# 交互式 CR 清单\n\n> 仅顶部 `AUTO-STATE` 区块由工具同步；其余人工签字与备注区由人工独占。\n\n{new_auto_state_block}\n\n---\n\n## 分轮 CR 清单（人工独占区）\n\n"
        )
    };

    let tmp_path = checklist_path.with_extension(format!("md.tmp-{}", std::process::id()));
    std::fs::write(&tmp_path, updated.as_bytes())
        .map_err(|e| IdeError::internal(format!("写入临时清单失败: {e}")))?;
    std::fs::rename(&tmp_path, checklist_path)
        .map_err(|e| IdeError::internal(format!("原子替换 CR-CHECKLIST.md 失败: {e}")))?;

    Ok(blake3::hash(updated.as_bytes()).to_hex().to_string())
}

struct LockGuard(std::path::PathBuf);
impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn acquire_lockfile(lock_path: &Path) -> IdeResult<LockGuard> {
    match OpenOptions::new().write(true).create_new(true).open(lock_path) {
        Ok(mut f) => {
            let _ = writeln!(f, "pid={}", std::process::id());
            Ok(LockGuard(lock_path.to_path_buf()))
        }
        Err(_) => Err(IdeError::invalid(format!(
            "并发锁冲突：{} 正被其他写入占用，已中止同步",
            lock_path.display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_human_zone_byte_for_byte_and_blocks_concurrent_edit() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("CR-CHECKLIST.md");
        let human_header = "# Demo CR\n\n<!-- header note -->\n";
        let human_footer = "\n---\n\n## 分轮 CR 清单\n- [x] **1.1 `已签字项`**\n  - **状态**：`已通过`\n  - **函数**：`demo.Foo.bar(Long)`\n  - **人工备注**：严禁机器改写此行！\n";
        let initial = format!("{human_header}{AUTO_STATE_BEGIN}\nOLD\n{AUTO_STATE_END}{human_footer}");
        std::fs::write(&file, &initial).unwrap();

        let parsed = read_checklist(&file);
        assert!(parsed.has_auto_state_block);
        assert_eq!(parsed.signed_by_signature.get("demo.Foo.bar(Long)"), Some(&CrStatus::Approved));
        let h0 = parsed.file_hash.as_deref().unwrap();

        // Disabled by default -> refused.
        assert!(write_auto_state_only(&file, Some(h0), &format!("{AUTO_STATE_BEGIN}\nNEW\n{AUTO_STATE_END}"), false, false).is_err());
        // Archived read-only -> refused even if enabled.
        assert!(write_auto_state_only(&file, Some(h0), &format!("{AUTO_STATE_BEGIN}\nNEW\n{AUTO_STATE_END}"), true, true).is_err());

        // Enabled & matching hash -> ONLY AUTO-STATE replaced.
        let new_block = format!("{AUTO_STATE_BEGIN}\nNEW-STATE\n{AUTO_STATE_END}");
        let h1 = write_auto_state_only(&file, Some(h0), &new_block, true, false).unwrap();
        let after = std::fs::read_to_string(&file).unwrap();
        assert_eq!(after, format!("{human_header}{new_block}{human_footer}"));

        // Concurrent human edit -> stale hash must abort write!
        std::fs::write(&file, format!("{after}\n人工追加备注\n")).unwrap();
        let err = write_auto_state_only(&file, Some(&h1), &new_block, true, false).unwrap_err();
        assert!(err.message.contains("并发写入保护"), "unexpected: {}", err.message);
    }
}
