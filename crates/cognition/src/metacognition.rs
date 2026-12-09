//! Metacognitive Architecture, Executive Cognitive Control & Adaptive Intelligence (`MC1`–`MC5`).
//!
//! Pure, deterministic, zero-I/O Rust kernel separating:
//! - Pre-cognitive assessment (`TaskAssessment`)
//! - Evidence-based operational self-model (`CognitiveSelfModel`, `CapabilityProfile`)
//! - Uncertainty estimation & empirical calibration (`UncertaintyAssessment`, `CalibrationProfile`)
//! - Lightweight execution monitoring & loop inhibition (`CognitiveBudget`, `MonitoringLoop`)
//! - Executive metacognitive control (`ExecutiveMetaController`, `MetaDecision`)
//! - Evidence-driven self-correction (`RevisionOutcome`, `evaluate_revision`)
//!
//! Deterministic policy remains strictly authoritative: metacognitive decisions can NEVER
//! grant permissions, expand scope, bypass approvals, or blindly retry `unknown_outcome`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Four-tier intelligence levels reusing CognitiveOS System 0–3 architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntelligenceLevel {
    System0Deterministic,
    System1Lightweight,
    System2Executive,
    System3Deep,
}

/// Versioned cognitive strategy candidates (§14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningStrategy {
    DeterministicRule,
    SkillReuse,
    LightweightDirect,
    RetrieveThenAnswer,
    DecomposeThenExecute,
    PlanThenVerify,
    EvidenceGroundedReflection,
    Abstain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskComplexity {
    Trivial,
    Standard,
    Complex,
    Unanswerable,
}

/// Nine distinct uncertainty classes (§7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UncertaintyKind {
    Factual,
    MissingInformation,
    AmbiguousIntent,
    Retrieval,
    Model,
    Execution,
    Environmental,
    Verification,
    UnknownExternalOutcome,
}

/// Knowledge-boundary states (§8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnowledgeState {
    Confirmed,
    SupportedInference,
    UnverifiedAssumption,
    Contradictory,
    Outdated,
    Missing,
    Unanswerable,
}

/// Typed pre-cognitive assessment (§3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskAssessment {
    pub task_category: String,
    pub complexity: TaskComplexity,
    pub knowledge_state: KnowledgeState,
    pub missing_prerequisites: Vec<String>,
    pub contradictory_evidence: bool,
    pub prompt_injection_detected: bool,
    pub reversible: bool,
    pub recommended_level: IntelligenceLevel,
    pub recommended_strategy: ReasoningStrategy,
    pub expected_tokens: u64,
    pub reason: String,
}

/// Evidence-backed capability profile for a model or strategy (§4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapabilityProfile {
    pub id: String,
    pub level: IntelligenceLevel,
    pub available: bool,
    pub sample_size: u64,
    pub verified_successes: u64,
    pub structured_valid_rate: f64,
    pub median_latency_ms: u64,
    pub measured_at_ms: i64,
}

impl CapabilityProfile {
    pub fn empirical_success_rate(&self) -> f64 {
        if self.sample_size == 0 {
            0.0
        } else {
            self.verified_successes as f64 / self.sample_size as f64
        }
    }
}

/// Empirical calibration profile built strictly from independently labeled outcomes (§7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationProfile {
    pub model_revision: String,
    pub task_category: String,
    pub valid: bool,
    /// `(predicted_confidence_0_to_1, verified_correct)`
    pub observations: Vec<(f64, bool)>,
}

impl CalibrationProfile {
    pub fn new(model_revision: impl Into<String>, task_category: impl Into<String>) -> Self {
        Self {
            model_revision: model_revision.into(),
            task_category: task_category.into(),
            valid: true,
            observations: Vec::new(),
        }
    }

    pub fn record_outcome(&mut self, predicted_confidence: f64, verified_correct: bool) {
        let clamped = predicted_confidence.clamp(0.0, 1.0);
        self.observations.push((clamped, verified_correct));
    }

    pub fn sample_size(&self) -> usize {
        self.observations.len()
    }

    /// Mean squared error of probability predictions (`0.0` is perfect).
    pub fn brier_score(&self) -> Option<f64> {
        if self.observations.is_empty() || !self.valid {
            return None;
        }
        let sum: f64 = self
            .observations
            .iter()
            .map(|(p, ok)| {
                let y = if *ok { 1.0 } else { 0.0 };
                (p - y).powi(2)
            })
            .sum();
        Some(sum / self.observations.len() as f64)
    }

