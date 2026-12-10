//! Shared typed contracts, state transitions, digests, and errors (§8, §9, §15).

pub mod ops;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const ARTIFACT_SCHEMA_VERSION: u32 = 1;
pub const ACTION_SCHEMA_VERSION: u32 = 1;

/// Closed enum for §8.1 note classification slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteCategory {
    Project,
    Reminder,
    Other,
}

impl NoteCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Reminder => "reminder",
            Self::Other => "other",
        }
    }
}

/// Strict structured inference output (§8.1 Case 4: unknown category or extra fields rejected).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteClassificationOutput {
    pub category: NoteCategory,
}

/// Durable task lifecycle states (§8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    Leased,
    Planning,
    AwaitingApproval,
    Executing,
    Verifying,
    Completed,
    RetryWait,
    Blocked,
    Failed,
    Cancelled,
    UnknownOutcome,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Leased => "leased",
            Self::Planning => "planning",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Executing => "executing",
            Self::Verifying => "verifying",
            Self::Completed => "completed",
            Self::RetryWait => "retry_wait",
            Self::Blocked => "blocked",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::UnknownOutcome => "unknown_outcome",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ContractError> {
        match raw {
            "queued" => Ok(Self::Queued),
            "leased" => Ok(Self::Leased),
            "planning" => Ok(Self::Planning),
            "awaiting_approval" => Ok(Self::AwaitingApproval),
            "executing" => Ok(Self::Executing),
            "verifying" => Ok(Self::Verifying),
            "completed" => Ok(Self::Completed),
            "retry_wait" => Ok(Self::RetryWait),
            "blocked" => Ok(Self::Blocked),
            "failed" => Ok(Self::Failed),
            "cancelled" => Ok(Self::Cancelled),
            "unknown_outcome" => Ok(Self::UnknownOutcome),
            other => Err(ContractError::InvalidState(other.to_string())),
        }
    }
}

/// Operator request to create a durable goal (§8.1, §8.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmitGoalRequest {
    pub request_id: String,
    pub owner: String,
    pub scope: String,
    pub goal_kind: String,
    pub input_ref: String,
    pub input_bytes: Vec<u8>,
    pub priority: i32,
}

impl SubmitGoalRequest {
    pub fn input_sha256(&self) -> String {
        sha256_hex(&self.input_bytes)
    }

    /// Canonical request digest binding scope, kind, input reference, and exact input bytes.
    pub fn canonical_request_sha256(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.owner.as_bytes());
        hasher.update(b"\0");
        hasher.update(self.scope.as_bytes());
        hasher.update(b"\0");
        hasher.update(self.goal_kind.as_bytes());
        hasher.update(b"\0");
        hasher.update(self.input_ref.as_bytes());
        hasher.update(b"\0");
        hasher.update(&self.input_bytes);
        hex::encode(hasher.finalize())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalSummary {
    pub goal_id: String,
    pub task_id: String,
    pub request_id: String,
    pub scope: String,
    pub input_ref: String,
    pub input_sha256: String,
    pub goal_status: String,
    pub task_status: TaskStatus,
    pub status_reason: Option<String>,
    pub category: Option<String>,
    pub result_artifact_ref: Option<String>,
    pub result_digest_sha256: Option<String>,
    pub backend_id: Option<String>,
    pub lease_generation: i64,
    pub attempt_count: i64,
    /// Durable `goals.created_at_ms` (DOT-QA-011): lets exporters render canonical,
    /// byte-stable frontmatter instead of stamping the export wall-clock time.
    #[serde(default)]
    pub created_at_ms: i64,
}

/// Outcome of an owner-initiated task cancellation (RQ-29, Phase 1 slice A).
/// `already_terminal` is true when the task was already in a terminal state
/// (`completed`, `failed`, `cancelled`, `unknown_outcome`) and nothing changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCancelOutcome {
    pub task_id: String,
    pub goal_id: String,
    pub previous_status: TaskStatus,
    pub task_status: TaskStatus,
    pub already_terminal: bool,
}

/// Goal kind for tasks created from a thread owner message (Phase 1 slice A/B).
/// The worker dispatches these through the thread-reply path, not the note
/// classification path.
pub const THREAD_MESSAGE_GOAL_KIND: &str = "thread_message";

/// Metacognitive telemetry category for thread-reply executions
/// (Phase 1 slice D). Thread replies are recorded under this category, never
/// under `note_classification`: the two executions have different correctness
/// semantics and must not share calibration.
pub const THREAD_REPLY_TASK_CATEGORY: &str = "thread_reply";

