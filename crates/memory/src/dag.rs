//! Durable Hierarchical Goal DAG, Dynamic Replanning, Approval Invalidation,
//! and Worker Device Revocation (Increment A: COG-01, COG-02, AGT-01, SEC-02).

use std::collections::{BTreeSet, VecDeque};

use cognitive_cognition::{
    validate_dag, GoalNodeStatus, GoalNodeView, GoalPlanSpec, GoalPlanView,
};
use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension, TransactionBehavior};

use crate::DurableStore;

impl DurableStore {
    /// Creates a validated DAG of subgoals/steps for an existing durable goal.
    pub fn create_goal_plan(
        &mut self,
        goal_id: &str,
        spec: &GoalPlanSpec,
        now_ms: i64,
    ) -> Result<GoalPlanView, ContractError> {
        let _order = validate_dag(spec)?;
        self.ensure_storage_writable()?;

        let goal_exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM goals WHERE goal_id = ?1)",
                [goal_id],
                |r| r.get(0),
            )
            .map_err(storage)?;
        if !goal_exists {
            return Err(ContractError::NotFound(format!("goal {goal_id}")));
        }

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;

        // Pass 1: insert nodes (parent_node_id FK is within same goal). We insert parents first
        // by sorting parents before children or temporarily keeping FK valid via spec ordering.
        // Insert nodes in topological dependency order? Parent might differ from depends_on,
        // so insert all nodes with NULL parent first then set parent_node_id safely inside the tx.
        for node in &spec.nodes {
            let initial_status = if node.depends_on.is_empty() {
                GoalNodeStatus::Ready
            } else {
                GoalNodeStatus::Pending
            };
            let payload_sha = sha256_hex(node.payload_json.as_bytes());
            tx.execute(
                "INSERT INTO goal_nodes (
                    node_id, goal_id, parent_node_id, title, action_kind,
                    payload_json, payload_sha256, status, version, created_at_ms, updated_at_ms
                 ) VALUES (?1, ?2, NULL, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?8)",
                params![
                    node.node_id,
                    goal_id,
                    node.title,
                    node.action_kind,
                    node.payload_json,
                    payload_sha,
                    initial_status.as_str(),
                    now_ms,
                ],
            )
            .map_err(storage)?;
        }

        for node in &spec.nodes {
            if let Some(parent) = &node.parent_node_id {
                tx.execute(
                    "UPDATE goal_nodes SET parent_node_id = ?1 WHERE node_id = ?2",
                    params![parent, node.node_id],
                )
                .map_err(storage)?;
            }
            for dep in &node.depends_on {
                tx.execute(
                    "INSERT OR IGNORE INTO goal_node_deps (node_id, depends_on_node_id)
                     VALUES (?1, ?2)",
                    params![node.node_id, dep],
                )
                .map_err(storage)?;
            }
        }

        tx.commit().map_err(storage)?;
        self.get_goal_plan(goal_id)
    }

    pub fn get_goal_node(&self, node_id: &str) -> Result<GoalNodeView, ContractError> {
        let row = self
            .conn
            .query_row(
                "SELECT node_id, goal_id, parent_node_id, title, action_kind,
                        payload_json, payload_sha256, approval_digest_sha256,
                        status, output_json, status_reason, version
                 FROM goal_nodes
                 WHERE node_id = ?1",
                [node_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, Option<String>>(7)?,
                        r.get::<_, String>(8)?,
                        r.get::<_, Option<String>>(9)?,
                        r.get::<_, Option<String>>(10)?,
                        r.get::<_, i64>(11)?,
                    ))
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("goal node {node_id}")))?;

        let mut stmt = self
            .conn
            .prepare(
                "SELECT depends_on_node_id FROM goal_node_deps WHERE node_id = ?1 ORDER BY depends_on_node_id",
            )
            .map_err(storage)?;
        let deps = stmt
            .query_map([node_id], |r| r.get::<_, String>(0))
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;

        Ok(GoalNodeView {
            node_id: row.0,
            goal_id: row.1,
            parent_node_id: row.2,
            title: row.3,
            action_kind: row.4,
            payload_json: row.5,
            payload_sha256: row.6,
            approval_digest_sha256: row.7,
            status: GoalNodeStatus::parse(&row.8)?,
            output_json: row.9,
            status_reason: row.10,
            version: row.11,
            depends_on: deps,
        })
    }

    pub fn get_goal_plan(&self, goal_id: &str) -> Result<GoalPlanView, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT node_id FROM goal_nodes WHERE goal_id = ?1 ORDER BY created_at_ms ASC, node_id ASC",
            )
            .map_err(storage)?;
        let node_ids = stmt
            .query_map([goal_id], |r| r.get::<_, String>(0))
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        if node_ids.is_empty() {
            return Err(ContractError::NotFound(format!("goal plan for {goal_id}")));
        }

        let mut nodes = Vec::with_capacity(node_ids.len());
        for nid in node_ids {
            nodes.push(self.get_goal_node(&nid)?);
        }
        Ok(GoalPlanView {
            goal_id: goal_id.to_string(),
            nodes,
        })
    }

    /// Pins an immutable approval digest equal to the node's current `payload_sha256`.
    pub fn approve_goal_node(
        &mut self,
        node_id: &str,
        now_ms: i64,
    ) -> Result<GoalNodeView, ContractError> {
        self.ensure_storage_writable()?;
        let node = self.get_goal_node(node_id)?;
        if matches!(
            node.status,
            GoalNodeStatus::Completed | GoalNodeStatus::Failed | GoalNodeStatus::Cancelled
        ) {
            return Err(ContractError::InvalidState(format!(
                "cannot approve terminal goal node '{node_id}' in state '{}'",
                node.status.as_str()
            )));
        }

        self.conn
            .execute(
                "UPDATE goal_nodes
                 SET approval_digest_sha256 = payload_sha256, updated_at_ms = ?1
                 WHERE node_id = ?2",
                params![now_ms, node_id],
            )
            .map_err(storage)?;
        self.get_goal_node(node_id)
    }

    /// Completes a `ready` node with `output_json` and unblocks any `pending` successor whose
    /// prerequisites have ALL reached `completed`.
    pub fn complete_goal_node(
        &mut self,
        node_id: &str,
        output_json: &str,
        now_ms: i64,
    ) -> Result<GoalPlanView, ContractError> {
        self.ensure_storage_writable()?;
        let node = self.get_goal_node(node_id)?;
        if node.status != GoalNodeStatus::Ready {
            return Err(ContractError::InvalidState(format!(
                "goal node '{node_id}' is '{}' (must be 'ready' before completion)",
                node.status.as_str()
            )));
        }

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        tx.execute(
            "UPDATE goal_nodes
             SET status = 'completed',
                 output_json = ?1,
                 status_reason = 'completed',
                 updated_at_ms = ?2
             WHERE node_id = ?3",
            params![output_json, now_ms, node_id],
        )
        .map_err(storage)?;

        // Promote any pending node in this goal whose prerequisites are all completed.
        let promoted_ids: Vec<String> = {
            let mut stmt = tx
                .prepare(
                    "SELECT n.node_id
                     FROM goal_nodes n
                     WHERE n.goal_id = ?1
                       AND n.status = 'pending'
                       AND NOT EXISTS (
                           SELECT 1
                           FROM goal_node_deps d
                           JOIN goal_nodes dep ON dep.node_id = d.depends_on_node_id
                           WHERE d.node_id = n.node_id
                             AND dep.status <> 'completed'
                       )",
                )
                .map_err(storage)?;
            let promoted = stmt
                .query_map([&node.goal_id], |r| r.get(0))
                .map_err(storage)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(storage)?;
            promoted
        };
        for pid in promoted_ids {
            tx.execute(
                "UPDATE goal_nodes
                 SET status = 'ready', status_reason = 'prerequisites_completed', updated_at_ms = ?1
                 WHERE node_id = ?2",
                params![now_ms, pid],
            )
            .map_err(storage)?;
        }

        tx.commit().map_err(storage)?;
        self.get_goal_plan(&node.goal_id)
    }

    /// Marks `node_id` as `failed` and transitively transitions downstream `pending`/`ready`
    /// dependents to `blocked` so dependent steps cannot execute after prerequisite failure.
    pub fn fail_goal_node(
        &mut self,
        node_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<GoalPlanView, ContractError> {
        self.ensure_storage_writable()?;
        let node = self.get_goal_node(node_id)?;
        if node.status == GoalNodeStatus::Completed {
            return Err(ContractError::InvalidState(format!(
                "cannot fail already completed goal node '{node_id}'"
            )));
        }

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        tx.execute(
            "UPDATE goal_nodes
             SET status = 'failed', status_reason = ?1, updated_at_ms = ?2
             WHERE node_id = ?3",
            params![reason, now_ms, node_id],
        )
        .map_err(storage)?;

        let mut queue = VecDeque::from([node_id.to_string()]);
        let mut visited = BTreeSet::from([node_id.to_string()]);
        while let Some(curr) = queue.pop_front() {
            let children: Vec<String> = {
                let mut stmt = tx
                    .prepare("SELECT node_id FROM goal_node_deps WHERE depends_on_node_id = ?1")
                    .map_err(storage)?;
                let found = stmt
                    .query_map([&curr], |r| r.get(0))
                    .map_err(storage)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(storage)?;
                found
            };
            for child in children {
                if visited.insert(child.clone()) {
                    tx.execute(
                        "UPDATE goal_nodes
                         SET status = 'blocked',
                             status_reason = ?1,
                             updated_at_ms = ?2
                         WHERE node_id = ?3
                           AND status IN ('pending', 'ready')",
                        params![format!("prerequisite failed: {node_id}"), now_ms, child],
                    )
                    .map_err(storage)?;
                    queue.push_back(child);
                }
            }
        }

        tx.commit().map_err(storage)?;
        self.get_goal_plan(&node.goal_id)
    }

    /// Dynamic replanning (`COG-02`): revises an unfinished node's payload without touching completed
    /// steps, and invalidates any pinned approval when the payload SHA-256 changes.
    pub fn replan_goal_node(
        &mut self,
        node_id: &str,
        new_payload_json: &str,
        now_ms: i64,
    ) -> Result<GoalNodeView, ContractError> {
        self.ensure_storage_writable()?;
        let existing = self.get_goal_node(node_id)?;
        if existing.status == GoalNodeStatus::Completed {
            return Err(ContractError::InvalidState(format!(
                "cannot replan completed goal node '{node_id}'; completed effects are retained"
            )));
        }

        let new_sha = sha256_hex(new_payload_json.as_bytes());
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;

        if new_sha != existing.payload_sha256 {
            tx.execute(
                "UPDATE goal_nodes
                 SET payload_json = ?1,
                     payload_sha256 = ?2,
                     approval_digest_sha256 = NULL,
                     version = version + 1,
                     updated_at_ms = ?3
                 WHERE node_id = ?4",
                params![new_payload_json, new_sha, now_ms, node_id],
            )
            .map_err(storage)?;
        } else {
            tx.execute(
                "UPDATE goal_nodes SET updated_at_ms = ?1 WHERE node_id = ?2",
                params![now_ms, node_id],
            )
            .map_err(storage)?;
        }

        tx.commit().map_err(storage)?;
        self.get_goal_node(node_id)
    }

    /// Permanently revokes a worker device (`SEC-02`) until explicitly re-enrolled by the owner.
    /// Rejects future registrations, heartbeats, and lease claims even if the worker reconnects.
    pub fn revoke_worker(
        &mut self,
        worker_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        if worker_id.trim().is_empty() || reason.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "worker_id and revocation reason must be non-empty".into(),
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        tx.execute(
            "INSERT INTO revoked_workers (worker_id, revoked_at_ms, reason)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(worker_id) DO UPDATE SET
                 revoked_at_ms = excluded.revoked_at_ms,
                 reason = excluded.reason",
            params![worker_id, now_ms, reason],
        )
        .map_err(storage)?;
        tx.execute(
            "UPDATE worker_nodes
             SET compatible = 0,
                 compatibility_reason = ?1,
                 model_ready = 0,
                 suspended_reason = ?1
             WHERE worker_id = ?2",
            params![format!("worker_revoked: {reason}"), worker_id],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;
        Ok(())
    }

    pub fn is_worker_revoked(&self, worker_id: &str) -> Result<Option<String>, ContractError> {
        let table_exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='revoked_workers')",
                [],
                |r| r.get(0),
            )
            .map_err(storage)?;
        if !table_exists {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT reason FROM revoked_workers WHERE worker_id = ?1",
                [worker_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)
    }

    pub(crate) fn ensure_worker_not_revoked(&self, worker_id: &str) -> Result<(), ContractError> {
        if let Some(reason) = self.is_worker_revoked(worker_id)? {
            return Err(ContractError::Unauthorized(format!(
                "worker '{worker_id}' is revoked: {reason}"
            )));
        }
        Ok(())
    }
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}
