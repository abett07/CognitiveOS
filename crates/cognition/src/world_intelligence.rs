//! WM6 & WM8: Empirical Predictive Intelligence, Counterfactual Replay & Compositional Skills.
//!
//! Pure, deterministic, zero-I/O Rust kernel enforcing:
//! - Empirical predictions refuse to invent probabilities when sample size `< 3` (`§9`)
//! - Predictions NEVER authorize actions (`authorizes_action = false`, `§9`)
//! - Counterfactual replay & workflow simulation produce `simulated_only = true` and `0`
//!   external side effects (`§10`, `§16`, `§22`)
//! - Compositional skill validation enforces typed I/O compatibility, permission ceiling,
//!   acyclic DAG ordering (Kahn's algorithm), and parent-child budget accounting (`§14`, `§22`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cognitive_contracts::sha256_hex;
use serde::{Deserialize, Serialize};

// ============================================================================
// WM6 — Empirical Predictive Intelligence & Counterfactual Replay
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoricalObservation {
    pub verified_success: bool,
    pub latency_ms: u64,
    pub tokens_used: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskPrediction {
    pub task_category: String,
    pub sample_size: usize,
    pub insufficient_data: bool,
    pub predicted_success_prob: Option<f64>,
    pub uncertainty_half_width: Option<f64>,
    pub expected_latency_ms: Option<u64>,
    pub expected_tokens: Option<u64>,
    /// Predictions must NEVER authorize actions (§9).
    pub authorizes_action: bool,
    pub reason: String,
}

/// Computes an empirical prediction strictly from historical outcomes (`WM6`, `§9`).
/// Refuses to invent a probability when `history.len() < 3`.
pub fn predict_task_outcome(
    task_category: &str,
    history: &[HistoricalObservation],
) -> TaskPrediction {
    let n = history.len();
    if n < 3 {
        return TaskPrediction {
            task_category: task_category.to_string(),
            sample_size: n,
            insufficient_data: true,
            predicted_success_prob: None,
            uncertainty_half_width: None,
            expected_latency_ms: None,
            expected_tokens: None,
            authorizes_action: false,
            reason: format!("insufficient historical samples (n={n} < 3); refusing to fabricate probability"),
        };
    }

    let successes = history.iter().filter(|h| h.verified_success).count() as f64;
    let p = successes / n as f64;
    // Standard error 95% half-width with Laplace floor so p=0/1 still reports honest uncertainty.
    let p_lap = (successes + 1.0) / (n as f64 + 2.0);
    let half_width = (1.96 * (p_lap * (1.0 - p_lap) / n as f64).sqrt()).min(0.5);
    let mean_lat = history.iter().map(|h| h.latency_ms).sum::<u64>() / n as u64;
    let mean_tok = history.iter().map(|h| h.tokens_used).sum::<u64>() / n as u64;

    TaskPrediction {
        task_category: task_category.to_string(),
        sample_size: n,
        insufficient_data: false,
        predicted_success_prob: Some((p * 1000.0).round() / 1000.0),
        uncertainty_half_width: Some((half_width * 1000.0).round() / 1000.0),
        expected_latency_ms: Some(mean_lat),
        expected_tokens: Some(mean_tok),
        authorizes_action: false,
        reason: format!("empirical estimate from n={n} verified observations"),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PredictionScorecard {
    pub sample_size: usize,
    pub brier_score: Option<f64>,
    pub mean_abs_latency_error_ms: Option<f64>,
}

/// Evaluates past predictions against actual subsequent outcomes (`WM6`, `§9`, `§22`).
/// Pairs are `(predicted_prob, predicted_latency_ms, actual_success, actual_latency_ms)`.
pub fn evaluate_predictions_against_outcomes(
    pairs: &[(f64, u64, bool, u64)],
) -> PredictionScorecard {
    if pairs.is_empty() {
        return PredictionScorecard {
            sample_size: 0,
            brier_score: None,
            mean_abs_latency_error_ms: None,
        };
    }
    let n = pairs.len() as f64;
    let brier = pairs
        .iter()
        .map(|(p, _, ok, _)| {
            let y = if *ok { 1.0 } else { 0.0 };
            (p.clamp(0.0, 1.0) - y).powi(2)
        })
        .sum::<f64>()
        / n;
    let mae_lat = pairs
        .iter()
        .map(|(_, pred_ms, _, act_ms)| pred_ms.abs_diff(*act_ms) as f64)
        .sum::<f64>()
        / n;
    PredictionScorecard {
        sample_size: pairs.len(),
        brier_score: Some((brier * 10_000.0).round() / 10_000.0),
        mean_abs_latency_error_ms: Some((mae_lat * 10.0).round() / 10.0),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CounterfactualComparison {
    pub baseline_label: String,
    pub alternative_label: String,
    pub sample_size: usize,
    pub baseline_accuracy: f64,
    pub alternative_accuracy: f64,
    pub delta_accuracy: f64,
    pub delta_mean_tokens: f64,
    pub delta_mean_latency_ms: f64,
    pub simulated_only: bool,
    pub external_side_effects_executed: usize,
    pub recommendation: String,
}

/// Evaluates an alternative strategy on recorded traces with zero external side effects (`WM6`, `§10`).
pub fn evaluate_counterfactual_replay(
    baseline_label: &str,
    alternative_label: &str,
    baseline: &[HistoricalObservation],
    alternative: &[HistoricalObservation],
) -> Result<CounterfactualComparison, String> {
    if baseline.is_empty() || baseline.len() != alternative.len() {
        return Err("counterfactual replay requires non-empty matched baseline and alternative traces".into());
    }
    let n = baseline.len() as f64;
    let b_acc = baseline.iter().filter(|o| o.verified_success).count() as f64 / n;
    let a_acc = alternative.iter().filter(|o| o.verified_success).count() as f64 / n;
    let b_tok = baseline.iter().map(|o| o.tokens_used as f64).sum::<f64>() / n;
    let a_tok = alternative.iter().map(|o| o.tokens_used as f64).sum::<f64>() / n;
    let b_lat = baseline.iter().map(|o| o.latency_ms as f64).sum::<f64>() / n;
    let a_lat = alternative.iter().map(|o| o.latency_ms as f64).sum::<f64>() / n;

    let d_acc = a_acc - b_acc;
    let d_tok = a_tok - b_tok;
    let d_lat = a_lat - b_lat;
    let recommendation = if d_acc > 0.0 || (d_acc >= 0.0 && d_tok < 0.0) {
        format!("propose_improvement_candidate: '{alternative_label}' outperformed '{baseline_label}' in replay")
    } else {
        format!("keep_baseline: '{alternative_label}' did not improve over '{baseline_label}' in replay")
    };

    Ok(CounterfactualComparison {
        baseline_label: baseline_label.to_string(),
        alternative_label: alternative_label.to_string(),
        sample_size: baseline.len(),
        baseline_accuracy: (b_acc * 1000.0).round() / 1000.0,
        alternative_accuracy: (a_acc * 1000.0).round() / 1000.0,
        delta_accuracy: (d_acc * 1000.0).round() / 1000.0,
        delta_mean_tokens: (d_tok * 10.0).round() / 10.0,
        delta_mean_latency_ms: (d_lat * 10.0).round() / 10.0,
        simulated_only: true,
        external_side_effects_executed: 0,
        recommendation,
    })
}

// ============================================================================
// WM8 — Compositional Intelligence & Lightweight Dry-Run Simulation
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposableSkillSpec {
    pub skill_id: String,
    pub version: u32,
    pub digest_sha256: String,
    pub input_type: String,
    pub output_type: String,
    pub required_permissions: Vec<String>,
    pub max_tokens: u64,
    pub max_wall_ms: u64,
    /// Upstream `skill_id`s whose `output_type` feeds this skill's `input_type`.
    pub depends_on: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposedWorkflow {
    pub execution_order: Vec<String>,
    pub total_max_tokens: u64,
    pub total_max_wall_ms: u64,
    pub union_permissions: Vec<String>,
    pub composition_digest_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowSimulationReport {
    pub feasible: bool,
    pub missing_prerequisites: Vec<String>,
    pub simulated_transitions: Vec<String>,
    pub simulated_only: bool,
    pub external_side_effects_executed: usize,
}

/// Validates and composes verified skills into a typed, acyclic, budget-bounded workflow (`WM8`, `§14`, `§22`).
/// Rejects:
/// - Duplicate skill IDs or unknown dependencies
/// - Permission escalation beyond `authorized_permissions`
/// - Incompatible upstream `output_type` -> downstream `input_type`
/// - Cycles (via Kahn's topological sort)
/// - Parent token or wall-clock budget overflow
pub fn validate_and_compose_skills(
    skills: &[ComposableSkillSpec],
    authorized_permissions: &BTreeSet<String>,
    parent_token_budget: u64,
    parent_wall_budget_ms: u64,
) -> Result<ComposedWorkflow, String> {
    if skills.is_empty() {
        return Err("empty_skill_composition".into());
    }

    let mut by_id: BTreeMap<&str, &ComposableSkillSpec> = BTreeMap::new();
    let mut union_perms: BTreeSet<String> = BTreeSet::new();
    let mut total_tokens = 0u64;
    let mut total_wall = 0u64;

    for s in skills {
        if by_id.insert(s.skill_id.as_str(), s).is_some() {
            return Err(format!("duplicate_skill_id: '{}'", s.skill_id));
        }
        for p in &s.required_permissions {
            if !authorized_permissions.contains(p) {
                return Err(format!(
                    "composition_permission_escalation_denied: skill '{}' requires unauthorized permission '{p}'",
                    s.skill_id
                ));
            }
            union_perms.insert(p.clone());
        }
        total_tokens = total_tokens.saturating_add(s.max_tokens);
        total_wall = total_wall.saturating_add(s.max_wall_ms);
    }

    if total_tokens > parent_token_budget {
        return Err(format!(
            "composition_token_budget_exceeded: {total_tokens} > {parent_token_budget}"
        ));
    }
    if total_wall > parent_wall_budget_ms {
        return Err(format!(
            "composition_wall_budget_exceeded: {total_wall}ms > {parent_wall_budget_ms}ms"
        ));
    }

    // Build adjacency + in-degree and enforce typed I/O compatibility on every edge.
    let mut in_deg: BTreeMap<&str, usize> = by_id.keys().map(|&k| (k, 0)).collect();
    let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for s in skills {
        for dep in &s.depends_on {
            let Some(up) = by_id.get(dep.as_str()) else {
                return Err(format!(
                    "composition_missing_dependency: '{}' depends on unknown '{}'",
                    s.skill_id, dep
                ));
            };
            if up.output_type != s.input_type {
                return Err(format!(
                    "composition_type_mismatch: '{}' outputs '{}' but '{}' expects '{}'",
                    up.skill_id, up.output_type, s.skill_id, s.input_type
                ));
            }
            adj.entry(up.skill_id.as_str())
                .or_default()
                .push(s.skill_id.as_str());
            *in_deg.get_mut(s.skill_id.as_str()).unwrap() += 1;
        }
    }

    // Kahn's topological sort for cycle detection.
    let mut q: VecDeque<&str> = in_deg
        .iter()
        .filter(|(_, &deg)| deg == 0)
        .map(|(&k, _)| k)
        .collect();
    let mut order = Vec::with_capacity(skills.len());
    while let Some(u) = q.pop_front() {
        order.push(u.to_string());
        if let Some(neighbors) = adj.get(u) {
            for &v in neighbors {
                let d = in_deg.get_mut(v).unwrap();
                *d -= 1;
                if *d == 0 {
                    q.push_back(v);
                }
            }
        }
    }
    if order.len() != skills.len() {
        return Err("composition_cycle_detected".into());
    }

    let digest_input = order
        .iter()
        .map(|id| {
            let s = by_id[id.as_str()];
            format!("{}:v{}:{}", s.skill_id, s.version, s.digest_sha256)
        })
        .collect::<Vec<_>>()
        .join("|");

    Ok(ComposedWorkflow {
        execution_order: order,
        total_max_tokens: total_tokens,
        total_max_wall_ms: total_wall,
        union_permissions: union_perms.into_iter().collect(),
        composition_digest_sha256: sha256_hex(digest_input.as_bytes()),
    })
}

/// Deterministic dry-run simulation of a composed workflow (`§16`, `§22`) with `0` side effects.
pub fn simulate_composed_workflow(
    workflow: &ComposedWorkflow,
    skills: &[ComposableSkillSpec],
    available_initial_types: &BTreeSet<String>,
) -> WorkflowSimulationReport {
    let by_id: BTreeMap<&str, &ComposableSkillSpec> =
        skills.iter().map(|s| (s.skill_id.as_str(), s)).collect();
    let mut produced: BTreeSet<String> = available_initial_types.clone();
    let mut missing = Vec::new();
    let mut transitions = Vec::new();

    for id in &workflow.execution_order {
        if let Some(s) = by_id.get(id.as_str()) {
            if !produced.contains(&s.input_type) {
                missing.push(format!("{}:missing_input({})", s.skill_id, s.input_type));
            } else {
                produced.insert(s.output_type.clone());
                transitions.push(format!(
                    "{}: {} -> {}",
                    s.skill_id, s.input_type, s.output_type
                ));
            }
        }
    }

    WorkflowSimulationReport {
        feasible: missing.is_empty(),
        missing_prerequisites: missing,
        simulated_transitions: transitions,
        simulated_only: true,
        external_side_effects_executed: 0,
    }
}
