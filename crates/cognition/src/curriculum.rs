//! ASDA9 — Bounded Self-Education Curriculum (§20).
//!
//! Deterministic, fail-closed planner that prioritizes authorized capability-gap
//! acquisition strictly linked to owner goals, bounded by item count, acquisition
//! cost, risk ceiling, evaluation feasibility, and global pause state.

use cognitive_contracts::ContractError;
use serde::{Deserialize, Serialize};

/// A candidate capability gap eligible for bounded self-education planning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurriculumCandidate {
    pub gap_id: String,
    pub capability_name: String,
    pub linked_goal_id: Option<String>,
    pub scope: String,
    pub task_demand_count: u32,
    pub verified_failure_count: u32,
    pub expected_token_savings: u64,
    pub estimated_acquisition_cost_ms: u64,
    /// Risk score in `0..=100` (higher means riskier).
    pub risk_score: u8,
    pub eval_feasible: bool,
    pub owner_authorized_scope: bool,
}

impl CurriculumCandidate {
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.gap_id.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "curriculum candidate gap_id must not be empty".into(),
            ));
        }
        if self.capability_name.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "curriculum candidate capability_name must not be empty".into(),
            ));
        }
        if self.scope.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "curriculum candidate scope must not be empty".into(),
            ));
        }
        if self.risk_score > 100 {
            return Err(ContractError::InvalidState(format!(
                "curriculum candidate risk_score {} exceeds 100",
                self.risk_score
            )));
        }
        Ok(())
    }
}

/// Hard bounds governing one self-education curriculum cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurriculumBudget {
    pub max_items: usize,
    pub max_total_cost_ms: u64,
    pub max_risk_score: u8,
    pub require_linked_goal: bool,
}

impl CurriculumBudget {
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.max_risk_score > 100 {
            return Err(ContractError::InvalidState(format!(
                "curriculum budget max_risk_score {} exceeds 100",
                self.max_risk_score
            )));
        }
        Ok(())
    }
}

/// Per-candidate deterministic decision emitted by the curriculum planner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurriculumDecision {
    pub gap_id: String,
    pub capability_name: String,
    pub priority_score: f64,
    pub selected: bool,
    pub reason: String,
}

/// Complete bounded curriculum plan with selected and deferred/rejected decisions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurriculumPlan {
    pub selected: Vec<CurriculumDecision>,
    pub deferred_or_rejected: Vec<CurriculumDecision>,
    pub total_budgeted_cost_ms: u64,
}

/// Computes a deterministic priority score favoring high `task_demand_count`,
/// `verified_failure_count`, and `expected_token_savings`, penalized by
/// `risk_score` and `estimated_acquisition_cost_ms`.
pub fn compute_curriculum_priority_score(candidate: &CurriculumCandidate) -> f64 {
    let demand_value = f64::from(candidate.task_demand_count) * 10.0;
    let failure_value = f64::from(candidate.verified_failure_count) * 15.0;
    let savings_value = (candidate.expected_token_savings as f64) / 250.0;
    let gross_value = demand_value + failure_value + savings_value;

    let risk_penalty = 1.0 + (f64::from(candidate.risk_score.min(100)) / 25.0);
    let cost_penalty = 1.0 + (candidate.estimated_acquisition_cost_ms as f64) / 30_000.0;

    gross_value / (risk_penalty * cost_penalty)
}

