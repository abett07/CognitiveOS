//! §16.3 Actionable Needs Review Queue with optimistic concurrency (`expected_version`).
//!
//! Combines:
//! 1. Pending approvals (with immutable payload digest check — changed draft invalidates old approval),
//! 2. Uncertain external outcomes (`unknown_outcome` — opening/dismissing never re-submits),
//! 3. Disputed memory facts (`topic_key` with >=2 active conflicting claims),
//! 4. Blocked worker capability tasks (inspect, wait, cancel, or reroute recording `route_selected_by`).

use cognitive_contracts::ops::{
    ApprovalDecision, ApprovalDecisionResult, ApprovalRecord, NeedsReviewView, ReviewCategory,
    ReviewDecisionRequest, ReviewDecisionResult, ReviewQueueItem,
};
use cognitive_contracts::{ContractError, ProposedAction, TaskStatus};
use rusqlite::{params, OptionalExtension, TransactionBehavior};

use crate::{DurableStore, MemoryEntryInput};

impl DurableStore {
    /// Queues an action draft in `pending_review` state (e.g. an ATS application draft preview)
    /// bound to its immutable SHA-256 payload digest (§16.3).
    pub fn create_pending_review_approval(
        &mut self,
        proposal: &ProposedAction,
        ttl_ms: i64,
        now_ms: i64,
    ) -> Result<String, ContractError> {
        let digest = proposal.action_digest_sha256()?;
        let args_json = proposal.normalized_args_json()?;
        let approval_id = self.next_id("appr", now_ms, &digest);
        let expires_at = now_ms + ttl_ms;

        let tx = self
            .conn
            .transaction()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO approvals (
                approval_id, task_id, action_type, schema_version, normalized_args_json,
                target_ref, action_digest_sha256, scope, allowed_effects, consumed_effects,
                issued_by, issued_at_ms, expires_at_ms, approval_state, review_version
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, 0, 'owner_review_gate', ?9, ?10, 'pending_review', 1)",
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
                expires_at,
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE tasks
             SET status = 'awaiting_approval',
                 status_reason = ?1,
                 version = version + 1,
                 updated_at_ms = ?2
             WHERE task_id = ?3",
            params![format!("pending_owner_approval:{approval_id}"), now_ms, proposal.task_id],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(approval_id)
    }