/// Request mode for a thread send (Phase 1 slice B, backend only). A mode
/// maps only to contracts that actually exist: `Ask` / `Research` / `Work` /
/// `Auto` are executable; `Automate` creates a routine DRAFT only (Phase 3
/// slice A -- never activates it, never schedules anything); `Learn` is
/// honestly unavailable (no learning backend exists yet) and must be rejected
/// at intake and failed closed by the worker. A mode never grants permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadMode {
    Ask,
    Research,
    Work,
    Automate,
    Learn,
    Auto,
}

impl ThreadMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Research => "research",
            Self::Work => "work",
            Self::Automate => "automate",
            Self::Learn => "learn",
            Self::Auto => "auto",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ContractError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ask" => Ok(Self::Ask),
            "research" => Ok(Self::Research),
            "work" => Ok(Self::Work),
            "automate" => Ok(Self::Automate),
            "learn" => Ok(Self::Learn),
            "auto" => Ok(Self::Auto),
            other => Err(ContractError::InvalidState(format!(
                "unknown thread mode '{other}' (expected ask, research, work, automate, learn, or auto)"
            ))),
        }
    }

    /// Whether the mode maps to a contract that exists after this slice.
    /// `Automate` became available in Phase 3 slice A (routine drafts only);
    /// `Learn` still has no backend.
    pub fn is_available(self) -> bool {
        !matches!(self, Self::Learn)
    }

    /// Honest reason for an unavailable mode; `None` when available.
    pub fn unavailable_reason(self) -> Option<&'static str> {
        match self {
            Self::Learn => Some(
                "mode 'learn' is not available: no learning backend exists yet, so nothing can be taught or retained as a skill",
            ),
            _ => None,
        }
    }

    /// Honest reason when a mode cannot drive a thread reply in the worker;
    /// `None` when the mode may drive a reply. `Automate` creates a routine
    /// draft at intake and never submits a task, so a task carrying it must
    /// fail closed here (defense in depth against stale/foreign tasks);
    /// `Learn` has no backend. This is separate from `unavailable_reason`
    /// (intake gating): intake accepts `Automate`, the worker never executes
    /// it as a reply.
    pub fn reply_unavailable_reason(self) -> Option<String> {
        match self {
            Self::Automate => Some(
                "mode 'automate' is not available for thread replies: automate creates a routine draft at intake and never submits a reply task".to_string(),
            ),
            Self::Learn => Some(
                "mode 'learn' is not available: no learning backend exists yet, so nothing can be taught or retained as a skill".to_string(),
            ),
            _ => None,
        }
    }
}

/// One message of thread history handed to the reply worker (Phase 1 slice B).
/// Roles are the stored `owner` / `assistant` / `system` roles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadHistoryMessage {
    pub role: String,
    pub content: String,
}

/// One retrieved context item for a thread reply (Phase 1 slice B).
/// `provenance` is the honest label shown to the user: `local memory` for
/// facts the owner stored locally, `imported docs` for owner-imported
/// documents/artifacts. `source_kind` carries the stored detail
/// (`owner_confirmed`, `model_inferred`, `tool_verified`,
/// `untrusted_external`, or the universal-search entity kind).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetrievedContextItem {
    pub provenance: String,
    pub source_kind: String,
    pub source_ref: String,
    pub snippet: String,
}

/// Everything the worker needs to answer a `thread_message` task
/// (Phase 1 slice B): the originating thread, the mode, the thread history
/// up to and including the source message, and the retrieval hits that were
/// found for it (possibly empty — never fabricated).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadReplyContext {
    pub task_id: String,
    pub goal_id: String,
    pub thread_id: String,
    pub scope: String,
    pub source_message_id: String,
    pub mode: ThreadMode,
    pub history: Vec<ThreadHistoryMessage>,
    pub retrieval: Vec<RetrievedContextItem>,
}

/// A finished assistant reply ready to be persisted (Phase 1 slice B).
/// `retrieval` is the exact set of items the reply was generated from, so
/// the controller can record provenance alongside the reply in one
/// transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadReplyCompletion {
    pub reply_text: String,
    pub backend_id: String,
    pub retrieval: Vec<RetrievedContextItem>,
}

