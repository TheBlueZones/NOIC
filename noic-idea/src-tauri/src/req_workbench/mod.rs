//! Native Requirement Workspace & Interactive CR Workbench backend.
//!
//! Coordinates all 6 pillars cleanly on top of OpenIDEA's existing `window_groups`,
//! `windows`, `ide-vcs`, `ide-language`, and `ide-cli` infrastructure without any extra daemon
//! or global service.

pub mod agent_bridge;
pub mod checklist;
pub mod cr;
pub mod draft;
pub mod evidence_closing;
pub mod java_ast;
pub mod java_nav;
pub mod personal_diff;
pub mod types;
pub mod workspace;

use crate::state::AppState;
use crate::windows;
use ide_core::{IdeError, IdeResult};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use types::*;

pub const WORKBENCH_CHANGED_EVENT: &str = "openidea://req-workbench-changed";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedConfig {
    records_root: Option<String>,
    active_req_dir: Option<String>,
    active_req_stage: Option<RequirementStage>,
    #[serde(default)]
    remembered_bases: BTreeMap<String, personal_diff::RememberedPersonalBase>,
}

/// Process-wide requirement workbench state persisted inside the isolated `config_dir`.
pub struct ReqWorkbenchState {
    config_dir: PathBuf,
    config: Mutex<PersistedConfig>,
    cr_stores: Mutex<HashMap<String, cr::PersistedCrStore>>,
    pub telemetry: Arc<agent_bridge::ViewTelemetry>,
}

impl ReqWorkbenchState {
    pub fn load(config_dir: PathBuf) -> Self {
        let cfg_file = config_dir.join("req-workbench.json");
        let config = std::fs::read_to_string(&cfg_file)
            .ok()
            .and_then(|s| serde_json::from_str::<PersistedConfig>(&s).ok())
            .unwrap_or_default();
        Self {
            config_dir,
            config: Mutex::new(config),
            cr_stores: Mutex::new(HashMap::new()),
            telemetry: Arc::new(agent_bridge::ViewTelemetry::default()),
        }
    }

    fn save_config(&self) -> IdeResult<()> {
        let cfg = self.config.lock().clone();
        let file = self.config_dir.join("req-workbench.json");
        let tmp = self.config_dir.join(format!("req-workbench.json.tmp-{}", std::process::id()));
        let bytes = serde_json::to_vec_pretty(&cfg).map_err(|e| IdeError::internal(e.to_string()))?;
        std::fs::write(&tmp, bytes).map_err(|e| IdeError::internal(e.to_string()))?;
        std::fs::rename(&tmp, &file).map_err(|e| IdeError::internal(e.to_string()))?;
        Ok(())
    }

    fn cr_store_path(&self, req_key: &str) -> PathBuf {
        let hash = blake3::hash(req_key.as_bytes()).to_hex();
        self.config_dir.join("req-workbench-state").join(format!("{}.json", &hash[..16]))
    }

    fn load_cr_store(&self, req_key: &str) -> cr::PersistedCrStore {
        let mut cache = self.cr_stores.lock();
        if let Some(existing) = cache.get(req_key) {
            return existing.clone();
        }
        let path = self.cr_store_path(req_key);
        let loaded = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<cr::PersistedCrStore>(&s).ok())
            .unwrap_or_default();
        cache.insert(req_key.to_owned(), loaded.clone());
        loaded
    }

    fn save_cr_store(&self, req_key: &str, store: &cr::PersistedCrStore) -> IdeResult<()> {
        self.cr_stores.lock().insert(req_key.to_owned(), store.clone());
        let path = self.cr_store_path(req_key);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| IdeError::internal(e.to_string()))?;
        }
        let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
        let bytes = serde_json::to_vec_pretty(store).map_err(|e| IdeError::internal(e.to_string()))?;
        std::fs::write(&tmp, bytes).map_err(|e| IdeError::internal(e.to_string()))?;
        std::fs::rename(&tmp, &path).map_err(|e| IdeError::internal(e.to_string()))?;
        Ok(())
    }
}