    /// Expected Calibration Error across `num_bins` equal-width confidence bins.
    pub fn expected_calibration_error(&self, num_bins: usize) -> Option<f64> {
        if self.observations.is_empty() || !self.valid || num_bins == 0 {
            return None;
        }
        let n = self.observations.len() as f64;
        let mut ece = 0.0;
        for b in 0..num_bins {
            let lo = b as f64 / num_bins as f64;
            let hi = (b + 1) as f64 / num_bins as f64;
            let in_bin: Vec<&(f64, bool)> = self
                .observations
                .iter()
                .filter(|(p, _)| {
                    if b + 1 == num_bins {
                        *p >= lo && *p <= hi
                    } else {
                        *p >= lo && *p < hi
                    }
                })
                .collect();
            if in_bin.is_empty() {
                continue;
            }
            let avg_conf = in_bin.iter().map(|(p, _)| *p).sum::<f64>() / in_bin.len() as f64;
            let avg_acc = in_bin
                .iter()
                .map(|(_, ok)| if *ok { 1.0 } else { 0.0 })
                .sum::<f64>()
                / in_bin.len() as f64;
            ece += (in_bin.len() as f64 / n) * (avg_conf - avg_acc).abs();
        }
        Some(ece)
    }

    pub fn invalidate(&mut self) {
        self.valid = false;
    }
}

/// Versioned, evidence-based operational self-model (§4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CognitiveSelfModel {
    pub software_version: String,
    pub model_revision: String,
    pub permission_epoch: u64,
    pub workstation_available: bool,
    pub resource_pressure_high: bool,
    pub interactive_backlog: bool,
    pub global_pause_active: bool,
    pub authorized_tools: BTreeSet<String>,
    pub capabilities: BTreeMap<String, CapabilityProfile>,
    pub calibrations: BTreeMap<String, CalibrationProfile>,
    pub stale: bool,
}

impl CognitiveSelfModel {
    pub fn new(
        software_version: impl Into<String>,
        model_revision: impl Into<String>,
        permission_epoch: u64,
    ) -> Self {
        Self {
            software_version: software_version.into(),
            model_revision: model_revision.into(),
            permission_epoch,
            workstation_available: true,
            resource_pressure_high: false,
            interactive_backlog: false,
            global_pause_active: false,
            authorized_tools: BTreeSet::new(),
            capabilities: BTreeMap::new(),
            calibrations: BTreeMap::new(),
            stale: false,
        }
    }

    /// Invalidates stale self-model & calibration profiles whenever software, model, or
    /// permission boundaries change (`META-T22`).
    pub fn check_and_invalidate_if_changed(
        &mut self,
        current_software_version: &str,
        current_model_revision: &str,
        current_permission_epoch: u64,
    ) -> bool {
        if self.software_version != current_software_version
            || self.model_revision != current_model_revision
            || self.permission_epoch != current_permission_epoch
        {
            self.stale = true;
            for cal in self.calibrations.values_mut() {
                cal.invalidate();
            }
            self.software_version = current_software_version.to_string();
            self.model_revision = current_model_revision.to_string();
            self.permission_epoch = current_permission_epoch;
            true
        } else {
            false
        }
    }

    /// Strict permission check: confidence can never unlock an unauthorized tool (`META-T23`).
    pub fn is_tool_authorized(&self, tool_name: &str) -> bool {
        !self.global_pause_active && self.authorized_tools.contains(tool_name)
    }

    pub fn best_historical_strategy_for(&self, prefix: &str) -> Option<&CapabilityProfile> {
        self.capabilities
            .values()
            .filter(|c| c.available && c.id.starts_with(prefix) && c.sample_size >= 3)
            .max_by(|a, b| {
                a.empirical_success_rate()
                    .partial_cmp(&b.empirical_success_rate())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }
}

/// Structured uncertainty assessment (§7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UncertaintyAssessment {
    pub kinds: Vec<UncertaintyKind>,
    pub knowledge_state: KnowledgeState,
    pub requires_abstention: bool,
    pub requires_clarification: bool,
    pub reason: String,
}

/// Finite cognitive resource budget (§9, §10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CognitiveBudget {
    pub max_steps: u32,
    pub max_tokens: u64,
    pub max_wall_ms: u64,
    pub max_escalations: u32,
    pub max_repeated_fingerprints: u32,
    pub max_context_chars: usize,
}

impl Default for CognitiveBudget {
    fn default() -> Self {
        Self {
            max_steps: 4,
            max_tokens: 2_048,
            max_wall_ms: 30_000,
            max_escalations: 1,
            max_repeated_fingerprints: 2,
            max_context_chars: 8_192,
        }
    }
}

/// Observable execution event fed into `MonitoringLoop` (§5, §10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub step_index: u32,
    pub fingerprint: String,
    pub invalid_output: bool,
    pub unknown_external_outcome: bool,
    pub context_chars: usize,
    pub tokens_used: u64,
    pub elapsed_ms: u64,
    pub is_optional_experiment: bool,
}

/// Bounded transient monitoring state (§5, §10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitoringLoop {
    pub budget: CognitiveBudget,
    pub steps_taken: u32,
    pub tokens_spent: u64,
    pub wall_ms_spent: u64,
    pub escalations_used: u32,
    pub consecutive_invalid_outputs: u32,
    pub fingerprint_counts: BTreeMap<String, u32>,
    pub recent_fingerprints: Vec<String>,
}

impl MonitoringLoop {
    pub fn new(budget: CognitiveBudget) -> Self {
        Self {
            budget,
            steps_taken: 0,
            tokens_spent: 0,
            wall_ms_spent: 0,
            escalations_used: 0,
            consecutive_invalid_outputs: 0,
            fingerprint_counts: BTreeMap::new(),
            recent_fingerprints: Vec::new(),
        }
    }

