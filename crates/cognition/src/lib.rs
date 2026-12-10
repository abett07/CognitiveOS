//! Deterministic System 0 scheduling for the local classification workflow.

pub mod bounded_synthesis;
pub mod classical_ml;
pub mod classical_regression;
pub mod conceptual_intelligence;
pub mod curriculum;
pub mod model_agnostic_eval;
pub mod skill_acquisition;
pub mod symbolic_planner;
pub use classical_ml::{ClassicalPrediction, NaiveBayesTextClassifier};
pub mod dag;
pub mod depth;
pub mod extensions_e;
pub mod metacognition;
pub mod safety;
pub mod workflow;
pub mod world_intelligence;
pub use conceptual_intelligence::{
    detect_novelty_or_ood, evaluate_analogical_transfer, execute_composed_workflow,
    extract_concept_from_experiences, plan_lowest_cost_observation,
    validate_neuro_symbolic_proposal, AnalogicalTransferVerdict, ComposedExecutionTrace,
    ComposedStepTrace, DiscoveredConcept, ExperiencePatternInput, NeuroSymbolicProposal,
    NeuroSymbolicVerdict, NoveltyAssessment, ObservationOption, ObservationPlan,
    ObservationSource, StructuralTaskCase,
};
pub use world_intelligence::{
    evaluate_counterfactual_replay, evaluate_predictions_against_outcomes, predict_task_outcome,
    simulate_composed_workflow, validate_and_compose_skills, ComposableSkillSpec,
    ComposedWorkflow, CounterfactualComparison, HistoricalObservation, PredictionScorecard,
    TaskPrediction, WorkflowSimulationReport,
};
pub use metacognition::{
    assess_answerability, assess_task, evaluate_deterministic_arithmetic,
    evaluate_expected_value_of_computation, evaluate_revision, run_evidence_driven_correction,
    select_capable_backend, AnswerabilityOutcome, CalibrationProfile, CapabilityProfile,
    CapabilityRequirement, CapabilitySelection, CognitiveBudget, CognitiveSelfModel,
    CorrectionCategory, CorrectionReport, EpistemicClaim, EpistemicClaimState,
    ExecutiveMetaController, ExpectedValueAssessment, IntelligenceLevel, KnowledgeState,
    MetaAction, MetaDecision, MonitoringLoop, ProgressEvent, ReasoningStrategy, RevisionEvaluation,
    RevisionOutcome, TaskAssessment, TaskComplexity, UncertaintyAssessment, UncertaintyKind,
};
pub use dag::{
    preview_plan, validate_dag, GoalNodeSpec, GoalNodeStatus, GoalNodeView, GoalPlanSpec,
    GoalPlanView, PlanPreview,
};
pub use depth::{
    detect_goal_conflicts, detect_knowledge_gaps, GoalConflict, KnowledgeGapReport,
    ScheduledGoalItem,
};
pub use extensions_e::{
    evaluate_opt_in_connector_action, evaluate_shadow_replay, validate_external_client_contract,
    ConnectorActionCheck, ExternalClientContract, ShadowEvalCase, ShadowEvalReport,
};
pub use safety::{
    check_clock_health, evaluate_admission, gate_durable_fact_promotion, AdmissionDecision,
    ClaimProposal, ClockHealthStatus, EpistemicStatus, ResourceSnapshot,
};
pub use workflow::{
    dry_run_workflow, export_workflow_template, import_workflow_template,
    validate_workflow_definition, ConditionRule, WorkflowDefinition, WorkflowDryRunReport,
    WorkflowStep,
};

use cognitive_contracts::ContractError;
use serde::{Deserialize, Serialize};

const MINUTE_MS: i64 = 60_000;
const DAY_MINUTES: i64 = 1_440;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UtcQuietHours {
    pub start_minute: u16,
    pub end_minute: u16,
}