pub fn notify_changed(app: &AppHandle) {
    let _ = app.emit(WORKBENCH_CHANGED_EVENT, ());
}

/// Collects live open editor buffers across all open local project windows so personal diff
/// reflects unsaved in-memory edits without touching disk or Git.
fn collect_open_buffers(app: &AppHandle) -> HashMap<PathBuf, String> {
    let mut out = HashMap::new();
    let Some(host) = app.try_state::<AppState>() else {
        return out;
    };
    for label in windows::project_window_labels(app) {
        if let Ok(project) = host.project(&label) {
            for doc_id in project.documents.open_documents() {
                if let Ok((path, _)) = project.documents.identity(doc_id)
                    && let Some(text) = project.documents.text_of(&path)
                {
                    let canon = dunce::canonicalize(&path).unwrap_or(path);
                    out.insert(canon, text);
                }
            }
        }
    }
    out
}

/// Sets the user-selected local records root (no hardcoded personal path).
pub fn set_records_root(app: &AppHandle, root: &Path) -> IdeResult<Vec<RequirementSummary>> {
    let canon = dunce::canonicalize(root)
        .map_err(|e| IdeError::not_found(format!("记录根目录不存在: {}: {e}", root.display())))?;
    if !canon.is_dir() {
        return Err(IdeError::invalid(format!("路径不是有效目录: {}", canon.display())));
    }
    let list = workspace::discover_requirements(&canon)?;
    let wb = app.state::<ReqWorkbenchState>();
    {
        let mut cfg = wb.config.lock();
        let next = canon.to_string_lossy().into_owned();
        if cfg.records_root.as_deref() != Some(next.as_str()) {
            cfg.records_root = Some(next);
            // Clear stale active requirement if it is outside the newly chosen root.
            if cfg
                .active_req_dir
                .as_deref()
                .is_some_and(|d| !Path::new(d).starts_with(&canon))
            {
                cfg.active_req_dir = None;
                cfg.active_req_stage = None;
            }
        }
    }
    wb.save_config()?;
    notify_changed(app);
    Ok(list)
}

pub fn list_requirements(app: &AppHandle, override_root: Option<&Path>) -> IdeResult<Vec<RequirementSummary>> {
    let wb = app.state::<ReqWorkbenchState>();
    let root = match override_root {
        Some(p) => p.to_path_buf(),
        None => wb
            .config
            .lock()
            .records_root
            .as_deref()
            .map(PathBuf::from)
            .ok_or_else(|| IdeError::invalid("尚未配置本地需求记录根目录；请先选择根目录或传入 --root"))?,
    };
    workspace::discover_requirements(&root)
}

/// Validates and opens a requirement workspace into a single named window group using existing
/// `window_groups::cli_group_create` (strict pre-open interception on conflict/missing/branch drift).
pub fn open_requirement(
    app: &AppHandle,
    query: &str,
    override_root: Option<&Path>,
) -> IdeResult<RequirementDetail> {
    let wb = app.state::<ReqWorkbenchState>();
    let root = match override_root {
        Some(p) => {
            let canon = dunce::canonicalize(p)
                .map_err(|e| IdeError::not_found(format!("记录根目录不存在: {}: {e}", p.display())))?;
            wb.config.lock().records_root = Some(canon.to_string_lossy().into_owned());
            wb.save_config()?;
            canon
        }
        None => wb
            .config
            .lock()
            .records_root
            .as_deref()
            .map(PathBuf::from)
            .ok_or_else(|| IdeError::invalid("尚未配置本地需求记录根目录；请先选择根目录或传入 --root"))?,
    };

    let (req_dir, stage) = workspace::resolve_requirement_dir(&root, query)?;
    let req_key = req_dir.to_string_lossy().into_owned();
    let store = wb.load_cr_store(&req_key);
    let detail = workspace::load_requirement_detail(&root, &req_dir, stage, store.checklist_auto_sync)?;

    if !detail.blocking_errors.is_empty() {
        return Err(IdeError::invalid(format!(
            "需求 `{}` 存在前置阻塞校验错误，已拦截打开（未切分支、未误开主仓）：\n- {}",
            detail.summary.short_name,
            detail.blocking_errors.join("\n- ")
        )));
    }
    if detail.worktrees.is_empty() {
        return Err(IdeError::invalid(format!(
            "需求 `{}` 的 airecord/WORKTREES.md 未解析到任何有效 Worktree 记录",
            detail.summary.short_name
        )));
    }

    let paths: Vec<PathBuf> = detail
        .worktrees
        .iter()
        .map(|w| PathBuf::from(&w.worktree_path))
        .collect();
    crate::window_groups::cli_group_create(app, &detail.group_name, &paths)?;

    {
        let mut cfg = wb.config.lock();
        cfg.active_req_dir = Some(req_key);
        cfg.active_req_stage = Some(stage);
    }
    wb.save_config()?;
    notify_changed(app);
    Ok(detail)
}