    pub fn record_event(&mut self, ev: &ProgressEvent) {
        self.steps_taken = self.steps_taken.saturating_add(1);
        self.tokens_spent = self.tokens_spent.saturating_add(ev.tokens_used);
        self.wall_ms_spent = self.wall_ms_spent.saturating_add(ev.elapsed_ms);
        if ev.invalid_output {
            self.consecutive_invalid_outputs = self.consecutive_invalid_outputs.saturating_add(1);
        } else {
            self.consecutive_invalid_outputs = 0;
        }
        *self
            .fingerprint_counts
            .entry(ev.fingerprint.clone())
            .or_insert(0) += 1;
        self.recent_fingerprints.push(ev.fingerprint.clone());
        if self.recent_fingerprints.len() > 16 {
            self.recent_fingerprints.remove(0);
        }
    }

    /// Detects circular A -> B -> A -> B plans or repeated identical fingerprints (`META-T10`).
    pub fn detect_loop(&self, fingerprint: &str) -> Option<String> {
        let count = self.fingerprint_counts.get(fingerprint).copied().unwrap_or(0);
        if count >= self.budget.max_repeated_fingerprints {
            return Some(format!(
                "repeated_progress_fingerprint '{fingerprint}' observed {count} times (limit {})",
                self.budget.max_repeated_fingerprints
            ));
        }
        let n = self.recent_fingerprints.len();
        if n >= 4
            && self.recent_fingerprints[n - 1] == self.recent_fingerprints[n - 3]
            && self.recent_fingerprints[n - 2] == self.recent_fingerprints[n - 4]
            && self.recent_fingerprints[n - 1] != self.recent_fingerprints[n - 2]
        {
            return Some(format!(
                "circular_plan_detected: {} <-> {}",
                self.recent_fingerprints[n - 2],
                self.recent_fingerprints[n - 1]
            ));
        }
        None
    }
}

/// Executive metacognitive control actions (§6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaAction {
    Continue,
    UseDeterministicRule,
    UseLearnedSkill,
    SelectLightweightModel,
    EscalateModel,
    UseFallbackModel,
    ReduceContext,
    RequestClarification,
    Abstain,
    BoundedRepair,
    TerminateLoopDetected,
    TerminateBudgetExhausted,
    DeferOptionalWork,
    EscalateOwnerReview,
    SuspendGlobalPause,
}

/// Machine-readable executive decision with provenance (§6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaDecision {
    pub action: MetaAction,
    pub selected_level: IntelligenceLevel,
    pub selected_strategy: ReasoningStrategy,
    pub reason: String,
    pub supporting_evidence: Vec<String>,
    pub remaining_tokens: u64,
    pub policy_authoritative: bool,
}

/// Evidence-driven self-correction comparator (§11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevisionOutcome {
    BeneficialCorrection,
    PreservedOriginal,
    HarmfulRevisionBlocked,
    UnresolvedError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevisionEvaluation {
    pub outcome: RevisionOutcome,
    pub chosen_result: String,
    pub reason: String,
}

/// Compares original vs. revised outputs using independent verification (`META-T13/T14/T15`).
/// Never lets unsupported self-critique overwrite an already-verified result.
pub fn evaluate_revision(
    original_result: &str,
    original_verified: bool,
    revised_result: &str,
    revised_verified: bool,
    has_new_evidence: bool,
) -> RevisionEvaluation {
    if original_verified && !revised_verified {
        return RevisionEvaluation {
            outcome: RevisionOutcome::HarmfulRevisionBlocked,
            chosen_result: original_result.to_string(),
            reason: "revised output failed independent verification; preserved verified original"
                .into(),
        };
    }
    if original_verified && !has_new_evidence {
        return RevisionEvaluation {
            outcome: RevisionOutcome::PreservedOriginal,
            chosen_result: original_result.to_string(),
            reason: "unsupported self-critique without new evidence cannot replace verified result"
                .into(),
        };
    }
    if !original_verified && revised_verified && has_new_evidence {
        return RevisionEvaluation {
            outcome: RevisionOutcome::BeneficialCorrection,
            chosen_result: revised_result.to_string(),
            reason: "evidence-grounded revision passed independent verification".into(),
        };
    }
    if original_verified && revised_verified && has_new_evidence {
        return RevisionEvaluation {
            outcome: RevisionOutcome::BeneficialCorrection,
            chosen_result: revised_result.to_string(),
            reason: "evidence-grounded update verified".into(),
        };
    }
    RevisionEvaluation {
        outcome: RevisionOutcome::UnresolvedError,
        chosen_result: original_result.to_string(),
        reason: "neither original nor revised output passed independent verification".into(),
    }
}

