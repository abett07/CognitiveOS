//! Single-writer SQLite WAL durable state, lease/approval/effect store, and §9 memory engine.

pub mod acquisition_research;
pub mod workbook;
pub mod asda_store;
pub mod automation;
pub mod budgets;
pub mod career_ops;
pub mod classical_dream;
pub mod compartments;
pub mod dag;
pub mod dream_router;
pub mod encrypted_backup;
pub mod evolution;
pub mod evolution_e3;
pub mod health_ops;
pub mod inbox_today;
pub mod ingestion;
pub mod intelligence_d;
pub mod metacognition_store;
pub mod research_and_projects;
pub mod review_ops;
pub mod routines;
pub mod standing;
pub mod sync_assistant;
pub mod world;
pub mod world_model_wm3;
pub mod workspace_ui;

pub use classical_dream::{ClassicalLearningDreamConfig, ClassicalLearningDreamOutcome};

use std::path::{Path, PathBuf};

use cognitive_contracts::{
    sha256_hex, ContractError, GoalSummary, IssuedApproval, LeasedTask, ProposedAction,
    SubmitGoalRequest, TaskCancelOutcome, TaskStatus, VerifiedEffectEvidence,
};
use cognitive_contracts::ops::{
    TaskEventSummary, TaskListItem, NO_LLM_CAPABILITY, SYSTEM2_CAPABILITY,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

const MIGRATION_0001: &str = include_str!("../../../migrations/0001_initial_durable_state.sql");
const MIGRATION_0002: &str = include_str!("../../../migrations/0002_health_inbox_today_review.sql");

const DEFAULT_SOFT_RESERVE_BYTES: u64 = 512 * 1024 * 1024;
const DEFAULT_HARD_FLOOR_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryEntryInput {
    pub record_id: String,
    pub memory_class: String,
    pub scope: String,
    pub sensitivity: String,
    pub source_kind: String,
    pub source_ref: String,
    pub statement: String,
    pub confidence_bp: i64,
    pub valid_from_ms: i64,
    pub expires_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetrievedMemory {
    pub record_id: String,
    pub statement: String,
    pub source_kind: String,
    pub source_ref: String,
    pub sensitivity: String,
}

pub struct DurableStore {
    pub(crate) conn: Connection,
    pub(crate) db_path: PathBuf,
    pub(crate) seq: u64,
    pub(crate) soft_reserve_bytes: u64,
    pub(crate) hard_floor_bytes: u64,
    pub(crate) simulated_free_bytes: Option<u64>,
}

/// Which approved workbook recipe a frozen task input maps to at completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompletionWorkbookKind {
    /// The builtin `table_to_xlsx/v1` identity recipe.
    Builtin,
    /// A bounded-synthesized normalizer program, bound by its exact digest.
    SynthesizedProgram { program_digest: String },
}

/// Phase 2 slice A: shared task-list projection. The title resolves to
/// the thread title for `thread_message` tasks and to the task `input_ref`
/// otherwise; the latest history row is the task's last meaningful event;
/// the scalar subquery is the oldest still-pending approval gating it.
const TASK_LIST_SELECT: &str = "
    SELECT t.task_id, t.goal_id, t.task_kind,
           COALESCE(ct.title, t.input_ref),
           t.scope, t.status, t.status_reason, t.version,
           t.created_at_ms, t.updated_at_ms,
           h.from_status, h.to_status, h.reason, h.recorded_at_ms,
           (SELECT a.approval_id FROM approvals a
             WHERE a.task_id = t.task_id
               AND a.approval_state = 'pending_review'
               AND a.revoked_at_ms IS NULL
             ORDER BY a.issued_at_ms ASC LIMIT 1)
    FROM tasks t
    LEFT JOIN conversation_threads ct
           ON ct.thread_id = t.input_ref AND t.task_kind = 'thread_message'
    LEFT JOIN task_history h
           ON h.history_id = (SELECT MAX(history_id) FROM task_history WHERE task_id = t.task_id)
";

/// Raw task-list row (column order matches `TASK_LIST_SELECT`); the
/// status string is parsed into `TaskStatus` here so a corrupt row
/// surfaces as a real `ContractError`, not a rusqlite conversion error.
#[allow(clippy::type_complexity)]
type RawTaskListRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    i64,
    i64,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
);

fn map_task_list_row(row: RawTaskListRow) -> Result<TaskListItem, ContractError> {
    let last_event = match row.11 {
        Some(to_status) => Some(TaskEventSummary {
            from_status: row.10,
            to_status,
            reason: row.12,
            recorded_at_ms: row.13.ok_or_else(|| {
                ContractError::InvalidState("task_history row without recorded_at_ms".into())
            })?,
        }),
        None => None,
    };
    Ok(TaskListItem {
        task_id: row.0,
        goal_id: row.1,
        task_kind: row.2,
        title: row.3,
        scope: row.4,
        status: TaskStatus::parse(&row.5)?,
        status_reason: row.6,
        version: row.7,
        created_at_ms: row.8,
        updated_at_ms: row.9,
        last_event,
        required_approval_id: row.14,
    })
}

impl DurableStore {
    pub fn open(path: &Path) -> Result<Self, ContractError> {
        Self::open_up_to_version(path, 20)
    }