fn active_req_context(app: &AppHandle) -> Option<(PathBuf, PathBuf, RequirementStage)> {
    let wb = app.state::<ReqWorkbenchState>();
    let cfg = wb.config.lock();
    let root = PathBuf::from(cfg.records_root.as_deref()?);
    let dir = PathBuf::from(cfg.active_req_dir.as_deref()?);
    let stage = cfg.active_req_stage?;
    (root.is_dir() && dir.is_dir()).then_some((root, dir, stage))
}

fn workspace_repos(app: &AppHandle, detail: Option<&RequirementDetail>) -> Vec<(String, PathBuf)> {
    if let Some(d) = detail {
        return d
            .worktrees
            .iter()
            .filter(|w| w.validation == WorktreeValidationKind::Ok)
            .map(|w| (w.repo_name.clone(), PathBuf::from(&w.worktree_path)))
            .collect();
    }
    // Fallback to open local project windows when no requirement is active yet.
    let mut out = Vec::new();
    for label in windows::project_window_labels(app) {
        if let Some(root) = windows::canonical_window_project_path(app, &label) {
            let name = root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or(label);
            out.push((name, root));
        }
    }
    out
}

/// Computes the complete workbench overview payload for the sidebar UI & status commands.
pub fn get_overview(app: &AppHandle) -> IdeResult<WorkbenchOverviewPayload> {
    let wb = app.state::<ReqWorkbenchState>();
    let (records_root, remembered_bases) = {
        let cfg = wb.config.lock();
        (cfg.records_root.clone(), cfg.remembered_bases.clone())
    };
    let requirements = records_root
        .as_deref()
        .and_then(|r| workspace::discover_requirements(Path::new(r)).ok())
        .unwrap_or_default();

    let active_ctx = active_req_context(app);
    let (active_detail, req_key) = match active_ctx {
        Some((ref root, ref dir, stage)) => {
            let key = dir.to_string_lossy().into_owned();
            let store = wb.load_cr_store(&key);
            let detail = workspace::load_requirement_detail(root, dir, stage, store.checklist_auto_sync).ok();
            (detail, key)
        }
        None => (None, "default-workspace".into()),
    };

    let repos = workspace_repos(app, active_detail.as_ref());
    let open_buffers = collect_open_buffers(app);
    let mut store = wb.load_cr_store(&req_key);

    let diffs: Vec<RepoPersonalDiff> = repos
        .iter()
        .map(|(name, root)| {
            personal_diff::compute_repo_personal_diff(root, name, &remembered_bases, &open_buffers, &|path, hash| {
                agent_bridge::resolve_file_attribution(&store, path, hash)
            })
        })
        .collect();

    let evidence = active_detail.as_ref().map(|d| {
        evidence_closing::scan_runtime_evidence(
            Path::new(&d.summary.dir_path),
            &d.worktrees,
            &diffs,
            &open_buffers,
        )
    });

    let graph = java_nav::WorkspaceJavaGraph::build(&repos);
    let cr_session = cr::build_cr_session(
        &req_key,
        active_detail.as_ref(),
        &diffs,
        &graph,
        evidence.as_ref(),
        &mut store,
    );
    let _ = wb.save_cr_store(&req_key, &store);

    let precheck = active_detail
        .as_ref()
        .map(|d| evidence_closing::run_archive_precheck(d, Some(&cr_session), evidence.as_ref()));

    Ok(WorkbenchOverviewPayload {
        records_root,
        requirements,
        active: active_detail,
        diffs,
        cr: Some(cr_session),
        evidence,
        precheck,
    })
}