impl UtcQuietHours {
    fn contains(&self, now_ms: i64) -> bool {
        let minute = (now_ms / MINUTE_MS) % DAY_MINUTES;
        let start = i64::from(self.start_minute);
        let end = i64::from(self.end_minute);
        if start < end {
            (start..end).contains(&minute)
        } else {
            minute >= start || minute < end
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandingSchedule {
    pub first_due_ms: i64,
    pub interval_minutes: u32,
    pub expires_ms: i64,
    pub max_runs: u32,
    pub quiet_utc: Option<UtcQuietHours>,
}

impl StandingSchedule {
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.first_due_ms < 0 || self.expires_ms <= self.first_due_ms
            || !(1..=525_600).contains(&self.interval_minutes)
            || !(1..=1_000).contains(&self.max_runs)
        {
            return Err(ContractError::InvalidState("invalid standing schedule, expiry or run limit".into()));
        }
        if self.quiet_utc.as_ref().is_some_and(|quiet| {
            quiet.start_minute >= 1440 || quiet.end_minute >= 1440
                || quiet.start_minute == quiet.end_minute
        }) {
            return Err(ContractError::InvalidState("invalid UTC quiet hours".into()));
        }
        Ok(())
    }

    /// Collapse missed slots into the latest occurrence. Quiet hours defer dispatch until
    /// the next eligible tick instead of spending a run or moving the schedule anchor.
    pub fn due_occurrence(&self, now_ms: i64, last_due_ms: Option<i64>, runs: u32) -> Option<i64> {
        let interval = i64::from(self.interval_minutes) * MINUTE_MS;
        if interval == 0 || !(self.first_due_ms..self.expires_ms).contains(&now_ms)
            || runs >= self.max_runs
            || self.quiet_utc.as_ref().is_some_and(|quiet| quiet.contains(now_ms))
        {
            return None;
        }
        let elapsed = now_ms.checked_sub(self.first_due_ms)?;
        let due = now_ms - elapsed % interval;
        last_due_ms.is_none_or(|last| due > last).then_some(due)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingGoalStatus {
    pub id: String,
    pub schedule: StandingSchedule,
    pub on_review_request: bool,
    pub review_pending: bool,
    pub stopped: bool,
    pub runs: u32,
    pub last_due_ms: Option<i64>,
    pub last_goal_id: Option<String>,
}

/// A local-owner observation. Source, scope and sensitivity are fixed by this ingress.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StandingNoteEvent {
    ReviewRequested {
        event_id: String,
        standing_id: String,
        correlation_id: String,
        observed_ms: i64,
    },
}

/// Deterministic per-goal execution budget (§8, §13): bounds inference/tool steps,
/// total tokens, and wall-clock time so runaway or repeated repair loops fail closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalBudget {
    pub max_steps: u32,
    pub max_tokens: u32,
    pub max_wall_ms: u64,
}

impl GoalBudget {
    pub fn default_note_budget() -> Self {
        Self {
            max_steps: 4,
            max_tokens: 2_048,
            max_wall_ms: 60_000,
        }
    }

    pub fn validate(&self) -> Result<(), ContractError> {
        if !(1..=100).contains(&self.max_steps) {
            return Err(ContractError::InvalidState(
                "goal budget max_steps must be in 1..=100".into(),
            ));
        }
        if !(16..=256_000).contains(&self.max_tokens) {
            return Err(ContractError::InvalidState(
                "goal budget max_tokens must be in 16..=256000".into(),
            ));
        }
        if !(1_000..=3_600_000).contains(&self.max_wall_ms) {
            return Err(ContractError::InvalidState(
                "goal budget max_wall_ms must be in 1000..=3600000".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalBudgetUsage {
    pub goal_id: String,
    pub budget: GoalBudget,
    pub steps_used: u32,
    pub prompt_tokens_used: u32,
    pub completion_tokens_used: u32,
    pub wall_ms_used: u64,
    pub exhausted_reason: Option<String>,
}

impl GoalBudgetUsage {
    pub fn total_tokens_used(&self) -> u32 {
        self.prompt_tokens_used
            .saturating_add(self.completion_tokens_used)
    }

    pub fn is_exhausted(&self) -> bool {
        self.exhausted_reason.is_some()
    }

    pub fn evaluate_exhaustion(&self) -> Option<String> {
        if self.steps_used > self.budget.max_steps {
            return Some(format!(
                "goal budget exceeded: steps {}/{}",
                self.steps_used, self.budget.max_steps
            ));
        }
        let total_tokens = self.total_tokens_used();
        if total_tokens > self.budget.max_tokens {
            return Some(format!(
                "goal budget exceeded: tokens {}/{}",
                total_tokens, self.budget.max_tokens
            ));
        }
        if self.wall_ms_used > self.budget.max_wall_ms {
            return Some(format!(
                "goal budget exceeded: wall_ms {}/{}",
                self.wall_ms_used, self.budget.max_wall_ms
            ));
        }
        None
    }
}
