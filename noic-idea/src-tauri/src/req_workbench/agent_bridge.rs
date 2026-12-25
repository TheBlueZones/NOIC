//! Pillar 4: Agent CLI bridge, change attribution tracking, and frontend reveal telemetry.
//!
//! Security & honesty boundaries:
//! - Agent writebacks can record notes, file snapshots, and transition an item to
//!   `ModifiedPendingReview` (`已改待复核`). Agents are STRICTLY FORBIDDEN from approving CR items,
//!   executing arbitrary commands, or silently overwriting conflicting external edits.
//! - Unknown local edits are labeled `本地变更 / 归属未知` — never guessed.
//! - Navigation explicitly separates `accepted` (CLI request routed) from `revealed` (frontend
//!   DiffEditor/Editor actually confirmed viewport positioning via `reveal_token`).

use super::cr::{PersistedCrStore, StoredFileAttribution};
use super::personal_diff::blake3_hex;
use super::types::*;
use ide_core::{IdeError, IdeResult};
use parking_lot::{Condvar, Mutex};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT_NAV_TOKEN: AtomicU64 = AtomicU64::new(100);

pub fn next_reveal_token() -> u64 {
    NEXT_NAV_TOKEN.fetch_add(1, Ordering::Relaxed)
}

/// Thread-safe tracker of live frontend viewport/diff reveal states across windows.
#[derive(Default)]
pub struct ViewTelemetry {
    inner: Mutex<ViewTelemetryInner>,
    changed: Condvar,
}

#[derive(Default)]
struct ViewTelemetryInner {
    by_window: HashMap<String, LiveViewState>,
    latest_window: Option<String>,
}

impl ViewTelemetry {
    pub fn record(&self, state: LiveViewState) {
        let mut guard = self.inner.lock();
        guard.latest_window = Some(state.window_label.clone());
        guard.by_window.insert(state.window_label.clone(), state);
        self.changed.notify_all();
    }

    pub fn latest(&self) -> Option<LiveViewState> {
        let guard = self.inner.lock();
        guard
            .latest_window
            .as_ref()
            .and_then(|w| guard.by_window.get(w))
            .cloned()
    }

    pub fn for_window(&self, label: &str) -> Option<LiveViewState> {
        self.inner.lock().by_window.get(label).cloned()
    }

