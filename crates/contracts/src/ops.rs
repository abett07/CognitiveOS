//! Typed contracts for §10.1 Degraded-Operation Health and §16.1–16.3 Inbox, Today & Review Queue.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{sha256_hex, TaskStatus};

pub const ACTIVE_PROTOCOL_VERSION: u32 = 1;

/// Capability a worker registers when it runs with neural inference disabled (`--no-llm`).
/// Such a worker reports `model_ready == false` by design, yet stays claim-eligible for
/// tasks it can satisfy classically (M-12 / H-01).
pub const NO_LLM_CAPABILITY: &str = "inference.no_llm";

/// Default `required_capability` assigned to tasks at submission (see migration 0002).
/// It records no per-task neural requirement: a No-LLM worker satisfies it classically,
/// and execution still fails closed (capability-gap detection) if a leased task turns
/// out to need neural inference (M-12).
pub const SYSTEM2_CAPABILITY: &str = "inference.system2";

// --- §10.1 Node Health & Degraded Operation ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerRegistration {
    pub worker_id: String,
    pub protocol_version: u32,
    pub capabilities: Vec<String>,
    pub model_ready: bool,
    pub suspended_reason: Option<String>,
    pub free_storage_bytes: u64,
    pub sampled_at_ms: i64,
    pub heartbeat_ttl_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeHealthView {
    pub node_id: String,
    pub role: String,
    pub reachable: bool,
    pub active_protocol_version: u32,
    pub protocol_compatible: bool,
    pub compatibility_reason: Option<String>,
    pub capabilities: Vec<String>,
    pub model_ready: bool,
    pub suspended_reason: Option<String>,
    pub free_storage_bytes: u64,
    pub sampled_at_ms: i64,
    pub sample_stale: bool,
    pub last_contact_ms: i64,
    pub heartbeat_expires_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupHealthView {
    pub last_backup_at_ms: Option<i64>,
    pub last_backup_path: Option<String>,
    pub last_backup_sha256: Option<String>,
    /// Recorded separately from newest backup timestamp (§10.1).
    pub last_restore_drill_at_ms: Option<i64>,
    pub last_restore_drill_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemHealthSnapshot {
    pub generated_at_ms: i64,
    pub controller_protocol_version: u32,
    pub schema_version: i64,
    pub failed_migration_version: Option<i64>,
    pub failed_migration_reason: Option<String>,
    pub global_pause_active: bool,
    pub global_pause_reason: Option<String>,
    pub optional_indexing_paused: bool,
    pub storage_reserve_reason: Option<String>,
    pub queued_by_capability: BTreeMap<String, usize>,
    pub backup: BackupHealthView,
    pub nodes: Vec<NodeHealthView>,
}

// --- §16.1 Offline Inbox & Commitment Capture ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureInboxRequest {
    pub request_id: String,
    pub raw_text: String,
    pub source: String,
    pub scope: String,
    pub url_ref: Option<String>,
    pub owner_timezone: String,
}

impl CaptureInboxRequest {
    pub fn canonical_sha256(&self) -> String {
        let joined = format!(
            "{}\0{}\0{}\0{}\0{}",
            self.raw_text,
            self.source,
            self.scope,
            self.url_ref.as_deref().unwrap_or(""),
            self.owner_timezone
        );
        sha256_hex(joined.as_bytes())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxItem {
    pub inbox_id: String,
    pub request_id: String,
    pub raw_text: String,
    pub source: String,
    pub scope: String,
    pub url_ref: Option<String>,
    pub status: String,
    pub proposed_title: String,
    pub proposed_local_date: Option<String>,
    pub date_ambiguous: bool,
    pub linked_commitment_id: Option<String>,
    pub captured_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmCommitmentRequest {
    pub confirm_request_id: String,
    pub inbox_id: String,
    pub title: String,
    pub due_local_date: Option<String>,
    pub due_at_ms: Option<i64>,
    pub is_all_day: bool,
    pub timezone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitmentRecord {
    pub commitment_id: String,
    pub origin_inbox_id: String,
    pub origin_raw_text: String,
    pub title: String,
    pub due_local_date: Option<String>,
    pub due_at_ms: Option<i64>,
    pub is_all_day: bool,
    pub timezone: String,
    pub scope: String,
    pub status: String,
    pub outcome_note: Option<String>,
    pub version: i64,
    pub created_at_ms: i64,
    pub completed_at_ms: Option<i64>,
}

// --- §16.2 Today View & Recurring Reminders ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringReminderSpec {
    pub reminder_id: String,
    pub title: String,
    pub scope: String,
    pub timezone: String,
    pub local_hour: u8,
    pub local_minute: u8,
    /// `shift_forward` (default) or `skip`
    pub skipped_hour_policy: String,
    /// `first_occurrence` (default) or `second_occurrence`
    pub repeated_hour_policy: String,
    /// `single_digest` (default) or `latest_only`
    pub catchup_policy: String,
    pub quiet_start_hour: Option<u8>,
    pub quiet_end_hour: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderTickOutcome {
    pub delivered_occurrences: Vec<String>,
    pub quiet_deferred_occurrences: Vec<String>,
    pub catchup_digest: Option<CatchupDigest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatchupDigest {
    pub digest_batch_id: String,
    pub occurrence_keys: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderOccurrenceView {
    pub occurrence_key: String,
    pub reminder_id: String,
    pub title: String,
    pub local_date: String,
    pub scheduled_due_ms: i64,
    pub snoozed_until_ms: Option<i64>,
    pub delivery_state: String,
    pub completion_state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayEntry {
    pub item_id: String,
    pub item_kind: String,
    pub title: String,
    pub due_sort_ms: Option<i64>,
    pub due_display: Option<String>,
    pub reason_shown: String,
    pub next_action: String,
    pub source_refreshed_at_ms: i64,
    /// Originating Inbox item for commitment rows, so the dashboard can link the
    /// Today row back to its underlying record (DOT-QA-003). `None` for reminders
    /// and task rows. Defaulted so older serialized views still parse.
    #[serde(default)]
    pub origin_inbox_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayView {
    pub generated_at_ms: i64,
    pub owner_local_date: String,
    pub scheduled_items: Vec<TodayEntry>,
    pub undated_items: Vec<TodayEntry>,
    pub daily_briefing_text: String,
}

// --- §16.3 Actionable Needs Review Queue ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewCategory {
    MockAts,
    PendingApproval,
    UncertainOutcome,
    DisputedMemoryFact,
    BlockedWorkerCapability,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewQueueItem {
    pub review_id: String,
    pub category: ReviewCategory,
    pub version: i64,
    pub triggering_goal_id: Option<String>,
    pub source_ref: String,
    pub summary: String,
    pub observed_at_ms: i64,
    pub destination: Option<String>,
    pub valid_choices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_digest_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision_kind", rename_all = "snake_case")]
pub enum ReviewDecisionRequest {
    DecideApproval {
        approval_id: String,
        expected_version: i64,
        approve: bool,
        current_action_digest: String,
        decided_by: String,
    },
    HandleUncertainOutcome {
        task_id: String,
        expected_version: i64,
        /// `dismiss_notice` or `leave_unresolved` — NEVER re-submits external action!
        action: String,
        decided_by: String,
    },
    ResolveDisputedMemory {
        topic_key: String,
        expected_version: i64,
        selected_or_corrected_statement: String,
        decided_by: String,
    },
    RerouteOrCancelTask {
        task_id: String,
        expected_version: i64,
        /// `wait`, `cancel`, or `select_fallback`
        action: String,
        fallback_capability: Option<String>,
        decided_by: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDecisionResult {
    pub committed: bool,
    pub current_state_note: String,
    pub task_status: Option<TaskStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeedsReviewView {
    pub generated_at_ms: i64,
    pub items: Vec<ReviewQueueItem>,
}

// --- Phase 2 slice A: task create/list, commitment actions, dedicated approvals API ---

/// Owner-submitted task creation (Phase 2 slice A). Only `classify_note`
/// is executable by the worker today: the executive's single non-chat
/// action type is `WriteClassificationArtifact`, so any other `goal_kind`
/// would queue a task no worker can ever complete honestly. The
/// restriction is enforced in `ControllerService::create_task`, not just
/// at the HTTP layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateTaskRequest {
    pub request_id: String,
    pub title: String,
    pub goal_kind: String,
    pub input_text: String,
    pub input_ref: Option<String>,
    pub scope: String,
    pub priority: i32,
}

/// The latest durable transition recorded for a task in `task_history`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskEventSummary {
    pub from_status: Option<String>,
    pub to_status: String,
    pub reason: Option<String>,
    pub recorded_at_ms: i64,
}

/// One row of `GET /v1/tasks`: the durable task plus its human-readable
/// title, current state, last meaningful event, related goal, and the
/// pending approval that gates it (if any).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskListItem {
    pub task_id: String,
    pub goal_id: String,
    pub task_kind: String,
    pub title: String,
    pub scope: String,
    pub status: TaskStatus,
    pub status_reason: Option<String>,
    pub version: i64,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub last_event: Option<TaskEventSummary>,
    pub required_approval_id: Option<String>,
}

/// One row of `GET /v1/approvals`: the durable approval row plus its
/// related goal and whether it is already past its server-time expiry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRecord {
    pub approval_id: String,
    pub task_id: String,
    pub goal_id: Option<String>,
    pub action_type: String,
    pub schema_version: i64,
    pub target_ref: String,
    pub action_digest_sha256: String,
    pub scope: String,
    pub allowed_effects: i64,
    pub consumed_effects: i64,
    pub issued_by: String,
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
    pub approval_state: String,
    pub review_version: i64,
    pub revoked_at_ms: Option<i64>,
    pub revocation_reason: Option<String>,
    pub is_expired: bool,
}

/// Owner decision on a pending approval (Phase 2 slice A). `Defer` leaves
/// the request `pending_review` and records the deferral; it never
/// approves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Approve,
    Reject,
    Defer,
}

/// Outcome of a dedicated approval decision. `committed: false` is the
/// optimistic-concurrency answer (stale `expected_version`), mirroring
/// `ReviewDecisionResult`; already-decided, expired, and digest-mismatched
/// approvals are errors, not `committed: false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalDecisionResult {
    pub approval_id: String,
    pub approval_state: String,
    pub review_version: i64,
    pub task_status: Option<TaskStatus>,
    pub committed: bool,
    pub note: String,
}

/// One row of `GET /v1/notifications` (Phase 2 slice B). `read` is derived
/// from the stored status (`acknowledged`); the store carries no priority
/// and no related task/goal, so those are absent here rather than invented.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationItem {
    pub notification_id: String,
    pub scope: String,
    pub title: String,
    pub body: String,
    pub status: String,
    pub read: bool,
    pub created_at_ms: i64,
    pub acked_at_ms: Option<i64>,
    /// Server time of the dismiss (Phase 3 slice A); `None` unless
    /// `status == "dismissed"`.
    pub dismissed_at_ms: Option<i64>,
}
