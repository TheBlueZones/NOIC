//! Pillar 3: Function-by-function Interactive CR engine implementing the strict 5-state machine,
//! deterministic Red/Yellow/Green 3-lane risk classification, 4-item pre-entry Evidence Gate,
//! call-order sorting, local async modification queue, and code/base/dependency stale invalidation.

use super::checklist::{self, ParsedChecklistHumanState};
use super::java_ast::{self, ParsedJavaMethod};
use super::java_nav::WorkspaceJavaGraph;
use super::types::*;
use ide_core::{IdeError, IdeResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedCrItemState {
    pub status: Option<CrStatus>,
    pub sub_note: Option<String>,
    pub exclude_reason: Option<String>,
    pub invalidation_reason: Option<String>,
    pub issues: Vec<CrIssue>,
    pub agent_notes: Vec<AgentWritebackRecord>,
    pub last_body_fingerprint: String,
    pub last_base_oid: String,
    pub last_dependency_fingerprint: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedCrStore {
    pub sort_mode: String,
    pub current_item_id: Option<String>,
    pub checklist_auto_sync: bool,
    pub last_checklist_hash: Option<String>,
    pub items: BTreeMap<String, PersistedCrItemState>,
    pub modification_queue: Vec<ModificationRequest>,
    /// File path -> latest explicit attribution snapshot.
    pub file_attributions: BTreeMap<String, StoredFileAttribution>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFileAttribution {
    pub agent_id: String,
    pub task_id: Option<String>,
    pub recorded_at: String,
    pub file_hash: String,
}

/// Deterministic 3-lane classifier matching `interactive-cr` rules.
/// Only upgrades risk with explicit reasons; never silently downgrades.
pub fn classify_risk_lane(
    rel_path: &str,
    sym: &ChangedFunctionSummary,
    method: Option<&ParsedJavaMethod>,
    body_text: &str,
) -> (RiskLane, Vec<String>, Vec<String>) {
    let lower_path = rel_path.to_ascii_lowercase();
    let lower_body = body_text.to_ascii_lowercase();
    let mut red_reasons = Vec::new();
    let mut yellow_reasons = Vec::new();
    let mut checkpoints = Vec::new();

    // Red-lane hard rules
    if sym.kind == "mybatis-write" {
        red_reasons.push("MyBatis 写 SQL（insert/update/delete）".into());
        checkpoints.push("核对 WHERE 条件、防全表误更新与批量 SQL 性能".into());
    }
    if method.is_some_and(|m| m.annotations.iter().any(|a| a.name == "Transactional"))
        || body_text.contains("@Transactional")
    {
        red_reasons.push("命中事务注解 @Transactional".into());
        checkpoints.push("核对事务传播、回滚异常类型与长事务锁范围".into());
    }
    if lower_body.contains("synchronized")
        || lower_body.contains("reentrantlock")
        || lower_body.contains("trylock(")
        || lower_body.contains("volatile ")
        || lower_body.contains("atomic")
        || lower_body.contains("concurrenthashmap")
    {
        red_reasons.push("命中并发锁或共享并发状态".into());
        checkpoints.push("核对锁粒度、释放路径与并发可见性".into());
    }
    if lower_body.contains("permission")
        || lower_body.contains("authorize")
        || lower_body.contains("tenant")
        || lower_body.contains("checkauth")
        || lower_path.contains("auth")
        || lower_path.contains("security")
    {
        red_reasons.push("命中权限 / 租户 / 安全校验逻辑".into());
        checkpoints.push("核对越权边界与空租户/默认放行风险".into());
    }
    if lower_body.contains("@dubboreference")
        || lower_body.contains("@feignclient")
        || lower_body.contains("resttemplate")
        || lower_body.contains("webclient")
        || lower_body.contains("retry")
        || lower_body.contains("rocketmq")
        || lower_body.contains("kafka")
        || lower_body.contains("sendmessage")
        || lower_body.contains("mqproducer")
    {
        red_reasons.push("命中外部 RPC / HTTP / MQ 调用或重试".into());
        checkpoints.push("核对超时、幂等键、重试放大与降级策略".into());
    }
    if has_exception_swallowing(body_text) {
        red_reasons.push("命中 catch 异常吞没或失败隔离分支".into());
        checkpoints.push("核对异常日志、告警透传及是否掩盖上游失败".into());
    }
    if lower_path.contains("/common/")
        || lower_path.contains("-common/")
        || lower_path.contains("/core/")
        || lower_path.contains("-core/")
    {
        red_reasons.push("公共包或核心共享模块改动".into());
        checkpoints.push("核对所有调用方兼容性与向后契约".into());
    }
    if lower_body.contains("insert(")
        || lower_body.contains("update(")
        || lower_body.contains("delete(")
        || lower_body.contains("batchinsert")
        || lower_body.contains("batchupdate")
        || lower_body.contains("saveall(")
    {
        red_reasons.push("命中数据库写操作调用".into());
        checkpoints.push("核对写入幂等性、空列表保护与数据一致性".into());
    }

    if !red_reasons.is_empty() {
        return (RiskLane::Red, red_reasons, checkpoints);
    }

    // Yellow-lane hard rules
    if lower_path.ends_with("pom.xml") || lower_path.ends_with("build.gradle") || lower_path.ends_with("build.gradle.kts") {
        yellow_reasons.push("构建或依赖配置变更".into());
        checkpoints.push("核对依赖版本冲突与传递依赖范围".into());
    }
    if body_text.contains("@Value") || body_text.contains("@ConfigurationProperties") || lower_path.ends_with(".yml") || lower_path.ends_with(".properties") {
        yellow_reasons.push("配置读取或外部配置项变更".into());
        checkpoints.push("核对默认值、多环境缺失配置回退行为".into());
    }
    if sym.kind == "mybatis-select" {
        yellow_reasons.push("MyBatis 只读查询 XML".into());
        checkpoints.push("核对索引命中、空集合 IN 保护与分页上限".into());
    }
    if lower_body.contains("null") || lower_body.contains("optional") || lower_body.contains("stream()") {
        yellow_reasons.push("含空值分支或集合转换逻辑".into());
        checkpoints.push("核对空指针边界与空集合默认返回值".into());
    }
    if lower_path.contains("service") || lower_path.contains("manager") || lower_path.contains("controller") {
        if !is_trivial_pojo_or_passthrough(method, body_text) {
            yellow_reasons.push("常规业务编排 / 参数校验逻辑".into());
            checkpoints.push("核对参数校验、错误码语义与边界输入".into());
        }
    }

    if !yellow_reasons.is_empty() {
        return (RiskLane::Yellow, yellow_reasons, checkpoints);
    }

    // Green-lane (pure DTO/POJO/constants/thin wrapper/imports/comments)
    let mut green_reasons = Vec::new();
    if sym.kind == "non-function" {
        green_reasons.push("声明/常量/导入或非核心文本变更".into());
    } else {
        green_reasons.push("纯 POJO / 薄入口透传 / 低风险工具逻辑".into());
    }
    checkpoints.push("核对命名语义与 Gate 绿灯即可快速确认".into());
    (RiskLane::Green, green_reasons, checkpoints)
}

fn has_exception_swallowing(body: &str) -> bool {
    let bytes = body.as_bytes();
    let mut idx = 0;
    while let Some(pos) = body[idx..].find("catch") {
        let abs = idx + pos;
        idx = abs + 5;
        let rest = &body[idx..];
        let Some(open) = rest.find('{') else { continue };
        let Some(close) = rest[open + 1..].find('}') else { continue };
        let inner = rest[open + 1..open + 1 + close].trim();
        let without_comments: String = inner
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("//") && !l.starts_with("/*") && !l.starts_with('*'))
            .collect();
        if without_comments.is_empty()
            || (!without_comments.contains("throw")
                && (without_comments.contains("return null")
                    || without_comments.contains("return false")
                    || without_comments.contains("return Collections.empty")
                    || without_comments.contains("ignore")))
        {
            return true;
        }
        let _ = bytes;
    }
    false
}

fn is_trivial_pojo_or_passthrough(method: Option<&ParsedJavaMethod>, body: &str) -> bool {
    let Some(m) = method else { return false };
    let lines = m.end_line.saturating_sub(m.start_line) + 1;
    if lines <= 4
        && (m.method_name.starts_with("get")
            || m.method_name.starts_with("set")
            || m.method_name.starts_with("is")
            || m.method_name == "toString"
            || m.method_name == "equals"
            || m.method_name == "hashCode")
    {
        return true;
    }
    lines <= 3 && !body.contains("if") && !body.contains("for") && !body.contains("while") && !body.contains("try")
}

/// Builds the full-coverage CR session state from personal diffs, workspace Java graph,
/// existing `airecord/CR-CHECKLIST.md`, runtime evidence, and persisted workbench state.
pub fn build_cr_session(
    req_key: &str,
    detail: Option<&RequirementDetail>,
    diffs: &[RepoPersonalDiff],
    graph: &WorkspaceJavaGraph,
    evidence: Option<&RuntimeEvidenceOverview>,
    store: &mut PersistedCrStore,
) -> CrSessionState {
    let sort_mode = if store.sort_mode.is_empty() {
        "entry_call_order".to_owned()
    } else {
        store.sort_mode.clone()
    };

    let checklist_path = detail.and_then(|d| d.checklist_path.as_deref()).map(Path::new);
    let parsed_checklist: ParsedChecklistHumanState = checklist_path
        .map(checklist::read_checklist)
        .unwrap_or_default();
    if parsed_checklist.file_hash.is_some() {
        store.last_checklist_hash = parsed_checklist.file_hash.clone();
    }

    let repo_ev_by_root: HashMap<String, &RepoEvidenceStatus> = evidence
        .map(|ev| {
            ev.repo_statuses
                .iter()
                .map(|r| {
                    let canon = dunce::canonicalize(Path::new(&r.repo_root))
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| r.repo_root.clone());
                    (canon, r)
                })
                .collect()
        })
        .unwrap_or_default();
    let base_status_by_root: HashMap<String, (BaseHealthStatus, String)> = diffs
        .iter()
        .map(|d| {
            let canon = dunce::canonicalize(Path::new(&d.base_info.repo_root))
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| d.base_info.repo_root.clone());
            (canon, (d.base_info.status, d.base_info.status_message.clone()))
        })
        .collect();

    // Step 1: Collect raw candidate items and their own body fingerprints.
    struct RawItem {
        item: CrItem,
        own_fp: String,
    }
    let mut raw_items: Vec<RawItem> = Vec::new();
    let mut fp_by_signature: HashMap<String, String> = HashMap::new();

    for repo_diff in diffs {
        let base_ref = repo_diff
            .base_info
            .effective_base_ref
            .clone()
            .unwrap_or_else(|| "未配置".into());
        let base_oid = repo_diff.base_info.effective_base_oid.clone().unwrap_or_default();
        let canon_repo_root = dunce::canonicalize(Path::new(&repo_diff.base_info.repo_root))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| repo_diff.base_info.repo_root.clone());
        let repo_ev = repo_ev_by_root.get(&canon_repo_root).copied();

        for file in &repo_diff.files {
            let new_text = if file.status == DiffChangeStatus::Deleted {
                String::new()
            } else {
                std::fs::read_to_string(&file.abs_path).unwrap_or_default()
            };
            let parsed_java = if file.rel_path.ends_with(".java") && file.status != DiffChangeStatus::Deleted {
                Some(java_ast::parse_java_source(&new_text))
            } else {
                None
            };
            let methods_by_sig: HashMap<String, &ParsedJavaMethod> = parsed_java
                .as_ref()
                .map(|pf| {
                    pf.types
                        .iter()
                        .flat_map(|t| t.methods.iter())
                        .map(|m| (m.full_signature.clone(), m))
                        .collect()
                })
                .unwrap_or_default();

            for sym in &file.functions {
                let method = methods_by_sig.get(&sym.full_signature).copied();
                let snippet = method
                    .map(|m| m.body_text.as_str())
                    .unwrap_or_else(|| slice_lines(&new_text, sym.new_start_line, sym.new_end_line));
                let body_fp = blake3::hash(
                    format!(
                        "{}|{}|{}|{}|{}",
                        file.status as u8,
                        sym.hunk_count,
                        sym.added_lines,
                        sym.removed_lines,
                        snippet
                    )
                    .as_bytes(),
                )
                .to_hex()
                .to_string();

                let (lane, risk_reasons, mut checkpoints) =
                    classify_risk_lane(&file.rel_path, sym, method, snippet);
                for rule in &parsed_checklist.business_rules {
                    if checkpoints.len() < 4 {
                        checkpoints.push(format!("口径对照: {rule}"));
                    }
                }

                // Attach ONLY evidence attributed to THIS item's repository (never copy another repo's run).
                let mut evidence_refs = Vec::new();
                if let Some(rev) = repo_ev {
                    evidence_refs.push(format!("[{}] {}", rev.status_label, rev.reason));
                    for run_id in rev.matched_run_ids.iter().take(2) {
                        evidence_refs.push(format!("关联记录: {run_id}"));
                    }
                    for opt in rev.optional_notes.iter().take(1) {
                        evidence_refs.push(opt.clone());
                    }
                }

                let (calls_out, called_by, call_rank) = graph.call_relations_for(&sym.full_signature);
                fp_by_signature.insert(sym.full_signature.clone(), body_fp.clone());

                let stable_key = format!("{}::{}", repo_diff.base_info.repo_name, sym.symbol_id);
                raw_items.push(RawItem {
                    own_fp: body_fp.clone(),
                    item: CrItem {
                        item_id: stable_key,
                        order_index: 0,
                        repo_name: repo_diff.base_info.repo_name.clone(),
                        repo_root: repo_diff.base_info.repo_root.clone(),
                        rel_path: file.rel_path.clone(),
                        abs_path: file.abs_path.clone(),
                        old_abs_path: file.old_abs_path.clone(),
                        file_status: file.status,
                        base_ref: base_ref.clone(),
                        base_oid: base_oid.clone(),
                        full_signature: sym.full_signature.clone(),
                        display_title: sym.display_name.clone(),
                        symbol_kind: sym.kind.clone(),
                        target_side: sym.side.clone(),
                        new_start_line: sym.new_start_line,
                        new_end_line: sym.new_end_line,
                        old_start_line: sym.old_start_line,
                        old_end_line: sym.old_end_line,
                        hunk_count: sym.hunk_count,
                        added_lines: sym.added_lines,
                        removed_lines: sym.removed_lines,
                        lane,
                        risk_reasons,
                        checkpoints,
                        evidence_refs,
                        status: CrStatus::Pending,
                        sub_note: Some("未预审".into()),
                        exclude_reason: None,
                        invalidation_reason: None,
                        issues: Vec::new(),
                        agent_notes: Vec::new(),
                        call_rank,
                        calls_out,
                        called_by,
                        body_fingerprint: body_fp,
                        dependency_fingerprint: String::new(),
                        human_signed_in_checklist: false,
                        can_approve: false,
                        approve_block_reason: None,
                    },
                });
            }
        }
    }

    // Step 2: Compute dependency fingerprint (transitively hashing direct callees & mappers)
    // and reconcile persisted state + human checklist sign-offs + stale invalidation!
    let mut items: Vec<CrItem> = Vec::with_capacity(raw_items.len());
    for mut raw in raw_items {
        let mut dep_hasher = blake3::Hasher::new();
        let mut sorted_deps = raw.item.calls_out.clone();
        sorted_deps.sort();
        for dep in &sorted_deps {
            dep_hasher.update(dep.as_bytes());
            if let Some(dep_fp) = fp_by_signature.get(dep) {
                dep_hasher.update(dep_fp.as_bytes());
            } else if let Some(graph_fp) = graph.symbol_fingerprint(dep) {
                dep_hasher.update(graph_fp.as_bytes());
            }
        }
        let dep_fp = dep_hasher.finalize().to_hex().to_string();
        raw.item.dependency_fingerprint = dep_fp.clone();

        // Check human sign-off in existing CR-CHECKLIST.md first.
        let human_status = parsed_checklist
            .signed_by_signature
            .get(&raw.item.full_signature)
            .copied();

        if let Some(saved) = store.items.get(&raw.item.item_id).cloned() {
            raw.item.issues = saved.issues;
            raw.item.agent_notes = saved.agent_notes;
            raw.item.exclude_reason = saved.exclude_reason;
            raw.item.sub_note = saved.sub_note;
            let mut status = saved.status.unwrap_or(CrStatus::Pending);
            let mut inv_reason = saved.invalidation_reason;

            // If checklist has a newer human sign-off and item was Pending, honor human sign-off.
            if let Some(hs) = human_status {
                raw.item.human_signed_in_checklist = true;
                if status == CrStatus::Pending {
                    status = hs;
                    if hs == CrStatus::Excluded && raw.item.exclude_reason.is_none() {
                        raw.item.exclude_reason = parsed_checklist
                            .exclude_reasons
                            .get(&raw.item.full_signature)
                            .cloned()
                            .or_else(|| Some("来自 CR-CHECKLIST.md 人工排除".into()));
                    }
                }
            }

            // Stale invalidation rule: if code, base, or dependency changed after approval -> downgrade!
            let code_changed = !saved.last_body_fingerprint.is_empty() && saved.last_body_fingerprint != raw.own_fp;
            let base_changed = !saved.last_base_oid.is_empty() && saved.last_base_oid != raw.item.base_oid;
            let dep_changed =
                !saved.last_dependency_fingerprint.is_empty() && saved.last_dependency_fingerprint != dep_fp;

            if status == CrStatus::Approved && (code_changed || base_changed || dep_changed) {
                let mut reasons = Vec::new();
                if code_changed {
                    reasons.push("函数代码变更");
                }
                if base_changed {
                    reasons.push("个人对比基线变更");
                }
                if dep_changed {
                    reasons.push("被调方法/SQL依赖变更");
                }
                status = CrStatus::ModifiedPendingReview;
                inv_reason = Some(format!("原已通过结论已失效（{}），请重新复核", reasons.join(" + ")));
                raw.item.sub_note = Some("失效待复核".into());
            } else if status == CrStatus::Pending && (code_changed || base_changed || dep_changed) {
                inv_reason = Some("代码或基线已更新，请按最新差异审查".into());
            }

            raw.item.status = status;
            raw.item.invalidation_reason = inv_reason;
        } else if let Some(hs) = human_status {
            raw.item.human_signed_in_checklist = true;
            raw.item.status = hs;
            if hs == CrStatus::Excluded {
                raw.item.exclude_reason = parsed_checklist
                    .exclude_reasons
                    .get(&raw.item.full_signature)
                    .cloned()
                    .or_else(|| Some("来自 CR-CHECKLIST.md 人工排除".into()));
            }
        }

        // Persist refreshed fingerprints (keeping status/invalidation intact).
        store.items.insert(
            raw.item.item_id.clone(),
            PersistedCrItemState {
                status: Some(raw.item.status),
                sub_note: raw.item.sub_note.clone(),
                exclude_reason: raw.item.exclude_reason.clone(),
                invalidation_reason: raw.item.invalidation_reason.clone(),
                issues: raw.item.issues.clone(),
                agent_notes: raw.item.agent_notes.clone(),
                last_body_fingerprint: raw.own_fp,
                last_base_oid: raw.item.base_oid.clone(),
                last_dependency_fingerprint: dep_fp,
            },
        );
        items.push(raw.item);
    }

    // Step 2b: Compute per-item approval eligibility (per-repo current-snapshot evidence & base health).
    // Independent items covered by valid repo snapshot evidence CAN be signed even while other repos
    // remain unverified; items depending directly on another repo's unverified changed symbol stay gated.
    let read_only = detail.is_some_and(|d| d.summary.read_only);
    let sig_to_repo: HashMap<String, (String, String)> = items
        .iter()
        .map(|i| {
            let canon = dunce::canonicalize(Path::new(&i.repo_root))
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| i.repo_root.clone());
            (i.full_signature.clone(), (i.repo_name.clone(), canon))
        })
        .collect();

    for item in &mut items {
        let canon_root = dunce::canonicalize(Path::new(&item.repo_root))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| item.repo_root.clone());
        let (can_approve, block_reason) = if read_only {
            (false, Some("已归档需求（done/）为只读状态，不可新签通过".into()))
        } else if let Some((b_status, b_msg)) = base_status_by_root.get(&canon_root)
            && *b_status != BaseHealthStatus::Valid
        {
            (false, Some(format!("仓库 {} 个人基准未就绪：{b_msg}", item.repo_name)))
        } else if let Some(rev) = repo_ev_by_root.get(&canon_root) {
            if !rev.can_approve_new {
                (false, Some(rev.reason.clone()))
            } else {
                // Check whether this item directly calls a changed item in another unverified repo.
                let unverified_deps: Vec<String> = item
                    .calls_out
                    .iter()
                    .filter_map(|dep_sig| {
                        let (dep_repo_name, dep_canon) = sig_to_repo.get(dep_sig)?;
                        if dep_canon == &canon_root {
                            return None;
                        }
                        let dep_ok = repo_ev_by_root
                            .get(dep_canon)
                            .is_some_and(|dep_ev| dep_ev.can_approve_new);
                        (!dep_ok).then(|| format!("{dep_repo_name}:{dep_sig}"))
                    })
                    .collect();
                if unverified_deps.is_empty() {
                    (true, None)
                } else {
                    (
                        false,
                        Some(format!(
                            "依赖尚未完成当前快照验证的下游仓变更（{}），请先补齐下游仓证据",
                            unverified_deps.join("、")
                        )),
                    )
                }
            }
        } else {
            (
                false,
                Some(format!(
                    "仓库 {} 缺少当前审查快照的编译/聚焦测试证据，待补验证后才可新签通过",
                    item.repo_name
                )),
            )
        };
        item.can_approve = can_approve;
        item.approve_block_reason = block_reason;
    }

    // Step 3: Sort items by entry-point & call hierarchy (or repo/file).
    if sort_mode == "repo_file" {
        items.sort_by(|a, b| {
            a.repo_name
                .cmp(&b.repo_name)
                .then_with(|| a.rel_path.cmp(&b.rel_path))
                .then_with(|| a.new_start_line.unwrap_or(0).cmp(&b.new_start_line.unwrap_or(0)))
        });
    } else {
        items.sort_by(|a, b| {
            a.call_rank
                .cmp(&b.call_rank)
                .then_with(|| a.lane.cmp(&b.lane))
                .then_with(|| a.repo_name.cmp(&b.repo_name))
                .then_with(|| a.rel_path.cmp(&b.rel_path))
                .then_with(|| a.new_start_line.unwrap_or(0).cmp(&b.new_start_line.unwrap_or(0)))
        });
    }
    for (idx, item) in items.iter_mut().enumerate() {
        item.order_index = (idx + 1) as u32;
    }

    // Step 4: Status counts & current item selection (restore remembered position if still valid).
    let mut counts = CrStatusCounts::default();
    for item in &items {
        counts.total += 1;
        match item.status {
            CrStatus::Pending => counts.pending += 1,
            CrStatus::Modifying => counts.modifying += 1,
            CrStatus::ModifiedPendingReview => counts.modified_pending_review += 1,
            CrStatus::Approved => counts.approved += 1,
            CrStatus::Excluded => counts.excluded += 1,
        }
        match item.lane {
            RiskLane::Red => counts.red += 1,
            RiskLane::Yellow => counts.yellow += 1,
            RiskLane::Green => counts.green += 1,
        }
    }

    let current_item_id = store
        .current_item_id
        .as_ref()
        .filter(|id| items.iter().any(|i| &i.item_id == *id))
        .cloned()
        .or_else(|| {
            items
                .iter()
                .find(|i| matches!(i.status, CrStatus::ModifiedPendingReview | CrStatus::Pending))
                .or_else(|| items.first())
                .map(|i| i.item_id.clone())
        });
    store.current_item_id = current_item_id.clone();

    // Step 5: 4-item Pre-entry Evidence Gate (`interactive-cr`).
    let gates = evaluate_evidence_gates(detail, diffs, &items, evidence);
    let gate_all_passed = gates.iter().all(|g| g.passed);
    let repo_evidences = evidence.map(|e| e.repo_statuses.clone()).unwrap_or_default();

    let read_only_reason = if detail.is_some_and(|d| d.summary.read_only) {
        Some("已归档需求（done/）为只读，禁止机器写入 CR-CHECKLIST.md".into())
    } else if !store.checklist_auto_sync {
        Some("默认只读；须由用户显式开启「同步 AUTO-STATE」后才写入唯一机器状态区".into())
    } else {
        None
    };

    CrSessionState {
        req_key: req_key.to_owned(),
        sort_mode,
        current_item_id,
        items,
        gates,
        gate_all_passed,
        repo_evidences,
        modification_queue: store.modification_queue.clone(),
        checklist: CrChecklistInfo {
            path: detail.and_then(|d| d.checklist_path.clone()),
            exists: detail.is_some_and(|d| d.checklist_exists),
            auto_sync_enabled: store.checklist_auto_sync && !detail.is_some_and(|d| d.summary.read_only),
            read_only_reason,
            has_auto_state_block: parsed_checklist.has_auto_state_block,
            last_sync_error: None,
            human_signed_count: parsed_checklist.human_signed_count,
            parsed_business_rules: parsed_checklist.business_rules,
        },
        counts,
    }
}