/// Explicitly sets and remembers the personal diff base for `(repo_root, current_branch)`.
pub fn set_personal_base(app: &AppHandle, repo_root: &Path, base_ref: &str) -> IdeResult<PersonalBaseInfo> {
    let rec = personal_diff::build_remembered_base(repo_root, base_ref)?;
    let canon = PathBuf::from(&rec.repo_root);
    let key = personal_diff::base_key(&canon, Some(rec.branch.as_str()));
    let repo_name = canon
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".into());
    let wb = app.state::<ReqWorkbenchState>();
    let remembered = {
        let mut cfg = wb.config.lock();
        cfg.remembered_bases.insert(key, rec);
        cfg.remembered_bases.clone()
    };
    wb.save_config()?;
    notify_changed(app);
    Ok(personal_diff::resolve_personal_base(&canon, &repo_name, &remembered))
}

/// Clears a remembered personal diff base for `(repo_root, current_branch)`.
pub fn clear_personal_base(app: &AppHandle, repo_root: &Path) -> IdeResult<PersonalBaseInfo> {
    let canon = dunce::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let (branch, _) = personal_diff::current_branch_and_head(&canon);
    let key = personal_diff::base_key(&canon, branch.as_deref());
    let repo_name = canon
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".into());
    let wb = app.state::<ReqWorkbenchState>();
    let remembered = {
        let mut cfg = wb.config.lock();
        cfg.remembered_bases.remove(&key);
        cfg.remembered_bases.clone()
    };
    wb.save_config()?;
    notify_changed(app);
    Ok(personal_diff::resolve_personal_base(&canon, &repo_name, &remembered))
}

/// Applies an explicit user CR action from the UI and optionally syncs `AUTO-STATE` if enabled.
pub fn user_cr_action(
    app: &AppHandle,
    item_id: &str,
    action: &str,
    reason_or_note: Option<&str>,
) -> IdeResult<CrSessionState> {
    let overview = get_overview(app)?;
    let Some(session) = overview.cr else {
        return Err(IdeError::invalid("当前无活动 CR 会话"));
    };
    let read_only = overview.active.as_ref().is_some_and(|a| a.summary.read_only);
    let wb = app.state::<ReqWorkbenchState>();
    let mut store = wb.load_cr_store(&session.req_key);
    cr::apply_user_cr_action(&mut store, &session, item_id, action, reason_or_note, read_only)?;
    wb.save_cr_store(&session.req_key, &store)?;

    let mut refreshed = get_overview(app)?;
    if let (Some(active), Some(cr_state)) = (refreshed.active.as_ref(), refreshed.cr.as_mut())
        && cr_state.checklist.auto_sync_enabled
    {
        if let Err(err) = sync_checklist_auto_state_internal(app, active, &refreshed.diffs, cr_state) {
            cr_state.checklist.last_sync_error = Some(err.message);
        }
    }
    notify_changed(app);
    refreshed.cr.ok_or_else(|| IdeError::internal("刷新 CR 会话失败"))
}

