//! Tauri IPC commands for the Requirement Workspace & Interactive CR Workbench.
//! Heavy Git / AST / disk work runs off the main UI thread via `spawn_blocking` so macOS UI
//! and accessibility remain 100% responsive.

use crate::req_workbench::{self, types::*};
use ide_command::desktop_command;
use ide_core::{IdeError, IdeResult};
use std::path::PathBuf;
use tauri::{Manager, WebviewWindow};

async fn run_blocking<T, F>(f: F) -> IdeResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> IdeResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| IdeError::internal(format!("background task failed: {e}")))?
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_set_root(window: WebviewWindow, root: String) -> IdeResult<Vec<RequirementSummary>> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::set_records_root(&app, &PathBuf::from(root))).await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_overview(window: WebviewWindow) -> IdeResult<WorkbenchOverviewPayload> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::get_overview(&app)).await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_open(
    window: WebviewWindow,
    query: String,
    root: Option<String>,
) -> IdeResult<RequirementDetail> {
    let detail = req_workbench::open_requirement(
        window.app_handle(),
        &query,
        root.as_deref().map(std::path::Path::new),
    )?;
    let _ = crate::window_groups::persist(window.app_handle()).await;
    Ok(detail)
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_set_base(
    window: WebviewWindow,
    repo_root: String,
    base_ref: String,
) -> IdeResult<PersonalBaseInfo> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::set_personal_base(&app, &PathBuf::from(repo_root), &base_ref)).await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_clear_base(window: WebviewWindow, repo_root: String) -> IdeResult<PersonalBaseInfo> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::clear_personal_base(&app, &PathBuf::from(repo_root))).await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub fn req_workbench_open_diff(
    window: WebviewWindow,
    repo_root: String,
    file_path: String,
    old_file_path: Option<String>,
    base_ref: String,
    file_status: DiffChangeStatus,
    side: String,
    line: u32,
) -> IdeResult<NavigateResult> {
    req_workbench::open_personal_diff_target(
        window.app_handle(),
        std::path::Path::new(&repo_root),
        std::path::Path::new(&file_path),
        old_file_path.as_deref().map(std::path::Path::new),
        &base_ref,
        file_status,
        &side,
        line,
    )
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub fn req_workbench_open_file(
    window: WebviewWindow,
    project_root: Option<String>,
    file_path: String,
    line: u32,
) -> IdeResult<NavigateResult> {
    req_workbench::open_local_file_at(
        window.app_handle(),
        project_root.as_deref().map(std::path::Path::new),
        std::path::Path::new(&file_path),
        line,
    )
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_cr_action(
    window: WebviewWindow,
    item_id: String,
    action: String,
    note: Option<String>,
) -> IdeResult<CrSessionState> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::user_cr_action(&app, &item_id, &action, note.as_deref())).await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_cr_approve_green(window: WebviewWindow) -> IdeResult<CrSessionState> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::user_bulk_approve_green(&app)).await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_cr_set_view(
    window: WebviewWindow,
    sort_mode: Option<String>,
    current_item_id: Option<String>,
) -> IdeResult<CrSessionState> {
    let app = window.app_handle().clone();
    run_blocking(move || {
        req_workbench::set_cr_sort_and_current(&app, sort_mode.as_deref(), current_item_id.as_deref())
    })
    .await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_set_checklist_sync(window: WebviewWindow, enabled: bool) -> IdeResult<CrChecklistInfo> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::set_checklist_auto_sync(&app, enabled)).await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_sync_checklist(window: WebviewWindow) -> IdeResult<CrChecklistInfo> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::sync_checklist_now(&app)).await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_report_view_state(window: WebviewWindow, mut state: LiveViewState) {
    state.window_label = window.label().to_owned();
    let app = window.app_handle().clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        req_workbench::report_view_state(&app, state);
    })
    .await;
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_java_entries(window: WebviewWindow) -> IdeResult<Vec<JavaEntryPoint>> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::list_java_entries(&app)).await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_trace_call_chain(
    window: WebviewWindow,
    entry_signature: String,
    max_depth: Option<u32>,
) -> IdeResult<CallChainNode> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::trace_java_call_chain(&app, &entry_signature, max_depth.unwrap_or(5))).await
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub async fn req_workbench_generate_draft(window: WebviewWindow, signature: String) -> IdeResult<InterfaceDraft> {
    let app = window.app_handle().clone();
    run_blocking(move || req_workbench::generate_draft(&app, &signature)).await
}

ide_command::desktop_domain!(
    req_workbench_clear_base,
    req_workbench_cr_action,
    req_workbench_cr_approve_green,
    req_workbench_cr_set_view,
    req_workbench_generate_draft,
    req_workbench_java_entries,
    req_workbench_open,
    req_workbench_open_diff,
    req_workbench_open_file,
    req_workbench_overview,
    req_workbench_report_view_state,
    req_workbench_set_base,
    req_workbench_set_checklist_sync,
    req_workbench_set_root,
    req_workbench_sync_checklist,
    req_workbench_trace_call_chain,
);
