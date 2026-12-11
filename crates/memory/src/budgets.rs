//! Durable per-goal step, token, and wall-clock budgets (Phase 9 / T-018).

use cognitive_cognition::{GoalBudget, GoalBudgetUsage};
use cognitive_contracts::{ContractError, TaskStatus};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use crate::DurableStore;

impl DurableStore {
    /// Attaches or updates a deterministic per-goal execution budget.
    pub fn set_goal_budget(
        &mut self,
        goal_id: &str,
        budget: &GoalBudget,
        now_ms: i64,
    ) -> Result<GoalBudgetUsage, ContractError> {
        budget.validate()?;
        self.ensure_storage_writable()?;
        let exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM goals WHERE goal_id = ?1)",
                [goal_id],
                |r| r.get(0),
            )
            .map_err(storage)?;
        if !exists {
            return Err(ContractError::NotFound(format!("goal {goal_id}")));
        }

        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        tx.execute(
            "INSERT INTO goal_budgets
             (goal_id, max_steps, max_tokens, max_wall_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(goal_id) DO UPDATE SET
                 max_steps = excluded.max_steps,
                 max_tokens = excluded.max_tokens,
                 max_wall_ms = excluded.max_wall_ms,
                 updated_at_ms = excluded.updated_at_ms",
            params![
                goal_id,
                i64::from(budget.max_steps),
                i64::from(budget.max_tokens),
                budget.max_wall_ms as i64,
                now_ms
            ],
        )
        .map_err(storage)?;
        tx.commit().map_err(storage)?;
        self.goal_budget_usage(goal_id)?
            .ok_or_else(|| ContractError::NotFound(format!("goal budget {goal_id}")))
    }

    /// Attaches a default per-goal budget to a standing schedule so every dispatched occurrence
    /// inherits the same step, token, and wall-clock limits atomically.
    pub fn set_standing_goal_budget(
        &mut self,
        standing_id: &str,
        budget: &GoalBudget,
    ) -> Result<GoalBudget, ContractError> {
        budget.validate()?;
        self.ensure_storage_writable()?;
        let exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM standing_note_goals WHERE standing_id = ?1)",
                [standing_id],
                |r| r.get(0),
            )
            .map_err(storage)?;
        if !exists {
            return Err(ContractError::NotFound(format!(
                "standing goal {standing_id}"
            )));
        }
        self.conn
            .execute(
                "INSERT INTO standing_goal_budgets
                 (standing_id, max_steps, max_tokens, max_wall_ms)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(standing_id) DO UPDATE SET
                     max_steps = excluded.max_steps,
                     max_tokens = excluded.max_tokens,
                     max_wall_ms = excluded.max_wall_ms",
                params![
                    standing_id,
                    i64::from(budget.max_steps),
                    i64::from(budget.max_tokens),
                    budget.max_wall_ms as i64
                ],
            )
            .map_err(storage)?;
        Ok(*budget)
    }

    pub fn goal_budget_usage(&self, goal_id: &str) -> Result<Option<GoalBudgetUsage>, ContractError> {
        self.conn
            .query_row(
                "SELECT max_steps, max_tokens, max_wall_ms,
                        steps_used, prompt_tokens_used, completion_tokens_used,
                        wall_ms_used, exhausted_reason
                 FROM goal_budgets
                 WHERE goal_id = ?1",
                [goal_id],
                |row| {
                    Ok(GoalBudgetUsage {
                        goal_id: goal_id.to_string(),
                        budget: GoalBudget {
                            max_steps: row.get::<_, i64>(0)? as u32,
                            max_tokens: row.get::<_, i64>(1)? as u32,
                            max_wall_ms: row.get::<_, i64>(2)? as u64,
                        },
                        steps_used: row.get::<_, i64>(3)? as u32,
                        prompt_tokens_used: row.get::<_, i64>(4)? as u32,
                        completion_tokens_used: row.get::<_, i64>(5)? as u32,
                        wall_ms_used: row.get::<_, i64>(6)? as u64,
                        exhausted_reason: row.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(storage)
    }

    /// Checks whether a goal has an exhausted budget before authorizing a side effect.
    pub fn check_goal_budget_not_exhausted(&self, goal_id: &str) -> Result<(), ContractError> {
        if let Some(usage) = self.goal_budget_usage(goal_id)? {
            if let Some(reason) = usage
                .exhausted_reason
                .clone()
                .or_else(|| usage.evaluate_exhaustion())
            {
                return Err(ContractError::PolicyDenied { reason });
            }
        }
        Ok(())
    }

    /// Atomically accounts for inference/tool steps, tokens, and wall-clock consumption for a
    /// leased task. If the goal has a configured budget and any bound is exceeded, persists
    /// `exhausted_reason`, transitions the task to `Blocked` and goal to `suspended`, and fails
    /// closed with `ContractError::PolicyDenied`.
    #[allow(clippy::too_many_arguments)]
    pub fn record_goal_budget_consumption(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        steps_delta: u32,
        prompt_tokens_delta: u32,
        completion_tokens_delta: u32,
        wall_ms_delta: u64,
        now_ms: i64,
    ) -> Result<Option<GoalBudgetUsage>, ContractError> {
        self.apply_goal_budget_consumption(
            task_id, lease_generation, steps_delta, prompt_tokens_delta, completion_tokens_delta,
            wall_ms_delta, now_ms, false,
        )
    }

    /// Debits a dispatched inference allowance only if the live goal can cover it.
    pub fn reserve_goal_inference_budget(
        &mut self,
        lease: &cognitive_contracts::LeasedTask,
        prompt_tokens: u32,
        completion_tokens: u32,
        wall_ms: u64,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.apply_goal_budget_consumption(
            &lease.task_id, lease.lease_generation, 1, prompt_tokens, completion_tokens,
            wall_ms, now_ms, true,
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_goal_budget_consumption(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        steps_delta: u32,
        prompt_tokens_delta: u32,
        completion_tokens_delta: u32,
        wall_ms_delta: u64,
        now_ms: i64,
        reservation: bool,
    ) -> Result<Option<GoalBudgetUsage>, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        if reservation {
            if let Some(reason) = self.global_pause_reason()? {
                return Err(ContractError::GlobalPauseActive { reason });
            }
        }
        let (goal_id, current_gen, current_status, deadline): (String, i64, String, Option<i64>) = tx
            .query_row(
                "SELECT goal_id, lease_generation, status, lease_deadline_ms
                 FROM tasks WHERE task_id = ?1",
                [task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("task {task_id}")))?;

        Self::verify_lease_generation(current_gen, lease_generation)?;
        Self::verify_lease_status_and_deadline(task_id, &current_status, deadline, now_ms)?;

        let Some(existing) = self.goal_budget_usage(&goal_id)? else {
            if reservation {
                return Err(ContractError::PolicyDenied {
                    reason: "Strata requires an explicitly budgeted goal".into(),
                });
            }
            return Ok(None);
        };

        let mut updated = existing;
        updated.steps_used = updated.steps_used.saturating_add(steps_delta);
        updated.prompt_tokens_used = updated
            .prompt_tokens_used
            .saturating_add(prompt_tokens_delta);
        updated.completion_tokens_used = updated
            .completion_tokens_used
            .saturating_add(completion_tokens_delta);
        updated.wall_ms_used = updated.wall_ms_used.saturating_add(wall_ms_delta);

        let exhausted = updated
            .exhausted_reason
            .clone()
            .or_else(|| updated.evaluate_exhaustion());
        if reservation {
            if let Some(reason) = exhausted {
                return Err(ContractError::PolicyDenied { reason });
            }
        }
        updated.exhausted_reason = exhausted.clone();

        tx.execute(
            "UPDATE goal_budgets
             SET steps_used = ?1,
                 prompt_tokens_used = ?2,
                 completion_tokens_used = ?3,
                 wall_ms_used = ?4,
                 exhausted_reason = ?5,
                 updated_at_ms = ?6
             WHERE goal_id = ?7",
            params![
                i64::from(updated.steps_used),
                i64::from(updated.prompt_tokens_used),
                i64::from(updated.completion_tokens_used),
                updated.wall_ms_used as i64,
                updated.exhausted_reason,
                now_ms,
                goal_id
            ],
        )
        .map_err(storage)?;

        if let Some(reason) = &exhausted {
            tx.execute(
                "UPDATE tasks
                 SET status = ?1,
                     status_reason = ?2,
                     version = version + 1,
                     updated_at_ms = ?3
                 WHERE task_id = ?4 AND lease_generation = ?5",
                params![
                    TaskStatus::Blocked.as_str(),
                    reason,
                    now_ms,
                    task_id,
                    lease_generation
                ],
            )
            .map_err(storage)?;
            tx.execute(
                "UPDATE goals SET status = 'suspended', updated_at_ms = ?1 WHERE goal_id = ?2",
                params![now_ms, goal_id],
            )
            .map_err(storage)?;
            tx.execute(
                "INSERT INTO task_history
                 (task_id, from_status, to_status, lease_generation, reason, correlation_id, recorded_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    task_id,
                    current_status,
                    TaskStatus::Blocked.as_str(),
                    lease_generation,
                    reason,
                    format!("budget:{goal_id}"),
                    now_ms
                ],
            )
            .map_err(storage)?;
        }

        tx.commit().map_err(storage)?;

        if let Some(reason) = exhausted {
            return Err(ContractError::PolicyDenied { reason });
        }
        Ok(Some(updated))
    }
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}