pub fn user_bulk_approve_green(app: &AppHandle) -> IdeResult<CrSessionState> {
    let overview = get_overview(app)?;
    let Some(session) = overview.cr else {
        return Err(IdeError::invalid("当前无活动 CR 会话"));
    };
    let read_only = overview.active.as_ref().is_some_and(|a| a.summary.read_only);
    let wb = app.state::<ReqWorkbenchState>();
    let mut store = wb.load_cr_store(&session.req_key);
    let count = cr::bulk_approve_green_items(&mut store, &session, read_only)?;
    if count == 0 {
        return Err(IdeError::invalid("没有可批量通过的待审绿道项"));
    }
    wb.save_cr_store(&session.req_key, &store)?;
    let mut refreshed = get_overview(app)?;
    if let (Some(active), Some(cr_state)) = (refreshed.active.as_ref(), refreshed.cr.as_mut())
        && cr_state.checklist.auto_sync_enabled
    {
        if let Err(err) = sync_checklist_auto_state_internal(app, active, &refreshed.diffs, cr_state) {
            cr_state.checklist.last_sync_error = Some(err.message);
        }
    }
    notify_changed(app);
    refreshed.cr.ok_or_else(|| IdeError::internal("刷新 CR 会话失败"))
}

pub fn set_cr_sort_and_current(
    app: &AppHandle,
    sort_mode: Option<&str>,
    current_item_id: Option<&str>,
) -> IdeResult<CrSessionState> {
    let wb = app.state::<ReqWorkbenchState>();
    let req_key = active_req_context(app)
        .map(|(_, dir, _)| dir.to_string_lossy().into_owned())
        .unwrap_or_else(|| "default-workspace".into());
    let mut store = wb.load_cr_store(&req_key);
    if let Some(m) = sort_mode {
        store.sort_mode = m.to_owned();
    }
    if let Some(cid) = current_item_id {
        store.current_item_id = Some(cid.to_owned());
    }
    wb.save_cr_store(&req_key, &store)?;
    get_overview(app)?.cr.ok_or_else(|| IdeError::internal("刷新 CR 会话失败"))
}

pub fn set_checklist_auto_sync(app: &AppHandle, enabled: bool) -> IdeResult<CrChecklistInfo> {
    let overview = get_overview(app)?;
    let Some(active) = overview.active else {
        return Err(IdeError::invalid("尚未打开需求工作区"));
    };
    if enabled && active.summary.read_only {
        return Err(IdeError::invalid("已归档需求（done/）为只读状态，不能开启 AUTO-STATE 写入"));
    }
    let Some(mut cr_state) = overview.cr else {
        return Err(IdeError::invalid("当前无活动 CR 会话"));
    };
    let wb = app.state::<ReqWorkbenchState>();
    let mut store = wb.load_cr_store(&cr_state.req_key);
    store.checklist_auto_sync = enabled;
    wb.save_cr_store(&cr_state.req_key, &store)?;
    cr_state.checklist.auto_sync_enabled = enabled;
    if enabled {
        sync_checklist_auto_state_internal(app, &active, &overview.diffs, &mut cr_state)?;
    }
    notify_changed(app);
    Ok(cr_state.checklist)
}

pub fn sync_checklist_now(app: &AppHandle) -> IdeResult<CrChecklistInfo> {
    let mut overview = get_overview(app)?;
    let Some(active) = overview.active else {
        return Err(IdeError::invalid("尚未打开需求工作区"));
    };
    let Some(mut cr_state) = overview.cr.take() else {
        return Err(IdeError::invalid("当前无活动 CR 会话"));
    };
    sync_checklist_auto_state_internal(app, &active, &overview.diffs, &mut cr_state)?;
    notify_changed(app);
    Ok(cr_state.checklist)
}