    /// Phase 2 slice A: durable approval list (state filter +
    /// pagination, newest first). `state` accepts `pending` /
    /// `pending_review` (unrevoked pending approvals, the review queue's
    /// notion of pending), `decided` (approved / rejected / revoked), or
    /// one exact state. `is_expired` is judged by server time.
    pub fn list_approvals(
        &self,
        state: Option<&str>,
        limit: i64,
        offset: i64,
        now_ms: i64,
    ) -> Result<Vec<ApprovalRecord>, ContractError> {
        let state_clause = match state {
            None => "1 = 1",
            Some("pending" | "pending_review") => {
                "a.approval_state = 'pending_review' AND a.revoked_at_ms IS NULL"
            }
            Some("decided") => "a.approval_state IN ('approved', 'rejected', 'revoked')",
            Some("approved") => "a.approval_state = 'approved'",
            Some("rejected") => "a.approval_state = 'rejected'",
            Some("revoked") => "a.approval_state = 'revoked'",
            Some(other) => {
                return Err(ContractError::InvalidState(format!(
                    "unknown approval state '{other}'"
                )));
            }
        };
        let limit = limit.clamp(1, 200);
        let offset = offset.max(0);
        let sql = format!(
            "SELECT a.approval_id, a.task_id, t.goal_id, a.action_type,
                    a.schema_version, a.target_ref, a.action_digest_sha256,
                    a.scope, a.allowed_effects, a.consumed_effects, a.issued_by,
                    a.issued_at_ms, a.expires_at_ms, a.approval_state,
                    a.review_version, a.revoked_at_ms, a.revocation_reason
             FROM approvals a
             LEFT JOIN tasks t ON t.task_id = a.task_id
             WHERE {state_clause}
             ORDER BY a.issued_at_ms DESC
             LIMIT ?1 OFFSET ?2"
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit, offset], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, i64>(11)?,
                    r.get::<_, i64>(12)?,
                    r.get::<_, String>(13)?,
                    r.get::<_, i64>(14)?,
                    r.get::<_, Option<i64>>(15)?,
                    r.get::<_, Option<String>>(16)?,
                ))
            })
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    approval_id,
                    task_id,
                    goal_id,
                    action_type,
                    schema_version,
                    target_ref,
                    action_digest_sha256,
                    scope,
                    allowed_effects,
                    consumed_effects,
                    issued_by,
                    issued_at_ms,
                    expires_at_ms,
                    approval_state,
                    review_version,
                    revoked_at_ms,
                    revocation_reason,
                )| {
                    let is_expired = approval_state == "pending_review"
                        && revoked_at_ms.is_none()
                        && expires_at_ms <= now_ms;
                    ApprovalRecord {
                        approval_id,
                        task_id,
                        goal_id,
                        action_type,
                        schema_version,
                        target_ref,
                        action_digest_sha256,
                        scope,
                        allowed_effects,
                        consumed_effects,
                        issued_by,
                        issued_at_ms,
                        expires_at_ms,
                        approval_state,
                        review_version,
                        revoked_at_ms,
                        revocation_reason,
                        is_expired,
                    }
                },
            )
            .collect())
    }

    /// Phase 2 slice A: dedicated approve / reject / defer decision on a
    /// pending approval, enforcing the same invariants as the review-queue
    /// path plus the ones it lacks:
    /// - only a `pending_review`, unrevoked approval can be decided
    ///   (already-decided is `InvalidState`, never a silent re-decision);
    /// - expiry is judged by server time only (SEC-P2-01): an expired
    ///   approval is `ApprovalInvalid`, for all three decisions;
    /// - `approve` requires the current action digest and it must match
    ///   the stored immutable digest (changed draft invalidates the old
    ///   approval, §16.3 Row 1);
    /// - the task must still be `awaiting_approval`, so a decision can
    ///   never resurrect or cancel a task that already moved on;
    /// - `expected_version`, when supplied, is optimistic concurrency:
    ///   a mismatch returns `committed: false` and writes nothing.
    /// `Defer` bumps `review_version`, records the deferral in
    /// `task_history` and in the task's `status_reason`, and leaves the
    /// approval `pending_review` with the task `awaiting_approval` — it
    /// never approves. `Approve` re-queues the task; `reject` cancels it
    /// (same task transitions as the review-queue path).
    pub fn decide_approval(
        &mut self,
        approval_id: &str,
        decision: ApprovalDecision,
        expected_version: Option<i64>,
        current_action_digest: Option<&str>,
        decided_by: &str,
        now_ms: i64,
    ) -> Result<ApprovalDecisionResult, ContractError> {
        let row: (String, String, String, i64, i64, Option<i64>) = self
            .conn
            .query_row(
                "SELECT task_id, action_digest_sha256, approval_state, review_version,
                        expires_at_ms, revoked_at_ms
                 FROM approvals WHERE approval_id = ?1",
                params![approval_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("approval '{approval_id}'")))?;
        let (task_id, stored_digest, approval_state, review_version, expires_at_ms, revoked_at_ms) =
            row;

        if approval_state != "pending_review" {
            return Err(ContractError::InvalidState(format!(
                "approval '{approval_id}' is already {approval_state}"
            )));
        }
        if revoked_at_ms.is_some() {
            return Err(ContractError::InvalidState(format!(
                "approval '{approval_id}' was revoked"
            )));
        }
        if now_ms >= expires_at_ms {
            return Err(ContractError::ApprovalInvalid {
                approval_id: approval_id.to_string(),
                reason: "approval_expired".into(),
            });
        }
        if let Some(expected) = expected_version {
            if expected != review_version {
                return Ok(ApprovalDecisionResult {
                    approval_id: approval_id.to_string(),
                    approval_state,
                    review_version,
                    task_status: None,
                    committed: false,
                    note: format!("version_conflict:current_version_{review_version}"),
                });
            }
        }
        if decision == ApprovalDecision::Approve {
            let provided = current_action_digest.ok_or_else(|| {
                ContractError::InvalidState(
                    "current_action_digest is required to approve".into(),
                )
            })?;
            if provided != stored_digest {
                return Err(ContractError::ApprovalInvalid {
                    approval_id: approval_id.to_string(),
                    reason: "draft_payload_changed_after_preview_reapproval_required".into(),
                });
            }
        }

        let task_row: (String, i64) = self
            .conn
            .query_row(
                "SELECT status, lease_generation FROM tasks WHERE task_id = ?1",
                params![task_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;
        let task_status = TaskStatus::parse(&task_row.0)?;
        if task_status != TaskStatus::AwaitingApproval {
            return Err(ContractError::InvalidState(format!(
                "task '{task_id}' is {} and no longer awaits approval",
                task_status.as_str()
            )));
        }
        let lease_generation = task_row.1;

        let tx = self
            .conn
            .transaction()
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let (new_state, next_task_status, note) = match decision {
            ApprovalDecision::Approve => ("approved", TaskStatus::Queued, "approval_approved"),
            ApprovalDecision::Reject => ("rejected", TaskStatus::Cancelled, "approval_rejected"),
            ApprovalDecision::Defer => (
                "pending_review",
                TaskStatus::AwaitingApproval,
                "approval_deferred",
            ),
        };
        let updated = match decision {
            ApprovalDecision::Reject => tx
                .execute(
                    "UPDATE approvals
                     SET approval_state = ?1,
                         revoked_at_ms = ?2,
                         revocation_reason = 'owner_rejected_draft',
                         review_version = review_version + 1
                     WHERE approval_id = ?3 AND review_version = ?4",
                    params![new_state, now_ms, approval_id, review_version],
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?,
            _ => tx
                .execute(
                    "UPDATE approvals
                     SET approval_state = ?1,
                         review_version = review_version + 1
                     WHERE approval_id = ?2 AND review_version = ?3",
                    params![new_state, approval_id, review_version],
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?,
        };
        if updated == 0 {
            return Ok(ApprovalDecisionResult {
                approval_id: approval_id.to_string(),
                approval_state,
                review_version,
                task_status: None,
                committed: false,
                note: "concurrent_version_conflict".into(),
            });
        }
        if decision == ApprovalDecision::Defer {
            tx.execute(
                "UPDATE tasks
                 SET status_reason = ?1, updated_at_ms = ?2
                 WHERE task_id = ?3",
                params![
                    format!("pending_owner_approval:{approval_id}:deferred_by:{decided_by}"),
                    now_ms,
                    task_id
                ],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
            tx.execute(
                "INSERT INTO task_history (
                    task_id, from_status, to_status, lease_generation, reason,
                    correlation_id, recorded_at_ms
                 ) VALUES (?1, 'awaiting_approval', 'awaiting_approval', ?2, ?3, ?4, ?5)",
                params![
                    task_id,
                    lease_generation,
                    format!("approval_deferred_by:{decided_by}"),
                    format!("corr-defer-{approval_id}"),
                    now_ms
                ],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        } else {
            tx.execute(
                "UPDATE tasks
                 SET status = ?1, status_reason = ?2,
                     version = version + 1, updated_at_ms = ?3
                 WHERE task_id = ?4",
                params![
                    next_task_status.as_str(),
                    format!("review_{new_state}_by:{decided_by}"),
                    now_ms,
                    task_id
                ],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        }
        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(ApprovalDecisionResult {
            approval_id: approval_id.to_string(),
            approval_state: new_state.to_string(),
            review_version: review_version + 1,
            task_status: Some(next_task_status),
            committed: true,
            note: note.to_string(),
        })
    }

    /// Inserts a semantic memory fact tagged with a `topic_key` so conflicting active statements
    /// on the same topic surface in `NeedsReviewView` until owner confirmation (§16.3).
    pub fn insert_topic_memory(
        &mut self,
        topic_key: &str,
        entry: &MemoryEntryInput,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.insert_memory(entry, now_ms)?;
        self.conn
            .execute(
                "UPDATE memory_records SET topic_key = ?1 WHERE record_id = ?2",
                params![topic_key, entry.record_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn build_needs_review_view(&self, now_ms: i64) -> Result<NeedsReviewView, ContractError> {
        let mut items = Vec::new();

        // 1. Pending approvals
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT a.approval_id, a.review_version, t.goal_id, a.action_type,
                            a.target_ref, a.action_digest_sha256, a.issued_at_ms
                     FROM approvals a
                     JOIN tasks t ON t.task_id = a.task_id
                     WHERE a.approval_state = 'pending_review'
                       AND a.revoked_at_ms IS NULL
                     ORDER BY a.issued_at_ms ASC",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, i64>(6)?,
                    ))
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for row in rows {
                let (aid, ver, gid, act, target, digest, issued_ms) =
                    row.map_err(|e| ContractError::Storage(e.to_string()))?;
                items.push(ReviewQueueItem {
                    review_id: aid,
                    category: ReviewCategory::PendingApproval,
                    version: ver,
                    triggering_goal_id: Some(gid),
                    source_ref: act,
                    summary: format!("Draft action awaiting approval (digest={})", &digest[..16]),
                    observed_at_ms: issued_ms,
                    destination: Some(target),
                    valid_choices: vec!["approve".to_string(), "reject".to_string()],
                    action_digest_sha256: Some(digest),
                });
            }
        }

        // 2. Uncertain external outcomes (`unknown_outcome`)
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT task_id, version, goal_id, input_ref, status_reason, updated_at_ms
                     FROM tasks
                     WHERE status = 'unknown_outcome'
                       AND review_dismissed_at_ms IS NULL
                     ORDER BY updated_at_ms ASC",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for row in rows {
                let (tid, ver, gid, src, reason, upd) =
                    row.map_err(|e| ContractError::Storage(e.to_string()))?;
                items.push(ReviewQueueItem {
                    review_id: tid,
                    category: ReviewCategory::UncertainOutcome,
                    version: ver,
                    triggering_goal_id: Some(gid),
                    source_ref: src,
                    summary: reason.unwrap_or_else(|| "uncertain_outcome_missing_receipt".into()),
                    observed_at_ms: upd,
                    destination: None,
                    valid_choices: vec![
                        "leave_unresolved".to_string(),
                        "dismiss_notice".to_string(),
                    ],
                    action_digest_sha256: None,
                });
            }
        }

        // 3. Disputed memory facts (topics with >= 2 active distinct statements)
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT topic_key, MAX(review_version), COUNT(DISTINCT statement),
                            GROUP_CONCAT(statement || ' [' || source_ref || ']', ' vs. '),
                            MAX(created_at_ms)
                     FROM memory_records
                     WHERE topic_key IS NOT NULL
                       AND superseded_by_id IS NULL
                       AND (expires_at_ms IS NULL OR expires_at_ms > ?1)
                     GROUP BY topic_key
                     HAVING COUNT(DISTINCT statement) >= 2
                     ORDER BY topic_key ASC",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![now_ms], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for row in rows {
                let (topic, ver, _cnt, joined, created_ms) =
                    row.map_err(|e| ContractError::Storage(e.to_string()))?;
                items.push(ReviewQueueItem {
                    review_id: topic.clone(),
                    category: ReviewCategory::DisputedMemoryFact,
                    version: ver,
                    triggering_goal_id: None,
                    source_ref: format!("topic:{topic}"),
                    summary: format!("Conflicting facts for '{topic}': {joined}"),
                    observed_at_ms: created_ms,
                    destination: None,
                    valid_choices: vec![
                        "select_or_correct".to_string(),
                        "defer".to_string(),
                    ],
                    action_digest_sha256: None,
                });
            }
        }

        // 4. Blocked tasks / missing worker capability
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT task_id, version, goal_id, required_capability, status_reason, updated_at_ms
                     FROM tasks
                     WHERE status IN ('blocked', 'queued')
                       AND (status = 'blocked' OR required_capability NOT IN ('system0.policy'))
                     ORDER BY updated_at_ms ASC",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for row in rows {
                let (tid, ver, gid, cap, reason, upd) =
                    row.map_err(|e| ContractError::Storage(e.to_string()))?;
                items.push(ReviewQueueItem {
                    review_id: tid,
                    category: ReviewCategory::BlockedWorkerCapability,
                    version: ver,
                    triggering_goal_id: Some(gid),
                    source_ref: format!("capability:{cap}"),
                    summary: reason.unwrap_or_else(|| format!("waiting for capability '{cap}'")),
                    observed_at_ms: upd,
                    destination: None,
                    valid_choices: vec![
                        "wait".to_string(),
                        "select_fallback".to_string(),
                        "cancel".to_string(),
                    ],
                    action_digest_sha256: None,
                });
            }
        }

        items.extend(self.mock_review_items(now_ms)?);
        Ok(NeedsReviewView {
            generated_at_ms: now_ms,
            items,
        })
    }

    /// Applies an owner decision from the Needs Review queue using optimistic concurrency
    /// (`expected_version`) so two concurrent dashboard tabs deciding the same item commit at
    /// most once, while the second tab receives `committed = false` and the recorded state (§16.3).
    pub fn apply_review_decision(
        &mut self,
        decision: &ReviewDecisionRequest,
        now_ms: i64,
    ) -> Result<ReviewDecisionResult, ContractError> {
        match decision {
            ReviewDecisionRequest::DecideApproval {
                approval_id,
                expected_version,
                approve,
                current_action_digest,
                decided_by,
            } => {
                let row: (String, String, String, i64) = self
                    .conn
                    .query_row(
                        "SELECT task_id, action_digest_sha256, approval_state, review_version
                         FROM approvals WHERE approval_id = ?1",
                        params![approval_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()
                    .map_err(|e| ContractError::Storage(e.to_string()))?
                    .ok_or_else(|| ContractError::NotFound(format!("approval '{approval_id}'")))?;

                if row.3 != *expected_version {
                    return Ok(ReviewDecisionResult {
                        committed: false,
                        current_state_note: format!("already_decided:{}", row.2),
                        task_status: None,
                    });
                }

                // §16.3 Row 1: If the draft changed after preview, the previous approval CANNOT
                // authorize the changed payload!
                if *approve && row.1 != *current_action_digest {
                    return Err(ContractError::ApprovalInvalid {
                        approval_id: approval_id.clone(),
                        reason: "draft_payload_changed_after_preview_reapproval_required".into(),
                    });
                }

                let new_state = if *approve { "approved" } else { "rejected" };
                let updated = self
                    .conn
                    .execute(
                        "UPDATE approvals
                         SET approval_state = ?1,
                             issued_by = ?2,
                             revoked_at_ms = CASE WHEN ?1 = 'rejected' THEN ?3 ELSE revoked_at_ms END,
                             revocation_reason = CASE WHEN ?1 = 'rejected' THEN 'owner_rejected_draft' ELSE revocation_reason END,
                             review_version = review_version + 1
                         WHERE approval_id = ?4 AND review_version = ?5",
                        params![new_state, decided_by, now_ms, approval_id, expected_version],
                    )
                    .map_err(|e| ContractError::Storage(e.to_string()))?;

                if updated == 0 {
                    return Ok(ReviewDecisionResult {
                        committed: false,
                        current_state_note: "concurrent_version_conflict".into(),
                        task_status: None,
                    });
                }

                let next_task_status = if *approve {
                    TaskStatus::Queued
                } else {
                    TaskStatus::Cancelled
                };
                self.conn
                    .execute(
                        "UPDATE tasks
                         SET status = ?1,
                             status_reason = ?2,
                             version = version + 1,
                             updated_at_ms = ?3
                         WHERE task_id = ?4",
                        params![
                            next_task_status.as_str(),
                            format!("review_{new_state}_by:{decided_by}"),
                            now_ms,
                            row.0
                        ],
                    )
                    .map_err(|e| ContractError::Storage(e.to_string()))?;

                Ok(ReviewDecisionResult {
                    committed: true,
                    current_state_note: format!("approval_{new_state}"),
                    task_status: Some(next_task_status),
                })
            }

            ReviewDecisionRequest::HandleUncertainOutcome {
                task_id,
                expected_version,
                action,
                decided_by,
            } => {
                // §16.3 Row 2: Opening or dismissing the notice NEVER re-submits or moves out of
                // `unknown_outcome` into automatic retry!
                let cur: (String, i64) = self
                    .conn
                    .query_row(
                        "SELECT status, version FROM tasks WHERE task_id = ?1",
                        params![task_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .map_err(|e| ContractError::Storage(e.to_string()))?
                    .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;

                if cur.1 != *expected_version {
                    return Ok(ReviewDecisionResult {
                        committed: false,
                        current_state_note: format!("already_at_version_{}", cur.1),
                        task_status: Some(TaskStatus::parse(&cur.0)?),
                    });
                }

                let dismiss_ts = if action == "dismiss_notice" {
                    Some(now_ms)
                } else {
                    None
                };
                let updated = self
                    .conn
                    .execute(
                        "UPDATE tasks
                         SET review_dismissed_at_ms = COALESCE(?1, review_dismissed_at_ms),
                             status_reason = ?2,
                             version = version + 1,
                             updated_at_ms = ?3
                         WHERE task_id = ?4 AND version = ?5 AND status = 'unknown_outcome'",
                        params![
                            dismiss_ts,
                            format!("uncertain_outcome_{action}_by:{decided_by}_no_resubmit"),
                            now_ms,
                            task_id,
                            expected_version
                        ],
                    )
                    .map_err(|e| ContractError::Storage(e.to_string()))?;

                Ok(ReviewDecisionResult {
                    committed: updated == 1,
                    current_state_note: format!("unknown_outcome_preserved_{action}"),
                    task_status: Some(TaskStatus::UnknownOutcome),
                })
            }

            ReviewDecisionRequest::ResolveDisputedMemory {
                topic_key,
                expected_version,
                selected_or_corrected_statement,
                decided_by,
            } => {
                // §16.3 Row 3: Supersede disputed facts with one owner-confirmed record carrying provenance.
                let active_ids: Vec<(String, String, String, i64)> = {
                    let mut stmt = self
                        .conn
                        .prepare(
                            "SELECT record_id, scope, sensitivity, review_version
                             FROM memory_records
                             WHERE topic_key = ?1 AND superseded_by_id IS NULL",
                        )
                        .map_err(|e| ContractError::Storage(e.to_string()))?;
                    let rows = stmt
                        .query_map(params![topic_key], |r| {
                            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                        })
                        .map_err(|e| ContractError::Storage(e.to_string()))?;
                    rows.collect::<Result<Vec<_>, _>>()
                        .map_err(|e| ContractError::Storage(e.to_string()))?
                };

                let max_ver = active_ids.iter().map(|r| r.3).max().unwrap_or(0);
                if active_ids.len() < 2 || max_ver != *expected_version {
                    return Ok(ReviewDecisionResult {
                        committed: false,
                        current_state_note: "dispute_already_resolved".into(),
                        task_status: None,
                    });
                }

                let scope = active_ids[0].1.clone();
                let sensitivity = active_ids[0].2.clone();
                let confirmed_id = self.next_id("mem-conf", now_ms, topic_key);
                let confirmed_entry = MemoryEntryInput {
                    record_id: confirmed_id.clone(),
                    memory_class: "semantic".into(),
                    scope,
                    sensitivity,
                    source_kind: "owner_confirmed".into(),
                    source_ref: format!("review_resolution:{decided_by}:{now_ms}"),
                    statement: selected_or_corrected_statement.clone(),
                    confidence_bp: 10_000,
                    valid_from_ms: now_ms,
                    expires_at_ms: None,
                };
                self.insert_topic_memory(topic_key, &confirmed_entry, now_ms)?;
                for (old_id, _, _, _) in &active_ids {
                    self.conn
                        .execute(
                            "UPDATE memory_records
                             SET superseded_by_id = ?1, review_version = review_version + 1
                             WHERE record_id = ?2",
                            params![confirmed_id, old_id],
                        )
                        .map_err(|e| ContractError::Storage(e.to_string()))?;
                }

                Ok(ReviewDecisionResult {
                    committed: true,
                    current_state_note: format!("confirmed_fact:{confirmed_id}"),
                    task_status: None,
                })
            }

            ReviewDecisionRequest::RerouteOrCancelTask {
                task_id,
                expected_version,
                action,
                fallback_capability,
                decided_by,
            } => {
                // Hold the write reservation from the version check through the decision.
                let tx = self
                    .conn
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(|e| ContractError::Storage(e.to_string()))?;
                let cur: (String, i64, String, Option<String>, i64) = tx
                    .query_row(
                        "SELECT status, version, required_capability, status_reason, lease_generation
                         FROM tasks WHERE task_id = ?1",
                        params![task_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )
                    .optional()
                    .map_err(|e| ContractError::Storage(e.to_string()))?
                    .ok_or_else(|| ContractError::NotFound(format!("task '{task_id}'")))?;

                if cur.1 != *expected_version {
                    return Ok(ReviewDecisionResult {
                        committed: false,
                        current_state_note: format!("already_updated_v{}", cur.1),
                        task_status: Some(TaskStatus::parse(&cur.0)?),
                    });
                }

                if cur.3.as_deref() == Some("acquisition_pending") {
                    return Err(ContractError::InvalidState("resolve this task with cogctl acquisition".into()));
                }

                let status = TaskStatus::parse(&cur.0)?;
                if !matches!(status, TaskStatus::Queued | TaskStatus::Blocked) {
                    return Err(ContractError::InvalidState(format!(
                        "task '{task_id}' is no longer eligible for capability review"
                    )));
                }

                if action == "cancel" {
                    let reason = format!("cancelled_by:{decided_by}");
                    Self::persist_task_cancellation(
                        &tx, task_id, status, cur.4, &reason, now_ms,
                    )?;
                    tx.execute(
                        "UPDATE tasks SET route_selected_by = ?1 WHERE task_id = ?2",
                        params![decided_by, task_id],
                    )
                    .map_err(|e| ContractError::Storage(e.to_string()))?;
                    tx.commit().map_err(|e| ContractError::Storage(e.to_string()))?;
                    return Ok(ReviewDecisionResult {
                        committed: true,
                        current_state_note: reason,
                        task_status: Some(TaskStatus::Cancelled),
                    });
                }

                let (next_status, next_cap, reason) = match action.as_str() {
                    "select_fallback" => {
                        let cap = fallback_capability
                            .clone()
                            .unwrap_or_else(|| "system1.local_cpu".to_string());
                        (
                            TaskStatus::Queued,
                            cap.clone(),
                            format!("rerouted_to:{cap}_by:{decided_by}"),
                        )
                    }
                    _ => (
                        TaskStatus::Queued,
                        cur.2,
                        format!("wait_confirmed_by:{decided_by}"),
                    ),
                };

                let updated = tx
                    .execute(
                        "UPDATE tasks
                         SET status = ?1,
                             required_capability = ?2,
                             route_selected_by = ?3,
                             status_reason = ?4,
                             version = version + 1,
                             updated_at_ms = ?5
                         WHERE task_id = ?6 AND version = ?7",
                        params![
                            next_status.as_str(),
                            next_cap,
                            decided_by,
                            reason,
                            now_ms,
                            task_id,
                            expected_version
                        ],
                    )
                    .map_err(|e| ContractError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| ContractError::Storage(e.to_string()))?;

                Ok(ReviewDecisionResult {
                    committed: updated == 1,
                    current_state_note: reason,
                    task_status: Some(next_status),
                })
            }
        }
    }
}
