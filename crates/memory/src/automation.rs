//! Durable Versioned Workflows (`AUT-01/05/06/07`, `AGT-10`), Structured Delegation (`AGT-02`),
//! Shared Task Workspace (`AGT-04`), Compensating Undo (`AGT-09`), and Skill Governance (`LRN-02/04`).

use std::collections::BTreeMap;

use cognitive_cognition::{
    dry_run_workflow, validate_workflow_definition, WorkflowDefinition, WorkflowDryRunReport,
};
use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::DurableStore;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowVersionView {
    pub workflow_id: String,
    pub version: i64,
    pub definition_sha256: String,
    pub status: String,
    pub test_passed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRunView {
    pub run_id: String,
    pub workflow_id: String,
    pub workflow_version: i64,
    pub trigger_event_id: String,
    pub status: String,
    pub state_json: String,
    pub status_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegationRequest {
    pub subtask_id: String,
    pub delegate_role: String,
    pub scope: String,
    pub requested_actions: Vec<String>,
    pub max_tokens: u32,
    pub deadline_ms: i64,
    pub input_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegatedSubtaskView {
    pub subtask_id: String,
    pub parent_goal_id: String,
    pub delegate_role: String,
    pub scope: String,
    pub granted_actions: Vec<String>,
    pub max_tokens: u32,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskWorkspaceLinkView {
    pub link_id: String,
    pub task_id: String,
    pub role: String,
    pub scope: String,
    pub artifact_kind: String,
    pub artifact_ref: String,
    pub provenance_ref: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompensationView {
    pub comp_id: String,
    pub run_id: String,
    pub step_id: String,
    pub irreversible_external: bool,
    pub compensating_action: Option<String>,
    pub status: String,
    pub approval_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillVersionView {
    pub skill_id: String,
    pub version: i64,
    pub permissions: Vec<String>,
    pub enabled: bool,
    pub regression_passed: bool,
    pub regression_summary: Option<String>,
}

impl DurableStore {
    /// Saves a new workflow version strictly in `'disabled'` state (`AUT-05`).
    pub fn save_workflow_version(
        &mut self,
        def: &WorkflowDefinition,
        now_ms: i64,
    ) -> Result<WorkflowVersionView, ContractError> {
        validate_workflow_definition(def)?;
        self.ensure_storage_writable()?;
        let json = serde_json::to_string(def)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let sha = sha256_hex(json.as_bytes());
        self.conn
            .execute(
                "INSERT INTO workflow_versions (
                    workflow_id, version, definition_json, definition_sha256,
                    status, test_passed, created_at_ms, updated_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, 'disabled', 0, ?5, ?5)",
                params![def.workflow_id, def.version, json, sha, now_ms],
            )
            .map_err(storage)?;
        self.get_workflow_version(&def.workflow_id, def.version)
    }

    pub fn get_workflow_version(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> Result<WorkflowVersionView, ContractError> {
        self.conn
            .query_row(
                "SELECT workflow_id, version, definition_sha256, status, test_passed <> 0
                 FROM workflow_versions
                 WHERE workflow_id = ?1 AND version = ?2",
                params![workflow_id, version],
                |r| {
                    Ok(WorkflowVersionView {
                        workflow_id: r.get(0)?,
                        version: r.get(1)?,
                        definition_sha256: r.get(2)?,
                        status: r.get(3)?,
                        test_passed: r.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| {
                ContractError::NotFound(format!("workflow {workflow_id} v{version}"))
            })
    }

    /// Runs fixture dry-run validation on `workflow_id@version` (`AUT-06`).
    pub fn test_workflow_version(
        &mut self,
        workflow_id: &str,
        version: i64,
        fixture_ctx: &BTreeMap<String, String>,
        now_ms: i64,
    ) -> Result<WorkflowDryRunReport, ContractError> {
        self.ensure_storage_writable()?;
        let def_json: String = self
            .conn
            .query_row(
                "SELECT definition_json FROM workflow_versions WHERE workflow_id = ?1 AND version = ?2",
                params![workflow_id, version],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| {
                ContractError::NotFound(format!("workflow {workflow_id} v{version}"))
            })?;
        let def: WorkflowDefinition = serde_json::from_str(&def_json)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let report = dry_run_workflow(&def, fixture_ctx)?;
        self.conn
            .execute(
                "UPDATE workflow_versions
                 SET status = CASE WHEN status = 'active' THEN 'active' ELSE 'tested' END,
                     test_passed = 1,
                     updated_at_ms = ?1
                 WHERE workflow_id = ?2 AND version = ?3",
                params![now_ms, workflow_id, version],
            )
            .map_err(storage)?;
        Ok(report)
    }

    /// Activates a workflow version only after fixture tests pass (`AUT-06`).
    pub fn activate_workflow_version(
        &mut self,
        workflow_id: &str,
        version: i64,
        now_ms: i64,
    ) -> Result<WorkflowVersionView, ContractError> {
        self.ensure_storage_writable()?;
        let view = self.get_workflow_version(workflow_id, version)?;
        if !view.test_passed {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "cannot activate untested workflow '{workflow_id}' v{version}"
                ),
            });
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        tx.execute(
            "UPDATE workflow_versions
             SET status = 'disabled', updated_at_ms = ?1
             WHERE workflow_id = ?2 AND status = 'active' AND version <> ?3",
            params![now_ms, workflow_id, version],
        )
        .map_err(storage)?;
        tx.execute(
            "UPDATE workflow_versions SET status = 'active', updated_at_ms = ?1
             WHERE workflow_id = ?2 AND version = ?3",
            params![now_ms, workflow_id, version],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;
        self.get_workflow_version(workflow_id, version)
    }

    /// Rolls back active execution to an earlier tested version without replaying historical runs (`AUT-07`).
    pub fn rollback_workflow_version(
        &mut self,
        workflow_id: &str,
        target_version: i64,
        now_ms: i64,
    ) -> Result<WorkflowVersionView, ContractError> {
        self.ensure_storage_writable()?;
        let target = self.get_workflow_version(workflow_id, target_version)?;
        if !target.test_passed {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "cannot rollback to untested workflow '{workflow_id}' v{target_version}"
                ),
            });
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        tx.execute(
            "UPDATE workflow_versions
             SET status = 'rolled_back', updated_at_ms = ?1
             WHERE workflow_id = ?2 AND status = 'active' AND version <> ?3",
            params![now_ms, workflow_id, target_version],
        )
        .map_err(storage)?;
        tx.execute(
            "UPDATE workflow_versions
             SET status = 'active', updated_at_ms = ?1
             WHERE workflow_id = ?2 AND version = ?3",
            params![now_ms, workflow_id, target_version],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;
        self.get_workflow_version(workflow_id, target_version)
    }

    /// Triggers at most one logical workflow run per `(workflow_id, trigger_event_id)` (`AUT-01`),
    /// pinned to the currently active version (`AUT-07`). Returns `(run, created_new)`.
    pub fn trigger_workflow_run(
        &mut self,
        workflow_id: &str,
        trigger_event_id: &str,
        state_json: &str,
        now_ms: i64,
    ) -> Result<(WorkflowRunView, bool), ContractError> {
        self.ensure_storage_writable()?;
        let existing_id: Option<String> = self
            .conn
            .query_row(
                "SELECT run_id FROM workflow_runs WHERE workflow_id = ?1 AND trigger_event_id = ?2",
                params![workflow_id, trigger_event_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?;
        if let Some(rid) = existing_id {
            return Ok((self.get_workflow_run(&rid)?, false));
        }

        let active_version: i64 = self
            .conn
            .query_row(
                "SELECT version FROM workflow_versions WHERE workflow_id = ?1 AND status = 'active'",
                [workflow_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::PolicyDenied {
                reason: format!("no active tested version for workflow '{workflow_id}'"),
            })?;

        let run_id = self.next_id("wfrun", now_ms, &format!("{workflow_id}:{trigger_event_id}"));
        self.conn
            .execute(
                "INSERT INTO workflow_runs (
                    run_id, workflow_id, workflow_version, trigger_event_id,
                    status, current_step_idx, state_json, created_at_ms, updated_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, 'running', 0, ?5, ?6, ?6)",
                params![
                    run_id,
                    workflow_id,
                    active_version,
                    trigger_event_id,
                    state_json,
                    now_ms
                ],
            )
            .map_err(storage)?;
        Ok((self.get_workflow_run(&run_id)?, true))
    }

    pub fn get_workflow_run(&self, run_id: &str) -> Result<WorkflowRunView, ContractError> {
        self.conn
            .query_row(
                "SELECT run_id, workflow_id, workflow_version, trigger_event_id,
                        status, state_json, status_reason
                 FROM workflow_runs WHERE run_id = ?1",
                [run_id],
                |r| {
                    Ok(WorkflowRunView {
                        run_id: r.get(0)?,
                        workflow_id: r.get(1)?,
                        workflow_version: r.get(2)?,
                        trigger_event_id: r.get(3)?,
                        status: r.get(4)?,
                        state_json: r.get(5)?,
                        status_reason: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("workflow run {run_id}")))
    }

    pub fn pause_run_for_human(
        &mut self,
        run_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<WorkflowRunView, ContractError> {
        self.ensure_storage_writable()?;
        let changed = self
            .conn
            .execute(
                "UPDATE workflow_runs
                 SET status = 'awaiting_human', status_reason = ?1, updated_at_ms = ?2
                 WHERE run_id = ?3 AND status = 'running'",
                params![reason, now_ms, run_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::InvalidState(format!(
                "workflow run '{run_id}' cannot pause from current state"
            )));
        }
        self.get_workflow_run(run_id)
    }

    pub fn mark_run_ambiguous(
        &mut self,
        run_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<WorkflowRunView, ContractError> {
        self.ensure_storage_writable()?;
        let changed = self
            .conn
            .execute(
                "UPDATE workflow_runs
                 SET status = 'ambiguous', status_reason = ?1, updated_at_ms = ?2
                 WHERE run_id = ?3",
                params![reason, now_ms, run_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("workflow run {run_id}")));
        }
        self.get_workflow_run(run_id)
    }

    /// Resumes an interactive run after verified human takeover (`AGT-10`). Fails closed if `ambiguous`.
    pub fn resume_run_after_human(
        &mut self,
        run_id: &str,
        verified_state_json: &str,
        now_ms: i64,
    ) -> Result<WorkflowRunView, ContractError> {
        self.ensure_storage_writable()?;
        let run = self.get_workflow_run(run_id)?;
        if run.status != "awaiting_human" {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "workflow run '{run_id}' is '{}' (must be 'awaiting_human' with verified state)",
                    run.status
                ),
            });
        }
        self.conn
            .execute(
                "UPDATE workflow_runs
                 SET status = 'running',
                     state_json = ?1,
                     status_reason = 'human_takeover_verified',
                     updated_at_ms = ?2
                 WHERE run_id = ?3",
                params![verified_state_json, now_ms, run_id],
            )
            .map_err(storage)?;
        self.get_workflow_run(run_id)
    }

    /// Delegates a typed subtask while strictly preventing authority or budget escalation (`AGT-02`).
    pub fn delegate_subtask(
        &mut self,
        parent_goal_id: &str,
        parent_allowed_actions: &[&str],
        parent_max_tokens: u32,
        req: &DelegationRequest,
        now_ms: i64,
    ) -> Result<DelegatedSubtaskView, ContractError> {
        self.ensure_storage_writable()?;
        if req.max_tokens > parent_max_tokens || req.max_tokens == 0 {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "delegated token budget {} exceeds parent limit {parent_max_tokens}",
                    req.max_tokens
                ),
            });
        }
        for act in &req.requested_actions {
            if !parent_allowed_actions.contains(&act.as_str()) {
                return Err(ContractError::PolicyDenied {
                    reason: format!(
                        "delegation cannot grant extra authority action '{act}'"
                    ),
                });
            }
        }
        let actions_json = serde_json::to_string(&req.requested_actions)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO delegated_subtasks (
                    subtask_id, parent_goal_id, delegate_role, scope, granted_actions_json,
                    max_tokens, deadline_ms, input_json, status, created_at_ms, updated_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'queued', ?9, ?9)",
                params![
                    req.subtask_id,
                    parent_goal_id,
                    req.delegate_role,
                    req.scope,
                    actions_json,
                    i64::from(req.max_tokens),
                    req.deadline_ms,
                    req.input_json,
                    now_ms
                ],
            )
            .map_err(storage)?;

        Ok(DelegatedSubtaskView {
            subtask_id: req.subtask_id.clone(),
            parent_goal_id: parent_goal_id.into(),
            delegate_role: req.delegate_role.clone(),
            scope: req.scope.clone(),
            granted_actions: req.requested_actions.clone(),
            max_tokens: req.max_tokens,
            status: "queued".into(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn link_task_workspace_artifact(
        &mut self,
        link_id: &str,
        task_id: &str,
        role: &str,
        scope: &str,
        artifact_kind: &str,
        artifact_ref: &str,
        provenance_ref: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO task_workspace_links (
                    link_id, task_id, role, scope, artifact_kind, artifact_ref, provenance_ref, created_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    link_id,
                    task_id,
                    role,
                    scope,
                    artifact_kind,
                    artifact_ref,
                    provenance_ref,
                    now_ms
                ],
            )
            .map_err(storage)?;
        Ok(())
    }

    pub fn list_task_workspace_links(
        &self,
        task_id: &str,
        allowed_scopes: &[&str],
    ) -> Result<Vec<TaskWorkspaceLinkView>, ContractError> {
        if allowed_scopes.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = (1..=allowed_scopes.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let task_idx = allowed_scopes.len() + 1;
        let mut bind: Vec<rusqlite::types::Value> = allowed_scopes
            .iter()
            .map(|s| rusqlite::types::Value::Text((*s).to_string()))
            .collect();
        bind.push(rusqlite::types::Value::Text(task_id.to_string()));

        let sql = format!(
            "SELECT link_id, task_id, role, scope, artifact_kind, artifact_ref, provenance_ref
             FROM task_workspace_links
             WHERE scope IN ({placeholders}) AND task_id = ?{task_idx}
             ORDER BY created_at_ms ASC, link_id ASC"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(storage)?;
        let out = stmt
            .query_map(rusqlite::params_from_iter(bind), |r| {
                Ok(TaskWorkspaceLinkView {
                    link_id: r.get(0)?,
                    task_id: r.get(1)?,
                    role: r.get(2)?,
                    scope: r.get(3)?,
                    artifact_kind: r.get(4)?,
                    artifact_ref: r.get(5)?,
                    provenance_ref: r.get(6)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    /// Registers a compensating undo entry (`AGT-09`).
    pub fn register_compensation(
        &mut self,
        comp_id: &str,
        run_id: &str,
        step_id: &str,
        irreversible_external: bool,
        compensating_action: Option<&str>,
        now_ms: i64,
    ) -> Result<CompensationView, ContractError> {
        self.ensure_storage_writable()?;
        let initial = if irreversible_external {
            "irreversible_blocked"
        } else {
            "registered"
        };
        self.conn
            .execute(
                "INSERT INTO compensation_records (
                    comp_id, run_id, step_id, irreversible_external, compensating_action, status, updated_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    comp_id,
                    run_id,
                    step_id,
                    i32::from(irreversible_external),
                    compensating_action,
                    initial,
                    now_ms
                ],
            )
            .map_err(storage)?;
        self.get_compensation(comp_id)
    }

    pub fn execute_compensation(
        &mut self,
        comp_id: &str,
        fresh_approval_ref: &str,
        now_ms: i64,
    ) -> Result<CompensationView, ContractError> {
        if fresh_approval_ref.trim().is_empty() {
            return Err(ContractError::PolicyDenied {
                reason: "compensation requires fresh_approval_ref".into(),
            });
        }
        let existing = self.get_compensation(comp_id)?;
        if existing.irreversible_external {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "step '{}' has irreversible external effect and cannot be auto-undone",
                    existing.step_id
                ),
            });
        }
        if existing.compensating_action.is_none() {
            return Err(ContractError::InvalidState(
                "no compensating_action registered".into(),
            ));
        }
        self.conn
            .execute(
                "UPDATE compensation_records
                 SET status = 'executed', approval_ref = ?1, updated_at_ms = ?2
                 WHERE comp_id = ?3",
                params![fresh_approval_ref, now_ms, comp_id],
            )
            .map_err(storage)?;
        self.get_compensation(comp_id)
    }

    pub fn get_compensation(&self, comp_id: &str) -> Result<CompensationView, ContractError> {
        self.conn
            .query_row(
                "SELECT comp_id, run_id, step_id, irreversible_external <> 0,
                        compensating_action, status, approval_ref
                 FROM compensation_records WHERE comp_id = ?1",
                [comp_id],
                |r| {
                    Ok(CompensationView {
                        comp_id: r.get(0)?,
                        run_id: r.get(1)?,
                        step_id: r.get(2)?,
                        irreversible_external: r.get(3)?,
                        compensating_action: r.get(4)?,
                        status: r.get(5)?,
                        approval_ref: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("compensation {comp_id}")))
    }

    /// Skill registry & regression gating (`LRN-02`, `LRN-04`).
    pub fn register_skill_version(
        &mut self,
        skill_id: &str,
        version: i64,
        permissions: &[String],
        now_ms: i64,
    ) -> Result<SkillVersionView, ContractError> {
        self.ensure_storage_writable()?;
        let perms_json = serde_json::to_string(permissions)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO skill_registry (skill_id, version, permissions_json, enabled, regression_passed, updated_at_ms)
                 VALUES (?1, ?2, ?3, 0, 0, ?4)",
                params![skill_id, version, perms_json, now_ms],
            )
            .map_err(storage)?;
        self.get_skill_version(skill_id, version)
    }

    pub fn record_skill_regression(
        &mut self,
        skill_id: &str,
        version: i64,
        passed: bool,
        summary: &str,
        now_ms: i64,
    ) -> Result<SkillVersionView, ContractError> {
        let changed = self
            .conn
            .execute(
                "UPDATE skill_registry
                 SET regression_passed = ?1, regression_summary = ?2, updated_at_ms = ?3
                 WHERE skill_id = ?4 AND version = ?5",
                params![i32::from(passed), summary, now_ms, skill_id, version],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("skill {skill_id} v{version}")));
        }
        self.get_skill_version(skill_id, version)
    }

    pub fn promote_skill_version(
        &mut self,
        skill_id: &str,
        version: i64,
        now_ms: i64,
    ) -> Result<SkillVersionView, ContractError> {
        let view = self.get_skill_version(skill_id, version)?;
        if !view.regression_passed {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "skill '{skill_id}' v{version} blocked from promotion: regression suite did not pass"
                ),
            });
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        tx.execute(
            "UPDATE skill_registry SET enabled = 0, updated_at_ms = ?1 WHERE skill_id = ?2",
            params![now_ms, skill_id],
        )
        .map_err(storage)?;
        tx.execute(
            "UPDATE skill_registry SET enabled = 1, updated_at_ms = ?1 WHERE skill_id = ?2 AND version = ?3",
            params![now_ms, skill_id, version],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;
        self.get_skill_version(skill_id, version)
    }

    pub fn get_workflow_definition(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> Result<WorkflowDefinition, ContractError> {
        let def_json: String = self
            .conn
            .query_row(
                "SELECT definition_json FROM workflow_versions WHERE workflow_id = ?1 AND version = ?2",
                params![workflow_id, version],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("workflow {workflow_id} v{version}")))?;
        serde_json::from_str(&def_json).map_err(|e| ContractError::Serialization(e.to_string()))
    }

    pub fn list_workflow_versions(&self) -> Result<Vec<WorkflowVersionView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT workflow_id, version, definition_sha256, status, test_passed <> 0
                 FROM workflow_versions
                 ORDER BY workflow_id ASC, version DESC",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map([], |r| {
                Ok(WorkflowVersionView {
                    workflow_id: r.get(0)?,
                    version: r.get(1)?,
                    definition_sha256: r.get(2)?,
                    status: r.get(3)?,
                    test_passed: r.get(4)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    pub fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
    ) -> Result<Vec<WorkflowRunView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT run_id, workflow_id, workflow_version, trigger_event_id,
                        status, state_json, status_reason
                 FROM workflow_runs
                 WHERE (?1 IS NULL OR workflow_id = ?1)
                 ORDER BY created_at_ms DESC, run_id ASC",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map(params![workflow_id], |r| {
                Ok(WorkflowRunView {
                    run_id: r.get(0)?,
                    workflow_id: r.get(1)?,
                    workflow_version: r.get(2)?,
                    trigger_event_id: r.get(3)?,
                    status: r.get(4)?,
                    state_json: r.get(5)?,
                    status_reason: r.get(6)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    pub fn get_skill_version(
        &self,
        skill_id: &str,
        version: i64,
    ) -> Result<SkillVersionView, ContractError> {
        self.conn
            .query_row(
                "SELECT skill_id, version, permissions_json, enabled <> 0, regression_passed <> 0, regression_summary
                 FROM skill_registry WHERE skill_id = ?1 AND version = ?2",
                params![skill_id, version],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, bool>(3)?,
                        r.get::<_, bool>(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("skill {skill_id} v{version}")))
            .and_then(|(sid, ver, perms_json, enabled, reg_ok, reg_sum)| {
                let permissions: Vec<String> = serde_json::from_str(&perms_json)
                    .map_err(|e| ContractError::Serialization(e.to_string()))?;
                Ok(SkillVersionView {
                    skill_id: sid,
                    version: ver,
                    permissions,
                    enabled,
                    regression_passed: reg_ok,
                    regression_summary: reg_sum,
                })
            })
    }
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}