    /// Waits off the main thread until the target window reports a `LiveViewState` matching `token`.
    pub fn wait_for_reveal(&self, label: &str, token: u64, timeout: Duration) -> Option<LiveViewState> {
        let deadline = Instant::now() + timeout;
        let mut guard = self.inner.lock();
        loop {
            if let Some(view) = guard.by_window.get(label)
                && view.reveal_token == Some(token)
            {
                return Some(view.clone());
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            self.changed.wait_for(&mut guard, deadline - now);
        }
    }
}

/// Resolves honest change attribution for `abs_path` using recorded Agent receipts + file content hash.
/// Never guesses an Agent when no matching receipt exists; flags conflicts when edited after an Agent receipt.
pub fn resolve_file_attribution(
    store: &PersistedCrStore,
    abs_path: &Path,
    current_hash: Option<&str>,
) -> ChangeAttribution {
    let canon = dunce::canonicalize(abs_path).unwrap_or_else(|_| abs_path.to_path_buf());
    let key = canon.to_string_lossy().into_owned();
    let Some(cur_h) = current_hash else {
        return ChangeAttribution {
            source: AttributionSource::LocalUnknown,
            label: "已删除 / 归属未知".into(),
            agent_id: None,
            task_id: None,
            recorded_at: None,
            current_hash: None,
            recorded_hash: store.file_attributions.get(&key).map(|a| a.file_hash.clone()),
        };
    };

    if let Some(rec) = store.file_attributions.get(&key) {
        if rec.file_hash == cur_h {
            return ChangeAttribution {
                source: AttributionSource::AgentWriteback,
                label: match rec.task_id.as_deref() {
                    Some(t) => format!("Agent 回执: {} (任务 {})", rec.agent_id, t),
                    None => format!("Agent 回执: {}", rec.agent_id),
                },
                agent_id: Some(rec.agent_id.clone()),
                task_id: rec.task_id.clone(),
                recorded_at: Some(rec.recorded_at.clone()),
                current_hash: Some(cur_h.to_owned()),
                recorded_hash: Some(rec.file_hash.clone()),
            };
        }
        return ChangeAttribution {
            source: AttributionSource::ConflictAfterAgent,
            label: format!("快照冲突：{} 回执后存在额外本地变更（不猜测归属）", rec.agent_id),
            agent_id: Some(rec.agent_id.clone()),
            task_id: rec.task_id.clone(),
            recorded_at: Some(rec.recorded_at.clone()),
            current_hash: Some(cur_h.to_owned()),
            recorded_hash: Some(rec.file_hash.clone()),
        };
    }

    ChangeAttribution {
        source: AttributionSource::LocalUnknown,
        label: "本地变更 / 归属未知".into(),
        agent_id: None,
        task_id: None,
        recorded_at: None,
        current_hash: Some(cur_h.to_owned()),
        recorded_hash: None,
    }
}

/// Applies an explicit Agent writeback receipt:
/// - Rejects any attempt to auto-approve or mutate archived (`done/`) requirements.
/// - Records SHA/BLAKE3 file snapshots for honest attribution tracking.
/// - Transitions the CR item to `ModifiedPendingReview` (`已改待复核`) and marks matching queue entry completed.
#[allow(clippy::too_many_arguments)]
pub fn apply_agent_writeback(
    store: &mut PersistedCrStore,
    session: &CrSessionState,
    item_id: &str,
    agent_id: &str,
    task_id: Option<&str>,
    note: &str,
    files: &[String],
    request_id: Option<&str>,
    requested_status: Option<&str>,
    read_only: bool,
) -> IdeResult<AgentWritebackRecord> {
    if read_only {
        return Err(IdeError::invalid("已归档需求（done/）为只读状态，禁止 Agent 回填"));
    }
    if let Some(st) = requested_status {
        let lower = st.trim().to_ascii_lowercase();
        if matches!(lower.as_str(), "approved" | "pass" | "passed" | "已通过" | "excluded" | "已排除") {
            return Err(IdeError::invalid(
                "权限拦截：严禁 Agent 自动签字通过或排除 CR 条目，仅允许回填说明并置为「已改待复核」",
            ));
        }
    }
    let agent = agent_id.trim();
    if agent.is_empty() {
        return Err(IdeError::invalid("Agent 回填必须提供明确的 --agent 标识"));
    }
    let Some(item) = session
        .items
        .iter()
        .find(|i| i.item_id == item_id || i.full_signature == item_id)
    else {
        return Err(IdeError::not_found(format!("未找到目标 CR 条目: {item_id}")));
    };

    let now = jiff::Timestamp::now().to_string();
    let mut normalized_files = Vec::new();
    let mut file_hashes = Vec::new();
    let repo_root = Path::new(&item.repo_root);
    let targets: Vec<String> = if files.is_empty() {
        vec![item.abs_path.clone()]
    } else {
        files.to_vec()
    };

    for f in targets {
        let pb = {
            let p = Path::new(f.trim());
            if p.is_absolute() { p.to_path_buf() } else { repo_root.join(p) }
        };
        let canon = dunce::canonicalize(&pb).unwrap_or(pb);
        if !canon.starts_with(repo_root) {
            return Err(IdeError::invalid(format!(
                "安全拦截：Agent 回填文件 {} 不在目标仓库 {} 内",
                canon.display(),
                repo_root.display()
            )));
        }
        let path_str = canon.to_string_lossy().into_owned();
        if let Ok(text) = std::fs::read_to_string(&canon) {
            let hash = blake3_hex(&text);
            store.file_attributions.insert(
                path_str.clone(),
                StoredFileAttribution {
                    agent_id: agent.to_owned(),
                    task_id: task_id.map(str::to_owned),
                    recorded_at: now.clone(),
                    file_hash: hash.clone(),
                },
            );
            file_hashes.push((path_str.clone(), hash));
        }
        normalized_files.push(path_str);
    }

    let record = AgentWritebackRecord {
        agent_id: agent.to_owned(),
        task_id: task_id.map(str::to_owned),
        request_id: request_id.map(str::to_owned),
        note: note.trim().to_owned(),
        files: normalized_files,
        file_hashes,
        timestamp: now.clone(),
    };

    let entry = store.items.entry(item.item_id.clone()).or_default();
    // Always move to ModifiedPendingReview — never Approved!
    entry.status = Some(CrStatus::ModifiedPendingReview);
    entry.sub_note = Some(format!("Agent({agent}) 已回填待复核"));
    entry.invalidation_reason = Some(format!("Agent `{agent}` 回填修改，待人工复核"));
    entry.agent_notes.push(record.clone());

    // Update matching modification queue request if any.
    for req in &mut store.modification_queue {
        let matched = request_id.is_some_and(|rid| req.request_id == rid)
            || (request_id.is_none() && req.item_id == item.item_id && req.status == "queued");
        if matched {
            req.status = "completed_pending_review".into();
            req.completed_at = Some(now.clone());
            req.handled_by_agent = Some(agent.to_owned());
            req.writeback_note = Some(note.trim().to_owned());
        }
    }

    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbids_agent_auto_approve_and_tracks_file_snapshot_attribution() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("Service.java");
        std::fs::write(&file, "class Service { int v = 1; }\n").unwrap();
        let canon_root = dunce::canonicalize(tmp.path()).unwrap();
        let canon_file = dunce::canonicalize(&file).unwrap();

        let mut store = PersistedCrStore::default();
        store.modification_queue.push(ModificationRequest {
            request_id: "mod-1".into(),
            item_id: "repo::sig".into(),
            repo_root: canon_root.to_string_lossy().into_owned(),
            rel_path: "Service.java".into(),
            full_signature: "demo.Service.run()".into(),
            instruction: "fix null".into(),
            status: "queued".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            completed_at: None,
            handled_by_agent: None,
            writeback_note: None,
        });
        let item = CrItem {
            item_id: "repo::sig".into(),
            order_index: 1,
            repo_name: "repo".into(),
            repo_root: canon_root.to_string_lossy().into_owned(),
            rel_path: "Service.java".into(),
            abs_path: canon_file.to_string_lossy().into_owned(),
            old_abs_path: None,
            file_status: DiffChangeStatus::Modified,
            base_ref: "base".into(),
            base_oid: "abc".into(),
            full_signature: "demo.Service.run()".into(),
            display_title: "Service.run()".into(),
            symbol_kind: "method".into(),
            target_side: "right".into(),
            new_start_line: Some(1),
            new_end_line: Some(1),
            old_start_line: Some(1),
            old_end_line: Some(1),
            hunk_count: 1,
            added_lines: 1,
            removed_lines: 0,
            lane: RiskLane::Yellow,
            risk_reasons: vec![],
            checkpoints: vec![],
            evidence_refs: vec![],
            status: CrStatus::Modifying,
            sub_note: None,
            exclude_reason: None,
            invalidation_reason: None,
            issues: vec![],
            agent_notes: vec![],
            call_rank: 40,
            calls_out: vec![],
            called_by: vec![],
            body_fingerprint: "fp".into(),
            dependency_fingerprint: "dp".into(),
            human_signed_in_checklist: false,
            can_approve: true,
            approve_block_reason: None,
        };
        let session = CrSessionState {
            req_key: "r".into(),
            sort_mode: "entry_call_order".into(),
            current_item_id: Some("repo::sig".into()),
            items: vec![item],
            gates: vec![],
            gate_all_passed: false,
            repo_evidences: vec![],
            modification_queue: vec![ModificationRequest {
                request_id: "mod-1".into(),
                item_id: "repo::sig".into(),
                repo_root: canon_root.to_string_lossy().into_owned(),
                rel_path: "Service.java".into(),
                full_signature: "demo.Service.run()".into(),
                instruction: "fix null".into(),
                status: "queued".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                completed_at: None,
                handled_by_agent: None,
                writeback_note: None,
            }],
            checklist: CrChecklistInfo {
                path: None,
                exists: false,
                auto_sync_enabled: false,
                read_only_reason: None,
                has_auto_state_block: false,
                last_sync_error: None,
                human_signed_count: 0,
                parsed_business_rules: vec![],
            },
            counts: CrStatusCounts::default(),
        };

        // Attempting auto-approve must fail!
        let err = apply_agent_writeback(
            &mut store,
            &session,
            "repo::sig",
            "agent-x",
            Some("task-1"),
            "done",
            &[],
            Some("mod-1"),
            Some("approved"),
            false,
        )
        .unwrap_err();
        assert!(err.message.contains("严禁 Agent 自动签字"));

        // Valid writeback moves item to ModifiedPendingReview and records file hash.
        apply_agent_writeback(
            &mut store,
            &session,
            "repo::sig",
            "agent-x",
            Some("task-1"),
            "已补空值校验",
            &[],
            Some("mod-1"),
            None,
            false,
        )
        .unwrap();
        assert_eq!(store.items.get("repo::sig").unwrap().status, Some(CrStatus::ModifiedPendingReview));
        assert_eq!(store.modification_queue[0].status, "completed_pending_review");

        // Matching hash -> AgentWriteback attribution.
        let h1 = blake3_hex(&std::fs::read_to_string(&canon_file).unwrap());
        let attr1 = resolve_file_attribution(&store, &canon_file, Some(&h1));
        assert_eq!(attr1.source, AttributionSource::AgentWriteback);

        // External edit after agent writeback -> ConflictAfterAgent (never falsely attributed!).
        std::fs::write(&canon_file, "class Service { int v = 2; }\n").unwrap();
        let h2 = blake3_hex(&std::fs::read_to_string(&canon_file).unwrap());
        let attr2 = resolve_file_attribution(&store, &canon_file, Some(&h2));
        assert_eq!(attr2.source, AttributionSource::ConflictAfterAgent);
    }
}