fn format_gate1_detail(item_count: usize, red_count: usize, total_changed_lines: u32) -> String {
    if item_count == 0 {
        return "当前无有效个人差异项（请确认各仓个人基准已配置）".into();
    }
    let over_lines = total_changed_lines > 300;
    let over_items = item_count > 8;
    if over_lines && over_items {
        format!(
            "共 {item_count} 项（红道 {red_count} 项），净变更 {total_changed_lines} 行（同时超过 8 个条目/函数与 300 行经验值，建议按入口分轮拆批）"
        )
    } else if over_lines {
        format!(
            "共 {item_count} 项（红道 {red_count} 项），净变更 {total_changed_lines} 行（超过 300 行经验值，建议按入口分轮拆批）"
        )
    } else if over_items {
        format!(
            "共 {item_count} 项（红道 {red_count} 项），净变更 {total_changed_lines} 行（超过 8 个条目/函数经验值，建议按入口分轮拆批）"
        )
    } else {
        format!("共 {item_count} 项（红道 {red_count} 项），净变更 {total_changed_lines} 行")
    }
}

fn evaluate_evidence_gates(
    detail: Option<&RequirementDetail>,
    diffs: &[RepoPersonalDiff],
    items: &[CrItem],
    evidence: Option<&RuntimeEvidenceOverview>,
) -> Vec<CrGateItem> {
    let total_changed_lines: u32 = diffs.iter().map(|d| d.total_added + d.total_removed).sum();
    let red_count = items.iter().filter(|i| i.lane == RiskLane::Red).count();
    let gate1 = CrGateItem {
        id: "batch-scope".into(),
        title: "1. 拆批与复杂度范围".into(),
        passed: !items.is_empty(),
        detail: format_gate1_detail(items.len(), red_count, total_changed_lines),
    };

    let bad_bases: Vec<String> = diffs
        .iter()
        .filter(|d| !matches!(d.base_info.status, BaseHealthStatus::Valid))
        .map(|d| format!("{}({:?})", d.base_info.repo_name, d.base_info.status))
        .collect();
    let worktree_blockers = detail.map(|d| d.blocking_errors.len()).unwrap_or(0);
    let gate2_ok = bad_bases.is_empty() && worktree_blockers == 0;
    let gate2 = CrGateItem {
        id: "workspace-clean".into(),
        title: "2. 个人基线与工作区洁净度".into(),
        passed: gate2_ok,
        detail: if gate2_ok {
            "所有仓库工作树校验通过、个人基准有效且无冲突标记".into()
        } else {
            format!(
                "存在待处理基线/工作树异常：工作树阻塞 {} 项；基线异常: {}",
                worktree_blockers,
                if bad_bases.is_empty() { "无".into() } else { bad_bases.join("、") }
            )
        },
    };

    // Gate 3: Per-repo current-reviewed-snapshot verification. One PASSED run NEVER vouches for
    // other changed repos or unverified post-HEAD local logic edits; optional logs/alerts never block.
    let mut changed_repos: Vec<(String, String)> = Vec::new();
    for item in items {
        let canon = dunce::canonicalize(Path::new(&item.repo_root))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| item.repo_root.clone());
        if !changed_repos.iter().any(|(_, r)| r == &canon) {
            changed_repos.push((item.repo_name.clone(), canon));
        }
    }
    let repo_ev_map: HashMap<String, &RepoEvidenceStatus> = evidence
        .map(|ev| {
            ev.repo_statuses
                .iter()
                .map(|r| {
                    let canon = dunce::canonicalize(Path::new(&r.repo_root))
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| r.repo_root.clone());
                    (canon, r)
                })
                .collect()
        })
        .unwrap_or_default();

    let mut verified_names = Vec::new();
    let mut pending_descs = Vec::new();
    for (name, canon) in &changed_repos {
        match repo_ev_map.get(canon) {
            Some(st) if st.verdict == RepoEvidenceVerdict::Verified => verified_names.push(name.clone()),
            Some(st) => pending_descs.push(format!("{}[{}]", name, st.status_label)),
            None => pending_descs.push(format!("{name}[缺失证据]")),
        }
    }
    let gate3_ok = !changed_repos.is_empty() && pending_descs.is_empty();
    let gate3_detail = if changed_repos.is_empty() {
        "当前无待审变更仓".into()
    } else if gate3_ok {
        format!(
            "全部 {}/{} 个变更仓已通过当前快照编译与聚焦测试核验（{}）；可选运行日志/告警缺失不阻塞",
            verified_names.len(),
            changed_repos.len(),
            verified_names.join("、")
        )
    } else {
        let covered = if verified_names.is_empty() {
            "无".to_owned()
        } else {
            format!("{}（受覆盖独立项可签字）", verified_names.join("、"))
        };
        format!(
            "已核验 {}/{} 个变更仓（已覆盖：{}；待补：{}）",
            verified_names.len(),
            changed_repos.len(),
            covered,
            pending_descs.join("、")
        )
    };
    let gate3 = CrGateItem {
        id: "runtime-evidence".into(),
        title: "3. 按仓当前快照编译/聚焦测试证据".into(),
        passed: gate3_ok,
        detail: gate3_detail,
    };

    let unresolved_issues: usize = items
        .iter()
        .flat_map(|i| i.issues.iter())
        .filter(|iss| !iss.resolved)
        .count();
    let gate4_ok = unresolved_issues == 0;
    let gate4 = CrGateItem {
        id: "open-issues".into(),
        title: "4. 遗留问题与待拍板清零".into(),
        passed: gate4_ok,
        detail: if gate4_ok {
            "无未关闭 CR 问题或阻断口径分叉".into()
        } else {
            format!("仍有 {} 条已保留问题未关闭", unresolved_issues)
        },
    };

    vec![gate1, gate2, gate3, gate4]
}

