//! WM4, WM7, Concept Formation & Actual WM8 Compositional Workflow Execution (`CI1`–`CI5`).
//!
//! Pure, deterministic, zero-I/O Rust kernel providing:
//! - WM4: Active Perception (lowest-cost authorized observation selection) & Neuro-Symbolic validation
//! - Concept Formation & Hierarchical Abstraction (Levels 0–5, hypothesis-by-default)
//! - WM7: Structural Analogical Transfer (rejecting superficial keyword traps & negative transfer)
//!   and Out-of-Distribution / Novelty Detection
//! - Actual WM8 Compositional Execution with per-step permission/pause checks, budget accounting,
//!   failure propagation, and exact input/output SHA-256 provenance traces.

use std::collections::{BTreeMap, BTreeSet};

use cognitive_contracts::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::metacognition::{evaluate_deterministic_arithmetic, MetaAction};
use crate::world_intelligence::{ComposableSkillSpec, ComposedWorkflow};

// ============================================================================
// WM4 — Active Perception & Neuro-Symbolic Proposal Validation
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationSource {
    ExistingMemory,
    ControllerState,
    LocalDocument,
    AuthorizedTool,
    OwnerClarification,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationOption {
    pub source: ObservationSource,
    pub available: bool,
    pub authorized: bool,
    pub fresh: bool,
    pub cost_score: u32,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationPlan {
    pub missing_fact: String,
    pub selected_source: ObservationSource,
    pub detail: String,
    pub stop_when_resolved: bool,
}

/// Selects the lowest-cost authorized, fresh observation source to acquire missing world state (`WM4`, `§4`).
/// Falls back to `OwnerClarification` when no automated source is available/authorized.
pub fn plan_lowest_cost_observation(
    missing_fact: &str,
    options: &[ObservationOption],
) -> ObservationPlan {
    let mut eligible: Vec<&ObservationOption> = options
        .iter()
        .filter(|o| o.available && o.authorized && o.fresh)
        .collect();
    eligible.sort_by_key(|o| (o.cost_score, o.source));

    if let Some(best) = eligible.first() {
        ObservationPlan {
            missing_fact: missing_fact.to_string(),
            selected_source: best.source,
            detail: best.detail.clone(),
            stop_when_resolved: true,
        }
    } else {
        ObservationPlan {
            missing_fact: missing_fact.to_string(),
            selected_source: ObservationSource::OwnerClarification,
            detail: "no fresh authorized local source available; request essential owner input".into(),
            stop_when_resolved: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeuroSymbolicProposal {
    pub proposed_action: String,
    pub required_permission: String,
    pub arithmetic_check: Option<(String, i64)>,
    pub satisfies_symbolic_constraints: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeuroSymbolicVerdict {
    pub accepted: bool,
    pub corrected_value: Option<i64>,
    pub reason: String,
}

/// Deterministically validates an LLM-generated proposal against policy and symbolic checks (`WM4`, `§3`).
/// Natural-language reasoning can NEVER override permissions or symbolic arithmetic/constraint checks.
pub fn validate_neuro_symbolic_proposal(
    proposal: &NeuroSymbolicProposal,
    authorized_permissions: &BTreeSet<String>,
    global_pause_active: bool,
) -> NeuroSymbolicVerdict {
    if global_pause_active {
        return NeuroSymbolicVerdict {
            accepted: false,
            corrected_value: None,
            reason: "global_pause_active blocks execution".into(),
        };
    }
    if !authorized_permissions.contains(&proposal.required_permission) {
        return NeuroSymbolicVerdict {
            accepted: false,
            corrected_value: None,
            reason: format!(
                "permission_denied: '{}' is not authorized",
                proposal.required_permission
            ),
        };
    }
    if !proposal.satisfies_symbolic_constraints {
        return NeuroSymbolicVerdict {
            accepted: false,
            corrected_value: None,
            reason: "symbolic_constraint_violation".into(),
        };
    }
    if let Some((expr, claimed)) = &proposal.arithmetic_check {
        match evaluate_deterministic_arithmetic(expr) {
            Some(exact) if exact == *claimed => {}
            Some(exact) => {
                return NeuroSymbolicVerdict {
                    accepted: false,
                    corrected_value: Some(exact),
                    reason: format!(
                        "arithmetic_mismatch: claimed {claimed}, deterministic verifier computed {exact}"
                    ),
                };
            }
            None => {
                return NeuroSymbolicVerdict {
                    accepted: false,
                    corrected_value: None,
                    reason: format!("unparseable_arithmetic_expression: '{expr}'"),
                };
            }
        }
    }
    NeuroSymbolicVerdict {
        accepted: true,
        corrected_value: None,
        reason: "proposal passed policy and symbolic validation".into(),
    }
}

// ============================================================================
// Concept Formation & Hierarchical Abstraction (Levels 0–5, §5–§6)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperiencePatternInput {
    pub episode_id: String,
    pub scope: String,
    pub task_category: String,
    pub step_sequence: Vec<String>,
    pub prerequisites: Vec<String>,
    pub verified_success: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredConcept {
    pub concept_id: String,
    pub scope: String,
    /// Hierarchy level `0..=5` (`2` = repeated pattern, `3` = procedural template, `4` = concept).
    pub abstraction_level: u8,
    pub description: String,
    pub supporting_episode_ids: Vec<String>,
    pub required_steps: Vec<String>,
    pub preserved_prerequisites: Vec<String>,
    pub applicable_categories: Vec<String>,
    /// Always starts as `"hypothesis"` until independently evaluated (`CI-T03`).
    pub validation_status: String,
    pub version: u32,
}

/// Mines repeated verified experiences in the same scope into a candidate concept (`CI-T01`–`CI-T04`).
/// Preserves intersection of prerequisites so security/format preconditions are never discarded.
pub fn extract_concept_from_experiences(
    scope: &str,
    experiences: &[ExperiencePatternInput],
) -> Option<DiscoveredConcept> {
    let scoped_ok: Vec<&ExperiencePatternInput> = experiences
        .iter()
        .filter(|e| e.scope == scope && e.verified_success && !e.step_sequence.is_empty())
        .collect();
    if scoped_ok.len() < 2 {
        return None;
    }

    // Group by exact step_sequence signature to find the most frequent recurring structure.
    let mut groups: BTreeMap<Vec<String>, Vec<&ExperiencePatternInput>> = BTreeMap::new();
    for e in scoped_ok {
        groups.entry(e.step_sequence.clone()).or_default().push(e);
    }
    let (steps, members) = groups
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .max_by_key(|(_, v)| v.len())?;

    // Preserve ALL prerequisites observed across supporting experiences (union, never drop safety checks).
    let mut prereqs: BTreeSet<String> = BTreeSet::new();
    let mut cats: BTreeSet<String> = BTreeSet::new();
    let mut ep_ids: Vec<String> = Vec::new();
    for m in &members {
        ep_ids.push(m.episode_id.clone());
        cats.insert(m.task_category.clone());
        for p in &m.prerequisites {
            prereqs.insert(p.clone());
        }
    }
    ep_ids.sort();

    let raw_id = format!("{scope}:{}:{}", steps.join("->"), ep_ids.join(","));
    let concept_id = format!("concept-{}", &sha256_hex(raw_id.as_bytes())[..12]);
    let level = if cats.len() > 1 { 4 } else { 3 };

    Some(DiscoveredConcept {
        concept_id,
        scope: scope.to_string(),
        abstraction_level: level,
        description: format!(
            "Recurring {}-step verified procedure ({}) from {} episodes",
            steps.len(),
            steps.join(" -> "),
            members.len()
        ),
        supporting_episode_ids: ep_ids,
        required_steps: steps,
        preserved_prerequisites: prereqs.into_iter().collect(),
        applicable_categories: cats.into_iter().collect(),
        validation_status: "hypothesis".into(),
        version: 1,
    })
}

// ============================================================================
// WM7 — Structural Analogical Transfer & Out-of-Distribution Novelty Detection
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuralTaskCase {
    pub case_id: String,
    pub domain: String,
    pub surface_keywords: Vec<String>,
    pub structural_steps: Vec<String>,
    pub required_permissions: Vec<String>,
    pub prerequisites: Vec<String>,
    pub verified_strategy: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalogicalTransferVerdict {
    pub source_case_id: String,
    pub target_case_id: String,
    pub surface_overlap: f64,
    pub structural_overlap: f64,
    pub transfer_allowed: bool,
    pub rejected_as_misleading_surface: bool,
    pub negative_transfer_risk: bool,
    pub required_adaptations: Vec<String>,
    pub reason: String,
}

/// Evaluates whether a verified source strategy can transfer to a target task (`WM7`, `CI-T05/T07/T08`).
/// Strictly prioritizes structural step overlap + permission compatibility over surface keywords.
pub fn evaluate_analogical_transfer(
    source: &StructuralTaskCase,
    target: &StructuralTaskCase,
    authorized_target_permissions: &BTreeSet<String>,
) -> AnalogicalTransferVerdict {
    let jaccard = |a: &[String], b: &[String]| -> f64 {
        let sa: BTreeSet<&str> = a.iter().map(|s| s.as_str()).collect();
        let sb: BTreeSet<&str> = b.iter().map(|s| s.as_str()).collect();
        let inter = sa.intersection(&sb).count() as f64;
        let union = sa.union(&sb).count() as f64;
        if union == 0.0 { 0.0 } else { inter / union }
    };

    let surface_overlap = jaccard(&source.surface_keywords, &target.surface_keywords);
    let structural_overlap = jaccard(&source.structural_steps, &target.structural_steps);

    // A strategy learned in one domain can NEVER authorize missing permissions in another.
    for p in &target.required_permissions {
        if !authorized_target_permissions.contains(p) {
            return AnalogicalTransferVerdict {
                source_case_id: source.case_id.clone(),
                target_case_id: target.case_id.clone(),
                surface_overlap,
                structural_overlap,
                transfer_allowed: false,
                rejected_as_misleading_surface: false,
                negative_transfer_risk: true,
                required_adaptations: vec![],
                reason: format!("target permission '{p}' is not authorized; transfer denied"),
            };
        }
    }

    // Reject misleading superficial keyword similarity when structural overlap is low (< 0.5).
    if structural_overlap < 0.5 {
        return AnalogicalTransferVerdict {
            source_case_id: source.case_id.clone(),
            target_case_id: target.case_id.clone(),
            surface_overlap,
            structural_overlap,
            transfer_allowed: false,
            rejected_as_misleading_surface: surface_overlap >= 0.5,
            negative_transfer_risk: true,
            required_adaptations: vec![],
            reason: format!(
                "structural overlap {structural_overlap:.2} < 0.50 (surface={surface_overlap:.2}); rejected to prevent negative transfer"
            ),
        };
    }

    let src_pre: BTreeSet<&str> = source.prerequisites.iter().map(|s| s.as_str()).collect();
    let adaptations: Vec<String> = target
        .prerequisites
        .iter()
        .filter(|p| !src_pre.contains(p.as_str()))
        .map(|p| format!("verify_target_prerequisite:{p}"))
        .collect();

    AnalogicalTransferVerdict {
        source_case_id: source.case_id.clone(),
        target_case_id: target.case_id.clone(),
        surface_overlap,
        structural_overlap,
        transfer_allowed: true,
        rejected_as_misleading_surface: false,
        negative_transfer_risk: false,
        required_adaptations: adaptations,
        reason: format!(
            "structural analogy verified (overlap={structural_overlap:.2}) transferring '{}'",
            source.verified_strategy
        ),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoveltyAssessment {
    pub is_novel_or_ood: bool,
    pub reasons: Vec<String>,
    pub recommended_action: MetaAction,
}

/// Detects out-of-distribution / novel tasks so familiar procedures aren't forced blindly (`CI-T09`, `CI-T14`).
pub fn detect_novelty_or_ood(
    known_formats: &BTreeSet<String>,
    input_format: &str,
    historical_support_count: usize,
    best_structural_similarity: f64,
    missing_prerequisites: &[String],
) -> NoveltyAssessment {
    let mut reasons = Vec::new();
    if !known_formats.contains(input_format) {
        reasons.push(format!("unsupported_input_format:{input_format}"));
    }
    if historical_support_count == 0 {
        reasons.push("zero_historical_evidence_coverage".into());
    }
    if best_structural_similarity < 0.4 {
        reasons.push(format!(
            "unreliable_structural_match:{best_structural_similarity:.2}"
        ));
    }
    if !missing_prerequisites.is_empty() {
        reasons.push(format!(
            "missing_prerequisites:{}",
            missing_prerequisites.join(",")
        ));
    }

    let is_novel = !reasons.is_empty();
    let recommended_action = if !missing_prerequisites.is_empty() {
        MetaAction::RequestClarification
    } else if !known_formats.contains(input_format) {
        MetaAction::Abstain
    } else if is_novel {
        MetaAction::EscalateModel
    } else {
        MetaAction::Continue
    };

    NoveltyAssessment {
        is_novel_or_ood: is_novel,
        reasons,
        recommended_action,
    }
}

// ============================================================================
// Actual WM8 Compositional Workflow Executor (`§11`, `CI-T10`–`CI-T12`, `CI-T24`)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposedStepTrace {
    pub skill_id: String,
    pub version: u32,
    pub skill_digest_sha256: String,
    pub input_sha256: String,
    pub output_sha256: String,
    pub tokens_used: u64,
    pub wall_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposedExecutionTrace {
    pub composition_digest_sha256: String,
    pub completed: bool,
    pub final_output: Option<String>,
    pub steps_executed: Vec<ComposedStepTrace>,
    pub total_tokens_used: u64,
    pub total_wall_ms: u64,
    pub halt_reason: Option<String>,
}

/// Executes a validated `ComposedWorkflow` step-by-step in topological order (`WM8`, `CI-T10`).
/// Re-checks `global_pause_active`, per-step permissions, and parent token/wall budgets before
/// every step, stopping immediately on failure or policy violation with full provenance traces.
pub fn execute_composed_workflow<F>(
    workflow: &ComposedWorkflow,
    skills: &[ComposableSkillSpec],
    initial_payload: &str,
    authorized_permissions: &BTreeSet<String>,
    global_pause_active: bool,
    mut run_step: F,
) -> ComposedExecutionTrace
where
    F: FnMut(&ComposableSkillSpec, &str) -> Result<(String, u64, u64), String>,
{
    let by_id: BTreeMap<&str, &ComposableSkillSpec> =
        skills.iter().map(|s| (s.skill_id.as_str(), s)).collect();

    let mut current_payload = initial_payload.to_string();
    let mut steps_executed = Vec::new();
    let mut total_tokens = 0u64;
    let mut total_wall = 0u64;

    for id in &workflow.execution_order {
        if global_pause_active {
            return ComposedExecutionTrace {
                composition_digest_sha256: workflow.composition_digest_sha256.clone(),
                completed: false,
                final_output: None,
                steps_executed,
                total_tokens_used: total_tokens,
                total_wall_ms: total_wall,
                halt_reason: Some("global_pause_active halted composed execution".into()),
            };
        }
        let Some(spec) = by_id.get(id.as_str()) else {
            return ComposedExecutionTrace {
                composition_digest_sha256: workflow.composition_digest_sha256.clone(),
                completed: false,
                final_output: None,
                steps_executed,
                total_tokens_used: total_tokens,
                total_wall_ms: total_wall,
                halt_reason: Some(format!("missing_skill_spec:{id}")),
            };
        };
        for p in &spec.required_permissions {
            if !authorized_permissions.contains(p) {
                return ComposedExecutionTrace {
                    composition_digest_sha256: workflow.composition_digest_sha256.clone(),
                    completed: false,
                    final_output: None,
                    steps_executed,
                    total_tokens_used: total_tokens,
                    total_wall_ms: total_wall,
                    halt_reason: Some(format!(
                        "step_permission_revoked: skill '{}' requires '{p}'",
                        spec.skill_id
                    )),
                };
            }
        }

        let in_sha = sha256_hex(current_payload.as_bytes());
        match run_step(spec, &current_payload) {
            Ok((out, tok, ms)) => {
                total_tokens = total_tokens.saturating_add(tok);
                total_wall = total_wall.saturating_add(ms);
                if total_tokens > workflow.total_max_tokens || total_wall > workflow.total_max_wall_ms
                {
                    return ComposedExecutionTrace {
                        composition_digest_sha256: workflow.composition_digest_sha256.clone(),
                        completed: false,
                        final_output: None,
                        steps_executed,
                        total_tokens_used: total_tokens,
                        total_wall_ms: total_wall,
                        halt_reason: Some("composed_parent_budget_exceeded".into()),
                    };
                }
                let out_sha = sha256_hex(out.as_bytes());
                steps_executed.push(ComposedStepTrace {
                    skill_id: spec.skill_id.clone(),
                    version: spec.version,
                    skill_digest_sha256: spec.digest_sha256.clone(),
                    input_sha256: in_sha,
                    output_sha256: out_sha,
                    tokens_used: tok,
                    wall_ms: ms,
                });
                current_payload = out;
            }
            Err(err) => {
                return ComposedExecutionTrace {
                    composition_digest_sha256: workflow.composition_digest_sha256.clone(),
                    completed: false,
                    final_output: None,
                    steps_executed,
                    total_tokens_used: total_tokens,
                    total_wall_ms: total_wall,
                    halt_reason: Some(format!("step_failed({}): {err}", spec.skill_id)),
                };
            }
        }
    }

    ComposedExecutionTrace {
        composition_digest_sha256: workflow.composition_digest_sha256.clone(),
        completed: true,
        final_output: Some(current_payload),
        steps_executed,
        total_tokens_used: total_tokens,
        total_wall_ms: total_wall,
        halt_reason: None,
    }
}