    pub fn open_up_to_version(path: &Path, max_version: i64) -> Result<Self, ContractError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| ContractError::Storage(format!("mkdir db parent: {e}")))?;
            }
        }
        let mut conn = Connection::open(path)
            .map_err(|e| ContractError::Storage(format!("open sqlite '{}': {e}", path.display())))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS schema_migrations (
                 version INTEGER PRIMARY KEY,
                 name TEXT NOT NULL,
                 applied_at_ms INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS migration_failures (
                 version INTEGER PRIMARY KEY,
                 error_text TEXT NOT NULL,
                 recorded_at_ms INTEGER NOT NULL
             );",
        )
        .map_err(|e| ContractError::Storage(format!("sqlite pragmas: {e}")))?;

        // Backfill version 1 marker if opening an existing pre-tracking v1 database.
        let goals_exists: bool = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'goals'",
                [],
                |_| Ok(true),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .unwrap_or(false);
        if goals_exists {
            conn.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, name, applied_at_ms)
                 VALUES (1, '0001_initial_durable_state', 0)",
                [],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        }

        let current_ver: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |r| r.get(0),
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        if current_ver < 1 && max_version >= 1 {
            let tx = conn
                .transaction()
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            tx.execute_batch(MIGRATION_0001)
                .map_err(|e| ContractError::Storage(format!("apply migration 0001: {e}")))?;
            tx.execute(
                "INSERT INTO schema_migrations (version, name, applied_at_ms)
                 VALUES (1, '0001_initial_durable_state', 0)",
                [],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
            tx.commit()
                .map_err(|e| ContractError::Storage(e.to_string()))?;
        }

        if current_ver < 2 && max_version >= 2 {
            let tx = conn
                .transaction()
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            tx.execute_batch(MIGRATION_0002)
                .map_err(|e| ContractError::Storage(format!("apply migration 0002: {e}")))?;
            tx.execute(
                "INSERT INTO schema_migrations (version, name, applied_at_ms)
                 VALUES (2, '0002_health_inbox_today_review', 0)",
                [],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
            tx.commit()
                .map_err(|e| ContractError::Storage(e.to_string()))?;
        }

        if current_ver < 3 && max_version >= 3 {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            // Another controller process may have upgraded while this connection waited.
            let applied: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 3)",
                [], |row| row.get(0),
            ).map_err(|e| ContractError::Storage(e.to_string()))?;
            if !applied {
                tx.execute_batch(include_str!("../../../migrations/0003_standing_note_goals.sql"))
                    .map_err(|e| ContractError::Storage(format!("apply migration 0003: {e}")))?;
                tx.execute(
                    "INSERT INTO schema_migrations (version, name, applied_at_ms)
                     VALUES (3, '0003_standing_note_goals', 0)",
                    [],
                ).map_err(|e| ContractError::Storage(e.to_string()))?;
            }
            tx.commit().map_err(|e| ContractError::Storage(e.to_string()))?;
        }

        if current_ver < 4 && max_version >= 4 {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!("../../../migrations/0004_world_facts.sql"))
                .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 5 && max_version >= 5 {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!("../../../migrations/0005_standing_note_events.sql"))
                .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 6 && max_version >= 6 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!("../../../migrations/0006_goal_budgets.sql"))
                .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 7 && max_version >= 7 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0007_goal_dag_and_device_revocation.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 8 && max_version >= 8 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0008_compartments_connectors_ingestion.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 9 && max_version >= 9 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0009_increment_b_complete.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 10 && max_version >= 10 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0010_increment_c_automation_and_skills.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 11 && max_version >= 11 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0011_increment_d_intelligence.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 12 && max_version >= 12 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0012_dream_and_evolution.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 13 && max_version >= 13 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0013_evolution_candidates_and_evals.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 14 && max_version >= 14 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0014_metacognition_memory.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 15 && max_version >= 15 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0015_world_model_and_causal.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 16 && max_version >= 16 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0016_asda_durable_state.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 17 && max_version >= 17 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0017_universal_search_fts.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 18 && max_version >= 18 {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            tx.execute_batch(include_str!(
                "../../../migrations/0018_routines_responsibilities.sql"
            ))
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 19 && max_version >= 19 {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(world::storage)?;
            // A second opener may have finished the ALTERs while we waited
            // for this write reservation.
            let applied: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=19)",
                [], |row| row.get(0),
            ).map_err(world::storage)?;
            if !applied {
                tx.execute_batch(include_str!("../../../migrations/0019_routine_task_briefings.sql"))
                    .map_err(world::storage)?;
            }
            tx.commit().map_err(world::storage)?;
        }

        if current_ver < 20 && max_version >= 20 {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(world::storage)?;
            if !tx.query_row("SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=20)", [],
                |r| r.get::<_,bool>(0)).map_err(world::storage)? {
                tx.execute_batch(include_str!("../../../migrations/0020_responsibility_followups.sql")).map_err(world::storage)?;
            }
            tx.commit().map_err(world::storage)?;
        }

        Ok(Self {
            conn,
            db_path: path.to_path_buf(),
            seq: 1,
            soft_reserve_bytes: DEFAULT_SOFT_RESERVE_BYTES,
            hard_floor_bytes: DEFAULT_HARD_FLOOR_BYTES,
            simulated_free_bytes: None,
        })
    }

    pub(crate) fn next_id(&mut self, prefix: &str, now_ms: i64, entropy: &str) -> String {
        Self::next_id_with_seq(&mut self.seq, prefix, now_ms, entropy)
    }

    fn next_id_with_seq(seq: &mut u64, prefix: &str, now_ms: i64, entropy: &str) -> String {
        *seq = seq.wrapping_add(1);
        let raw = format!("{prefix}:{now_ms}:{seq}:{entropy}");
        let digest = sha256_hex(raw.as_bytes());
        format!("{prefix}-{}", &digest[..16])
    }

    pub fn set_global_pause(
        &mut self,
        paused: bool,
        reason: Option<&str>,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.conn
            .execute(
                "UPDATE system_control
                 SET global_pause = ?1, pause_reason = ?2, updated_at_ms = ?3
                 WHERE singleton_id = 1",
                params![i32::from(paused), reason, now_ms],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn global_pause_reason(&self) -> Result<Option<String>, ContractError> {
        let row: (i32, Option<String>) = self
            .conn
            .query_row(
                "SELECT global_pause, pause_reason FROM system_control WHERE singleton_id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        if row.0 != 0 {
            Ok(Some(
                row.1
                    .unwrap_or_else(|| "operator_emergency_pause".to_string()),
            ))
        } else {
            Ok(None)
        }
    }

    /// Commits Goal + initial queued Task + TaskHistory + OutboxEvent in one transaction (§8.2).
    /// Idempotent on identical `(request_id, canonical_request_sha256)`; rejects conflicting payloads.
    pub fn submit_goal(
        &mut self,
        req: &SubmitGoalRequest,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        if req.request_id.starts_with(standing::REQUEST_PREFIX) {
            return Err(ContractError::InvalidState("standing goal request IDs are reserved".into()));
        }
        if req.request_id.starts_with("routine-briefing:") {
            return Err(ContractError::InvalidState("routine briefing request IDs are reserved".into()));
        }
        let req_sha = req.canonical_request_sha256();

        if let Some((existing_goal_id, existing_req_sha)) = self
            .conn
            .query_row(
                "SELECT goal_id, request_sha256 FROM goals WHERE request_id = ?1",
                params![req.request_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
        {
            if existing_req_sha == req_sha {
                return self.get_goal_summary(&existing_goal_id);
            }
            return Err(ContractError::ConflictingRequestId {
                request_id: req.request_id.clone(),
            });
        }

        self.ensure_storage_writable()?;

        let goal_id = self.next_id("goal", now_ms, &req.request_id);
        let task_id = self.next_id("task", now_ms, &goal_id);
        let event_id = self.next_id("evt", now_ms, &task_id);

        let tx = self
            .conn
            .transaction()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Self::insert_queued_goal(&tx, req, &goal_id, &task_id, &event_id, now_ms)?;
        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        self.get_goal_summary(&goal_id)
    }

    fn insert_queued_goal(
        tx: &rusqlite::Transaction<'_>,
        req: &SubmitGoalRequest,
        goal_id: &str,
        task_id: &str,
        event_id: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        let req_sha = req.canonical_request_sha256();
        let input_sha = req.input_sha256();
        let corr_id = format!("corr-{goal_id}");
        tx.execute(
            "INSERT INTO goals (
                goal_id, request_id, request_sha256, owner, scope, goal_kind,
                input_ref, input_sha256, input_payload, priority, status, created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'active', ?11, ?11)",
            params![
                goal_id,
                req.request_id,
                req_sha,
                req.owner,
                req.scope,
                req.goal_kind,
                req.input_ref,
                input_sha,
                req.input_bytes,
                req.priority,
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO tasks (
                task_id, goal_id, task_kind, scope, input_ref, input_sha256,
                status, status_reason, version, attempt_count, max_attempts,
                next_eligible_at_ms, lease_generation, created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued', 'awaiting_worker_claim', 1, 0, 3, ?7, 0, ?7, ?7)",
            params![
                task_id,
                goal_id,
                req.goal_kind,
                req.scope,
                req.input_ref,
                input_sha,
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO task_history (
                task_id, from_status, to_status, lease_generation, reason, correlation_id, recorded_at_ms
             ) VALUES (?1, NULL, 'queued', 0, 'goal_submitted', ?2, ?3)",
            params![task_id, corr_id, now_ms],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        let outbox_payload = serde_json::json!({
            "goal_id": goal_id,
            "task_id": task_id,
            "task_kind": req.goal_kind,
            "scope": req.scope,
        })
        .to_string();

        tx.execute(
            "INSERT INTO outbox_events (
                event_id, correlation_id, origin_transition, payload_json,
                delivery_status, attempt_count, created_at_ms
             ) VALUES (?1, ?2, 'None->queued', ?3, 'pending', 0, ?4)",
            params![event_id, corr_id, outbox_payload, now_ms],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(())
    }

    /// Requeues tasks whose active worker lease expired without completion, preserving prior
    /// effect records so the next worker reconciles before re-executing (§8.2).
    pub fn expire_stale_leases(&mut self, now_ms: i64) -> Result<usize, ContractError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(world::storage)?;
        let count = Self::expire_stale_leases_in(&tx, now_ms)?;
        tx.commit().map_err(world::storage)?;
        Ok(count)
    }

    fn expire_stale_leases_in(tx: &Transaction<'_>, now_ms: i64) -> Result<usize, ContractError> {
        let stale: Vec<(String, String, i64)> = {
            let mut stmt = tx
                .prepare(
                    "SELECT task_id, status, lease_generation
                     FROM tasks
                     WHERE status IN ('leased', 'planning', 'awaiting_approval', 'executing', 'verifying')
                       AND lease_deadline_ms IS NOT NULL
                       AND lease_deadline_ms <= ?1",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![now_ms], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(|e| ContractError::Storage(e.to_string()))?);
            }
            out
        };

        for (task_id, old_status, gen) in &stale {
            tx.execute(
                "UPDATE tasks
                 SET status = 'retry_wait',
                     status_reason = 'lease_expired_reconcile_required',
                     active_attempt_id = NULL,
                     lease_worker_id = NULL,
                     lease_deadline_ms = NULL,
                     version = version + 1,
                     next_eligible_at_ms = ?1,
                     updated_at_ms = ?1
                 WHERE task_id = ?2 AND lease_generation = ?3",
                params![now_ms, task_id, gen],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

            tx.execute(
                "INSERT INTO task_history (
                    task_id, from_status, to_status, lease_generation, reason, correlation_id, recorded_at_ms
                 ) VALUES (?1, ?2, 'retry_wait', ?3, 'lease_expired', ?4, ?5)",
                params![task_id, old_status, gen, format!("corr-expire-{task_id}-{gen}"), now_ms],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        }
        Ok(stale.len())
    }

    /// Atomically claims the next eligible queued/retry_wait task and increments `lease_generation`.
    /// This is the atomic CAS effect at the bottom of the gated admission contract only
    /// (H-01): production callers must claim via `claim_next_task_for_registered_worker`,
    /// which enforces registration, protocol, heartbeat, `model_ready`, and capability
    /// gates in the claim transaction. Direct calls are test-only.
    pub fn claim_next_task(
        &mut self,
        worker_id: &str,
        lease_duration_ms: i64,
        now_ms: i64,
    ) -> Result<Option<LeasedTask>, ContractError> {
        self.claim_next_task_inner(worker_id, lease_duration_ms, now_ms, false, None)
    }

    fn claim_next_task_inner(
        &mut self,
        worker_id: &str,
        lease_duration_ms: i64,
        now_ms: i64,
        require_registration: bool,
        selected_note_goal: Option<&str>,
    ) -> Result<Option<LeasedTask>, ContractError> {
        // The gate helpers read through this same connection. Acquire the write lock
        // before those reads so pause, revocation, registration and routing cannot
        // change between admission and the lease write on another connection.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(world::storage)?;
        self.ensure_worker_not_revoked(worker_id)?;
        let capabilities = if require_registration {
            Some(self.registered_worker_capabilities(worker_id, now_ms)?)
        } else {
            None
        };
        let paused = self.global_pause_reason()?.is_some();
        // As before, registered polls reconcile expired leases while dispatch is paused.
        if require_registration || !paused {
            Self::expire_stale_leases_in(&tx, now_ms)?;
        }
        if paused {
            tx.commit().map_err(world::storage)?;
            return Ok(None);
        }

        let candidate: Option<(
            String,
            String,
            String,
            String,
            String,
            String,
            Option<Vec<u8>>,
            String,
            i64,
            i64,
            i64,
        )> = tx
            .query_row(
                "SELECT t.task_id, t.goal_id, t.task_kind, t.scope, t.input_ref, t.input_sha256,
                        g.input_payload, t.status, t.lease_generation, t.attempt_count, t.max_attempts
                 FROM tasks t
                 JOIN goals g ON g.goal_id = t.goal_id
                 WHERE t.status IN ('queued', 'retry_wait')
                   AND t.task_id NOT GLOB 'task-briefing-*'
                   AND t.next_eligible_at_ms <= ?1
                 ORDER BY (g.priority + MIN(50, MAX(0, (?1 - t.created_at_ms) / 60000))) DESC,
                          t.next_eligible_at_ms ASC,
                          t.created_at_ms ASC
                 LIMIT 1",
                params![now_ms],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                        r.get(10)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let Some((
            task_id,
            goal_id,
            task_kind,
            scope,
            input_ref,
            input_sha256,
            input_payload,
            prev_status,
            prev_gen,
            attempt_count,
            max_attempts,
        )) = candidate
        else {
            tx.commit().map_err(world::storage)?;
            return Ok(None);
        };

        if selected_note_goal.is_some_and(|selected| {
            selected != goal_id || task_kind != "classify_note" || scope != "notes.local"
        }) {
            tx.commit().map_err(world::storage)?;
            return Ok(None);
        }

        if let Some(caps) = capabilities {
            // Look up the requirement on the selected row. The test-only path also
            // supports schema v1, which predates required_capability.
            let required: String = tx
                .query_row(
                    "SELECT required_capability FROM tasks WHERE task_id = ?1",
                    [&task_id],
                    |r| r.get(0),
                )
                .map_err(world::storage)?;
            let satisfied = caps.contains(&required)
                || (required == SYSTEM2_CAPABILITY
                    && caps.iter().any(|cap| cap == NO_LLM_CAPABILITY));
            if !satisfied {
                tx.commit().map_err(world::storage)?;
                return Ok(None);
            }
        }

        if attempt_count >= max_attempts {
            tx.execute(
                "UPDATE tasks
                 SET status = 'failed', status_reason = 'max_attempts_exhausted', updated_at_ms = ?1
                 WHERE task_id = ?2",
                params![now_ms, task_id],
            )
            .map_err(world::storage)?;
            tx.commit().map_err(world::storage)?;
            return Ok(None);
        }

        let new_gen = prev_gen + 1;
        let deadline_ms = now_ms + lease_duration_ms;
        let attempt_id =
            Self::next_id_with_seq(&mut self.seq, "att", now_ms, &format!("{task_id}:{new_gen}"));

        let updated = tx
            .execute(
                "UPDATE tasks
                 SET status = 'leased',
                     status_reason = NULL,
                     version = version + 1,
                     attempt_count = attempt_count + 1,
                     active_attempt_id = ?1,
                     lease_generation = ?2,
                     lease_worker_id = ?3,
                     lease_deadline_ms = ?4,
                     updated_at_ms = ?5
                 WHERE task_id = ?6 AND lease_generation = ?7",
                params![attempt_id, new_gen, worker_id, deadline_ms, now_ms, task_id, prev_gen],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        if updated != 1 {
            return Ok(None);
        }

        tx.execute(
            "INSERT INTO task_attempts (
                attempt_id, task_id, worker_id, lease_generation,
                leased_at_ms, deadline_ms, heartbeat_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?5)",
            params![attempt_id, task_id, worker_id, new_gen, now_ms, deadline_ms],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO task_history (
                task_id, from_status, to_status, lease_generation, reason, correlation_id, recorded_at_ms
             ) VALUES (?1, ?2, 'leased', ?3, ?4, ?5, ?6)",
            params![
                task_id,
                prev_status,
                new_gen,
                format!("claimed_by:{worker_id}"),
                format!("corr-lease-{attempt_id}"),
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(Some(LeasedTask {
            attempt_id,
            task_id,
            goal_id,
            task_kind,
            scope,
            input_ref,
            input_sha256,
            input_payload,
            lease_generation: new_gen,
            deadline_ms,
        }))
    }

    fn verify_active_lease(
        conn: &Connection,
        task_id: &str,
        lease_generation: i64,
        now_ms: i64,
    ) -> Result<String, ContractError> {
        let (status, stored_generation, deadline): (String, i64, Option<i64>) = conn
            .query_row(
                "SELECT status, lease_generation, lease_deadline_ms
                 FROM tasks WHERE task_id = ?1",
                params![task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;

        Self::verify_lease_generation(stored_generation, lease_generation)?;
        Self::verify_lease_status_and_deadline(task_id, &status, deadline, now_ms)?;
        Ok(status)
    }

    fn verify_lease_generation(
        stored_generation: i64,
        lease_generation: i64,
    ) -> Result<(), ContractError> {
        if lease_generation <= 0 || stored_generation != lease_generation {
            return Err(ContractError::StaleLeaseGeneration {
                got: lease_generation,
            });
        }
        Ok(())
    }

    fn verify_lease_status_and_deadline(
        task_id: &str,
        status: &str,
        deadline: Option<i64>,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        if !matches!(
            status,
            "leased" | "planning" | "awaiting_approval" | "executing" | "verifying"
        ) {
            return Err(ContractError::InvalidState(format!(
                "task '{task_id}' has no active lease in status '{status}'"
            )));
        }
        let deadline_ms = deadline.ok_or_else(|| {
            ContractError::InvalidState(format!("task '{task_id}' has no lease deadline"))
        })?;
        if now_ms > deadline_ms {
            return Err(ContractError::LeaseExpired { deadline_ms, now_ms });
        }
        Ok(())
    }

    pub fn heartbeat(
        &mut self,
        task_id: &str,
        attempt_id: &str,
        lease_generation: i64,
        checkpoint: &str,
        extend_ms: i64,
        now_ms: i64,
    ) -> Result<i64, ContractError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(world::storage)?;
        Self::verify_active_lease(&tx, task_id, lease_generation, now_ms)?;
        let owner_worker: Option<String> = tx
            .query_row(
                "SELECT lease_worker_id FROM tasks WHERE task_id = ?1",
                [task_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .flatten();
        if let Some(worker_id) = owner_worker {
            self.ensure_worker_not_revoked(&worker_id)?;
        }
        let new_deadline = now_ms + extend_ms;
        let updated = tx
            .execute(
                "UPDATE tasks
                 SET lease_deadline_ms = ?1, last_checkpoint = ?2, updated_at_ms = ?3
                 WHERE task_id = ?4 AND lease_generation = ?5 AND active_attempt_id = ?6",
                params![new_deadline, checkpoint, now_ms, task_id, lease_generation, attempt_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        if updated != 1 {
            return Err(ContractError::InvalidState(format!(
                "attempt '{attempt_id}' is not active for task '{task_id}'"
            )));
        }
        let updated = tx
            .execute(
                "UPDATE task_attempts
                 SET heartbeat_at_ms = ?1, deadline_ms = ?2, last_checkpoint = ?3
                 WHERE attempt_id = ?4 AND lease_generation = ?5 AND task_id = ?6",
                params![now_ms, new_deadline, checkpoint, attempt_id, lease_generation, task_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        if updated != 1 {
            return Err(ContractError::InvalidState(format!(
                "active attempt '{attempt_id}' is missing for task '{task_id}'"
            )));
        }
        tx.commit().map_err(world::storage)?;
        Ok(new_deadline)
    }

    /// Records an immutable approval and durable `prepared` effect intent before execution (§8.2).
    pub fn record_issued_approval(
        &mut self,
        proposal: &ProposedAction,
        ttl_ms: i64,
        now_ms: i64,
    ) -> Result<IssuedApproval, ContractError> {
        let digest = proposal.action_digest_sha256()?;
        let args_json = proposal.normalized_args_json()?;
        let effect_key = proposal.stable_effect_key();
        let expires_at_ms = now_ms + ttl_ms;
        let approval_id = self.next_id("appr", now_ms, &digest);

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let prev_status =
            Self::verify_active_lease(&tx, &proposal.task_id, proposal.lease_generation, now_ms)?;

        tx.execute(
            "INSERT INTO approvals (
                approval_id, task_id, action_type, schema_version, normalized_args_json,
                target_ref, action_digest_sha256, scope, allowed_effects, consumed_effects,
                issued_by, issued_at_ms, expires_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, 0, 'system0_policy', ?9, ?10)",
            params![
                approval_id,
                proposal.task_id,
                proposal.action_type.as_str(),
                proposal.schema_version,
                args_json,
                proposal.target_path,
                digest,
                proposal.scope,
                now_ms,
                expires_at_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        // Persist effect intent before execution; preserve existing row across retries if present.
        tx.execute(
            "INSERT INTO effects (
                effect_key, task_id, approval_id, action_digest_sha256, state,
                artifact_ref, created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, 'prepared', ?5, ?6, ?6)
             ON CONFLICT(effect_key) DO UPDATE SET
                approval_id = excluded.approval_id,
                updated_at_ms = excluded.updated_at_ms",
            params![
                effect_key,
                proposal.task_id,
                approval_id,
                digest,
                proposal.target_path,
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE tasks
             SET status = 'executing', version = version + 1, updated_at_ms = ?1
             WHERE task_id = ?2 AND lease_generation = ?3",
            params![now_ms, proposal.task_id, proposal.lease_generation],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO task_history (
                task_id, from_status, to_status, lease_generation, reason, correlation_id, recorded_at_ms
             ) VALUES (?1, ?2, 'executing', ?3, ?4, ?5, ?6)",
            params![
                proposal.task_id,
                prev_status,
                proposal.lease_generation,
                format!("approved:{approval_id}"),
                format!("corr-appr-{approval_id}"),
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(IssuedApproval {
            approval_id,
            task_id: proposal.task_id.clone(),
            effect_key,
            action_digest_sha256: digest,
            target_ref: proposal.target_path.clone(),
            expires_at_ms,
        })
    }

    pub fn revoke_approval(
        &mut self,
        approval_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        let updated = self
            .conn
            .execute(
                "UPDATE approvals
                 SET revoked_at_ms = ?1, revocation_reason = ?2
                 WHERE approval_id = ?3",
                params![now_ms, reason, approval_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        if updated == 0 {
            return Err(ContractError::NotFound(format!("approval '{approval_id}'")));
        }
        Ok(())
    }

    /// Revalidates pause, lease generation, revocation, expiry, effect budget, and exact
    /// immutable action digest immediately at the effect execution boundary (§8.2, §15).
    pub fn revalidate_and_consume_approval(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        approval_id: &str,
        expected_action_digest: &str,
        allowed_actions: &std::collections::BTreeSet<String>,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(world::storage)?;
        let status = Self::verify_active_lease(&tx, task_id, lease_generation, now_ms)
            .map_err(|err| match err {
                ContractError::InvalidState(reason) => ContractError::ApprovalInvalid {
                    approval_id: approval_id.into(),
                    reason,
                },
                other => other,
            })?;
        if status == "awaiting_approval" {
            return Err(ContractError::InvalidState(format!("cannot dispatch a task in {status}")));
        }
        if let Some(reason) = self.global_pause_reason()? {
            return Err(ContractError::GlobalPauseActive { reason });
        }

        let row: (String, i64, i64, i64, Option<i64>, Option<String>, String) = tx
            .query_row(
                "SELECT action_digest_sha256, allowed_effects, consumed_effects,
                        expires_at_ms, revoked_at_ms, revocation_reason, action_type
                 FROM approvals
                 WHERE approval_id = ?1 AND task_id = ?2",
                params![approval_id, task_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::ApprovalInvalid {
                approval_id: approval_id.to_string(),
                reason: "approval_not_found".to_string(),
            })?;

        if !allowed_actions.contains(&row.6) {
            return Err(ContractError::PolicyDenied { reason: "action revoked before dispatch".into() });
        }
        if let Some(_revoked_at) = row.4 {
            return Err(ContractError::ApprovalInvalid {
                approval_id: approval_id.to_string(),
                reason: row
                    .5
                    .unwrap_or_else(|| "revoked_before_dispatch".to_string()),
            });
        }
        if now_ms > row.3 {
            return Err(ContractError::ApprovalInvalid {
                approval_id: approval_id.to_string(),
                reason: "approval_expired".to_string(),
            });
        }
        if row.0 != expected_action_digest {
            return Err(ContractError::ApprovalInvalid {
                approval_id: approval_id.to_string(),
                reason: "immutable_action_digest_mismatch".to_string(),
            });
        }
        if row.2 >= row.1 {
            return Err(ContractError::ApprovalInvalid {
                approval_id: approval_id.to_string(),
                reason: "allowed_effect_budget_exhausted".to_string(),
            });
        }

        let consumed = tx
            .execute(
                "UPDATE approvals
                 SET consumed_effects = consumed_effects + 1
                 WHERE approval_id = ?1 AND approval_state='approved' AND consumed_effects<allowed_effects
                   AND revoked_at_ms IS NULL AND expires_at_ms>=?2
                   AND (SELECT global_pause FROM system_control WHERE singleton_id=1)=0
                   AND EXISTS (SELECT 1 FROM tasks WHERE tasks.task_id=approvals.task_id
                     AND status='executing' AND lease_generation=?3 AND lease_deadline_ms>=?2)
                   AND (json_extract(normalized_args_json,'$.backend_id') NOT LIKE 'asda_skill:%:builtin-table-v1:%'
                     AND json_extract(normalized_args_json,'$.backend_id') NOT LIKE 'asda_skill:expense_table_normalize_to_xlsx:%'
                     OR EXISTS (SELECT 1 FROM asda_registry_state
                       WHERE json_extract(checkpoint_json,'$.active_by_capability.table_to_xlsx_extractor')='builtin-table-v1'
                         AND json_extract(normalized_args_json,'$.backend_id') =
                           'asda_skill:table_to_xlsx_extractor:builtin-table-v1:' ||
                           json_extract(checkpoint_json,'$.candidates.builtin-table-v1.artifact_digest_sha256')
                         AND json_extract(checkpoint_json,'$.candidates.builtin-table-v1.state')='active')
                     OR EXISTS (SELECT 1 FROM asda_registry_state
                       WHERE json_extract(normalized_args_json,'$.backend_id') =
                           'asda_skill:expense_table_normalize_to_xlsx:synth-v1:' ||
                           json_extract(checkpoint_json,'$.candidates.' || json_extract(checkpoint_json,'$.active_by_capability.expense_table_normalize_to_xlsx') || '.artifact_digest_sha256')
                         AND json_extract(checkpoint_json,'$.candidates.' || json_extract(checkpoint_json,'$.active_by_capability.expense_table_normalize_to_xlsx') || '.state')='active'))",
                params![approval_id, now_ms, lease_generation],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        if consumed != 1 {
            return Err(ContractError::ApprovalInvalid { approval_id: approval_id.into(),
                reason: "approval or task no longer dispatchable".into() });
        }
        tx.commit().map_err(world::storage)?;
        Ok(())
    }

    pub fn query_consumed_approval_for_task_audit(
        &self,
        task_id: &str,
    ) -> Result<(String, i64, String), ContractError> {
        self.conn
            .query_row(
                "SELECT a.approval_id, t.lease_generation, a.action_digest_sha256
                 FROM approvals a
                 JOIN tasks t ON t.task_id = a.task_id
                 WHERE a.task_id = ?1 AND a.consumed_effects > 0
                 ORDER BY a.issued_at_ms DESC LIMIT 1",
                params![task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| ContractError::Storage(e.to_string()))
    }

    pub fn complete_task_verified(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        evidence: &VerifiedEffectEvidence,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        self.complete_task_with_workbook(task_id, lease_generation, evidence, None, now_ms)
    }

    pub fn completion_workbook_input(
        &self, task_id: &str, evidence: &VerifiedEffectEvidence,
    ) -> Result<Option<(Vec<u8>, String, CompletionWorkbookKind)>, ContractError> {
        let row: Option<(String, Option<Vec<u8>>, String)> = self.conn.query_row(
            "SELECT json_extract(a.normalized_args_json,'$.backend_id'),g.input_payload,g.input_sha256
             FROM approvals a JOIN tasks t ON a.task_id=t.task_id JOIN goals g ON t.goal_id=g.goal_id
             WHERE t.task_id=?1 AND a.approval_id=?2 AND a.action_digest_sha256=?3 AND a.consumed_effects=1",
            params![task_id,evidence.approval_id,evidence.action_digest_sha256],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).optional().map_err(world::storage)?;
        let Some((backend, payload, digest)) = row else { return Ok(None); };
        let payload = payload.ok_or_else(|| ContractError::InvalidState("missing frozen workbook input".into()))?;
        if payload.len() > 65_560 || sha256_hex(&payload) != digest {
            return Err(ContractError::InvalidState("invalid frozen workbook input".into()));
        }
        let recipe = sha256_hex(cognitive_contracts::TABLE_SKILL_RECIPE.as_bytes());
        if backend == format!("asda_skill:table_to_xlsx_extractor:builtin-table-v1:{recipe}") {
            return Ok(Some((payload,digest,CompletionWorkbookKind::Builtin)));
        }
        if let Some(rest) = backend.strip_prefix("asda_skill:expense_table_normalize_to_xlsx:synth-v1:") {
            let (_, program_digest) =
                self.synthesized_program_json(cognitive_contracts::SYNTH_TABLE_CAPABILITY)?;
            if rest != program_digest {
                return Ok(None);
            }
            return Ok(Some((payload,digest,CompletionWorkbookKind::SynthesizedProgram { program_digest })));
        }
        Ok(None)
    }

    pub fn complete_task_with_workbook(
        &mut self, task_id: &str, lease_generation: i64, evidence: &VerifiedEffectEvidence,
        workbook: Option<&workbook::Workbook>, now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        // The receipt this completion would persist, computed before touching the
        // database: the already-completed check below compares a replay against
        // the stored receipt instead of re-running the inserts (R3-01).
        let workbook_id = format!("{}{task_id}", workbook::WORKBOOK_PREFIX);
        let (result_ref, result_digest) = if let Some(output) = workbook {
            (workbook_id.as_str(), output.sha256.as_str())
        } else {
            (evidence.artifact_path.as_str(), evidence.artifact_sha256.as_str())
        };
        // Computed before the transaction (next_id needs &mut self while the
        // transaction borrows self.conn); burning one in-memory sequence number
        // on a rejected replay is harmless — ids are never reused.
        let mem_id = self.next_id("mem", now_ms, &evidence.artifact_sha256);

        // Immediate transaction: the status check, the idempotency lookup, and
        // all inserts below are one atomic unit. A concurrent second completion
        // blocks on the write lock (busy_timeout = 5 s), then observes
        // status='completed' and replays instead of inserting duplicates.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let row: (
            String,
            i64,
            Option<i64>,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ) = tx
            .query_row(
                "SELECT status, lease_generation, lease_deadline_ms, goal_id,
                        result_category, result_artifact_ref, result_digest_sha256,
                        backend_id,
                        (SELECT artifact_sha256 FROM effects WHERE effect_key = ?2)
                 FROM tasks WHERE task_id = ?1",
                params![task_id, evidence.effect_key],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;

        let (
            status,
            stored_generation,
            stored_deadline,
            goal_id,
            stored_category,
            stored_ref,
            stored_digest,
            stored_backend,
            stored_effect_digest,
        ) = row;

        Self::verify_lease_generation(stored_generation, lease_generation)?;
        // Idempotent replay: a task already completed with the identical result
        // returns the persisted receipt and writes nothing. Any difference in
        // the persisted result — or in the recorded effect artifact digest — is
        // a conflicting completion and is rejected, never merged or re-executed.
        if status == "completed" {
            let identical = stored_category.as_deref() == Some(evidence.category.as_str())
                && stored_ref.as_deref() == Some(result_ref)
                && stored_digest.as_deref() == Some(result_digest)
                && stored_backend.as_deref() == Some(evidence.backend_id.as_str())
                && stored_effect_digest
                    .as_deref()
                    .map_or(true, |digest| digest == evidence.artifact_sha256);
            if identical {
                drop(tx);
                return self.get_goal_summary(&goal_id);
            }
            return Err(ContractError::InvalidState(format!(
                "conflicting completion for already-completed task '{task_id}'"
            )));
        }
        Self::verify_lease_status_and_deadline(task_id, &status, stored_deadline, now_ms)?;
        let prev_status = status;

        let effect_state = if evidence.adopted_from_prior_attempt {
            "reconciled_adopted"
        } else {
            "verified"
        };
        let reason = if evidence.adopted_from_prior_attempt {
            "reconciled_existing_verified_artifact"
        } else {
            "verified_artifact_digest"
        };

        if let Some(output) = workbook {
            let active: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM tasks t JOIN approvals a ON a.task_id=t.task_id
                   JOIN effects e ON e.approval_id=a.approval_id AND e.task_id=t.task_id
                   WHERE t.task_id=?1 AND t.scope='notes.local' AND t.status='executing'
                     AND t.lease_generation=?2 AND t.lease_deadline_ms>=?3 AND a.approval_id=?4
                     AND a.action_digest_sha256=?5 AND a.consumed_effects=1 AND a.revoked_at_ms IS NULL
                     AND e.effect_key=?6
                     AND json_extract(a.normalized_args_json,'$.backend_id')=?7
                     AND (SELECT global_pause FROM system_control WHERE singleton_id=1)=0
                     AND NOT EXISTS(SELECT 1 FROM revoked_workers WHERE worker_id=t.lease_worker_id)
                     AND (EXISTS(SELECT 1 FROM asda_registry_state
                      WHERE json_extract(checkpoint_json,'$.active_by_capability.table_to_xlsx_extractor')='builtin-table-v1'
                        AND json_extract(checkpoint_json,'$.candidates.builtin-table-v1.artifact_digest_sha256')=?8
                        AND json_extract(checkpoint_json,'$.candidates.builtin-table-v1.state')='active')
                      OR EXISTS(SELECT 1 FROM asda_registry_state
                      WHERE json_extract(checkpoint_json,'$.candidates.' || json_extract(checkpoint_json,'$.active_by_capability.expense_table_normalize_to_xlsx') || '.artifact_digest_sha256')=?8
                        AND json_extract(checkpoint_json,'$.candidates.' || json_extract(checkpoint_json,'$.active_by_capability.expense_table_normalize_to_xlsx') || '.state')='active')))",
                params![task_id,lease_generation,now_ms,evidence.approval_id,evidence.action_digest_sha256,
                    evidence.effect_key,evidence.backend_id,output.recipe_sha256], |r| r.get(0),
            ).map_err(world::storage)?;
            if !active {
                return Err(ContractError::PolicyDenied { reason: "workbook publication no longer authorized".into() });
            }
            // Upsert-safe: a replay never reaches this insert (the completed
            // short-circuit above returns first), but the artifact id is
            // deterministic per task, so re-inserting the same workbook must
            // not fail closed on a primary-key conflict (R3-01).
            tx.execute(
                "INSERT INTO workspace_artifacts(artifact_id,scope,title,format,content,content_sha256,status,updated_at_ms)
                 VALUES (?1,'notes.local','ExtractedTable.xlsx',?2,?3,?4,'verified',?5)
                 ON CONFLICT(artifact_id) DO UPDATE SET
                   title=excluded.title, format=excluded.format, content=excluded.content,
                   content_sha256=excluded.content_sha256, status=excluded.status,
                   updated_at_ms=excluded.updated_at_ms",
                params![workbook_id,output.mime_type,
                    serde_json::to_string(output).map_err(|e| ContractError::Serialization(e.to_string()))?,
                    output.sha256,now_ms],
            ).map_err(world::storage)?;
        }

        tx.execute(
            "UPDATE effects
             SET state = ?1,
                 artifact_ref = ?2,
                 artifact_sha256 = ?3,
                 verifier_version = ?4,
                 observation_note = ?5,
                 updated_at_ms = ?6
             WHERE effect_key = ?7",
            params![
                effect_state,
                evidence.artifact_path,
                evidence.artifact_sha256,
                evidence.verifier_version,
                reason,
                now_ms,
                evidence.effect_key
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE tasks
             SET status = 'completed',
                 status_reason = ?1,
                 version = version + 1,
                 lease_deadline_ms = NULL,
                 result_category = ?2,
                 result_artifact_ref = ?3,
                 result_digest_sha256 = ?4,
                 backend_id = ?5,
                 updated_at_ms = ?6
             WHERE task_id = ?7 AND lease_generation = ?8",
            params![
                reason,
                evidence.category.as_str(),
                result_ref,
                result_digest,
                evidence.backend_id,
                now_ms,
                task_id,
                lease_generation
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE goals SET status = 'completed', updated_at_ms = ?1 WHERE goal_id = ?2",
            params![now_ms, goal_id],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO task_history (
                task_id, from_status, to_status, lease_generation, reason, correlation_id, recorded_at_ms
             ) VALUES (?1, ?2, 'completed', ?3, ?4, ?5, ?6)",
            params![
                task_id,
                prev_status,
                lease_generation,
                reason,
                format!("corr-done-{task_id}"),
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        // Record episodic memory with verified tool provenance (§9).
        let statement = format!(
            "Classified note for goal {} as '{}' (artifact digest {})",
            goal_id,
            evidence.category.as_str(),
            evidence.artifact_sha256
        );
        tx.execute(
            "INSERT INTO memory_records (
                record_id, memory_class, scope, sensitivity, source_kind, source_ref,
                statement, confidence_bp, valid_from_ms, expires_at_ms, superseded_by_id, created_at_ms
             ) VALUES (?1, 'episodic', 'notes.local', 'personal', 'tool_verified', ?2, ?3, 10000, ?4, NULL, NULL, ?4)",
            params![mem_id, evidence.artifact_path, statement, now_ms],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO memory_fts (record_id, statement) VALUES (?1, ?2)",
            params![mem_id, statement],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        self.get_goal_summary(&goal_id)
    }

    pub fn transition_task_terminal_or_blocked(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        new_status: TaskStatus,
        reason: &str,
        effect_key_if_ambiguous: Option<&str>,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(world::storage)?;
        let prev_status = Self::verify_active_lease(&tx, task_id, lease_generation, now_ms)?;
        let goal_id: String = tx
            .query_row(
                "SELECT goal_id FROM tasks WHERE task_id = ?1",
                params![task_id],
                |r| r.get(0),
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let goal_status = match new_status {
            TaskStatus::Failed => "failed",
            TaskStatus::Blocked | TaskStatus::UnknownOutcome => "suspended",
            _ => "active",
        };

        if let Some(effect_key) = effect_key_if_ambiguous {
            tx.execute(
                "UPDATE effects
                 SET state = 'ambiguous_suspended', observation_note = ?1, updated_at_ms = ?2
                 WHERE effect_key = ?3",
                params![reason, now_ms, effect_key],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        }

        tx.execute(
            "UPDATE tasks
             SET status = ?1,
                 status_reason = ?2,
                 version = version + 1,
                 lease_deadline_ms = NULL,
                 updated_at_ms = ?3
             WHERE task_id = ?4 AND lease_generation = ?5",
            params![new_status.as_str(), reason, now_ms, task_id, lease_generation],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE goals SET status = ?1, updated_at_ms = ?2 WHERE goal_id = ?3",
            params![goal_status, now_ms, goal_id],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO task_history (
                task_id, from_status, to_status, lease_generation, reason, correlation_id, recorded_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                task_id,
                prev_status,
                new_status.as_str(),
                lease_generation,
                reason,
                format!("corr-term-{task_id}"),
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        self.get_goal_summary(&goal_id)
    }

    /// Owner-initiated task cancellation (RQ-29, Phase 1 slice A). Eligible
    /// non-terminal tasks (`queued`, `retry_wait`, `leased`, `planning`,
    /// `awaiting_approval`, `executing`, `verifying`, `blocked`) move to
    /// `cancelled` with a persisted `task_history` row. The parent settles when
    /// no sibling work or unresolved outcome remains. Terminal tasks
    /// (`completed`, `failed`, `cancelled`, `unknown_outcome`) are a safe no-op
    /// returning `already_terminal: true`.
    /// Unknown tasks are `NotFound`. This deliberately does not touch the
    /// completion paths (`complete_task_with_workbook`) or lease-claim code.
    pub fn cancel_task(
        &mut self,
        task_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<TaskCancelOutcome, ContractError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(world::storage)?;
        let (status_raw, lease_generation, goal_id): (String, i64, String) = tx
            .query_row(
                "SELECT status, lease_generation, goal_id FROM tasks WHERE task_id = ?1",
                params![task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;
        let prev_status = TaskStatus::parse(&status_raw)?;
        let terminal = matches!(
            prev_status,
            TaskStatus::Completed
                | TaskStatus::Failed
                | TaskStatus::Cancelled
                | TaskStatus::UnknownOutcome
        );
        if terminal {
            return Ok(TaskCancelOutcome {
                task_id: task_id.to_string(),
                goal_id,
                previous_status: prev_status,
                task_status: prev_status,
                already_terminal: true,
            });
        }

        Self::persist_task_cancellation(
            &tx, task_id, prev_status, lease_generation, reason, now_ms,
        )?;
        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(TaskCancelOutcome {
            task_id: task_id.to_string(),
            goal_id,
            previous_status: prev_status,
            task_status: TaskStatus::Cancelled,
            already_terminal: false,
        })
    }

    fn persist_task_cancellation(
        tx: &rusqlite::Transaction<'_>,
        task_id: &str,
        prev_status: TaskStatus,
        lease_generation: i64,
        reason: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        tx.execute(
            "UPDATE tasks
             SET status = 'cancelled',
                 status_reason = ?1,
                 version = version + 1,
                 lease_deadline_ms = NULL,
                 updated_at_ms = ?2
             WHERE task_id = ?3",
            params![reason, now_ms, task_id],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE goals
             SET status = CASE WHEN EXISTS (
                     SELECT 1 FROM tasks AS sibling
                     WHERE sibling.goal_id = goals.goal_id AND sibling.status = 'failed'
                 ) THEN 'failed' ELSE 'cancelled' END,
                 updated_at_ms = ?1
             WHERE goal_id = (SELECT goal_id FROM tasks WHERE task_id = ?2)
               AND status IN ('active', 'suspended')
               AND NOT EXISTS (
                   SELECT 1 FROM tasks AS sibling
                   WHERE sibling.goal_id = goals.goal_id
                     AND sibling.status NOT IN ('completed', 'failed', 'cancelled')
               )",
            params![now_ms, task_id],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO task_history (
                task_id, from_status, to_status, lease_generation, reason, correlation_id, recorded_at_ms
             ) VALUES (?1, ?2, 'cancelled', ?3, ?4, ?5, ?6)",
            params![
                task_id,
                prev_status.as_str(),
                lease_generation,
                reason,
                format!("corr-cancel-{task_id}"),
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(())
    }

    /// Phase 2 slice A: durable task list. One row per task with its
    /// human-readable title (`conversation_threads.title` for
    /// `thread_message` tasks, otherwise the task `input_ref`), current
    /// state, latest `task_history` event, related goal, and the pending
    /// approval gating it (if any). Newest first.
    pub fn list_tasks(
        &self,
        status: Option<TaskStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<TaskListItem>, ContractError> {
        let limit = limit.clamp(1, 200);
        let offset = offset.max(0);
        let sql = format!(
            "{TASK_LIST_SELECT} WHERE (?1 IS NULL OR t.status = ?1)
             ORDER BY t.created_at_ms DESC, t.task_id ASC
             LIMIT ?2 OFFSET ?3"
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![status.map(|s| s.as_str()), limit, offset], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, Option<i64>>(13)?,
                    r.get::<_, Option<String>>(14)?,
                ))
            })
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        rows.into_iter().map(map_task_list_row).collect()
    }

    /// Phase 2 slice A: one durable task as a list item. Unknown tasks
    /// are `NotFound`.
    pub fn get_task(&self, task_id: &str) -> Result<TaskListItem, ContractError> {
        let row = self
            .conn
            .query_row(
                &format!("{TASK_LIST_SELECT} WHERE t.task_id = ?1"),
                params![task_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, i64>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, i64>(9)?,
                        r.get::<_, Option<String>>(10)?,
                        r.get::<_, Option<String>>(11)?,
                        r.get::<_, Option<String>>(12)?,
                        r.get::<_, Option<i64>>(13)?,
                        r.get::<_, Option<String>>(14)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;
        map_task_list_row(row)
    }

    /// Read-only task status lookup (Phase 1 slice D): backs the worker's
    /// cooperative-cancellation check (`ControllerService::is_task_cancelled`).
    /// Unknown tasks are `NotFound`.
    pub fn task_status(&self, task_id: &str) -> Result<TaskStatus, ContractError> {
        let status_raw: String = self
            .conn
            .query_row(
                "SELECT status FROM tasks WHERE task_id = ?1",
                params![task_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;
        TaskStatus::parse(&status_raw)
    }

    /// Read-only lease-owner lookup (Phase 1 slice D): backs the bound
    /// metacognitive telemetry recorder, which validates the executing
    /// worker against the authoritative tasks row (`DEF-010`). `None` when
    /// the task was never leased (no bound telemetry can be recorded).
    pub fn task_lease_worker_id(
        &self,
        task_id: &str,
    ) -> Result<Option<String>, ContractError> {
        self.conn
            .query_row(
                "SELECT lease_worker_id FROM tasks WHERE task_id = ?1",
                params![task_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))
    }

    /// Bounded owner dashboard view; unrelated scopes are never scanned into the result.
    pub fn recent_dashboard_goals(&self) -> Result<Vec<GoalSummary>, ContractError> {
        let mut statement = self.conn.prepare(
            "SELECT goal_id FROM goals WHERE scope IN ('personal','notes.local')
             ORDER BY updated_at_ms DESC, goal_id DESC LIMIT 40",
        ).map_err(|e| ContractError::Storage(e.to_string()))?;
        let ids = statement.query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        ids.iter().map(|id| self.get_goal_summary(id)).collect()
    }

    pub fn get_goal_summary(&self, goal_id: &str) -> Result<GoalSummary, ContractError> {
        self.conn
            .query_row(
                "SELECT g.goal_id, t.task_id, g.request_id, g.scope, g.input_ref, g.input_sha256,
                        g.status, t.status, t.status_reason, t.result_category,
                        t.result_artifact_ref, t.result_digest_sha256, t.backend_id,
                        t.lease_generation, t.attempt_count, g.created_at_ms
                 FROM goals g
                 JOIN tasks t ON t.goal_id = g.goal_id
                 WHERE g.goal_id = ?1",
                params![goal_id],
                |r| {
                    let raw_status: String = r.get(7)?;
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        raw_status,
                        r.get::<_, Option<String>>(8)?,
                        r.get::<_, Option<String>>(9)?,
                        r.get::<_, Option<String>>(10)?,
                        r.get::<_, Option<String>>(11)?,
                        r.get::<_, Option<String>>(12)?,
                        r.get::<_, i64>(13)?,
                        r.get::<_, i64>(14)?,
                        r.get::<_, i64>(15)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("goal '{goal_id}'")))
            .and_then(|row| {
                Ok(GoalSummary {
                    goal_id: row.0,
                    task_id: row.1,
                    request_id: row.2,
                    scope: row.3,
                    input_ref: row.4,
                    input_sha256: row.5,
                    goal_status: row.6,
                    task_status: TaskStatus::parse(&row.7)?,
                    status_reason: row.8,
                    category: row.9,
                    result_artifact_ref: row.10,
                    result_digest_sha256: row.11,
                    backend_id: row.12,
                    lease_generation: row.13,
                    attempt_count: row.14,
                    created_at_ms: row.15,
                })
            })
    }

    // --- §9 & §9.1 Persistent Memory, Supersession, Derivation Graph & Deletion ---

    pub fn insert_memory(
        &mut self,
        entry: &MemoryEntryInput,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        let tx = self.conn.transaction().map_err(world::storage)?;
        Self::insert_memory_rows(&tx, entry, now_ms)?;
        tx.commit().map_err(world::storage)
    }

    fn insert_memory_rows(
        tx: &rusqlite::Transaction<'_>, entry: &MemoryEntryInput, now_ms: i64,
    ) -> Result<(), ContractError> {
        if entry.source_kind == "untrusted_external" && entry.memory_class == "procedural" {
            return Err(ContractError::PolicyDenied { reason: "untrusted procedural source".into() });
        }
        let deleted: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM deletion_tombstones WHERE record_id=?1)",
            [&entry.record_id], |row| row.get(0),
        ).map_err(world::storage)?;
        if deleted {
            return Err(ContractError::InvalidState("source was deleted".into()));
        }
        tx.execute(
            "INSERT INTO memory_records (
                record_id, memory_class, scope, sensitivity, source_kind, source_ref,
                statement, confidence_bp, valid_from_ms, expires_at_ms, superseded_by_id, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, ?11)",
            params![
                entry.record_id,
                entry.memory_class,
                entry.scope,
                entry.sensitivity,
                entry.source_kind,
                entry.source_ref,
                entry.statement,
                entry.confidence_bp,
                entry.valid_from_ms,
                entry.expires_at_ms,
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;
        tx.execute(
            "INSERT INTO memory_fts (record_id, statement) VALUES (?1, ?2)",
            params![entry.record_id, entry.statement],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn link_derivation(
        &mut self,
        parent_record_id: &str,
        derived_kind: &str,
        derived_ref: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO memory_derivations (
                    parent_record_id, derived_kind, derived_ref, created_at_ms
                 ) VALUES (?1, ?2, ?3, ?4)",
                params![parent_record_id, derived_kind, derived_ref, now_ms],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Supersedes an older fact with an owner-confirmed correction while preserving audit history (§9.1).
    pub fn supersede_memory(
        &mut self,
        old_record_id: &str,
        correction: &MemoryEntryInput,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        let tx = self.conn.transaction().map_err(world::storage)?;
        Self::insert_memory_rows(&tx, correction, now_ms)?;
        let changed = tx.execute(
            "UPDATE memory_records SET superseded_by_id = ?1
             WHERE record_id = ?2 AND record_id <> ?1 AND scope = ?3 AND sensitivity = ?4
               AND superseded_by_id IS NULL",
            params![correction.record_id, old_record_id, correction.scope, correction.sensitivity],
        ).map_err(world::storage)?;
        if changed != 1 {
            return Err(ContractError::InvalidState("correction requires a current source of matching scope and sensitivity".into()));
        }
        tx.commit().map_err(world::storage)
    }

    /// Filters by requesting scope, sensitivity allowance, validity window, and supersession
    /// BEFORE returning ranked FTS5 results (§9.1).
    pub fn search_memory_scoped(
        &self,
        fts_query: &str,
        allowed_scopes: &[&str],
        allow_private_career: bool,
        now_ms: i64,
        limit: usize,
    ) -> Result<Vec<RetrievedMemory>, ContractError> {
        if allowed_scopes.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let scopes = serde_json::to_string(allowed_scopes)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let mut stmt = self.conn.prepare(
            "SELECT m.record_id, m.statement, m.source_kind, m.source_ref, m.sensitivity
             FROM memory_fts JOIN memory_records m ON m.record_id = memory_fts.record_id
             WHERE memory_fts MATCH ?1 AND m.scope IN (SELECT value FROM json_each(?2))
               AND (m.sensitivity IN ('public','personal') OR (?3 AND m.sensitivity = 'private_career'))
               AND m.superseded_by_id IS NULL AND m.valid_from_ms <= ?4
               AND (m.expires_at_ms IS NULL OR m.expires_at_ms > ?4)
               AND NOT EXISTS (
                   WITH RECURSIVE ancestors(id) AS (
                       SELECT parent_record_id FROM memory_derivations
                        WHERE derived_kind='memory_record' AND derived_ref=m.record_id
                       UNION
                       SELECT edge.parent_record_id FROM ancestors a JOIN memory_derivations edge
                         ON edge.derived_kind='memory_record' AND edge.derived_ref=a.id
                   )
                   SELECT 1 FROM ancestors LEFT JOIN memory_records parent ON parent.record_id=ancestors.id
                    WHERE parent.record_id IS NULL OR parent.superseded_by_id IS NOT NULL
                       OR parent.valid_from_ms>?4 OR parent.expires_at_ms<=?4
                       OR parent.scope NOT IN (SELECT value FROM json_each(?2))
                       OR NOT (parent.sensitivity IN ('public','personal')
                               OR (?3 AND parent.sensitivity='private_career'))
               )
             ORDER BY bm25(memory_fts), m.record_id LIMIT ?5"
        ).map_err(world::storage)?;
        let rows = stmt.query_map(params![fts_query, scopes, allow_private_career, now_ms,
            i64::try_from(limit).unwrap_or(i64::MAX)], |r| Ok(RetrievedMemory {
                record_id: r.get(0)?, statement: r.get(1)?, source_kind: r.get(2)?,
                source_ref: r.get(3)?, sensitivity: r.get(4)?,
            })).map_err(world::storage)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(world::storage)
    }

    /// Deletes a memory record, its FTS5 entries, and derived records/artifacts, recording an
    /// opaque tombstone so restored backups purge deleted items before enabling retrieval (§9.1).
    pub fn delete_memory_cascade(
        &mut self,
        record_id: &str,
        reason_code: &str,
        now_ms: i64,
    ) -> Result<Vec<String>, ContractError> {
        self.purge_memory(record_id, reason_code, now_ms, false)
    }

    fn purge_memory(
        &mut self, record_id: &str, reason_code: &str, now_ms: i64, replay: bool,
    ) -> Result<Vec<String>, ContractError> {
        // Fence concurrent writers before discovering descendants, so a new derivation
        // cannot appear between traversal and deletion.
        let tx = self.conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let mut to_purge = vec![record_id.to_string()];
        let mut artifact_paths = Vec::new();
        let mut idx = 0;

        while idx < to_purge.len() {
            let current = to_purge[idx].clone();
            idx += 1;
            let mut stmt = tx
                .prepare(
                    "SELECT derived_kind, derived_ref
                     FROM memory_derivations
                     WHERE parent_record_id = ?1",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let edges: Vec<(String, String)> = stmt
                .query_map(params![current], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| ContractError::Storage(e.to_string()))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| ContractError::Storage(e.to_string()))?;

            for (kind, target) in edges {
                if kind == "memory_record" && !to_purge.contains(&target) {
                    to_purge.push(target);
                } else if kind == "artifact_file" {
                    artifact_paths.push(target);
                }
            }
        }

        for id in to_purge.iter().rev() {
            tx.execute(
                "UPDATE memory_records SET superseded_by_id = record_id WHERE superseded_by_id = ?1",
                params![id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
            tx.execute(
                "DELETE FROM memory_fts WHERE record_id = ?1",
                params![id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
            tx.execute(
                "DELETE FROM memory_derivations WHERE parent_record_id = ?1 OR (derived_kind = 'memory_record' AND derived_ref = ?1)",
                params![id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
            tx.execute(
                "DELETE FROM memory_records WHERE record_id = ?1",
                params![id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
            tx.execute(
                "INSERT OR REPLACE INTO deletion_tombstones (
                    record_id, record_id_sha256, deleted_at_ms, reason_code
                 ) VALUES (?1, ?2, ?3, ?4)",
                params![id, sha256_hex(id.as_bytes()), now_ms, reason_code],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        }

        // Retain the graph on failure, so retry can finish outstanding file removals.
        // A backup can name a file on a different machine or a reused live path.
        for path in artifact_paths {
            if replay {
                match std::fs::symlink_metadata(&path) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Ok(_) => return Err(ContractError::Storage(
                        "restored source references an existing artifact; reconcile the archive before retrieval".into()
                    )),
                    Err(e) => return Err(ContractError::Storage(format!("inspect archived derivative: {e}"))),
                }
            }
            match std::fs::remove_file(&path) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(ContractError::Storage(format!("remove derived artifact: {e}"))),
            }
        }
        tx.commit().map_err(world::storage)?;
        Ok(to_purge)
    }

    pub fn export_tombstones(&self) -> Result<Vec<(String, String)>, ContractError> {
        let mut stmt = self
            .conn
            .prepare("SELECT record_id, reason_code FROM deletion_tombstones")
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(rows)
    }

    /// Replays retained deletion tombstones onto a restored older backup snapshot before retrieval.
    pub fn apply_retained_tombstones(
        &mut self,
        tombstones: &[(String, String)],
        now_ms: i64,
    ) -> Result<usize, ContractError> {
        let mut purged = 0;
        for (record_id, reason) in tombstones {
            purged += self
                .purge_memory(record_id, reason, now_ms, true)?
                .len();
        }
        Ok(purged)
    }

    pub fn backup_to_file(&self, dest: &Path) -> Result<(), ContractError> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| ContractError::Storage(format!("mkdir backup dir: {e}")))?;
        }
        let mut dst_conn = Connection::open(dest)
            .map_err(|e| ContractError::Storage(format!("open backup dest: {e}")))?;
        let backup = rusqlite::backup::Backup::new(&self.conn, &mut dst_conn)
            .map_err(|e| ContractError::Storage(format!("init sqlite backup: {e}")))?;
        backup
            .run_to_completion(64, std::time::Duration::from_millis(5), None)
            .map_err(|e| ContractError::Storage(format!("run sqlite backup: {e}")))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// §9.1 Retrieval, conflicting-fact correction, scope isolation, expiry, and backup deletion replay.
    #[test]
    fn memory_retrieval_correction_scope_and_backup_deletion_acceptance() {
        let tmp = TempDir::new().expect("tempdir");
        let db_path = tmp.path().join("controller.db");
        let backup_path = tmp.path().join("backup-before-delete.db");
        let derived_file = tmp.path().join("derived-career-summary.txt");
        std::fs::write(&derived_file, "derived summary").expect("write derived");

        let mut store = DurableStore::open(&db_path).expect("open store");

        // 1. Two conflicting facts + owner correction superseding the old one
        store
            .insert_memory(
                &MemoryEntryInput {
                    record_id: "fact-city-old".into(),
                    memory_class: "semantic".into(),
                    scope: "profile.general".into(),
                    sensitivity: "personal".into(),
                    source_kind: "model_inferred".into(),
                    source_ref: "chat:2026-01".into(),
                    statement: "Preferred work arrangement is full relocation to Austin".into(),
                    confidence_bp: 6500,
                    valid_from_ms: 1_000,
                    expires_at_ms: None,
                },
                1_000,
            )
            .unwrap();

        store
            .supersede_memory(
                "fact-city-old",
                &MemoryEntryInput {
                    record_id: "fact-city-corrected".into(),
                    memory_class: "semantic".into(),
                    scope: "profile.general".into(),
                    sensitivity: "personal".into(),
                    source_kind: "owner_confirmed".into(),
                    source_ref: "correction:2026-12".into(),
                    statement: "Preferred work arrangement is remote or Chicago hybrid".into(),
                    confidence_bp: 10_000,
                    valid_from_ms: 2_000,
                    expires_at_ms: None,
                },
                2_000,
            )
            .unwrap();

        // 2. Private career record + derived summary record + derived file
        store
            .insert_memory(
                &MemoryEntryInput {
                    record_id: "career-comp-1".into(),
                    memory_class: "semantic".into(),
                    scope: "career.private".into(),
                    sensitivity: "private_career".into(),
                    source_kind: "owner_confirmed".into(),
                    source_ref: "profile:compensation".into(),
                    statement: "Target base compensation band for Rust systems roles".into(),
                    confidence_bp: 10_000,
                    valid_from_ms: 1_000,
                    expires_at_ms: None,
                },
                2_100,
            )
            .unwrap();
        store
            .insert_memory(
                &MemoryEntryInput {
                    record_id: "career-comp-summary".into(),
                    memory_class: "semantic".into(),
                    scope: "career.private".into(),
                    sensitivity: "private_career".into(),
                    source_kind: "model_inferred".into(),
                    source_ref: "derive:career-comp-1".into(),
                    statement: "Derived summary of Rust systems compensation band".into(),
                    confidence_bp: 9000,
                    valid_from_ms: 2_100,
                    expires_at_ms: None,
                },
                2_100,
            )
            .unwrap();
        store
            .link_derivation("career-comp-1", "memory_record", "career-comp-summary", 2_100)
            .unwrap();
        store
            .link_derivation(
                "career-comp-1",
                "artifact_file",
                &derived_file.to_string_lossy(),
                2_100,
            )
            .unwrap();

        // 3. Expired commitment
        store
            .insert_memory(
                &MemoryEntryInput {
                    record_id: "commit-expired".into(),
                    memory_class: "prospective".into(),
                    scope: "profile.general".into(),
                    sensitivity: "personal".into(),
                    source_kind: "owner_confirmed".into(),
                    source_ref: "reminder:old".into(),
                    statement: "Submit Q1 systems benchmark arrangement draft".into(),
                    confidence_bp: 10_000,
                    valid_from_ms: 1_000,
                    expires_at_ms: Some(3_000),
                },
                1_000,
            )
            .unwrap();

        // Take consistent SQLite online backup BEFORE deletion
        store.backup_to_file(&backup_path).unwrap();

        // Query A: Superseded fact and expired commitment excluded; corrected fact returned with provenance
        let hits = store
            .search_memory_scoped("arrangement", &["profile.general"], false, 5_000, 10)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].record_id, "fact-city-corrected");
        assert_eq!(hits[0].source_ref, "correction:2026-12");

        // Query B: Private career record blocked when career scope / sensitivity not granted
        let unauthorized = store
            .search_memory_scoped("compensation", &["profile.general"], false, 5_000, 10)
            .unwrap();
        assert!(unauthorized.is_empty());

        let authorized = store
            .search_memory_scoped(
                "compensation",
                &["profile.general", "career.private"],
                true,
                5_000,
                10,
            )
            .unwrap();
        assert_eq!(authorized.len(), 2);

        // Cascading deletion removes parent, derived summary, FTS entries, and derived artifact file
        store
            .delete_memory_cascade("career-comp-1", "owner_delete_request", 6_000)
            .unwrap();
        assert!(!derived_file.exists());
        let post_delete = store
            .search_memory_scoped("compensation", &["career.private"], true, 6_001, 10)
            .unwrap();
        assert!(post_delete.is_empty());

        // Restore older backup to isolated path and replay tombstones before retrieval
        let tombstones = store.export_tombstones().unwrap();
        let mut restored = DurableStore::open(&backup_path).unwrap();
        restored
            .apply_retained_tombstones(&tombstones, 7_000)
            .unwrap();
        let restored_hits = restored
            .search_memory_scoped("compensation", &["career.private"], true, 7_001, 10)
            .unwrap();
        assert!(restored_hits.is_empty());
    }

    use cognitive_contracts::{
        ActionType, NoteCategory, WriteArtifactArgs, ACTION_SCHEMA_VERSION,
    };
    use std::collections::BTreeSet;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CompletionTableCounts {
        memory_records: i64,
        memory_fts: i64,
        task_history: i64,
        task_history_completed: i64,
        experience_episodes: i64,
        outbox_events: i64,
        workspace_artifacts: i64,
    }

    fn completion_table_counts(store: &DurableStore) -> CompletionTableCounts {
        let count = |sql: &str| -> i64 {
            store
                .conn
                .query_row(sql, [], |r| r.get(0))
                .unwrap_or_else(|e| panic!("count [{sql}]: {e}"))
        };
        CompletionTableCounts {
            memory_records: count("SELECT COUNT(*) FROM memory_records"),
            memory_fts: count("SELECT COUNT(*) FROM memory_fts"),
            task_history: count("SELECT COUNT(*) FROM task_history"),
            task_history_completed: count(
                "SELECT COUNT(*) FROM task_history WHERE to_status = 'completed'",
            ),
            experience_episodes: count("SELECT COUNT(*) FROM experience_episodes"),
            outbox_events: count("SELECT COUNT(*) FROM outbox_events"),
            workspace_artifacts: count("SELECT COUNT(*) FROM workspace_artifacts"),
        }
    }

    fn submit_classify_note_goal(
        store: &mut DurableStore,
        request_id: &str,
        input_bytes: &[u8],
        now_ms: i64,
    ) -> GoalSummary {
        store
            .submit_goal(
                &SubmitGoalRequest {
                    request_id: request_id.into(),
                    owner: "owner".into(),
                    scope: "notes.local".into(),
                    goal_kind: "classify_note".into(),
                    input_ref: format!("fixtures/{request_id}.txt"),
                    input_bytes: input_bytes.to_vec(),
                    priority: 50,
                },
                now_ms,
            )
            .expect("submit goal")
    }

    /// R3-01 (normal path): completing a task twice with identical evidence
    /// returns the persisted receipt and writes no duplicate rows; a replay
    /// with conflicting evidence is rejected; completing from a terminal
    /// non-completed status is rejected.
    #[test]
    fn complete_task_is_idempotent_on_identical_replay_and_rejects_conflicts() {
        let tmp = TempDir::new().expect("tempdir");
        let db_path = tmp.path().join("controller.db");
        let mut store = DurableStore::open(&db_path).expect("open store");

        let now_ms = 1_772_300_000_000_i64;
        let summary = submit_classify_note_goal(
            &mut store,
            "req-r3-01-normal",
            b"synthetic note payload",
            now_ms,
        );
        let leased = store
            .claim_next_task("worker-1", 30_000, now_ms + 100)
            .expect("claim")
            .expect("leased task");
        assert_eq!(leased.task_id, summary.task_id);

        let evidence = VerifiedEffectEvidence {
            effect_key: format!("eff-{}", leased.task_id),
            approval_id: "appr-none".into(),
            action_digest_sha256: "b".repeat(64),
            artifact_path: format!("notes.local/{}/classification.json", leased.task_id),
            artifact_sha256: "a".repeat(64),
            category: NoteCategory::Project,
            backend_id: "test_fake:v1".into(),
            adopted_from_prior_attempt: false,
            verifier_version: "v1".into(),
        };

        let first = store
            .complete_task_verified(
                &leased.task_id,
                leased.lease_generation,
                &evidence,
                now_ms + 200,
            )
            .expect("first completion");
        assert_eq!(first.goal_status, "completed");
        assert_eq!(first.task_status, TaskStatus::Completed);
        assert_eq!(
            first.result_digest_sha256.as_deref(),
            Some(evidence.artifact_sha256.as_str())
        );

        let counts = completion_table_counts(&store);
        assert_eq!(counts.memory_records, 1, "one episodic memory row");
        assert_eq!(counts.memory_fts, 1, "one FTS row");
        assert_eq!(counts.task_history_completed, 1, "one completed history row");

        // (a) Identical replay: same receipt, no new rows in any table.
        let replay = store
            .complete_task_verified(
                &leased.task_id,
                leased.lease_generation,
                &evidence,
                now_ms + 300,
            )
            .expect("identical replay must succeed");
        assert_eq!(replay, first, "replay must return the persisted receipt");
        assert_eq!(completion_table_counts(&store), counts);

        // (b) Conflicting replay: a different artifact digest is rejected
        // and writes nothing.
        let mut conflicting = evidence.clone();
        conflicting.artifact_sha256 = "c".repeat(64);
        let err = store
            .complete_task_verified(
                &leased.task_id,
                leased.lease_generation,
                &conflicting,
                now_ms + 400,
            )
            .expect_err("conflicting replay must be rejected");
        assert!(
            matches!(err, ContractError::InvalidState(_)),
            "unexpected error: {err}"
        );
        assert_eq!(completion_table_counts(&store), counts);

        // Terminal non-completed status: fail a second task, then completion
        // with its own valid lease is rejected.
        let summary2 = submit_classify_note_goal(
            &mut store,
            "req-r3-01-failed",
            b"second note payload",
            now_ms + 1_000,
        );
        let leased2 = store
            .claim_next_task("worker-1", 30_000, now_ms + 1_100)
            .expect("claim 2")
            .expect("leased task 2");
        assert_eq!(leased2.task_id, summary2.task_id);
        store
            .transition_task_terminal_or_blocked(
                &leased2.task_id,
                leased2.lease_generation,
                TaskStatus::Failed,
                "boom",
                None,
                now_ms + 1_200,
            )
            .expect("fail task 2");
        let evidence2 = VerifiedEffectEvidence {
            effect_key: format!("eff-{}", leased2.task_id),
            approval_id: "appr-none".into(),
            action_digest_sha256: "b".repeat(64),
            artifact_path: format!("notes.local/{}/classification.json", leased2.task_id),
            artifact_sha256: "a".repeat(64),
            category: NoteCategory::Project,
            backend_id: "test_fake:v1".into(),
            adopted_from_prior_attempt: false,
            verifier_version: "v1".into(),
        };
        let err = store
            .complete_task_verified(
                &leased2.task_id,
                leased2.lease_generation,
                &evidence2,
                now_ms + 1_300,
            )
            .expect_err("completing a failed task must be rejected");
        assert!(
            matches!(err, ContractError::InvalidState(_)),
            "unexpected error: {err}"
        );
    }

    /// R3-01 (workbook path): the workbook completion agrees with the normal
    /// path — identical replay returns the persisted receipt, writes no
    /// duplicate rows, and does not fail on the workspace_artifacts primary
    /// key; a different workbook is rejected.
    #[test]
    fn complete_task_with_workbook_is_idempotent_on_identical_replay() {
        let tmp = TempDir::new().expect("tempdir");
        let db_path = tmp.path().join("controller.db");
        let mut store = DurableStore::open(&db_path).expect("open store");

        let now_ms = 1_772_300_000_000_i64;
        let recipe_sha = sha256_hex(cognitive_contracts::TABLE_SKILL_RECIPE.as_bytes());
        let backend_id = format!(
            "asda_skill:table_to_xlsx_extractor:builtin-table-v1:{recipe_sha}"
        );

        let summary = submit_classify_note_goal(
            &mut store,
            "req-r3-01-workbook",
            b"asda:table_to_xlsx\n| Col | Val |\n|---|---|\n| a | 1 |",
            now_ms,
        );
        let leased = store
            .claim_next_task("worker-1", 30_000, now_ms + 100)
            .expect("claim")
            .expect("leased task");

        let target_path = format!("sandbox/{}/ExtractedTable.xlsx", leased.task_id);
        let proposal = ProposedAction {
            task_id: leased.task_id.clone(),
            attempt_id: leased.attempt_id.clone(),
            lease_generation: leased.lease_generation,
            scope: "notes.local".into(),
            action_type: ActionType::WriteClassificationArtifact,
            schema_version: ACTION_SCHEMA_VERSION,
            args: WriteArtifactArgs {
                goal_id: summary.goal_id.clone(),
                task_id: leased.task_id.clone(),
                source_ref: "fixtures/req-r3-01-workbook.txt".into(),
                source_sha256: summary.input_sha256.clone(),
                category: NoteCategory::Project,
                backend_id: backend_id.clone(),
                is_test_fake: true,
            },
            target_path: target_path.clone(),
        };
        let approval = store
            .record_issued_approval(&proposal, 30_000, now_ms + 200)
            .expect("issue approval");
        // The builtin-table-v1 registry state must exist before the approval
        // is consumed: revalidate requires it for this backend id.
        let checkpoint = serde_json::json!({
            "active_by_capability": {"table_to_xlsx_extractor": "builtin-table-v1"},
            "candidates": {"builtin-table-v1": {
                "artifact_digest_sha256": recipe_sha,
                "state": "active",
            }},
        })
        .to_string();
        store
            .conn
            .execute(
                "INSERT INTO asda_registry_state(id, revision, checkpoint_json, updated_at_ms)
                 VALUES (1, 1, ?1, ?2)",
                params![checkpoint, now_ms + 200],
            )
            .expect("seed asda registry");
        let mut allowed = BTreeSet::new();
        allowed.insert(ActionType::WriteClassificationArtifact.as_str().to_string());
        store
            .revalidate_and_consume_approval(
                &leased.task_id,
                leased.lease_generation,
                &approval.approval_id,
                &approval.action_digest_sha256,
                &allowed,
                now_ms + 300,
            )
            .expect("consume approval");

        let workbook = workbook::Workbook::new(
            b"PK\x03\x04fake-xlsx-bytes-r3-01",
            summary.input_sha256.clone(),
            recipe_sha.clone(),
            3,
        );
        let evidence = VerifiedEffectEvidence {
            effect_key: approval.effect_key.clone(),
            approval_id: approval.approval_id.clone(),
            action_digest_sha256: approval.action_digest_sha256.clone(),
            artifact_path: target_path,
            artifact_sha256: "d".repeat(64),
            category: NoteCategory::Project,
            backend_id: backend_id.clone(),
            adopted_from_prior_attempt: false,
            verifier_version: "v1".into(),
        };

        let first = store
            .complete_task_with_workbook(
                &leased.task_id,
                leased.lease_generation,
                &evidence,
                Some(&workbook),
                now_ms + 400,
            )
            .expect("first workbook completion");
        assert_eq!(first.goal_status, "completed");
        assert_eq!(
            first.result_artifact_ref.as_deref(),
            Some(format!("xlsx-task-{}", leased.task_id).as_str())
        );
        assert_eq!(
            first.result_digest_sha256.as_deref(),
            Some(workbook.sha256.as_str())
        );
        let counts = completion_table_counts(&store);
        assert_eq!(counts.memory_records, 1, "one episodic memory row");
        assert_eq!(counts.memory_fts, 1, "one FTS row");
        assert_eq!(counts.task_history_completed, 1, "one completed history row");
        assert_eq!(counts.workspace_artifacts, 1, "one workbook artifact row");

        // (a) Identical replay: same receipt, no new rows, no PK conflict.
        let replay = store
            .complete_task_with_workbook(
                &leased.task_id,
                leased.lease_generation,
                &evidence,
                Some(&workbook),
                now_ms + 500,
            )
            .expect("identical workbook replay must succeed");
        assert_eq!(replay, first, "replay must return the persisted receipt");
        assert_eq!(completion_table_counts(&store), counts);

        // (b) Conflicting replay: a different workbook is rejected and
        // writes nothing.
        let other = workbook::Workbook::new(
            b"PK\x03\x04different-xlsx-bytes-r3-01",
            summary.input_sha256.clone(),
            recipe_sha.clone(),
            3,
        );
        let err = store
            .complete_task_with_workbook(
                &leased.task_id,
                leased.lease_generation,
                &evidence,
                Some(&other),
                now_ms + 600,
            )
            .expect_err("conflicting workbook replay must be rejected");
        assert!(
            matches!(err, ContractError::InvalidState(_)),
            "unexpected error: {err}"
        );
        assert_eq!(completion_table_counts(&store), counts);
    }
    /// RQ-29 (Phase 1 slice A): task cancellation transitions.
    #[test]
    fn cancel_task_queued_to_cancelled_and_safe_noop_when_terminal() {
        let tmp = TempDir::new().expect("tempdir");
        let db_path = tmp.path().join("controller.db");
        let mut store = DurableStore::open(&db_path).expect("open store");

        let summary = store
            .submit_goal(
                &SubmitGoalRequest {
                    request_id: "req-cancel-1".into(),
                    owner: "owner".into(),
                    scope: "notes.local".into(),
                    goal_kind: "classify_note".into(),
                    input_ref: "note-1.md".into(),
                    input_bytes: b"note body".to_vec(),
                    priority: 50,
                },
                1_000,
            )
            .unwrap();
        assert_eq!(summary.task_status, TaskStatus::Queued);

        // Queued -> cancelled, with persisted record.
        let out = store
            .cancel_task(&summary.task_id, "cancelled_by_owner", 2_000)
            .unwrap();
        assert!(!out.already_terminal);
        assert_eq!(out.previous_status, TaskStatus::Queued);
        assert_eq!(out.task_status, TaskStatus::Cancelled);
        assert_eq!(out.goal_id, summary.goal_id);
        let after = store.get_goal_summary(&summary.goal_id).unwrap();
        assert_eq!(after.task_status, TaskStatus::Cancelled);
        assert_eq!(after.goal_status, "cancelled");

        // History row records the transition.
        let history: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM task_history WHERE task_id = ?1 AND to_status = 'cancelled'",
                [&summary.task_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(history, 1);

        // Second cancel is a safe no-op, not an error, and changes nothing.
        let again = store
            .cancel_task(&summary.task_id, "cancelled_by_owner", 3_000)
            .unwrap();
        assert!(again.already_terminal);
        assert_eq!(again.previous_status, TaskStatus::Cancelled);
        assert_eq!(again.task_status, TaskStatus::Cancelled);
        let still = store.get_goal_summary(&summary.goal_id).unwrap();
        assert_eq!(still.task_status, TaskStatus::Cancelled);
    }

    #[test]
    fn review_cancellation_preserves_active_siblings_and_rolls_back_on_history_failure() {
        use cognitive_contracts::ops::ReviewDecisionRequest;

        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("controller.db");
        let mut store = DurableStore::open(&db_path).unwrap();
        let goal = store.submit_goal(&SubmitGoalRequest {
            request_id: "review-multi-task".into(),
            owner: "owner".into(),
            scope: "notes.local".into(),
            goal_kind: "classify_note".into(),
            input_ref: "note:shared-goal".into(),
            input_bytes: b"synthetic note".to_vec(),
            priority: 50,
        }, 1_000).unwrap();
        let sibling = "sibling-task";
        store.conn.execute(
            "INSERT INTO tasks (task_id, goal_id, task_kind, scope, input_ref, input_sha256,
                                status, next_eligible_at_ms, created_at_ms, updated_at_ms)
             SELECT ?1, goal_id, task_kind, scope, input_ref, input_sha256,
                    'queued', next_eligible_at_ms, created_at_ms, updated_at_ms
             FROM tasks WHERE task_id = ?2",
            params![sibling, goal.task_id],
        ).unwrap();
        let review = ReviewDecisionRequest::RerouteOrCancelTask {
            task_id: goal.task_id.clone(),
            expected_version: 1,
            action: "cancel".into(),
            fallback_capability: None,
            decided_by: "owner".into(),
        };
        assert!(store.apply_review_decision(&review, 2_000).unwrap().committed);
        assert_eq!(store.get_goal_summary(&goal.goal_id).unwrap().goal_status, "active");
        assert_eq!(store.task_status(sibling).unwrap(), TaskStatus::Queued);

        store.conn.execute_batch(
            "CREATE TRIGGER fail_cancellation_history BEFORE INSERT ON task_history
             WHEN NEW.task_id = 'sibling-task' AND NEW.to_status = 'cancelled'
             BEGIN SELECT RAISE(ABORT, 'synthetic history write failure'); END;",
        ).unwrap();
        assert!(matches!(
            store.cancel_task(sibling, "owner requested cancellation", 3_000),
            Err(ContractError::Storage(_))
        ));
        drop(store);

        let mut store = DurableStore::open(&db_path).unwrap();
        assert_eq!(store.get_goal_summary(&goal.goal_id).unwrap().goal_status, "active");
        let task = store.get_task(sibling).unwrap();
        assert_eq!(task.status, TaskStatus::Queued);
        assert_eq!(task.version, 1);
        store.conn.execute_batch("DROP TRIGGER fail_cancellation_history").unwrap();
        store.cancel_task(sibling, "owner requested cancellation", 4_000).unwrap();
        drop(store);

        let mut store = DurableStore::open(&db_path).unwrap();
        assert!(!store.apply_review_decision(&review, 5_000).unwrap().committed);
        assert_eq!(store.get_goal_summary(&goal.goal_id).unwrap().goal_status, "cancelled");
        for (task_id, at) in [(goal.task_id.as_str(), 2_000), (sibling, 4_000)] {
            let task = store.get_task(task_id).unwrap();
            assert_eq!(task.status, TaskStatus::Cancelled);
            assert_eq!(task.version, 2);
            assert_eq!(task.last_event.unwrap().recorded_at_ms, at);
            let count: i64 = store.conn.query_row(
                "SELECT COUNT(*) FROM task_history WHERE task_id = ?1 AND to_status = 'cancelled'",
                [task_id], |row| row.get(0),
            ).unwrap();
            assert_eq!(count, 1);
        }
    }

    #[test]
    fn cancel_task_leased_task_cancels_and_unknown_task_is_not_found() {
        let tmp = TempDir::new().expect("tempdir");
        let db_path = tmp.path().join("controller.db");
        let mut store = DurableStore::open(&db_path).expect("open store");

        let summary = store
            .submit_goal(
                &SubmitGoalRequest {
                    request_id: "req-cancel-2".into(),
                    owner: "owner".into(),
                    scope: "notes.local".into(),
                    goal_kind: "classify_note".into(),
                    input_ref: "note-2.md".into(),
                    input_bytes: b"note body".to_vec(),
                    priority: 50,
                },
                1_000,
            )
            .unwrap();

        // Claim the task so it is leased, then cancel it.
        let leased = store
            .claim_next_task("worker-1", 60_000, 1_500)
            .unwrap()
            .expect("task claimed");
        assert_eq!(leased.task_id, summary.task_id);
        let out = store
            .cancel_task(&summary.task_id, "cancelled_by_owner", 2_000)
            .unwrap();
        assert!(!out.already_terminal);
        assert_eq!(out.previous_status, TaskStatus::Leased);
        assert_eq!(out.task_status, TaskStatus::Cancelled);

        // Unknown task id is NotFound, not a silent no-op.
        assert!(matches!(
            store.cancel_task("task-does-not-exist", "x", 2_000),
            Err(ContractError::NotFound(_))
        ));
    }

    /// Phase 2 slice A: `list_tasks` returns created tasks newest-first
    /// with title, state, last event and goal link; status filter and
    /// pagination narrow it; `get_task` is 404 for unknown ids.
    #[test]
    fn phase2_list_tasks_returns_created_task_with_title_state_and_last_event() {
        let tmp = TempDir::new().expect("tempdir");
        let db_path = tmp.path().join("controller.db");
        let mut store = DurableStore::open(&db_path).expect("open store");
        let now_ms = 1_772_300_000_000_i64;
        let summary = submit_classify_note_goal(&mut store, "req-list-1", b"note one", now_ms);
        let summary2 =
            submit_classify_note_goal(&mut store, "req-list-2", b"note two", now_ms + 1_000);

        let all = store.list_tasks(None, 50, 0).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].task_id, summary2.task_id, "newest first");
        assert_eq!(all[0].title, "fixtures/req-list-2.txt");
        assert_eq!(all[0].task_kind, "classify_note");
        assert_eq!(all[0].status, TaskStatus::Queued);
        assert_eq!(all[0].goal_id, summary2.goal_id);
        assert_eq!(all[0].required_approval_id, None);
        let ev = all[0].last_event.as_ref().expect("last event");
        assert_eq!(ev.to_status, "queued");
        assert_eq!(ev.from_status, None);
        assert_eq!(ev.reason.as_deref(), Some("goal_submitted"));
        assert_eq!(ev.recorded_at_ms, now_ms + 1_000);

        assert_eq!(store.list_tasks(Some(TaskStatus::Queued), 50, 0).unwrap().len(), 2);
        assert!(store
            .list_tasks(Some(TaskStatus::Completed), 50, 0)
            .unwrap()
            .is_empty());
        let page = store.list_tasks(None, 1, 1).unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].task_id, summary.task_id);

        let one = store.get_task(&summary.task_id).unwrap();
        assert_eq!(one.title, "fixtures/req-list-1.txt");
        assert!(matches!(
            store.get_task("task-nope"),
            Err(ContractError::NotFound(_))
        ));
    }

    fn confirm_test_commitment(
        store: &mut DurableStore,
        request_id: &str,
        title: &str,
        now_ms: i64,
    ) -> cognitive_contracts::ops::CommitmentRecord {
        let captured = store
            .capture_inbox_item(
                &cognitive_contracts::ops::CaptureInboxRequest {
                    request_id: format!("{request_id}-inb"),
                    raw_text: format!("{title} raw"),
                    source: "test".into(),
                    scope: "personal".into(),
                    url_ref: None,
                    owner_timezone: "America/Chicago".into(),
                },
                now_ms,
            )
            .unwrap();
        store
            .confirm_inbox_commitment(
                &cognitive_contracts::ops::ConfirmCommitmentRequest {
                    confirm_request_id: format!("{request_id}-confirm"),
                    inbox_id: captured.inbox_id,
                    title: title.into(),
                    due_local_date: Some("2026-12-20".into()),
                    due_at_ms: None,
                    is_all_day: true,
                    timezone: "America/Chicago".into(),
                },
                now_ms + 1_000,
            )
            .unwrap()
    }

    /// Phase 2 slice A: commitment snooze / reschedule / cancel persist
    /// (re-read + reopen), the list reflects each transition, and
    /// `cancelled` becomes reachable only through `cancel_commitment`.
    #[test]
    fn phase2_commitment_snooze_reschedule_cancel_persist_and_list() {
        let tmp = TempDir::new().expect("tempdir");
        let db_path = tmp.path().join("controller.db");
        let mut store = DurableStore::open(&db_path).expect("open store");
        let now_ms = 1_772_300_000_000_i64;
        let c1 = confirm_test_commitment(&mut store, "cmt-a", "Call the dentist", now_ms);
        let c2 = confirm_test_commitment(&mut store, "cmt-b", "Buy milk", now_ms + 5_000);
        assert_eq!(c1.status, "upcoming");
        assert_eq!(c1.due_local_date.as_deref(), Some("2026-12-20"));

        assert_eq!(
            store.list_commitments(Some("upcoming"), 50, 0).unwrap().len(),
            2
        );
        assert!(matches!(
            store.list_commitments(Some("bogus"), 50, 0),
            Err(ContractError::InvalidState(_))
        ));

        // Snooze by one hour from server time; the new deadline is exact.
        let snooze_now = now_ms + 10_000;
        let snoozed = store
            .snooze_commitment(&c1.commitment_id, 3_600_000, snooze_now)
            .unwrap();
        assert_eq!(snoozed.due_at_ms, Some(snooze_now + 3_600_000));
        assert_eq!(snoozed.version, c1.version + 1);
        assert!(snoozed.due_local_date.is_some());
        assert_eq!(
            store.get_commitment(&c1.commitment_id).unwrap().due_at_ms,
            Some(snooze_now + 3_600_000),
            "snooze persisted"
        );
        assert!(matches!(
            store.snooze_commitment(&c1.commitment_id, 0, snooze_now),
            Err(ContractError::InvalidState(_))
        ));
        assert!(matches!(
            store.snooze_commitment("cmt-nope", 60_000, snooze_now),
            Err(ContractError::NotFound(_))
        ));

        // Reschedule by date resolves to 09:00 local in the commitment tz.
        let resched = store
            .reschedule_commitment(&c1.commitment_id, Some("2026-12-25"), None, snooze_now + 20_000)
            .unwrap();
        assert_eq!(resched.due_local_date.as_deref(), Some("2026-12-25"));
        let expected_ms = crate::inbox_today::local_wall_to_utc_ms(
            2026,
            12,
            25,
            9,
            0,
            "America/Chicago",
            "shift_forward",
            "first_occurrence",
        )
        .unwrap();
        assert_eq!(resched.due_at_ms, Some(expected_ms));
        // Past explicit instant and empty reschedule are rejected.
        assert!(matches!(
            store.reschedule_commitment(&c1.commitment_id, None, Some(snooze_now), snooze_now + 30_000),
            Err(ContractError::InvalidState(_))
        ));
        assert!(matches!(
            store.reschedule_commitment(&c1.commitment_id, None, None, snooze_now + 30_000),
            Err(ContractError::InvalidState(_))
        ));
        // Explicit future instant wins over the date.
        let future_ms = snooze_now + 90_000_000;
        let resched2 = store
            .reschedule_commitment(
                &c1.commitment_id,
                Some("2026-12-31"),
                Some(future_ms),
                snooze_now + 40_000,
            )
            .unwrap();
        assert_eq!(resched2.due_at_ms, Some(future_ms));

        // Cancel makes `cancelled` reachable and the list reflects it.
        let cancelled = store
            .cancel_commitment(&c2.commitment_id, snooze_now + 50_000)
            .unwrap();
        assert_eq!(cancelled.status, "cancelled");
        assert_eq!(cancelled.version, c2.version + 1);
        assert_eq!(cancelled.completed_at_ms, None);
        let upcoming = store.list_commitments(Some("upcoming"), 50, 0).unwrap();
        assert_eq!(upcoming.len(), 1);
        assert_eq!(upcoming[0].commitment_id, c1.commitment_id);
        assert_eq!(
            store.list_commitments(Some("cancelled"), 50, 0).unwrap().len(),
            1
        );
        // Re-cancel is a safe no-op; snooze/reschedule on cancelled fail.
        let again = store
            .cancel_commitment(&c2.commitment_id, snooze_now + 60_000)
            .unwrap();
        assert_eq!(again.status, "cancelled");
        assert_eq!(again.version, cancelled.version);
        assert!(matches!(
            store.snooze_commitment(&c2.commitment_id, 60_000, snooze_now + 70_000),
            Err(ContractError::InvalidState(_))
        ));
        assert!(matches!(
            store.reschedule_commitment(&c2.commitment_id, Some("2026-12-26"), None, snooze_now + 70_000),
            Err(ContractError::InvalidState(_))
        ));
        // A completed commitment cannot be cancelled.
        store
            .complete_commitment(&c1.commitment_id, "done", snooze_now + 80_000)
            .unwrap();
        assert!(matches!(
            store.cancel_commitment(&c1.commitment_id, snooze_now + 90_000),
            Err(ContractError::InvalidState(_))
        ));

        // Persisted across reopen.
        drop(store);
        let reopened = DurableStore::open(&db_path).unwrap();
        assert_eq!(
            reopened.get_commitment(&c2.commitment_id).unwrap().status,
            "cancelled"
        );
        assert_eq!(
            reopened.get_commitment(&c1.commitment_id).unwrap().status,
            "completed"
        );
    }

    fn make_pending_approval(
        store: &mut DurableStore,
        request_id: &str,
        ttl_ms: i64,
        now_ms: i64,
    ) -> (String, String, String) {
        let summary = submit_classify_note_goal(store, request_id, b"approval note", now_ms);
        let proposal = ProposedAction {
            task_id: summary.task_id.clone(),
            attempt_id: format!("att-{request_id}"),
            lease_generation: 0,
            scope: "notes.local".into(),
            action_type: ActionType::WriteClassificationArtifact,
            schema_version: ACTION_SCHEMA_VERSION,
            args: WriteArtifactArgs {
                goal_id: summary.goal_id.clone(),
                task_id: summary.task_id.clone(),
                source_ref: format!("fixtures/{request_id}.txt"),
                source_sha256: summary.input_sha256.clone(),
                category: NoteCategory::Project,
                backend_id: "test_fake:v1".into(),
                is_test_fake: true,
            },
            target_path: format!("/tmp/sandbox/{}/classification.json", summary.task_id),
        };
        let digest = proposal.action_digest_sha256().unwrap();
        let approval_id = store
            .create_pending_review_approval(&proposal, ttl_ms, now_ms)
            .unwrap();
        (approval_id, digest, summary.task_id)
    }

    /// Phase 2 slice A: dedicated approval decisions persist — approve
    /// re-queues, reject cancels, defer leaves pending and recorded;
    /// expired approvals and digest mismatches fail closed; stale
    /// versions do not commit.
    #[test]
    fn phase2_decide_approval_approve_reject_defer_expiry_digest_and_version() {
        use cognitive_contracts::ops::ApprovalDecision;

        let tmp = TempDir::new().expect("tempdir");
        let db_path = tmp.path().join("controller.db");
        let mut store = DurableStore::open(&db_path).expect("open store");
        let now_ms = 1_772_300_000_000_i64;

        // Approve path.
        let (appr1, digest1, task1) = make_pending_approval(&mut store, "req-appr-1", 300_000, now_ms);
        assert_eq!(
            store.task_status(&task1).unwrap(),
            TaskStatus::AwaitingApproval
        );
        let err = store
            .decide_approval(
                &appr1,
                ApprovalDecision::Approve,
                Some(1),
                Some("00".repeat(32).as_str()),
                "owner",
                now_ms + 1_000,
            )
            .unwrap_err();
        assert!(
            matches!(err, ContractError::ApprovalInvalid { .. }),
            "wrong digest must fail closed, got: {err}"
        );
        assert!(matches!(
            store.decide_approval(&appr1, ApprovalDecision::Approve, Some(1), None, "owner", now_ms + 1_000),
            Err(ContractError::InvalidState(_))
        ));
        let stale = store
            .decide_approval(
                &appr1,
                ApprovalDecision::Approve,
                Some(99),
                Some(&digest1),
                "owner",
                now_ms + 1_000,
            )
            .unwrap();
        assert!(!stale.committed);
        assert_eq!(
            store.task_status(&task1).unwrap(),
            TaskStatus::AwaitingApproval,
            "stale version writes nothing"
        );
        let ok = store
            .decide_approval(
                &appr1,
                ApprovalDecision::Approve,
                Some(1),
                Some(&digest1),
                "owner",
                now_ms + 2_000,
            )
            .unwrap();
        assert!(ok.committed);
        assert_eq!(ok.approval_state, "approved");
        assert_eq!(ok.review_version, 2);
        assert_eq!(ok.task_status, Some(TaskStatus::Queued));
        assert_eq!(store.task_status(&task1).unwrap(), TaskStatus::Queued);
        assert!(matches!(
            store.decide_approval(&appr1, ApprovalDecision::Reject, None, None, "owner", now_ms + 3_000),
            Err(ContractError::InvalidState(_))
        ));
        let decided = store
            .list_approvals(Some("decided"), 50, 0, now_ms + 3_000)
            .unwrap();
        assert_eq!(decided.len(), 1);
        assert_eq!(decided[0].approval_id, appr1);
        assert!(!decided[0].is_expired);
        assert!(store
            .list_approvals(Some("pending"), 50, 0, now_ms + 3_000)
            .unwrap()
            .is_empty());

        // Defer path: stays pending, version bumps, then approve with the
        // new version works and the old version no longer commits.
        let (appr2, digest2, task2) =
            make_pending_approval(&mut store, "req-appr-2", 300_000, now_ms + 4_000);
        let deferred = store
            .decide_approval(&appr2, ApprovalDecision::Defer, Some(1), None, "owner", now_ms + 5_000)
            .unwrap();
        assert!(deferred.committed);
        assert_eq!(deferred.approval_state, "pending_review");
        assert_eq!(deferred.review_version, 2);
        assert_eq!(deferred.task_status, Some(TaskStatus::AwaitingApproval));
        assert_eq!(
            store.task_status(&task2).unwrap(),
            TaskStatus::AwaitingApproval
        );
        let still_pending = store
            .list_approvals(Some("pending"), 50, 0, now_ms + 5_000)
            .unwrap();
        assert_eq!(still_pending.len(), 1);
        assert_eq!(still_pending[0].approval_id, appr2);
        let defer_rows: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM task_history WHERE task_id = ?1 AND reason LIKE 'approval_deferred_by:%'",
                params![task2],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(defer_rows, 1, "deferral recorded in task_history");
        let stale2 = store
            .decide_approval(
                &appr2,
                ApprovalDecision::Approve,
                Some(1),
                Some(&digest2),
                "owner",
                now_ms + 6_000,
            )
            .unwrap();
        assert!(!stale2.committed, "old version must not commit after defer");
        let ok2 = store
            .decide_approval(
                &appr2,
                ApprovalDecision::Approve,
                Some(2),
                Some(&digest2),
                "owner",
                now_ms + 6_000,
            )
            .unwrap();
        assert!(ok2.committed);

        // Reject path: task cancelled.
        let (appr3, _d3, task3) =
            make_pending_approval(&mut store, "req-appr-3", 300_000, now_ms + 7_000);
        let rej = store
            .decide_approval(&appr3, ApprovalDecision::Reject, None, None, "owner", now_ms + 8_000)
            .unwrap();
        assert!(rej.committed);
        assert_eq!(rej.approval_state, "rejected");
        assert_eq!(rej.task_status, Some(TaskStatus::Cancelled));
        assert_eq!(store.task_status(&task3).unwrap(), TaskStatus::Cancelled);

        // Expired approval: decided after expiry fails closed, the list
        // flags it expired, and defer is rejected too.
        let (appr4, digest4, _t4) =
            make_pending_approval(&mut store, "req-appr-4", 1_000, now_ms + 9_000);
        let err = store
            .decide_approval(
                &appr4,
                ApprovalDecision::Approve,
                None,
                Some(&digest4),
                "owner",
                now_ms + 20_000,
            )
            .unwrap_err();
        assert!(
            matches!(&err, ContractError::ApprovalInvalid { reason, .. } if reason == "approval_expired"),
            "unexpected: {err}"
        );
        let listed = store
            .list_approvals(Some("pending"), 50, 0, now_ms + 20_000)
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].approval_id, appr4);
        assert!(listed[0].is_expired);
        assert!(matches!(
            store.decide_approval(&appr4, ApprovalDecision::Defer, None, None, "owner", now_ms + 20_000),
            Err(ContractError::ApprovalInvalid { .. })
        ));
        assert!(matches!(
            store.decide_approval("appr-nope", ApprovalDecision::Approve, None, Some("x"), "owner", now_ms),
            Err(ContractError::NotFound(_))
        ));
        assert!(matches!(
            store.list_approvals(Some("bogus"), 50, 0, now_ms),
            Err(ContractError::InvalidState(_))
        ));
    }
}