fn sync_checklist_auto_state_internal(
    app: &AppHandle,
    active: &RequirementDetail,
    diffs: &[RepoPersonalDiff],
    cr_state: &mut CrSessionState,
) -> IdeResult<()> {
    let Some(path_str) = active.checklist_path.as_deref() else {
        return Err(IdeError::invalid("未确定 CR-CHECKLIST.md 路径"));
    };
    let wb = app.state::<ReqWorkbenchState>();
    let mut store = wb.load_cr_store(&cr_state.req_key);
    let bases: Vec<PersonalBaseInfo> = diffs.iter().map(|d| d.base_info.clone()).collect();
    let block = checklist::render_auto_state_block(&active.group_name, &bases, cr_state);
    let new_hash = checklist::write_auto_state_only(
        Path::new(path_str),
        store.last_checklist_hash.as_deref(),
        &block,
        store.checklist_auto_sync,
        active.summary.read_only,
    )?;
    store.last_checklist_hash = Some(new_hash);
    wb.save_cr_store(&cr_state.req_key, &store)?;
    cr_state.checklist.exists = true;
    cr_state.checklist.has_auto_state_block = true;
    cr_state.checklist.last_sync_error = None;
    Ok(())
}

/// Opens a personal-diff split view (left = effective base, right = live working tree) for a file/line/side,
/// switching project tab inside the requirement window group as needed.
#[allow(clippy::too_many_arguments)]
pub fn open_personal_diff_target(
    app: &AppHandle,
    repo_root: &Path,
    file_path: &Path,
    old_file_path: Option<&Path>,
    base_ref: &str,
    file_status: DiffChangeStatus,
    side: &str,
    line_1based: u32,
) -> IdeResult<NavigateResult> {
    let token = agent_bridge::next_reveal_token();
    let canon_repo = dunce::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let left_absent = matches!(file_status, DiffChangeStatus::Added | DiffChangeStatus::Untracked);
    let right_absent = file_status == DiffChangeStatus::Deleted;
    let label = windows::open_git_diff_extended(
        app,
        Some(canon_repo.clone()),
        base_ref.to_owned(),
        file_path.to_path_buf(),
        old_file_path.map(Path::to_path_buf),
        Some(side.to_owned()),
        left_absent,
        right_absent,
        Some(line_1based.max(1)),
        None,
        token,
    )?;
    Ok(NavigateResult {
        accepted: true,
        revealed: false,
        reveal_status: "accepted_not_yet_revealed".into(),
        request_token: token,
        target_window: label,
        target_project: canon_repo.to_string_lossy().into_owned(),
        target_file: file_path.to_string_lossy().into_owned(),
        target_signature: String::new(),
        target_mode: "diff".into(),
        target_base: Some(base_ref.to_owned()),
        target_side: side.to_owned(),
        target_line: line_1based.max(1),
        actual_view: None,
    })
}

/// Opens a local file at `line_1based` inside the matching project window (or active window).
pub fn open_local_file_at(
    app: &AppHandle,
    project_root: Option<&Path>,
    file_path: &Path,
    line_1based: u32,
) -> IdeResult<NavigateResult> {
    let token = agent_bridge::next_reveal_token();
    let canon_file = dunce::canonicalize(file_path)
        .map_err(|e| IdeError::not_found(format!("文件不存在: {}: {e}", file_path.display())))?;
    let label = windows::open_workbench_file_in_window(
        app,
        project_root,
        &canon_file,
        Some(line_1based.max(1)),
        Some(token),
    )?;
    let proj_str = project_root
        .map(|p| dunce::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()))
        .or_else(|| windows::canonical_window_project_path(app, &label))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(NavigateResult {
        accepted: true,
        revealed: false,
        reveal_status: "accepted_not_yet_revealed".into(),
        request_token: token,
        target_window: label,
        target_project: proj_str,
        target_file: canon_file.to_string_lossy().into_owned(),
        target_signature: String::new(),
        target_mode: "source".into(),
        target_base: None,
        target_side: "right".into(),
        target_line: line_1based.max(1),
        actual_view: None,
    })
}