/// An assistant message appended to a thread for a task (Phase 1 slice B).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadReplyMessage {
    pub message_id: String,
    pub thread_id: String,
    pub role: String,
    pub content: String,
    pub model_id: Option<String>,
    pub created_at_ms: i64,
}

/// Active lease handed to an authenticated worker (§8.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeasedTask {
    pub attempt_id: String,
    pub task_id: String,
    pub goal_id: String,
    pub task_kind: String,
    pub scope: String,
    pub input_ref: String,
    pub input_sha256: String,
    pub input_payload: Option<Vec<u8>>,
    pub lease_generation: i64,
    pub deadline_ms: i64,
}

/// Closed set of deterministic tool actions (§11, §15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionType {
    WriteClassificationArtifact,
}

impl ActionType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WriteClassificationArtifact => "write_classification_artifact",
        }
    }
}

/// Canonical arguments bound into an immutable approval digest (§8.2, §15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteArtifactArgs {
    pub goal_id: String,
    pub task_id: String,
    pub source_ref: String,
    pub source_sha256: String,
    pub category: NoteCategory,
    pub backend_id: String,
    pub is_test_fake: bool,
}

/// Proposed action sent by worker to controller for deterministic policy evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedAction {
    pub task_id: String,
    pub attempt_id: String,
    pub lease_generation: i64,
    pub scope: String,
    pub action_type: ActionType,
    pub schema_version: u32,
    pub args: WriteArtifactArgs,
    pub target_path: String,
}

impl ProposedAction {
    pub fn normalized_args_json(&self) -> Result<String, ContractError> {
        serde_json::to_string(&self.args).map_err(|e| ContractError::Serialization(e.to_string()))
    }

    pub fn action_digest_sha256(&self) -> Result<String, ContractError> {
        let args_json = self.normalized_args_json()?;
        let mut hasher = Sha256::new();
        hasher.update(self.action_type.as_str().as_bytes());
        hasher.update(b"\0");
        hasher.update(self.schema_version.to_be_bytes());
        hasher.update(b"\0");
        hasher.update(self.scope.as_bytes());
        hasher.update(b"\0");
        hasher.update(args_json.as_bytes());
        hasher.update(b"\0");
        hasher.update(self.target_path.as_bytes());
        Ok(hex::encode(hasher.finalize()))
    }