fn slice_lines(text: &str, start: Option<u32>, end: Option<u32>) -> &str {
    let Some(s) = start else { return "" };
    let e = end.unwrap_or(s).max(s);
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() || s == 0 {
        return "";
    }
    let lo = (s as usize).saturating_sub(1).min(lines.len().saturating_sub(1));
    let hi = (e as usize).min(lines.len());
    let start_ptr = lines[lo].as_ptr() as usize - text.as_ptr() as usize;
    let end_line = lines[hi.saturating_sub(1)];
    let end_ptr = (end_line.as_ptr() as usize - text.as_ptr() as usize) + end_line.len();
    text.get(start_ptr..end_ptr).unwrap_or("")
}

/// Applies an explicit user CR action (`approve`, `exclude`, `request_modify`, `add_issue`, `reopen`).
/// NEVER invoked from Agent CLI for approval.
pub fn apply_user_cr_action(
    store: &mut PersistedCrStore,
    session: &CrSessionState,
    item_id: &str,
    action: &str,
    reason_or_note: Option<&str>,
    read_only: bool,
) -> IdeResult<Option<String>> {
    if read_only {
        return Err(IdeError::invalid("已归档需求（done/）为只读状态，不能修改 CR 结论"));
    }
    let Some(item) = session.items.iter().find(|i| i.item_id == item_id) else {
        return Err(IdeError::not_found(format!("未找到 CR 项: {item_id}")));
    };
    let entry = store.items.entry(item_id.to_owned()).or_insert_with(|| PersistedCrItemState {
        last_body_fingerprint: item.body_fingerprint.clone(),
        last_base_oid: item.base_oid.clone(),
        last_dependency_fingerprint: item.dependency_fingerprint.clone(),
        ..Default::default()
    });

    let mut next_item_id: Option<String> = None;
    match action {
        "approve" => {
            if !item.can_approve {
                return Err(IdeError::invalid(
                    item.approve_block_reason
                        .clone()
                        .unwrap_or_else(|| "当前条目所属仓库缺少覆盖当前审查快照的编译/聚焦测试证据，拒绝签字通过".into()),
                ));
            }
            entry.status = Some(CrStatus::Approved);
            entry.sub_note = Some("用户已确认通过".into());
            entry.invalidation_reason = None;
            entry.last_body_fingerprint = item.body_fingerprint.clone();
            entry.last_base_oid = item.base_oid.clone();
            entry.last_dependency_fingerprint = item.dependency_fingerprint.clone();
            next_item_id = find_next_reviewable_item(session, item_id);
        }
        "exclude" => {
            let reason = reason_or_note.map(str::trim).unwrap_or("");
            if reason.is_empty() {
                return Err(IdeError::invalid("将条目设为「已排除」时必须填写明确原因"));
            }
            if entry.status == Some(CrStatus::Modifying) {
                return Err(IdeError::invalid("「修改中」的条目严禁标记为「已排除」"));
            }
            entry.status = Some(CrStatus::Excluded);
            entry.exclude_reason = Some(reason.to_owned());
            entry.sub_note = Some("已排除".into());
            entry.invalidation_reason = None;
            next_item_id = find_next_reviewable_item(session, item_id);
        }
        "request_modify" => {
            let instruction = reason_or_note.map(str::trim).unwrap_or("");
            if instruction.is_empty() {
                return Err(IdeError::invalid("请填写具体的修改说明后再提交到异步修改队列"));
            }
            entry.status = Some(CrStatus::Modifying);
            entry.sub_note = Some("已入异步修改队列".into());
            let req_id = format!("mod-{}", store.modification_queue.len() + 1);
            store.modification_queue.push(ModificationRequest {
                request_id: req_id,
                item_id: item.item_id.clone(),
                repo_root: item.repo_root.clone(),
                rel_path: item.rel_path.clone(),
                full_signature: item.full_signature.clone(),
                instruction: instruction.to_owned(),
                status: "queued".into(),
                created_at: jiff::Timestamp::now().to_string(),
                completed_at: None,
                handled_by_agent: None,
                writeback_note: None,
            });
            // Non-blocking: immediately advance to next pending item.
            next_item_id = find_next_reviewable_item(session, item_id);
        }
        "add_issue" => {
            let msg = reason_or_note.map(str::trim).unwrap_or("");
            if msg.is_empty() {
                return Err(IdeError::invalid("问题说明不能为空"));
            }
            let id = format!("iss-{}", entry.issues.len() + 1);
            entry.issues.push(CrIssue {
                id,
                message: msg.to_owned(),
                severity: if item.lane == RiskLane::Red { "high".into() } else { "medium".into() },
                created_at: jiff::Timestamp::now().to_string(),
                resolved: false,
            });
        }
        "resolve_issues" => {
            for iss in &mut entry.issues {
                iss.resolved = true;
            }
        }
        "reopen" => {
            entry.status = Some(CrStatus::Pending);
            entry.sub_note = Some("重新待审".into());
        }
        other => {
            return Err(IdeError::invalid(format!("不支持的用户 CR 动作: {other}")));
        }
    }
    if let Some(ref next) = next_item_id {
        store.current_item_id = Some(next.clone());
    }
    Ok(next_item_id)
}