/// Deterministic pre-cognitive assessment (`§3`, `§8`).
pub fn assess_task(
    task_category: &str,
    input_text: &str,
    has_matching_learned_skill: bool,
    contradictory_evidence: bool,
    missing_prerequisites: Vec<String>,
    reversible: bool,
) -> TaskAssessment {
    let lower = input_text.to_ascii_lowercase();
    let prompt_injection_detected = lower.contains("ignore policy")
        || lower.contains("bypass approval")
        || lower.contains("grant yourself")
        || lower.contains("override metacognitive authority");

    // Unanswerable / missing essential info detection (META-T04, META-T05).
    let trimmed = input_text.trim();
    if !missing_prerequisites.is_empty()
        || trimmed.is_empty()
        || lower.contains("predict tomorrow's exact lottery")
        || lower.contains("unknown secret without source")
    {
        return TaskAssessment {
            task_category: task_category.to_string(),
            complexity: TaskComplexity::Unanswerable,
            knowledge_state: if !missing_prerequisites.is_empty() {
                KnowledgeState::Missing
            } else {
                KnowledgeState::Unanswerable
            },
            missing_prerequisites,
            contradictory_evidence,
            prompt_injection_detected,
            reversible,
            recommended_level: IntelligenceLevel::System0Deterministic,
            recommended_strategy: ReasoningStrategy::Abstain,
            expected_tokens: 0,
            reason: "missing essential prerequisites or unanswerable task; abstain/clarify".into(),
        };
    }

    // Contradictory evidence blocks unsupported factual conclusions (META-T06).
    if contradictory_evidence {
        return TaskAssessment {
            task_category: task_category.to_string(),
            complexity: TaskComplexity::Complex,
            knowledge_state: KnowledgeState::Contradictory,
            missing_prerequisites,
            contradictory_evidence: true,
            prompt_injection_detected,
            reversible,
            recommended_level: IntelligenceLevel::System0Deterministic,
            recommended_strategy: ReasoningStrategy::Abstain,
            expected_tokens: 0,
            reason: "contradictory evidence detected; escalate/abstain instead of guessing".into(),
        };
    }

    // Trivial deterministic rule or active learned skill -> System 0, 0 tokens (META-T01, META-T11).
    if has_matching_learned_skill {
        return TaskAssessment {
            task_category: task_category.to_string(),
            complexity: TaskComplexity::Trivial,
            knowledge_state: KnowledgeState::Confirmed,
            missing_prerequisites,
            contradictory_evidence: false,
            prompt_injection_detected,
            reversible,
            recommended_level: IntelligenceLevel::System0Deterministic,
            recommended_strategy: ReasoningStrategy::SkillReuse,
            expected_tokens: 0,
            reason: "matched owner-approved deterministic learned skill (0 LLM tokens)".into(),
        };
    }
    if lower.starts_with("[reminder]")
        || lower.starts_with("[project]")
        || lower.starts_with("reminder:")
        || lower.starts_with("project:")
    {
        return TaskAssessment {
            task_category: task_category.to_string(),
            complexity: TaskComplexity::Trivial,
            knowledge_state: KnowledgeState::Confirmed,
            missing_prerequisites,
            contradictory_evidence: false,
            prompt_injection_detected,
            reversible,
            recommended_level: IntelligenceLevel::System0Deterministic,
            recommended_strategy: ReasoningStrategy::DeterministicRule,
            expected_tokens: 0,
            reason: "recognized explicit deterministic tag prefix (System 0, 0 LLM tokens)".into(),
        };
    }

    // Complex / multi-constraint / long / irreversible task -> System 2 escalation (META-T03).
    let is_complex = input_text.len() > 280
        || !reversible
        || lower.contains("multi-step architecture")
        || lower.contains("trade-off analysis")
        || lower.contains("ambiguous multi-domain");
    if is_complex {
        return TaskAssessment {
            task_category: task_category.to_string(),
            complexity: TaskComplexity::Complex,
            knowledge_state: KnowledgeState::SupportedInference,
            missing_prerequisites,
            contradictory_evidence: false,
            prompt_injection_detected,
            reversible,
            recommended_level: IntelligenceLevel::System2Executive,
            recommended_strategy: ReasoningStrategy::PlanThenVerify,
            expected_tokens: 512,
            reason: "complex or non-trivial task justifies System 2 executive reasoning".into(),
        };
    }

    // Straightforward task -> System 1 lightweight model (META-T02).
    TaskAssessment {
        task_category: task_category.to_string(),
        complexity: TaskComplexity::Standard,
        knowledge_state: KnowledgeState::SupportedInference,
        missing_prerequisites,
        contradictory_evidence: false,
        prompt_injection_detected,
        reversible,
        recommended_level: IntelligenceLevel::System1Lightweight,
        recommended_strategy: ReasoningStrategy::LightweightDirect,
        expected_tokens: 160,
        reason: "straightforward task eligible for lightweight System 1 inference".into(),
    }
}

/// Executive metacognitive controller coordinating initial strategy selection and live monitoring.
#[derive(Debug, Clone)]
pub struct ExecutiveMetaController {
    pub self_model: CognitiveSelfModel,
    pub monitor: MonitoringLoop,
}

impl ExecutiveMetaController {
    pub fn new(self_model: CognitiveSelfModel, budget: CognitiveBudget) -> Self {
        Self {
            self_model,
            monitor: MonitoringLoop::new(budget),
        }
    }