    /// Stable effect key across retry attempts of the same logical task action (§8.2).
    pub fn stable_effect_key(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.task_id.as_bytes());
        hasher.update(b"\0");
        hasher.update(self.action_type.as_str().as_bytes());
        hasher.update(b"\0");
        hasher.update(self.target_path.as_bytes());
        format!("eff-{}", &hex::encode(hasher.finalize())[..24])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuedApproval {
    pub approval_id: String,
    pub task_id: String,
    pub effect_key: String,
    pub action_digest_sha256: String,
    pub target_ref: String,
    pub expires_at_ms: i64,
}

/// Published local artifact written atomically into the per-task sandbox directory (§8.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassificationArtifact {
    pub schema_version: u32,
    pub goal_id: String,
    pub task_id: String,
    pub source_ref: String,
    pub source_sha256: String,
    pub category: NoteCategory,
    pub backend_id: String,
    pub is_test_fake: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedEffectEvidence {
    pub effect_key: String,
    pub approval_id: String,
    pub action_digest_sha256: String,
    pub artifact_path: String,
    pub artifact_sha256: String,
    pub category: NoteCategory,
    pub backend_id: String,
    pub adopted_from_prior_attempt: bool,
    pub verifier_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContractErrorWire {
    ConflictingRequestId { request_id: String },
    StaleLeaseGeneration { got: i64 },
    LeaseExpired { deadline_ms: i64, now_ms: i64 },
    PolicyDenied { reason: String },
    GlobalPauseActive { reason: String },
    ApprovalInvalid { approval_id: String, reason: String },
    MalformedInference { attempts: u32, reason: String },
    AmbiguousEffect { effect_key: String, reason: String },
    SandboxViolation(String),
    NotFound(String),
    InvalidState(String),
    Serialization(String),
    Storage(String),
    Unauthorized(String),
}

#[derive(Debug, Error, PartialEq, Eq, Clone, Serialize, Deserialize)]
pub enum ContractError {
    #[error("conflicting payload for existing request_id '{request_id}'")]
    ConflictingRequestId { request_id: String },

    #[error("stale or mismatched lease generation (expected active generation, got {got})")]
    StaleLeaseGeneration { got: i64 },

    #[error("lease expired at {deadline_ms} ms (now {now_ms} ms)")]
    LeaseExpired { deadline_ms: i64, now_ms: i64 },

    #[error("policy denied action: {reason}")]
    PolicyDenied { reason: String },

    #[error("global pause active: {reason}")]
    GlobalPauseActive { reason: String },

    #[error("approval '{approval_id}' invalid at effect boundary: {reason}")]
    ApprovalInvalid { approval_id: String, reason: String },

    #[error("malformed inference output after {attempts} attempt(s): {reason}")]
    MalformedInference { attempts: u32, reason: String },

    #[error("ambiguous external/local effect for '{effect_key}': {reason}")]
    AmbiguousEffect { effect_key: String, reason: String },

    #[error("sandbox or verification violation: {0}")]
    SandboxViolation(String),

    #[error("entity not found: {0}")]
    NotFound(String),

    #[error("invalid durable state '{0}'")]
    InvalidState(String),

    #[error("serialization error: {0}")]
    Serialization(String),

    #[error("storage or IO error: {0}")]
    Storage(String),

    #[error("unauthorized transport request: {0}")]
    Unauthorized(String),
}

/// Transport-agnostic controller boundary implemented by both in-process `ControllerService`
/// and authenticated two-node `RemoteControllerClient` (§10).
pub const TABLE_SKILL_NAME: &str = "table_to_xlsx_extractor";
pub const TABLE_SKILL_VERSION: &str = "builtin-table-v1";
pub const TABLE_SKILL_RECIPE: &str = "table-to-xlsx/v1:extract pipe-or-csv; encode OOXML; validate worksheet";

/// Capability, version, and candidate id of the bounded-synthesized expense-table
/// normalizer (single continuous run, P2). The program is data stored on the candidate
/// (`artifact_content_json`) and bound by `artifact_digest_sha256`; the worker and the
/// controller only execute it when that digest matches exactly.
pub const SYNTH_TABLE_CAPABILITY: &str = "expense_table_normalize_to_xlsx";
pub const SYNTH_TABLE_VERSION: &str = "synth-v1";
pub const SYNTH_TABLE_CANDIDATE_ID: &str = "synth-expense-normalizer-v1";

pub trait ControllerEndpoint {
    fn claim_next_task(
        &mut self,
        worker_id: &str,
        lease_duration_ms: i64,
        now_ms: i64,
    ) -> Result<Option<LeasedTask>, ContractError>;

    fn heartbeat(
        &mut self,
        task_id: &str,
        attempt_id: &str,
        lease_generation: i64,
        checkpoint: &str,
        extend_ms: i64,
        now_ms: i64,
    ) -> Result<i64, ContractError>;

    fn authorize_action(
        &mut self,
        proposal: &ProposedAction,
        now_ms: i64,
    ) -> Result<IssuedApproval, ContractError>;

    fn revalidate_before_dispatch(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        approval_id: &str,
        expected_action_digest: &str,
        now_ms: i64,
    ) -> Result<(), ContractError>;

    fn complete_verified(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        evidence: &VerifiedEffectEvidence,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError>;

    fn defer_table_skill(
        &mut self, task_id: &str, attempt_id: &str, generation: i64, now_ms: i64,
    ) -> Result<GoalSummary, ContractError>;

    fn report_malformed_inference(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        reason: &str,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError>;

    fn report_ambiguous_effect(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        effect_key: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError>;

    /// Resolves the thread, mode, history, and retrieval for a
    /// `thread_message` task (Phase 1 slice B). The default fails closed:
    /// endpoints that do not serve thread state (e.g. the remote HTTP
    /// client, until routes exist for it) cannot fabricate context.
    fn get_thread_reply_context(
        &mut self,
        task_id: &str,
        now_ms: i64,
    ) -> Result<ThreadReplyContext, ContractError> {
        let _ = (task_id, now_ms);
        Err(ContractError::PolicyDenied {
            reason: "thread reply context is not supported by this controller endpoint".into(),
        })
    }

    /// Persists an assistant reply to its thread and completes the
    /// `thread_message` task in one durable step (Phase 1 slice B). The
    /// default fails closed like `get_thread_reply_context`.
    fn complete_thread_reply(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        completion: &ThreadReplyCompletion,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        let _ = (task_id, lease_generation, completion, now_ms);
        Err(ContractError::PolicyDenied {
            reason: "thread reply completion is not supported by this controller endpoint".into(),
        })
    }

    /// Appends an assistant message to a task's thread without completing
    /// the task (Phase 1 slice B): used for the outcome note after a
    /// `thread_message` task that ran an existing executable contract
    /// (e.g. `goap:`) and already completed through its own path.
    fn append_thread_reply_message(
        &mut self,
        task_id: &str,
        content: &str,
        backend_id: &str,
        now_ms: i64,
    ) -> Result<ThreadReplyMessage, ContractError> {
        let _ = (task_id, content, backend_id, now_ms);
        Err(ContractError::PolicyDenied {
            reason: "thread reply append is not supported by this controller endpoint".into(),
        })
    }

    /// Cooperative cancellation check (Phase 1 slice D): whether `task_id`
    /// has been owner-cancelled. The worker calls this before/after
    /// generation so a cancelled task produces no reply and stays
    /// `cancelled`. Best-effort by design: an endpoint that cannot answer
    /// (the fail-closed default below) returns `Err`, and the worker
    /// proceeds -- the store's in-transaction terminal-status guard on
    /// completion/append remains authoritative and rejects the write.
    fn is_task_cancelled(&mut self, task_id: &str) -> Result<bool, ContractError> {
        let _ = task_id;
        Err(ContractError::PolicyDenied {
            reason: "task cancellation check is not supported by this controller endpoint".into(),
        })
    }

    /// Reports step, token, and wall-clock consumption for per-goal budget enforcement (§8, §13).
    /// Returns `Err(ContractError::PolicyDenied)` and blocks the task if any configured limit is exceeded.
    #[allow(clippy::too_many_arguments)]
    fn record_budget_usage(
        &mut self,
        _task_id: &str,
        _lease_generation: i64,
        _steps_delta: u32,
        _prompt_tokens_delta: u32,
        _completion_tokens_delta: u32,
        _wall_ms_delta: u64,
        _now_ms: i64,
    ) -> Result<(), ContractError> {
        Ok(())
    }
}

/// Full controller administration + worker RPC surface exposed by `ControllerService` to `cognitive-api`.
pub trait ControllerHost: ControllerEndpoint + Send + 'static {
    fn consolidate_world(&mut self, now_ms: i64) -> Result<usize, ContractError>;

    fn tick_standing_notes(&mut self, now_ms: i64) -> Result<Vec<String>, ContractError>;

    fn submit_goal_request(
        &mut self,
        req: &SubmitGoalRequest,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError>;

    fn query_goal(&self, goal_id: &str) -> Result<GoalSummary, ContractError>;

    /// Owner-initiated task cancellation (RQ-29, Phase 1 slice A). Eligible
    /// non-terminal tasks move to `cancelled` with a persisted history row;
    /// terminal tasks are a safe no-op (`already_terminal: true`).
    fn cancel_task(
        &mut self,
        task_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<TaskCancelOutcome, ContractError>;

    fn set_global_pause(
        &mut self,
        paused: bool,
        reason: Option<&str>,
        now_ms: i64,
    ) -> Result<(), ContractError>;

    fn health_snapshot(&self, now_ms: i64) -> Result<ops::SystemHealthSnapshot, ContractError>;

    fn register_worker_heartbeat(
        &mut self,
        reg: &ops::WorkerRegistration,
        now_ms: i64,
    ) -> Result<ops::NodeHealthView, ContractError>;

    fn capture_inbox_item(
        &mut self,
        req: &ops::CaptureInboxRequest,
        now_ms: i64,
    ) -> Result<ops::InboxItem, ContractError>;

    fn list_inbox_items(&self) -> Result<Vec<ops::InboxItem>, ContractError>;

    fn confirm_inbox_commitment(
        &mut self,
        req: &ops::ConfirmCommitmentRequest,
        now_ms: i64,
    ) -> Result<ops::CommitmentRecord, ContractError>;

    fn complete_commitment(
        &mut self,
        commitment_id: &str,
        outcome_note: &str,
        now_ms: i64,
    ) -> Result<ops::CommitmentRecord, ContractError>;

    fn build_today_view(
        &self,
        owner_timezone: &str,
        now_ms: i64,
    ) -> Result<ops::TodayView, ContractError>;

    fn build_needs_review_view(&self, now_ms: i64) -> Result<ops::NeedsReviewView, ContractError>;

    fn apply_review_decision(
        &mut self,
        decision: &ops::ReviewDecisionRequest,
        now_ms: i64,
    ) -> Result<ops::ReviewDecisionResult, ContractError>;

    /// Phase 2 slice A: owner-submitted task through the existing
    /// executive (goal + queued task in one transaction, via
    /// `submit_goal`). Only executable `goal_kind`s are accepted.
    fn create_task(
        &mut self,
        req: &ops::CreateTaskRequest,
        now_ms: i64,
    ) -> Result<ops::TaskListItem, ContractError>;

    /// Phase 2 slice A: durable task list (status filter + pagination).
    fn list_tasks(
        &self,
        status: Option<TaskStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ops::TaskListItem>, ContractError>;

    fn get_task(&self, task_id: &str) -> Result<ops::TaskListItem, ContractError>;

    /// Phase 2 slice A: durable commitment list (status filter +
    /// pagination).
    fn list_commitments(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ops::CommitmentRecord>, ContractError>;

    /// Phase 2 slice A: snooze an upcoming commitment by a duration.
    /// The new deadline is computed from server time only (SEC-P2-01):
    /// the caller supplies a duration, never a clock reading.
    fn snooze_commitment(
        &mut self,
        commitment_id: &str,
        snooze_ms: i64,
        now_ms: i64,
    ) -> Result<ops::CommitmentRecord, ContractError>;

    fn reschedule_commitment(
        &mut self,
        commitment_id: &str,
        due_local_date: Option<&str>,
        due_at_ms: Option<i64>,
        now_ms: i64,
    ) -> Result<ops::CommitmentRecord, ContractError>;

    /// Phase 2 slice A: cancel an upcoming commitment. This is the only
    /// transition that reaches the `cancelled` status.
    fn cancel_commitment(
        &mut self,
        commitment_id: &str,
        now_ms: i64,
    ) -> Result<ops::CommitmentRecord, ContractError>;

    /// Phase 2 slice A: durable approval list (state filter +
    /// pagination). `state` accepts `pending`, `pending_review`,
    /// `decided`, `approved`, `rejected`, `revoked`.
    fn list_approvals(
        &self,
        state: Option<&str>,
        limit: i64,
        offset: i64,
        now_ms: i64,
    ) -> Result<Vec<ops::ApprovalRecord>, ContractError>;

    /// Phase 2 slice A: dedicated approve / reject / defer decision on a
    /// pending approval. `Defer` leaves the request pending and recorded;
    /// it never approves.
    fn decide_approval(
        &mut self,
        approval_id: &str,
        decision: ops::ApprovalDecision,
        expected_version: Option<i64>,
        current_action_digest: Option<&str>,
        decided_by: &str,
        now_ms: i64,
    ) -> Result<ops::ApprovalDecisionResult, ContractError>;
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_mode_parses_and_gates_availability() {
        assert_eq!(ThreadMode::parse("ask").unwrap(), ThreadMode::Ask);
        assert_eq!(ThreadMode::parse("Research").unwrap(), ThreadMode::Research);
        assert_eq!(ThreadMode::parse(" AUTO ").unwrap(), ThreadMode::Auto);
        assert_eq!(ThreadMode::parse("work").unwrap(), ThreadMode::Work);
        assert!(ThreadMode::parse("bogus").is_err());
        assert!(ThreadMode::Ask.is_available());
        assert!(ThreadMode::Research.is_available());
        assert!(ThreadMode::Work.is_available());
        assert!(ThreadMode::Auto.is_available());
        // Phase 3 slice A: Automate creates a routine draft only.
        assert!(ThreadMode::Automate.is_available());
        assert_eq!(ThreadMode::Automate.unavailable_reason(), None);
        assert!(!ThreadMode::Learn.is_available());
        assert!(ThreadMode::Learn
            .unavailable_reason()
            .unwrap()
            .contains("no learning backend"));
        assert_eq!(ThreadMode::Ask.unavailable_reason(), None);
        // Phase 3 slice A: the worker never executes automate/learn as a
        // reply, even though intake accepts automate (draft only).
        assert!(ThreadMode::Automate
            .reply_unavailable_reason()
            .unwrap()
            .contains("not available for thread replies"));
        assert!(ThreadMode::Learn
            .reply_unavailable_reason()
            .unwrap()
            .contains("no learning backend"));
        assert_eq!(ThreadMode::Ask.reply_unavailable_reason(), None);
        assert_eq!(ThreadMode::Auto.reply_unavailable_reason(), None);
    }
}