pub fn bulk_approve_green_items(
    store: &mut PersistedCrStore,
    session: &CrSessionState,
    read_only: bool,
) -> IdeResult<u32> {
    if read_only {
        return Err(IdeError::invalid("已归档需求（done/）为只读状态，不能批量通过"));
    }
    if !session.gate_all_passed {
        return Err(IdeError::invalid("前置证据 Gate 尚未全部通过，拒绝执行「绿道全过」"));
    }
    let mut approved = 0u32;
    for item in &session.items {
        if item.lane == RiskLane::Green
            && item.can_approve
            && matches!(item.status, CrStatus::Pending | CrStatus::ModifiedPendingReview)
            && item.issues.iter().all(|i| i.resolved)
        {
            let entry = store.items.entry(item.item_id.clone()).or_default();
            entry.status = Some(CrStatus::Approved);
            entry.sub_note = Some("用户批量确认绿道通过".into());
            entry.invalidation_reason = None;
            entry.last_body_fingerprint = item.body_fingerprint.clone();
            entry.last_base_oid = item.base_oid.clone();
            entry.last_dependency_fingerprint = item.dependency_fingerprint.clone();
            approved += 1;
        }
    }
    Ok(approved)
}

fn find_next_reviewable_item(session: &CrSessionState, current_id: &str) -> Option<String> {
    let idx = session.items.iter().position(|i| i.item_id == current_id).unwrap_or(0);
    let is_reviewable = |i: &CrItem| {
        i.item_id != current_id
            && matches!(i.status, CrStatus::ModifiedPendingReview | CrStatus::Pending)
    };
    session.items[idx + 1..]
        .iter()
        .chain(session.items[..idx].iter())
        .find(|i| is_reviewable(i))
        .map(|i| i.item_id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_lane_triggers_on_transactional_and_catch_swallow() {
        let sym = ChangedFunctionSummary {
            symbol_id: "OrderService.java::demo.OrderService.pay(Long)".into(),
            display_name: "OrderService.pay(Long)".into(),
            full_signature: "demo.OrderService.pay(Long)".into(),
            kind: "method".into(),
            side: "right".into(),
            new_start_line: Some(10),
            new_end_line: Some(25),
            old_start_line: Some(10),
            old_end_line: Some(20),
            hunk_count: 1,
            added_lines: 5,
            removed_lines: 0,
        };
        let body = "@Transactional\npublic boolean pay(Long id) { try { repo.update(id); } catch (Exception e) { return false; } return true; }";
        let (lane, reasons, _) = classify_risk_lane("src/OrderService.java", &sym, None, body);
        assert_eq!(lane, RiskLane::Red);
        assert!(reasons.iter().any(|r| r.contains("@Transactional")));
        assert!(reasons.iter().any(|r| r.contains("catch")));
    }

    #[test]
    fn exclude_requires_reason_and_blocks_modifying_items() {
        let mut store = PersistedCrStore::default();
        let item = CrItem {
            item_id: "repo::a".into(),
            order_index: 1,
            repo_name: "repo".into(),
            repo_root: "/tmp/repo".into(),
            rel_path: "A.java".into(),
            abs_path: "/tmp/repo/A.java".into(),
            old_abs_path: None,
            file_status: DiffChangeStatus::Modified,
            base_ref: "base".into(),
            base_oid: "111".into(),
            full_signature: "demo.A.f()".into(),
            display_title: "A.f()".into(),
            symbol_kind: "method".into(),
            target_side: "right".into(),
            new_start_line: Some(1),
            new_end_line: Some(5),
            old_start_line: Some(1),
            old_end_line: Some(5),
            hunk_count: 1,
            added_lines: 1,
            removed_lines: 0,
            lane: RiskLane::Green,
            risk_reasons: vec![],
            checkpoints: vec![],
            evidence_refs: vec![],
            status: CrStatus::Pending,
            sub_note: None,
            exclude_reason: None,
            invalidation_reason: None,
            issues: vec![],
            agent_notes: vec![],
            call_rank: 10,
            calls_out: vec![],
            called_by: vec![],
            body_fingerprint: "fp1".into(),
            dependency_fingerprint: "dep1".into(),
            human_signed_in_checklist: false,
            can_approve: false,
            approve_block_reason: Some("缺少当前快照编译/聚焦测试证据".into()),
        };
        let session = CrSessionState {
            req_key: "r".into(),
            sort_mode: "entry_call_order".into(),
            current_item_id: Some("repo::a".into()),
            items: vec![item],
            gates: vec![],
            gate_all_passed: false,
            repo_evidences: vec![],
            modification_queue: vec![],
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
        // Missing evidence -> approve must be rejected!
        let err = apply_user_cr_action(&mut store, &session, "repo::a", "approve", None, false).unwrap_err();
        assert!(err.message.contains("缺少当前快照"), "unexpected err: {}", err.message);
        // Empty exclude reason -> error.
        assert!(apply_user_cr_action(&mut store, &session, "repo::a", "exclude", Some("  "), false).is_err());
        // Request modify -> queued & status Modifying.
        apply_user_cr_action(&mut store, &session, "repo::a", "request_modify", Some("补充空指针判断"), false).unwrap();
        assert_eq!(store.modification_queue.len(), 1);
        assert_eq!(store.items.get("repo::a").unwrap().status, Some(CrStatus::Modifying));
        // Cannot exclude an item currently in Modifying!
        assert!(apply_user_cr_action(&mut store, &session, "repo::a", "exclude", Some("不想看了"), false).is_err());
    }

    #[test]
    fn gate1_reports_actual_triggered_threshold() {
        let low = format_gate1_detail(4, 1, 45);
        assert!(!low.contains("超过"));
        let items_only = format_gate1_detail(11, 2, 45);
        assert!(items_only.contains("超过 8 个条目/函数"), "got: {items_only}");
        assert!(!items_only.contains("300 行"), "must not falsely claim >300 lines: {items_only}");
        let lines_only = format_gate1_detail(3, 1, 350);
        assert!(lines_only.contains("超过 300 行"), "got: {lines_only}");
        assert!(!lines_only.contains("8 个条目"), "got: {lines_only}");
        let both = format_gate1_detail(10, 2, 350);
        assert!(both.contains("同时超过 8 个条目/函数与 300 行"), "got: {both}");
    }

    #[test]
    fn per_repo_snapshot_evidence_blocks_dirty_or_missing_allows_covered_independent_and_preserves_human_signoff() {
        use std::process::Command;
        let tmp = tempfile::tempdir().unwrap();
        let req_dir = tmp.path().join("req");
        let repo_a = tmp.path().join("repo-a");
        let repo_b = tmp.path().join("repo-b");
        let repo_c = tmp.path().join("repo-c");
        for (repo, file, content) in [
            (&repo_a, "A.java", "package d;\npublic class A { public int f() { return 1; } }\n"),
            (&repo_b, "B.java", "package d;\npublic class B { public int g() { return 2; } }\n"),
            (&repo_c, "C.java", "package d;\npublic class C { public int h() { return 3; } }\n"),
        ] {
            std::fs::create_dir_all(repo).unwrap();
            Command::new("git").current_dir(repo).args(["init", "-b", "master"]).output().unwrap();
            Command::new("git").current_dir(repo).args(["config", "user.name", "Me"]).output().unwrap();
            Command::new("git").current_dir(repo).args(["config", "user.email", "me@example.invalid"]).output().unwrap();
            std::fs::write(repo.join(file), content).unwrap();
            Command::new("git").current_dir(repo).args(["add", "."]).output().unwrap();
            Command::new("git").current_dir(repo).args(["commit", "-m", "init"]).output().unwrap();
        }
        let head_of = |repo: &Path| {
            let out = Command::new("git").current_dir(repo).args(["rev-parse", "HEAD"]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        let head_a = head_of(&repo_a);
        let head_b = head_of(&repo_b);
        let head_c = head_of(&repo_c);

        // repo-a: clean at HEAD, evidence has compile+test PASSED (NO optional logs/alerts -> still valid!).
        // repo-b: dirty logic edit after HEAD, evidence only matches HEAD without snapshotHash -> StaleLocalChanges!
        // repo-c: NO evidence at all, but has existing human sign-off in CR-CHECKLIST.md -> preserved!
        std::fs::write(repo_b.join("B.java"), "package d;\npublic class B { public int g() { return 22; } }\n").unwrap();

        let run_dir = req_dir.join("airecord/environments/staging/runs/run-1");
        std::fs::create_dir_all(&run_dir).unwrap();
        std::fs::write(
            run_dir.join("summary.json"),
            serde_json::json!({
                "status": "PASSED",
                "repos": {
                    "repo-a": { "commit": head_a, "buildVersion": "a-1.0", "compile": "PASSED", "tests": "PASSED" },
                    "repo-b": { "commit": head_b, "buildVersion": "b-1.0", "compile": "PASSED", "tests": "PASSED" }
                }
            })
            .to_string(),
        )
        .unwrap();
        let checklist_path = req_dir.join("airecord/CR-CHECKLIST.md");
        std::fs::create_dir_all(checklist_path.parent().unwrap()).unwrap();
        std::fs::write(
            &checklist_path,
            "## 人工签字\n- [x] **1.1 `C.h`**\n  - **状态**：`已通过`\n  - **函数**：`d.C.h()`\n",
        )
        .unwrap();

        let mk_wt = |name: &str, repo: &Path, head: &str| WorktreeRuntimeStatus {
            repo_name: name.into(),
            expected_branch: "master".into(),
            actual_branch: Some("master".into()),
            head_oid: Some(head.into()),
            worktree_path: repo.to_string_lossy().into_owned(),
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
        let mk_diff = |name: &str, repo: &Path, head: &str, rel: &str, sig: &str| RepoPersonalDiff {
            base_info: PersonalBaseInfo {
                repo_root: repo.to_string_lossy().into_owned(),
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
                repo_root: repo.to_string_lossy().into_owned(),
                rel_path: rel.into(),
                abs_path: repo.join(rel).to_string_lossy().into_owned(),
                old_rel_path: None,
                old_abs_path: None,
                status: DiffChangeStatus::Modified,
                in_commits: true,
                in_staged: false,
                in_unstaged: false,
                in_untracked: false,
                in_unsaved_buffer: false,
                added_lines: 1,
                removed_lines: 1,
                first_target_side: "right".into(),
                first_target_line: 2,
                hunks: vec![],
                functions: vec![ChangedFunctionSummary {
                    symbol_id: format!("{rel}::{sig}"),
                    display_name: sig.into(),
                    full_signature: sig.into(),
                    kind: "method".into(),
                    side: "right".into(),
                    new_start_line: Some(2),
                    new_end_line: Some(2),
                    old_start_line: Some(2),
                    old_end_line: Some(2),
                    hunk_count: 1,
                    added_lines: 1,
                    removed_lines: 1,
                }],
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
            total_removed: 1,
            committed_count: 1,
            staged_count: 0,
            unstaged_count: 0,
            untracked_count: 0,
            deleted_count: 0,
            renamed_count: 0,
            unsaved_count: 0,
        };

        let wts = vec![
            mk_wt("repo-a", &repo_a, &head_a),
            mk_wt("repo-b", &repo_b, &head_b),
            mk_wt("repo-c", &repo_c, &head_c),
        ];
        let diffs = vec![
            mk_diff("repo-a", &repo_a, &head_a, "A.java", "d.A.f()"),
            mk_diff("repo-b", &repo_b, &head_b, "B.java", "d.B.g()"),
            mk_diff("repo-c", &repo_c, &head_c, "C.java", "d.C.h()"),
        ];
        let detail = RequirementDetail {
            summary: RequirementSummary {
                req_id: Some("REQ-1".into()),
                req_url: None,
                req_label: None,
                short_name: "demo".into(),
                stage: RequirementStage::Ing,
                read_only: false,
                dir_path: req_dir.to_string_lossy().into_owned(),
                status: None,
                last_activity: None,
                completed_at: None,
                completion_mode: None,
                worktree_count: 3,
                open_todo_count: 0,
                done_todo_count: 0,
            },
            group_name: "REQ-1 demo".into(),
            links: vec![],
            todos: vec![],
            verification_notes: vec![],
            worktrees: wts.clone(),
            blocking_errors: vec![],
            checklist_path: Some(checklist_path.to_string_lossy().into_owned()),
            checklist_exists: true,
            checklist_auto_sync: false,
        };

        let open_bufs = HashMap::new();
        let ev = super::super::evidence_closing::scan_runtime_evidence(&req_dir, &wts, &diffs, &open_bufs);
        let graph = WorkspaceJavaGraph::default();
        let mut store = PersistedCrStore::default();
        let session = build_cr_session("req", Some(&detail), &diffs, &graph, Some(&ev), &mut store);

        // Global gate MUST be false (only 1/3 repos verified)!
        assert!(!session.gate_all_passed, "one repo PASSED must never mark global gateAllPassed=true");
        let item_a = session.items.iter().find(|i| i.repo_name == "repo-a").unwrap();
        let item_b = session.items.iter().find(|i| i.repo_name == "repo-b").unwrap();
        let item_c = session.items.iter().find(|i| i.repo_name == "repo-c").unwrap();
        // Covered independent repo-a CAN be approved even without optional logs/alerts!
        assert!(item_a.can_approve, "repo-a should be approvable: {:?}", item_a.approve_block_reason);
        apply_user_cr_action(&mut store, &session, &item_a.item_id, "approve", None, false).unwrap();
        // Dirty post-HEAD repo-b MUST be rejected!
        assert!(!item_b.can_approve);
        assert!(apply_user_cr_action(&mut store, &session, &item_b.item_id, "approve", None, false).is_err());
        // Missing-evidence repo-c preserves existing human sign-off without overwriting it!
        assert_eq!(item_c.status, CrStatus::Approved);
        assert!(item_c.human_signed_in_checklist);
        assert!(!item_c.can_approve);

        // Now supply snapshotHash matching repo-b's exact dirty snapshot -> repo-b becomes approvable!
        let (snap_b, dirty_b) =
            super::super::evidence_closing::compute_repo_reviewed_snapshot(&repo_b, Some(&head_b), &open_bufs);
        assert!(dirty_b);
        std::fs::write(
            run_dir.join("summary.json"),
            serde_json::json!({
                "status": "PASSED",
                "repos": {
                    "repo-a": { "commit": head_a, "buildVersion": "a-1.0", "compile": "PASSED", "tests": "PASSED" },
                    "repo-b": { "commit": head_b, "snapshotHash": snap_b, "buildVersion": "b-1.0", "compile": "PASSED", "tests": "PASSED" }
                }
            })
            .to_string(),
        )
        .unwrap();
        let ev2 = super::super::evidence_closing::scan_runtime_evidence(&req_dir, &wts, &diffs, &open_bufs);
        let session2 = build_cr_session("req", Some(&detail), &diffs, &graph, Some(&ev2), &mut store);
        let item_b2 = session2.items.iter().find(|i| i.repo_name == "repo-b").unwrap();
        assert!(item_b2.can_approve, "repo-b snapshot matched should allow approval: {:?}", item_b2.approve_block_reason);
        apply_user_cr_action(&mut store, &session2, &item_b2.item_id, "approve", None, false).unwrap();

        // Editing repo-b again invalidates BOTH the approval AND the snapshot evidence!
        std::fs::write(repo_b.join("B.java"), "package d;\npublic class B { public int g() { return 999; } }\n").unwrap();
        let ev3 = super::super::evidence_closing::scan_runtime_evidence(&req_dir, &wts, &diffs, &open_bufs);
        let session3 = build_cr_session("req", Some(&detail), &diffs, &graph, Some(&ev3), &mut store);
        let item_b3 = session3.items.iter().find(|i| i.repo_name == "repo-b").unwrap();
        assert_eq!(item_b3.status, CrStatus::ModifiedPendingReview);
        assert!(!item_b3.can_approve);
        assert!(apply_user_cr_action(&mut store, &session3, &item_b3.item_id, "approve", None, false).is_err());
    }
}