/// Navigates by project root and exact full Java method signature (disambiguating overloads),
/// returning the `accepted` receipt (CLI caller may then wait off-main-thread for `revealed`).
pub fn navigate_by_signature(
    app: &AppHandle,
    project_root: &Path,
    signature: &str,
    mode: &str,
) -> IdeResult<NavigateResult> {
    let canon_proj = dunce::canonicalize(project_root)
        .map_err(|e| IdeError::not_found(format!("项目路径不存在: {}: {e}", project_root.display())))?;
    let overview = get_overview(app)?;
    let repo_name = canon_proj
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".into());
    let graph = java_nav::WorkspaceJavaGraph::build(&[(repo_name.clone(), canon_proj.clone())]);

    // Also match CR items directly (supports deleted methods & MyBatis XML IDs).
    let cr_item = overview.cr.as_ref().and_then(|c| {
        c.items.iter().find(|i| {
            Path::new(&i.repo_root) == canon_proj
                && (i.full_signature == signature.trim()
                    || i.full_signature.replace(' ', "") == signature.trim().replace(' ', ""))
        })
    });

    let (target_file, target_line, target_sig, old_path, file_status, target_side) = if let Some(item) = cr_item {
        let line = if item.target_side == "left" {
            item.old_start_line.unwrap_or(1)
        } else {
            item.new_start_line.or(item.old_start_line).unwrap_or(1)
        };
        (
            PathBuf::from(&item.abs_path),
            line,
            item.full_signature.clone(),
            item.old_abs_path.as_deref().map(PathBuf::from),
            item.file_status,
            item.target_side.clone(),
        )
    } else {
        let method = graph
            .find_method_in_project(&canon_proj, signature)
            .map_err(IdeError::not_found)?;
        (
            PathBuf::from(&method.file_path),
            method.method.start_line,
            method.method.full_signature.clone(),
            None,
            DiffChangeStatus::Modified,
            "right".to_owned(),
        )
    };

    if mode.eq_ignore_ascii_case("source") {
        let mut res = open_local_file_at(app, Some(&canon_proj), &target_file, target_line)?;
        res.target_signature = target_sig;
        return Ok(res);
    }

    // Diff mode: use the repo's confirmed effective personal base (NEVER silently fall back to origin/master!).
    let wb = app.state::<ReqWorkbenchState>();
    let remembered = wb.config.lock().remembered_bases.clone();
    let base_info = personal_diff::resolve_personal_base(&canon_proj, &repo_name, &remembered);
    let Some(base_ref) = base_info.effective_base_ref else {
        return Err(IdeError::invalid(format!(
            "仓库 {} 尚未配置有效个人基准（{}），无法按个人基线打开双栏 diff",
            canon_proj.display(),
            base_info.status_message
        )));
    };
    let mut res = open_personal_diff_target(
        app,
        &canon_proj,
        &target_file,
        old_path.as_deref(),
        &base_ref,
        file_status,
        &target_side,
        target_line,
    )?;
    res.target_signature = target_sig;
    Ok(res)
}

/// Waits off the main thread for frontend reveal confirmation matching `res.request_token`.
pub fn wait_for_navigate_reveal(app: &AppHandle, mut res: NavigateResult, timeout: Duration) -> NavigateResult {
    let wb = app.state::<ReqWorkbenchState>();
    if let Some(view) = wb.telemetry.wait_for_reveal(&res.target_window, res.request_token, timeout) {
        res.revealed = true;
        res.reveal_status = "revealed".into();
        res.actual_view = Some(view);
    } else {
        res.revealed = false;
        res.reveal_status = "accepted_not_yet_revealed".into();
        res.actual_view = wb.telemetry.for_window(&res.target_window);
    }
    res
}

/// Records live frontend editor/diff reveal state and enriches with enclosing Java/XML method signature.
pub fn report_view_state(app: &AppHandle, mut view: LiveViewState) {
    if view.active_signature.is_none()
        && let (Some(path), Some(line)) = (view.active_file.as_deref(), view.diff_line.or(view.active_line))
        && let Ok(text) = std::fs::read_to_string(path)
    {
        view.active_signature = java_ast::enclosing_signature_at(path, &text, line);
    }
    app.state::<ReqWorkbenchState>().telemetry.record(view);
}

