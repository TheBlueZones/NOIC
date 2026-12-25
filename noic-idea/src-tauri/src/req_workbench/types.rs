//! Data transfer objects for the Requirement Workspace & Interactive CR Workbench.
//! Shared by Tauri IPC commands (`src/bindings.ts`) and machine-readable CLI JSON responses.

use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RequirementStage {
    Todo,
    Ing,
    Done,
}

impl RequirementStage {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Ing => "ing",
            Self::Done => "done",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LinkKind {
    LocalFile,
    ExternalUrl,
    BlockedUnsafe,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RequirementLink {
    pub label: String,
    pub target: String,
    pub source_file: String,
    pub kind: LinkKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RequirementTodoItem {
    pub text: String,
    pub done: bool,
    pub source_file: String,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeEntry {
    pub repo_name: String,
    pub main_repo_raw: String,
    pub main_repo_path: Option<String>,
    pub worktree_raw: String,
    pub worktree_path: Option<String>,
    pub expected_branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_upstream: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeValidationKind {
    Ok,
    MissingPath,
    NotGitRepo,
    PointsToMainRepo,
    BranchDrift,
    DuplicatePath,
    UnsafePath,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeRuntimeStatus {
    pub repo_name: String,
    pub expected_branch: String,
    pub actual_branch: Option<String>,
    pub head_oid: Option<String>,
    pub worktree_path: String,
    pub main_repo_path: Option<String>,
    pub purpose: Option<String>,
    pub validation: WorktreeValidationKind,
    pub validation_message: Option<String>,
    pub dirty_count: u32,
    pub staged_count: u32,
    pub unstaged_count: u32,
    pub untracked_count: u32,
    pub conflicted_count: u32,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RequirementSummary {
    pub req_id: Option<String>,
    pub req_url: Option<String>,
    pub req_label: Option<String>,
    pub short_name: String,
    pub stage: RequirementStage,
    pub read_only: bool,
    pub dir_path: String,
    pub status: Option<String>,
    pub last_activity: Option<String>,
    pub completed_at: Option<String>,
    pub completion_mode: Option<String>,
    pub worktree_count: u32,
    pub open_todo_count: u32,
    pub done_todo_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RequirementDetail {
    pub summary: RequirementSummary,
    pub group_name: String,
    pub links: Vec<RequirementLink>,
    pub todos: Vec<RequirementTodoItem>,
    pub verification_notes: Vec<String>,
    pub worktrees: Vec<WorktreeRuntimeStatus>,
    pub blocking_errors: Vec<String>,
    pub checklist_path: Option<String>,
    pub checklist_exists: bool,
    pub checklist_auto_sync: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum BaseSourceKind {
    UserConfirmed,
    GitConfigMyDiffBase,
    TmpMyDiffBase,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum BaseHealthStatus {
    Valid,
    Unconfigured,
    MissingRef,
    Stale,
    Conflict,
    AmbiguousMergeAttribution,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BaseCandidate {
    pub ref_name: String,
    pub oid: String,
    pub kind: String,
    pub is_shared_baseline: bool,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PersonalBaseInfo {
    pub repo_root: String,
    pub repo_name: String,
    pub branch: Option<String>,
    pub head_oid: Option<String>,
    pub source: BaseSourceKind,
    pub status: BaseHealthStatus,
    pub status_message: String,
    pub effective_base_ref: Option<String>,
    pub effective_base_oid: Option<String>,
    pub confirmed_head_oid: Option<String>,
    pub scope_description: String,
    pub attribution_warnings: Vec<String>,
    pub candidates: Vec<BaseCandidate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DiffChangeStatus {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiffHunkRange {
    pub kind: String,
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFunctionSummary {
    pub symbol_id: String,
    pub display_name: String,
    pub full_signature: String,
    pub kind: String,
    pub side: String,
    pub new_start_line: Option<u32>,
    pub new_end_line: Option<u32>,
    pub old_start_line: Option<u32>,
    pub old_end_line: Option<u32>,
    pub hunk_count: u32,
    pub added_lines: u32,
    pub removed_lines: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PersonalDiffFile {
    pub repo_root: String,
    pub rel_path: String,
    pub abs_path: String,
    pub old_rel_path: Option<String>,
    pub old_abs_path: Option<String>,
    pub status: DiffChangeStatus,
    pub in_commits: bool,
    pub in_staged: bool,
    pub in_unstaged: bool,
    pub in_untracked: bool,
    pub in_unsaved_buffer: bool,
    pub added_lines: u32,
    pub removed_lines: u32,
    pub first_target_side: String,
    pub first_target_line: u32,
    pub hunks: Vec<DiffHunkRange>,
    pub functions: Vec<ChangedFunctionSummary>,
    pub attribution: ChangeAttribution,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoPersonalDiff {
    pub base_info: PersonalBaseInfo,
    pub files: Vec<PersonalDiffFile>,
    pub total_added: u32,
    pub total_removed: u32,
    pub committed_count: u32,
    pub staged_count: u32,
    pub unstaged_count: u32,
    pub untracked_count: u32,
    pub deleted_count: u32,
    pub renamed_count: u32,
    pub unsaved_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CrStatus {
    Pending,
    Modifying,
    ModifiedPendingReview,
    Approved,
    Excluded,
}

impl CrStatus {
    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::Pending => "待审",
            Self::Modifying => "修改中",
            Self::ModifiedPendingReview => "已改待复核",
            Self::Approved => "已通过",
            Self::Excluded => "已排除",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RiskLane {
    Red,
    Yellow,
    Green,
}

impl RiskLane {
    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::Red => "红道",
            Self::Yellow => "黄道",
            Self::Green => "绿道",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CrIssue {
    pub id: String,
    pub message: String,
    pub severity: String,
    pub created_at: String,
    pub resolved: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CrGateItem {
    pub id: String,
    pub title: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CrItem {
    pub item_id: String,
    pub order_index: u32,
    pub repo_name: String,
    pub repo_root: String,
    pub rel_path: String,
    pub abs_path: String,
    pub old_abs_path: Option<String>,
    pub file_status: DiffChangeStatus,
    pub base_ref: String,
    pub base_oid: String,
    pub full_signature: String,
    pub display_title: String,
    pub symbol_kind: String,
    pub target_side: String,
    pub new_start_line: Option<u32>,
    pub new_end_line: Option<u32>,
    pub old_start_line: Option<u32>,
    pub old_end_line: Option<u32>,
    pub hunk_count: u32,
    pub added_lines: u32,
    pub removed_lines: u32,
    pub lane: RiskLane,
    pub risk_reasons: Vec<String>,
    pub checkpoints: Vec<String>,
    pub evidence_refs: Vec<String>,
    pub status: CrStatus,
    pub sub_note: Option<String>,
    pub exclude_reason: Option<String>,
    pub invalidation_reason: Option<String>,
    pub issues: Vec<CrIssue>,
    pub agent_notes: Vec<AgentWritebackRecord>,
    pub call_rank: u32,
    pub calls_out: Vec<String>,
    pub called_by: Vec<String>,
    pub body_fingerprint: String,
    pub dependency_fingerprint: String,
    pub human_signed_in_checklist: bool,
    pub can_approve: bool,
    pub approve_block_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModificationRequest {
    pub request_id: String,
    pub item_id: String,
    pub repo_root: String,
    pub rel_path: String,
    pub full_signature: String,
    pub instruction: String,
    pub status: String,
    pub created_at: String,
    pub completed_at: Option<String>,
    pub handled_by_agent: Option<String>,
    pub writeback_note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentWritebackRecord {
    pub agent_id: String,
    pub task_id: Option<String>,
    pub request_id: Option<String>,
    pub note: String,
    pub files: Vec<String>,
    pub file_hashes: Vec<(String, String)>,
    pub timestamp: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AttributionSource {
    Unchanged,
    AgentWriteback,
    LocalUnknown,
    ConflictAfterAgent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChangeAttribution {
    pub source: AttributionSource,
    pub label: String,
    pub agent_id: Option<String>,
    pub task_id: Option<String>,
    pub recorded_at: Option<String>,
    pub current_hash: Option<String>,
    pub recorded_hash: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CrChecklistInfo {
    pub path: Option<String>,
    pub exists: bool,
    pub auto_sync_enabled: bool,
    pub read_only_reason: Option<String>,
    pub has_auto_state_block: bool,
    pub last_sync_error: Option<String>,
    pub human_signed_count: u32,
    pub parsed_business_rules: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CrSessionState {
    pub req_key: String,
    pub sort_mode: String,
    pub current_item_id: Option<String>,
    pub items: Vec<CrItem>,
    pub gates: Vec<CrGateItem>,
    pub gate_all_passed: bool,
    pub repo_evidences: Vec<RepoEvidenceStatus>,
    pub modification_queue: Vec<ModificationRequest>,
    pub checklist: CrChecklistInfo,
    pub counts: CrStatusCounts,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CrStatusCounts {
    pub total: u32,
    pub pending: u32,
    pub modifying: u32,
    pub modified_pending_review: u32,
    pub approved: u32,
    pub excluded: u32,
    pub red: u32,
    pub yellow: u32,
    pub green: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LiveViewState {
    pub window_label: String,
    pub project_root: Option<String>,
    pub active_file: Option<String>,
    pub active_line: Option<u32>,
    pub active_signature: Option<String>,
    pub view_kind: String,
    pub diff_base: Option<String>,
    pub diff_side: Option<String>,
    pub diff_line: Option<u32>,
    pub diff_mode: Option<String>,
    pub reveal_token: Option<u64>,
    pub revealed_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NavigateResult {
    pub accepted: bool,
    pub revealed: bool,
    pub reveal_status: String,
    pub request_token: u64,
    pub target_window: String,
    pub target_project: String,
    pub target_file: String,
    pub target_signature: String,
    pub target_mode: String,
    pub target_base: Option<String>,
    pub target_side: String,
    pub target_line: u32,
    pub actual_view: Option<LiveViewState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchContextSnapshot {
    pub records_root: Option<String>,
    pub active_requirement: Option<RequirementSummary>,
    pub worktrees: Vec<WorktreeRuntimeStatus>,
    pub bases: Vec<PersonalBaseInfo>,
    pub live_view: Option<LiveViewState>,
    pub cr_counts: CrStatusCounts,
    pub current_cr_item_id: Option<String>,
    pub pending_queue_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum EdgeCertainty {
    Resolved,
    AmbiguousCandidates,
    Unresolved,
    CycleDetected,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CallTargetCandidate {
    pub repo_name: String,
    pub repo_root: String,
    pub file_path: String,
    pub line: u32,
    pub full_signature: String,
    pub kind: String,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CallChainNode {
    pub id: String,
    pub depth: u32,
    pub repo_name: String,
    pub repo_root: String,
    pub file_path: String,
    pub line: u32,
    pub full_signature: String,
    pub kind: String,
    pub edge_label: String,
    pub certainty: EdgeCertainty,
    pub note: Option<String>,
    pub sql_preview: Option<String>,
    pub candidates: Vec<CallTargetCandidate>,
    pub children: Vec<CallChainNode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JavaEntryPoint {
    pub repo_name: String,
    pub repo_root: String,
    pub file_path: String,
    pub line: u32,
    pub full_signature: String,
    pub entry_kind: String,
    pub route_or_service: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InterfaceDraft {
    pub protocol: String,
    pub entry_signature: String,
    pub file_path: String,
    pub line: u32,
    pub title: String,
    pub method_or_rpc: String,
    pub endpoint_or_interface: String,
    pub http_draft: Option<String>,
    pub curl_draft: Option<String>,
    pub dubbo_draft: Option<String>,
    pub unknown_fields: Vec<String>,
    pub offline_notice: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceFileEntry {
    pub rel_path: String,
    pub abs_path: String,
    pub category: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub preview: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RepoEvidenceVerdict {
    Verified,
    Missing,
    Unattributed,
    StaleCommit,
    StaleLocalChanges,
    FailedOrIncomplete,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoEvidenceStatus {
    pub repo_name: String,
    pub repo_root: String,
    pub head_oid: Option<String>,
    pub reviewed_snapshot_hash: String,
    pub has_local_logic_changes_after_head: bool,
    pub has_cr_items: bool,
    pub verdict: RepoEvidenceVerdict,
    pub can_approve_new: bool,
    pub status_label: String,
    pub reason: String,
    pub matched_run_ids: Vec<String>,
    pub optional_notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentRunEvidence {
    pub environment: String,
    pub run_id: String,
    pub dir_path: String,
    pub recorded_time: Option<String>,
    pub build_version: Option<String>,
    pub commit_sha: Option<String>,
    pub snapshot_hash: Option<String>,
    pub attributed_repos: Vec<String>,
    pub unattributed: bool,
    pub status_label: String,
    pub stale: bool,
    pub stale_reason: Option<String>,
    pub missing_categories: Vec<String>,
    pub optional_missing_categories: Vec<String>,
    pub files: Vec<EvidenceFileEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeEvidenceOverview {
    pub environments_dir: String,
    pub runs: Vec<EnvironmentRunEvidence>,
    pub repo_statuses: Vec<RepoEvidenceStatus>,
    pub missing_notice: Option<String>,
    pub offline_only_notice: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoArchiveCheck {
    pub repo_name: String,
    pub repo_root: String,
    pub branch: Option<String>,
    pub head_oid: Option<String>,
    pub dirty_files: Vec<String>,
    pub untracked_files: Vec<String>,
    pub push_status: String,
    pub merge_status: String,
    pub tmp_diff_bases: Vec<String>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArchivePrecheckReport {
    pub req_id: Option<String>,
    pub short_name: String,
    pub stage: RequirementStage,
    pub ready_to_archive: bool,
    pub read_only_notice: String,
    pub repos: Vec<RepoArchiveCheck>,
    pub incomplete_cr_count: u32,
    pub pending_queue_count: u32,
    pub open_todo_count: u32,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchOverviewPayload {
    pub records_root: Option<String>,
    pub requirements: Vec<RequirementSummary>,
    pub active: Option<RequirementDetail>,
    pub diffs: Vec<RepoPersonalDiff>,
    pub cr: Option<CrSessionState>,
    pub evidence: Option<RuntimeEvidenceOverview>,
    pub precheck: Option<ArchivePrecheckReport>,
}