/// Plans a bounded self-education curriculum (§20):
/// - If `global_paused`, selects 0 items and records `"global_pause_active"` for all candidates.
/// - Rejects candidates that lack owner scope authorization, lack a linked goal when required,
///   are not evaluation-feasible, or exceed `budget.max_risk_score`.
/// - Deterministically ranks remaining candidates by priority score and greedily selects
///   within `budget.max_items` and `budget.max_total_cost_ms`, deferring the rest with
///   `"budget_exhausted"`.
pub fn plan_self_education_curriculum(
    candidates: &[CurriculumCandidate],
    budget: &CurriculumBudget,
    global_paused: bool,
) -> CurriculumPlan {
    if global_paused {
        let deferred_or_rejected = candidates
            .iter()
            .map(|c| CurriculumDecision {
                gap_id: c.gap_id.clone(),
                capability_name: c.capability_name.clone(),
                priority_score: 0.0,
                selected: false,
                reason: "global_pause_active".into(),
            })
            .collect();
        return CurriculumPlan {
            selected: Vec::new(),
            deferred_or_rejected,
            total_budgeted_cost_ms: 0,
        };
    }

    let max_risk = budget.max_risk_score.min(100);
    let mut eligible: Vec<(&CurriculumCandidate, f64)> = Vec::new();
    let mut deferred_or_rejected: Vec<CurriculumDecision> = Vec::new();

    for candidate in candidates {
        if !candidate.owner_authorized_scope {
            deferred_or_rejected.push(CurriculumDecision {
                gap_id: candidate.gap_id.clone(),
                capability_name: candidate.capability_name.clone(),
                priority_score: 0.0,
                selected: false,
                reason: "unauthorized_scope".into(),
            });
            continue;
        }
        if budget.require_linked_goal
            && candidate
                .linked_goal_id
                .as_deref()
                .is_none_or(|g| g.trim().is_empty())
        {
            deferred_or_rejected.push(CurriculumDecision {
                gap_id: candidate.gap_id.clone(),
                capability_name: candidate.capability_name.clone(),
                priority_score: 0.0,
                selected: false,
                reason: "missing_linked_goal".into(),
            });
            continue;
        }
        if !candidate.eval_feasible {
            deferred_or_rejected.push(CurriculumDecision {
                gap_id: candidate.gap_id.clone(),
                capability_name: candidate.capability_name.clone(),
                priority_score: 0.0,
                selected: false,
                reason: "eval_infeasible".into(),
            });
            continue;
        }
        if candidate.risk_score > max_risk {
            deferred_or_rejected.push(CurriculumDecision {
                gap_id: candidate.gap_id.clone(),
                capability_name: candidate.capability_name.clone(),
                priority_score: 0.0,
                selected: false,
                reason: "risk_exceeds_budget".into(),
            });
            continue;
        }
        if let Err(err) = candidate.validate() {
            deferred_or_rejected.push(CurriculumDecision {
                gap_id: candidate.gap_id.clone(),
                capability_name: candidate.capability_name.clone(),
                priority_score: 0.0,
                selected: false,
                reason: format!("invalid_candidate: {err}"),
            });
            continue;
        }

        let score = compute_curriculum_priority_score(candidate);
        eligible.push((candidate, score));
    }

    // Deterministic descending priority order; tie-break by lower cost, then gap_id.
    eligible.sort_by(|(a, score_a), (b, score_b)| {
        score_b
            .total_cmp(score_a)
            .then_with(|| a.estimated_acquisition_cost_ms.cmp(&b.estimated_acquisition_cost_ms))
            .then_with(|| a.gap_id.cmp(&b.gap_id))
    });

    let mut selected = Vec::new();
    let mut total_budgeted_cost_ms: u64 = 0;

    for (candidate, score) in eligible {
        let within_item_limit = selected.len() < budget.max_items;
        let next_cost = total_budgeted_cost_ms
            .checked_add(candidate.estimated_acquisition_cost_ms);
        let within_cost_limit = next_cost.is_some_and(|c| c <= budget.max_total_cost_ms);

        if within_item_limit && within_cost_limit {
            total_budgeted_cost_ms = next_cost.unwrap_or(total_budgeted_cost_ms);
            selected.push(CurriculumDecision {
                gap_id: candidate.gap_id.clone(),
                capability_name: candidate.capability_name.clone(),
                priority_score: score,
                selected: true,
                reason: "selected_within_budget".into(),
            });
        } else {
            deferred_or_rejected.push(CurriculumDecision {
                gap_id: candidate.gap_id.clone(),
                capability_name: candidate.capability_name.clone(),
                priority_score: score,
                selected: false,
                reason: "budget_exhausted".into(),
            });
        }
    }

    CurriculumPlan {
        selected,
        deferred_or_rejected,
        total_budgeted_cost_ms,
    }
}