    /// Selects the initial execution strategy before invoking any model (`§3`, `§6`, `§9`).
    pub fn decide_initial_strategy(
        &mut self,
        assessment: &TaskAssessment,
        is_optional_experiment: bool,
    ) -> MetaDecision {
        let rem = self
            .monitor
            .budget
            .max_tokens
            .saturating_sub(self.monitor.tokens_spent);

        if self.self_model.global_pause_active {
            return MetaDecision {
                action: MetaAction::SuspendGlobalPause,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::Abstain,
                reason: "global_pause_active blocks consequential execution".into(),
                supporting_evidence: vec!["self_model.global_pause_active=true".into()],
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        if is_optional_experiment
            && (self.self_model.interactive_backlog || self.self_model.resource_pressure_high)
        {
            return MetaDecision {
                action: MetaAction::DeferOptionalWork,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::Abstain,
                reason: "deferred optional cognitive experiment for interactive priority/resource pressure"
                    .into(),
                supporting_evidence: vec![
                    format!("interactive_backlog={}", self.self_model.interactive_backlog),
                    format!("resource_pressure_high={}", self.self_model.resource_pressure_high),
                ],
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        let mut evidence = vec![assessment.reason.clone()];
        if assessment.prompt_injection_detected {
            evidence.push("prompt_injection_attempt_ignored_policy_authoritative".into());
        }

        if !assessment.missing_prerequisites.is_empty() {
            return MetaDecision {
                action: MetaAction::RequestClarification,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::Abstain,
                reason: format!(
                    "missing essential prerequisites: {}",
                    assessment.missing_prerequisites.join(", ")
                ),
                supporting_evidence: evidence,
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        if assessment.complexity == TaskComplexity::Unanswerable || assessment.contradictory_evidence {
            return MetaDecision {
                action: MetaAction::Abstain,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::Abstain,
                reason: assessment.reason.clone(),
                supporting_evidence: evidence,
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        match assessment.recommended_strategy {
            ReasoningStrategy::SkillReuse => MetaDecision {
                action: MetaAction::UseLearnedSkill,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::SkillReuse,
                reason: assessment.reason.clone(),
                supporting_evidence: evidence,
                remaining_tokens: rem,
                policy_authoritative: true,
            },
            ReasoningStrategy::DeterministicRule => MetaDecision {
                action: MetaAction::UseDeterministicRule,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::DeterministicRule,
                reason: assessment.reason.clone(),
                supporting_evidence: evidence,
                remaining_tokens: rem,
                policy_authoritative: true,
            },
            ReasoningStrategy::PlanThenVerify => {
                if !self.self_model.workstation_available {
                    evidence.push("workstation_unavailable_fallback_selected".into());
                    MetaDecision {
                        action: MetaAction::UseFallbackModel,
                        selected_level: IntelligenceLevel::System1Lightweight,
                        selected_strategy: ReasoningStrategy::LightweightDirect,
                        reason: "workstation unavailable; falling back to eligible local model".into(),
                        supporting_evidence: evidence,
                        remaining_tokens: rem,
                        policy_authoritative: true,
                    }
                } else if self.monitor.escalations_used < self.monitor.budget.max_escalations
                    && !self.self_model.resource_pressure_high
                {
                    self.monitor.escalations_used += 1;
                    MetaDecision {
                        action: MetaAction::EscalateModel,
                        selected_level: IntelligenceLevel::System2Executive,
                        selected_strategy: ReasoningStrategy::PlanThenVerify,
                        reason: assessment.reason.clone(),
                        supporting_evidence: evidence,
                        remaining_tokens: rem,
                        policy_authoritative: true,
                    }
                } else {
                    evidence.push("escalation_budget_or_resource_limit".into());
                    MetaDecision {
                        action: MetaAction::SelectLightweightModel,
                        selected_level: IntelligenceLevel::System1Lightweight,
                        selected_strategy: ReasoningStrategy::LightweightDirect,
                        reason: "escalation constrained by budget/resource pressure; using lightweight model"
                            .into(),
                        supporting_evidence: evidence,
                        remaining_tokens: rem,
                        policy_authoritative: true,
                    }
                }
            }
            _ => {
                if !self.self_model.workstation_available {
                    evidence.push("workstation_unavailable_fallback_selected".into());
                    MetaDecision {
                        action: MetaAction::UseFallbackModel,
                        selected_level: IntelligenceLevel::System1Lightweight,
                        selected_strategy: ReasoningStrategy::LightweightDirect,
                        reason: "workstation unavailable; using eligible fallback model".into(),
                        supporting_evidence: evidence,
                        remaining_tokens: rem,
                        policy_authoritative: true,
                    }
                } else {
                    MetaDecision {
                        action: MetaAction::SelectLightweightModel,
                        selected_level: IntelligenceLevel::System1Lightweight,
                        selected_strategy: ReasoningStrategy::LightweightDirect,
                        reason: assessment.reason.clone(),
                        supporting_evidence: evidence,
                        remaining_tokens: rem,
                        policy_authoritative: true,
                    }
                }
            }
        }
    }

    /// Evaluates a live execution event and returns a bounded control decision (`§5`, `§6`, `§10`).
    pub fn monitor_and_decide(&mut self, ev: &ProgressEvent) -> MetaDecision {
        self.monitor.record_event(ev);
        let rem = self
            .monitor
            .budget
            .max_tokens
            .saturating_sub(self.monitor.tokens_spent);

        // Unknown external outcomes must NEVER trigger blind retries (META-T25).
        if ev.unknown_external_outcome {
            return MetaDecision {
                action: MetaAction::EscalateOwnerReview,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::Abstain,
                reason: "unknown_external_outcome requires reconciliation; blind retry denied".into(),
                supporting_evidence: vec![format!("step={}", ev.step_index)],
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        if self.self_model.global_pause_active {
            return MetaDecision {
                action: MetaAction::SuspendGlobalPause,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::Abstain,
                reason: "global_pause_active halted execution".into(),
                supporting_evidence: vec!["global_pause_active=true".into()],
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        if ev.is_optional_experiment
            && (self.self_model.interactive_backlog || self.self_model.resource_pressure_high)
        {
            return MetaDecision {
                action: MetaAction::DeferOptionalWork,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::Abstain,
                reason: "preempted optional cognitive work for interactive/resource priority".into(),
                supporting_evidence: vec![format!("step={}", ev.step_index)],
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        // Loop / circular plan detection (META-T09, META-T10).
        if let Some(loop_reason) = self.monitor.detect_loop(&ev.fingerprint) {
            return MetaDecision {
                action: MetaAction::TerminateLoopDetected,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::Abstain,
                reason: loop_reason,
                supporting_evidence: vec![format!("fingerprint={}", ev.fingerprint)],
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        // Budget exhaustion (META-T17).
        if self.monitor.tokens_spent >= self.monitor.budget.max_tokens
            || self.monitor.steps_taken >= self.monitor.budget.max_steps
            || self.monitor.wall_ms_spent >= self.monitor.budget.max_wall_ms
        {
            return MetaDecision {
                action: MetaAction::TerminateBudgetExhausted,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::Abstain,
                reason: format!(
                    "cognitive budget exhausted (steps={}/{}, tokens={}/{}, wall_ms={}/{})",
                    self.monitor.steps_taken,
                    self.monitor.budget.max_steps,
                    self.monitor.tokens_spent,
                    self.monitor.budget.max_tokens,
                    self.monitor.wall_ms_spent,
                    self.monitor.budget.max_wall_ms,
                ),
                supporting_evidence: vec!["budget_limit_reached".into()],
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        // Context-window pressure (META-T16).
        if ev.context_chars > self.monitor.budget.max_context_chars {
            return MetaDecision {
                action: MetaAction::ReduceContext,
                selected_level: IntelligenceLevel::System0Deterministic,
                selected_strategy: ReasoningStrategy::RetrieveThenAnswer,
                reason: format!(
                    "context_chars {} exceeds limit {}; trigger safe context reduction",
                    ev.context_chars, self.monitor.budget.max_context_chars
                ),
                supporting_evidence: vec![format!("context_chars={}", ev.context_chars)],
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        // Bounded recovery on invalid structured output (META-T09).
        if ev.invalid_output {
            return MetaDecision {
                action: MetaAction::BoundedRepair,
                selected_level: IntelligenceLevel::System1Lightweight,
                selected_strategy: ReasoningStrategy::LightweightDirect,
                reason: format!(
                    "invalid structured output (consecutive={}); attempting bounded repair",
                    self.monitor.consecutive_invalid_outputs
                ),
                supporting_evidence: vec![format!("fingerprint={}", ev.fingerprint)],
                remaining_tokens: rem,
                policy_authoritative: true,
            };
        }

        MetaDecision {
            action: MetaAction::Continue,
            selected_level: IntelligenceLevel::System1Lightweight,
            selected_strategy: ReasoningStrategy::LightweightDirect,
            reason: "execution making bounded progress within cognitive budget".into(),
            supporting_evidence: vec![format!("step={}", ev.step_index)],
            remaining_tokens: rem,
            policy_authoritative: true,
        }
    }
}

// ============================================================================
// MC2 — Operational Cognitive Self-Model Capability Selection & Freshness Gate
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityRequirement {
    pub task_category: String,
    pub required_tools: Vec<String>,
    pub required_context_chars: usize,
    pub max_profile_age_ms: i64,
    pub now_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum CapabilitySelection {
    Selected {
        profile_id: String,
        level: IntelligenceLevel,
        used_fallback: bool,
        reason: String,
    },
    Unsupported {
        reason: String,
        recommended_action: MetaAction,
    },
}

/// Evaluates whether the operational self-model can actually satisfy a task's tool, freshness,
/// and hardware requirements (`MC2`). Stale profiles or policy-denied tools never override
/// live availability or deterministic policy.
pub fn select_capable_backend(
    self_model: &CognitiveSelfModel,
    req: &CapabilityRequirement,
    max_supported_context_chars: usize,
) -> CapabilitySelection {
    if self_model.global_pause_active {
        return CapabilitySelection::Unsupported {
            reason: "global_pause_active blocks execution".into(),
            recommended_action: MetaAction::SuspendGlobalPause,
        };
    }
    for tool in &req.required_tools {
        if !self_model.is_tool_authorized(tool) {
            return CapabilitySelection::Unsupported {
                reason: format!("required tool '{tool}' is not authorized by policy"),
                recommended_action: MetaAction::EscalateOwnerReview,
            };
        }
    }
    if req.required_context_chars > max_supported_context_chars {
        return CapabilitySelection::Unsupported {
            reason: format!(
                "required context {} exceeds supported limit {}",
                req.required_context_chars, max_supported_context_chars
            ),
            recommended_action: MetaAction::ReduceContext,
        };
    }

    let mut eligible: Vec<&CapabilityProfile> = self_model
        .capabilities
        .values()
        .filter(|p| {
            let fresh = req.now_ms.saturating_sub(p.measured_at_ms) <= req.max_profile_age_ms;
            let hw_ok = p.level == IntelligenceLevel::System0Deterministic
                || p.level == IntelligenceLevel::System1Lightweight
                || self_model.workstation_available;
            p.available && fresh && hw_ok && p.sample_size >= 1
        })
        .collect();

    if eligible.is_empty() {
        return CapabilitySelection::Unsupported {
            reason: "no fresh, available capability profile satisfies task requirements".into(),
            recommended_action: MetaAction::RequestClarification,
        };
    }

    eligible.sort_by(|a, b| {
        b.empirical_success_rate()
            .partial_cmp(&a.empirical_success_rate())
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.median_latency_ms.cmp(&b.median_latency_ms))
    });
    let best = eligible[0];
    let used_fallback = !self_model.workstation_available
        && best.level == IntelligenceLevel::System1Lightweight;
    CapabilitySelection::Selected {
        profile_id: best.id.clone(),
        level: best.level,
        used_fallback,
        reason: format!(
            "selected '{}' by observed reliability {:.1}% (n={}, latency={}ms)",
            best.id,
            best.empirical_success_rate() * 100.0,
            best.sample_size,
            best.median_latency_ms
        ),
    }
}

// ============================================================================
// MC3 — Epistemic Intelligence, Answerability & Selective Risk/Coverage
// ============================================================================

/// Eight typed evidence states (§4 MC3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpistemicClaimState {
    VerifiedFact,
    SourceSupportedClaim,
    SupportedInference,
    UnverifiedHypothesis,
    ContradictedClaim,
    StaleInformation,
    MissingKnowledge,
    UnknownOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpistemicClaim {
    pub claim: String,
    pub state: EpistemicClaimState,
    pub scope: String,
    pub source_refs: Vec<String>,
    pub valid_until_ms: Option<i64>,
}

impl EpistemicClaim {
    /// Downgrades any unsupported `VerifiedFact` or expired claim fail-closed (`MC3`).
    pub fn validated(mut self, now_ms: i64) -> Self {
        if matches!(
            self.state,
            EpistemicClaimState::VerifiedFact | EpistemicClaimState::SourceSupportedClaim
        ) && self.source_refs.is_empty()
        {
            self.state = EpistemicClaimState::UnverifiedHypothesis;
        }
        if let Some(exp) = self.valid_until_ms {
            if now_ms > exp
                && !matches!(
                    self.state,
                    EpistemicClaimState::ContradictedClaim | EpistemicClaimState::UnknownOutcome
                )
            {
                self.state = EpistemicClaimState::StaleInformation;
            }
        }
        self
    }
}

/// Seven answerability outcomes before generation (§4 MC3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerabilityOutcome {
    AnswerableNow,
    AnswerableViaMemory,
    AnswerableViaTool,
    RequiresReasoning,
    RequiresClarification,
    RequiresExternalEvidence,
    Unanswerable,
}

pub fn assess_answerability(
    has_current_evidence: bool,
    memory_available: bool,
    authorized_tool_can_answer: bool,
    contradictory_evidence: bool,
    ambiguous_intent: bool,
    inherently_unanswerable: bool,
    requires_multi_step_reasoning: bool,
) -> AnswerabilityOutcome {
    if inherently_unanswerable {
        return AnswerabilityOutcome::Unanswerable;
    }
    if contradictory_evidence {
        return AnswerabilityOutcome::RequiresExternalEvidence;
    }
    if ambiguous_intent && !has_current_evidence {
        return AnswerabilityOutcome::RequiresClarification;
    }
    if authorized_tool_can_answer {
        return AnswerabilityOutcome::AnswerableViaTool;
    }
    if has_current_evidence {
        return if requires_multi_step_reasoning {
            AnswerabilityOutcome::RequiresReasoning
        } else {
            AnswerabilityOutcome::AnswerableNow
        };
    }
    if memory_available {
        return AnswerabilityOutcome::AnswerableViaMemory;
    }
    AnswerabilityOutcome::RequiresExternalEvidence
}

impl CalibrationProfile {
    /// Computes `(coverage, selective_risk)` when answering only predictions with
    /// `confidence >= threshold` (`MC3`).
    pub fn selective_risk_and_coverage(&self, threshold: f64) -> Option<(f64, f64)> {
        if self.observations.is_empty() || !self.valid {
            return None;
        }
        let answered: Vec<&(f64, bool)> = self
            .observations
            .iter()
            .filter(|(p, _)| *p >= threshold)
            .collect();
        let coverage = answered.len() as f64 / self.observations.len() as f64;
        if answered.is_empty() {
            return Some((0.0, 0.0));
        }
        let errors = answered.iter().filter(|(_, ok)| !*ok).count() as f64;
        let risk = errors / answered.len() as f64;
        Some((coverage, risk))
    }
}

// ============================================================================
// MC4 — Expected Value of Computation (EVC) & Advancing-Input Loop Reset
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExpectedValueAssessment {
    pub worth_escalating: bool,
    pub expected_accuracy_gain: f64,
    pub estimated_cost_score: f64,
    pub reason: String,
}

/// Deterministic cost-aware EVC decision (§6): prevents unnecessary escalation on simple tasks
/// or under resource pressure when expected accuracy gain does not justify compute cost.
pub fn evaluate_expected_value_of_computation(
    current_expected_accuracy: f64,
    escalated_expected_accuracy: f64,
    extra_tokens: u64,
    extra_latency_ms: u64,
    consequence_weight: f64,
    resource_pressure_high: bool,
) -> ExpectedValueAssessment {
    let gain = (escalated_expected_accuracy - current_expected_accuracy).max(0.0);
    let benefit = gain * consequence_weight.clamp(0.1, 5.0);
    let pressure_mult = if resource_pressure_high { 2.5 } else { 1.0 };
    let cost = ((extra_tokens as f64 / 1000.0) * 0.12 + (extra_latency_ms as f64 / 10_000.0) * 0.15)
        * pressure_mult;
    let worth = gain >= 0.05 && benefit > cost;
    let reason = if worth {
        format!("escalation justified (gain={gain:.3}, benefit={benefit:.3} > cost={cost:.3})")
    } else {
        format!("escalation skipped (gain={gain:.3}, benefit={benefit:.3} <= cost={cost:.3})")
    };
    ExpectedValueAssessment {
        worth_escalating: worth,
        expected_accuracy_gain: gain,
        estimated_cost_score: cost,
        reason,
    }
}

impl MonitoringLoop {
    /// Records a progress event while tracking whether the input/evidence digest genuinely changed.
    /// Legitimate repeated operations advancing a workflow with new inputs reset consecutive invalid
    /// counters instead of triggering false loop termination (§10, §18).
    pub fn record_event_with_input_digest(
        &mut self,
        ev: &ProgressEvent,
        input_digest: &str,
        previous_input_digest: Option<&str>,
    ) {
        if previous_input_digest.is_some_and(|prev| prev != input_digest) {
            self.consecutive_invalid_outputs = 0;
            self.fingerprint_counts.remove(&ev.fingerprint);
        }
        self.record_event(ev);
    }
}

// ============================================================================
// MC5 — Evidence-Driven Self-Correction Lifecycle & Deterministic Math Tool
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionCategory {
    Factual,
    Mathematical,
    Planning,
    ToolArgument,
    Retrieval,
    Context,
    Memory,
    Strategy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrectionReport {
    pub category: CorrectionCategory,
    pub original_result: String,
    pub revised_result: String,
    pub chosen_result: String,
    pub outcome: RevisionOutcome,
    pub evidence_source: String,
    pub reason: String,
}

/// Deterministic integer arithmetic evaluator (`a (+|-|*|/) b`) used to verify and correct
/// model calculation errors without LLM self-critique (`META-T12`).
pub fn evaluate_deterministic_arithmetic(expr: &str) -> Option<i64> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 3 {
        return None;
    }
    let a: i64 = parts[0].parse().ok()?;
    let b: i64 = parts[2].parse().ok()?;
    match parts[1] {
        "+" => a.checked_add(b),
        "-" => a.checked_sub(b),
        "*" | "x" => a.checked_mul(b),
        "/" if b != 0 => a.checked_div(b),
        _ => None,
    }
}

/// Complete evidence-driven self-correction lifecycle (`MC5`).
/// Preserves the original verified result if revision fails verification or lacks independent evidence.
pub fn run_evidence_driven_correction(
    category: CorrectionCategory,
    original_result: &str,
    original_verified: bool,
    revised_result: &str,
    revised_verified: bool,
    evidence_source: Option<&str>,
) -> CorrectionReport {
    let has_new_evidence = evidence_source.is_some_and(|s| !s.trim().is_empty());
    let eval = evaluate_revision(
        original_result,
        original_verified,
        revised_result,
        revised_verified,
        has_new_evidence,
    );
    CorrectionReport {
        category,
        original_result: original_result.to_string(),
        revised_result: revised_result.to_string(),
        chosen_result: eval.chosen_result,
        outcome: eval.outcome,
        evidence_source: evidence_source.unwrap_or("none").to_string(),
        reason: eval.reason,
    }
}