pub fn get_workbench_context(app: &AppHandle) -> IdeResult<WorkbenchContextSnapshot> {
    let overview = get_overview(app)?;
    let wb = app.state::<ReqWorkbenchState>();
    let live_view = wb.telemetry.latest();
    let bases = overview.diffs.iter().map(|d| d.base_info.clone()).collect();
    let (cr_counts, current_cr_item_id, pending_queue_count) = match overview.cr {
        Some(c) => (
            c.counts,
            c.current_item_id,
            c.modification_queue.iter().filter(|q| q.status == "queued").count() as u32,
        ),
        None => (CrStatusCounts::default(), None, 0),
    };
    Ok(WorkbenchContextSnapshot {
        records_root: overview.records_root,
        active_requirement: overview.active.as_ref().map(|a| a.summary.clone()),
        worktrees: overview.active.map(|a| a.worktrees).unwrap_or_default(),
        bases,
        live_view,
        cr_counts,
        current_cr_item_id,
        pending_queue_count,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn cli_agent_writeback(
    app: &AppHandle,
    item_id: &str,
    agent_id: &str,
    task_id: Option<&str>,
    note: &str,
    files: &[String],
    request_id: Option<&str>,
    requested_status: Option<&str>,
) -> IdeResult<AgentWritebackRecord> {
    let overview = get_overview(app)?;
    let Some(session) = overview.cr else {
        return Err(IdeError::invalid("当前无活动 CR 会话"));
    };
    let read_only = overview.active.as_ref().is_some_and(|a| a.summary.read_only);
    let wb = app.state::<ReqWorkbenchState>();
    let mut store = wb.load_cr_store(&session.req_key);
    let rec = agent_bridge::apply_agent_writeback(
        &mut store,
        &session,
        item_id,
        agent_id,
        task_id,
        note,
        files,
        request_id,
        requested_status,
        read_only,
    )?;
    wb.save_cr_store(&session.req_key, &store)?;

    // Re-evaluate overview so AUTO-STATE syncs if explicitly enabled.
    let mut refreshed = get_overview(app)?;
    if let (Some(active), Some(cr_state)) = (refreshed.active.as_ref(), refreshed.cr.as_mut())
        && cr_state.checklist.auto_sync_enabled
    {
        let _ = sync_checklist_auto_state_internal(app, active, &refreshed.diffs, cr_state);
    }
    notify_changed(app);
    Ok(rec)
}

pub fn list_java_entries(app: &AppHandle) -> IdeResult<Vec<JavaEntryPoint>> {
    let overview = get_overview(app)?;
    let repos = workspace_repos(app, overview.active.as_ref());
    let graph = java_nav::WorkspaceJavaGraph::build(&repos);
    Ok(graph.list_entry_points())
}

pub fn trace_java_call_chain(app: &AppHandle, entry_signature: &str, max_depth: u32) -> IdeResult<CallChainNode> {
    let overview = get_overview(app)?;
    let repos = workspace_repos(app, overview.active.as_ref());
    let graph = java_nav::WorkspaceJavaGraph::build(&repos);
    graph
        .trace_call_chain(entry_signature, max_depth)
        .ok_or_else(|| IdeError::not_found(format!("未在当前工作区 Java 索引中找到方法: {entry_signature}")))
}

pub fn generate_draft(app: &AppHandle, signature: &str) -> IdeResult<InterfaceDraft> {
    let overview = get_overview(app)?;
    let repos = workspace_repos(app, overview.active.as_ref());
    let graph = java_nav::WorkspaceJavaGraph::build(&repos);
    draft::generate_interface_draft(&graph, signature).map_err(IdeError::invalid)
}
