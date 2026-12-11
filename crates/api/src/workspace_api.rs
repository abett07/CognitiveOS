//! Extended `/v1/*` JSON API and `/dashboard/*` interactive HTML handlers covering
//! Increments B–E (universal search, compartments, connectors, threads, artifacts,
//! workflows + visual graph, project Kanban boards, cited research, decisions,
//! period review, and deduplicated webhook ingress).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Form, Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use cognitive_cognition::{WorkflowDefinition, WorkflowDryRunReport};
use cognitive_contracts::ops::{CaptureInboxRequest, NotificationItem};
use cognitive_contracts::{ContractError, TaskStatus, ThreadMode};
use cognitive_dashboard::{
    render_artifacts_html, render_connectors_html, render_evolution_html, render_intelligence_html, render_memory_html,
    render_models_html, render_observatory_html, render_projects_html, render_search_html,
    render_tasks_html, render_workflow_graph_html, render_workflows_html, render_workspace_html_with_start, EvalRecordSummary,
    ModelLabEntry, SoakSampleSummary,
};
use cognitive_engineering::self_rewrite::FaultCluster;
use cognitive_inference::InferenceBackend;
use cognitive_memory::automation::{WorkflowRunView, WorkflowVersionView};
use cognitive_memory::compartments::{CompartmentKind, CompartmentView, ConnectorView};
use cognitive_memory::evolution::{
    DreamRunView, EvolutionStatusView, ExperienceEpisodeInput, ExperienceEpisodeView,
    LearningProposalView, MicroDreamRequest, ProposalDecisionResult,
};
use cognitive_memory::evolution_e3::{
    CandidateEvalInput, CandidateInput, EvolutionCandidateView, EvolutionEvaluationView,
    EvolutionPromotionView,
};
use cognitive_memory::ingestion::UniversalSearchHit;
use cognitive_memory::intelligence_d::DecisionJournalEntry;
use cognitive_memory::world::{FactInput, WorldAnswer};
use cognitive_memory::RetrievedMemory;
use cognitive_memory::research_and_projects::{
    CitedResearchReport, PeriodReviewSummary, ProjectBoardView, ResearchIngestResult,
    ResearchSourceSummary,
};
use cognitive_memory::routines::{
    DeletionReceipt, FixtureTestReport, ResponsibilityVersionView, ResponsibilityView,
    RoutineDefinition, RoutineRunView, RoutineVersionView, RoutineView, TaskBriefingActivation, ValidationReport,
};
use cognitive_memory::sync_assistant::NotificationView;
use cognitive_memory::workspace_ui::{
    ConversationMessageView, ConversationThreadView, ThreadBranchView, WorkspaceArtifactView,
};
use serde::{Deserialize, Serialize};

use crate::{clock_or_system_ms, lock_controller, map_error_response, ApiErrorEnvelope, ApiServerState};

pub trait ExtendedWorkspaceHost: Send + 'static {
    fn universal_search(
        &self,
        allowed_scopes: &[&str],
        query: &str,
        limit: usize,
    ) -> Result<Vec<UniversalSearchHit>, ContractError>;

    fn list_compartments(&self) -> Result<Vec<CompartmentView>, ContractError>;
    fn create_compartment(
        &mut self,
        compartment_id: &str,
        name: &str,
        kind: CompartmentKind,
        scope: &str,
        now_ms: i64,
    ) -> Result<CompartmentView, ContractError>;
    fn grant_compartment_read(
        &mut self,
        from_id: &str,
        to_id: &str,
        now_ms: i64,
    ) -> Result<(), ContractError>;
    fn revoke_compartment_read(&mut self, from_id: &str, to_id: &str) -> Result<(), ContractError>;

    fn list_connectors(&self) -> Result<Vec<ConnectorView>, ContractError>;
    fn get_connector(&self, connector_id: &str) -> Result<ConnectorView, ContractError>;
    fn install_connector(
        &mut self,
        connector_id: &str,
        kind: &str,
        display_name: &str,
        scopes: &[String],
        token_ref: Option<&str>,
        now_ms: i64,
    ) -> Result<ConnectorView, ContractError>;
    fn set_connector_enabled(
        &mut self,
        connector_id: &str,
        enabled: bool,
        now_ms: i64,
    ) -> Result<ConnectorView, ContractError>;
    fn revoke_connector(
        &mut self,
        connector_id: &str,
        now_ms: i64,
    ) -> Result<ConnectorView, ContractError>;
    fn list_notifications(&self, limit: usize) -> Result<Vec<NotificationView>, ContractError>;

    fn acknowledge_notification(
        &mut self,
        notification_id: &str,
        now_ms: i64,
    ) -> Result<NotificationView, ContractError>;

    /// Dismisses a notification (Phase 3 slice A; migration 0018 added the
    /// `dismissed` status). Unknown id -> 404.
    fn dismiss_notification(
        &mut self,
        notification_id: &str,
        now_ms: i64,
    ) -> Result<NotificationView, ContractError>;

    // --- Routines + responsibilities (Phase 3 slice A) ---
    //
    // Routines are versioned records: `draft -> tested -> scheduled ->
    // paused -> scheduled`, with `disabled` / soft-`deleted` terminal.
    // Nothing auto-activates: activation needs a passing fixture test AND
    // an explicit owner call. Responsibilities are ongoing delegations
    // (`draft -> active -> paused -> completed/disabled`) that execute
    // nothing in this slice.

    /// Structured routine create: strict six-point validation; any problem
    /// rejects the create (422) and persists nothing. Born `draft`.
    fn create_routine(
        &mut self,
        def: &RoutineDefinition,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError>;
    fn get_routine(&self, routine_id: &str) -> Result<RoutineView, ContractError>;
    fn list_routines(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RoutineView>, ContractError>;
    /// Dry-run validation: no state change, no run recorded.
    fn validate_routine(
        &self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<ValidationReport, ContractError>;
    /// Fixture test against the bounded fixture (no side effects). Records
    /// a run; moves `draft -> tested` only on a full pass.
    fn test_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<FixtureTestReport, ContractError>;
    /// Explicit owner activation: `tested -> scheduled` only.
    fn activate_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError>;
    fn activate_task_briefing(&mut self, id: &str, grant: &TaskBriefingActivation, now_ms: i64)
        -> Result<RoutineView, ContractError>;
    fn tick_task_briefings(&mut self, now_ms: i64) -> Result<(), ContractError>;
    fn pause_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError>;
    fn resume_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError>;
    /// Edit snapshots the prior version and returns the record to `draft`.
    fn edit_routine(
        &mut self,
        routine_id: &str,
        def: &RoutineDefinition,
        expected_version: Option<i64>,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError>;
    fn list_routine_versions(
        &self,
        routine_id: &str,
    ) -> Result<Vec<RoutineVersionView>, ContractError>;
    /// Manual trigger: requires `scheduled`; records a `queued` run (no
    /// executor exists in this slice, so no work is performed).
    fn run_routine_now(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<RoutineRunView, ContractError>;
    fn list_routine_runs(
        &self,
        routine_id: &str,
        limit: usize,
    ) -> Result<Vec<RoutineRunView>, ContractError>;
    /// Cancel is eligible only for `queued` runs.
    fn cancel_routine_run(
        &mut self,
        routine_id: &str,
        run_id: &str,
        now_ms: i64,
    ) -> Result<RoutineRunView, ContractError>;
    fn disable_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError>;
    /// Soft delete under the retention policy; returns a receipt.
    fn delete_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<DeletionReceipt, ContractError>;
    /// Persists the Automate message, routine draft and replay receipt together.
    fn send_automate_draft(
        &mut self,
        thread_id: &str,
        content: &str,
        idempotency_key: &str,
        now_ms: i64,
    ) -> Result<(ConversationMessageView, String, bool), ContractError>;

    fn create_responsibility(
        &mut self,
        def: &RoutineDefinition,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError>;
    fn get_responsibility(
        &self,
        responsibility_id: &str,
    ) -> Result<ResponsibilityView, ContractError>;
    fn list_responsibilities(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ResponsibilityView>, ContractError>;
    fn validate_responsibility(
        &self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ValidationReport, ContractError>;
    /// Explicit owner activation: `draft -> active` only. Activation does
    /// NOT wire execution: the responsibility stays `execution_wired: false`.
    fn activate_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError>;
    fn activate_responsibility_followup(&mut self, id: &str,
        grant: &cognitive_memory::routines::ResponsibilityFollowupActivation, now_ms: i64)
        -> Result<ResponsibilityView, ContractError>;
    fn tick_responsibility_followups(&mut self, now_ms: i64) -> Result<(), ContractError>;
    fn pause_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError>;
    fn resume_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError>;
    fn complete_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError>;
    fn disable_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError>;
    fn edit_responsibility(
        &mut self,
        responsibility_id: &str,
        def: &RoutineDefinition,
        expected_version: Option<i64>,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError>;
    fn list_responsibility_versions(
        &self,
        responsibility_id: &str,
    ) -> Result<Vec<ResponsibilityVersionView>, ContractError>;
    fn delete_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<DeletionReceipt, ContractError>;

    fn list_threads(
        &self,
        scope: Option<&str>,
        include_archived: bool,
    ) -> Result<Vec<ConversationThreadView>, ContractError>;
    fn create_thread(
        &mut self,
        thread_id: &str,
        scope: &str,
        title: &str,
        model_id: &str,
        now_ms: i64,
    ) -> Result<ConversationThreadView, ContractError>;
    fn append_thread_message(
        &mut self,
        thread_id: &str,
        role: &str,
        content: &str,
        model_id: Option<&str>,
        now_ms: i64,
    ) -> Result<ConversationMessageView, ContractError>;
    fn get_thread_messages(
        &self,
        thread_id: &str,
    ) -> Result<Vec<ConversationMessageView>, ContractError>;
    /// Branches a thread from one of its messages (DOT-QA-010). Returns the new branch
    /// thread plus its recorded origin; the parent thread is never modified.
    fn branch_thread(
        &mut self,
        parent_thread_id: &str,
        message_id: &str,
        new_thread_id: &str,
        title: Option<&str>,
        now_ms: i64,
    ) -> Result<(ConversationThreadView, ThreadBranchView), ContractError>;
    fn get_thread_branch(
        &self,
        thread_id: &str,
    ) -> Result<Option<ThreadBranchView>, ContractError>;

    /// Submits a thread owner message as a durable cognitive goal/task (Phase 1
    /// slice A). Persists the message and creates the queued task in one
    /// transaction; replays the original outcome for a seen idempotency key.
    /// Never generates or fakes an assistant reply.
    /// Phase 1 slice B: `mode` is the request mode (`ask` / `research` /
    /// `work` / `automate` / `learn` / `auto`); unknown modes are rejected.
    fn submit_thread_message_task(
        &mut self,
        thread_id: &str,
        content: &str,
        idempotency_key: &str,
        mode: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::workspace_ui::ThreadMessageTaskOutcome, ContractError>;

    /// Owner memory inspection/correction/deletion for the browser Memory page
    /// (DOT-QA-006, `UI-10`). These delegate to the same store operations the
    /// CLI uses, so browser and CLI outcomes agree.
    fn lookup_world_fact(
        &self,
        scope: &str,
        subject: &str,
        relation: &str,
        now_ms: i64,
    ) -> Result<WorldAnswer, ContractError>;
    fn search_memory_scoped(
        &self,
        query: &str,
        allowed_scopes: &[&str],
        now_ms: i64,
        limit: usize,
    ) -> Result<Vec<RetrievedMemory>, ContractError>;
    fn record_owner_fact(
        &mut self,
        fact: &FactInput,
        replaces: Option<&str>,
        now_ms: i64,
    ) -> Result<String, ContractError>;
    fn forget_owner_fact(
        &mut self,
        record_id: &str,
        now_ms: i64,
    ) -> Result<Vec<String>, ContractError>;

    fn list_workspace_artifacts(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<WorkspaceArtifactView>, ContractError>;
    fn recent_dashboard_goals(&self) -> Result<Vec<cognitive_contracts::GoalSummary>, ContractError>;
    fn list_dashboard_workbooks(
        &self, scope: Option<&str>,
    ) -> Result<Vec<cognitive_memory::workbook::WorkbookListing>, ContractError>;
    fn read_downloadable_workbook(
        &self, artifact_id: &str, scope: &str, revision: i64, digest: &str,
    ) -> Result<Vec<u8>, ContractError>;
    fn save_workspace_artifact(
        &mut self,
        artifact_id: &str,
        scope: &str,
        title: &str,
        format: &str,
        content: &str,
        now_ms: i64,
    ) -> Result<WorkspaceArtifactView, ContractError>;
    fn verify_workspace_artifact(
        &mut self,
        artifact_id: &str,
        expected_sha256: &str,
        now_ms: i64,
    ) -> Result<WorkspaceArtifactView, ContractError>;

    fn list_workflow_versions(&self) -> Result<Vec<WorkflowVersionView>, ContractError>;
    fn get_workflow_definition(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> Result<WorkflowDefinition, ContractError>;
    fn save_workflow_version(
        &mut self,
        def: &WorkflowDefinition,
        now_ms: i64,
    ) -> Result<WorkflowVersionView, ContractError>;
    fn test_workflow_version(
        &mut self,
        workflow_id: &str,
        version: i64,
        fixture_ctx: &BTreeMap<String, String>,
        now_ms: i64,
    ) -> Result<WorkflowDryRunReport, ContractError>;
    fn activate_workflow_version(
        &mut self,
        workflow_id: &str,
        version: i64,
        now_ms: i64,
    ) -> Result<WorkflowVersionView, ContractError>;
    fn trigger_workflow_run(
        &mut self,
        workflow_id: &str,
        trigger_event_id: &str,
        state_json: &str,
        now_ms: i64,
    ) -> Result<(WorkflowRunView, bool), ContractError>;
    fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
    ) -> Result<Vec<WorkflowRunView>, ContractError>;

    fn list_projects(&self) -> Result<Vec<ProjectBoardView>, ContractError>;
    fn create_project(
        &mut self,
        project_id: &str,
        scope: &str,
        name: &str,
        now_ms: i64,
    ) -> Result<ProjectBoardView, ContractError>;
    fn add_project_item(
        &mut self,
        item_id: &str,
        project_id: &str,
        title: &str,
        lane: &str,
        goal_id: Option<&str>,
        now_ms: i64,
    ) -> Result<ProjectBoardView, ContractError>;
    fn move_project_item_lane(
        &mut self,
        item_id: &str,
        new_lane: &str,
        now_ms: i64,
    ) -> Result<(), ContractError>;
    fn get_project_board(&self, project_id: &str) -> Result<ProjectBoardView, ContractError>;

    fn ingest_research_source(
        &mut self,
        scope: &str,
        url: &str,
        published_at_ms: i64,
        excerpt: &str,
        now_ms: i64,
    ) -> Result<ResearchIngestResult, ContractError>;
    fn list_research_sources(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<ResearchSourceSummary>, ContractError>;
    fn build_cited_research_report(
        &self,
        scope: &str,
        topic: &str,
        claims: &[(String, Option<String>)],
    ) -> Result<CitedResearchReport, ContractError>;

    #[allow(clippy::too_many_arguments)]
    fn record_decision(
        &mut self,
        decision_id: &str,
        scope: &str,
        choice: &str,
        alternatives: &[String],
        evidence_refs: &[String],
        outcome_note: Option<&str>,
        revision_of_id: Option<&str>,
        now_ms: i64,
    ) -> Result<(), ContractError>;
    fn list_decisions(&self, scope: &str) -> Result<Vec<DecisionJournalEntry>, ContractError>;
    fn generate_period_review(
        &self,
        scope: &str,
        period: &str,
        timezone: &str,
        now_ms: i64,
    ) -> Result<PeriodReviewSummary, ContractError>;
    fn sync_external_connector(
        &mut self,
        connector_id: &str,
        req: &ConnectorSyncRequest,
        now_ms: i64,
    ) -> Result<serde_json::Value, ContractError>;

    // Phases E1-E2: Experience Reservoir, Dream Engine & Evolution Governor
    fn evolution_status(&self) -> Result<EvolutionStatusView, ContractError>;
    fn set_evolution_pause(
        &mut self,
        paused: bool,
        reason: Option<&str>,
        now_ms: i64,
    ) -> Result<EvolutionStatusView, ContractError>;
    fn record_experience_episode(
        &mut self,
        input: &ExperienceEpisodeInput,
        now_ms: i64,
    ) -> Result<(ExperienceEpisodeView, bool), ContractError>;
    fn list_experience_episodes(
        &self,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ExperienceEpisodeView>, ContractError>;
    fn delete_experience_episode(
        &mut self,
        episode_id: &str,
        now_ms: i64,
    ) -> Result<usize, ContractError>;
    fn run_micro_dream(
        &mut self,
        req: &MicroDreamRequest,
        now_ms: i64,
    ) -> Result<(DreamRunView, LearningProposalView, bool), ContractError>;
    fn cancel_dream_run(&mut self, run_id: &str, now_ms: i64) -> Result<DreamRunView, ContractError>;
    fn list_dream_runs(&self, scope: Option<&str>) -> Result<Vec<DreamRunView>, ContractError>;
    fn list_learning_proposals(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<LearningProposalView>, ContractError>;
    fn decide_learning_proposal(
        &mut self,
        proposal_id: &str,
        expected_version: i64,
        approve: bool,
        decided_by: &str,
        now_ms: i64,
    ) -> Result<ProposalDecisionResult, ContractError>;

    // Phase E3: Versioned Prompt/Skill Candidates, Independent Evals & Exact-Digest Promotion
    fn register_evolution_candidate(
        &mut self,
        input: &CandidateInput,
        now_ms: i64,
    ) -> Result<EvolutionCandidateView, ContractError>;
    fn evaluate_evolution_candidate(
        &mut self,
        candidate_id: &str,
        eval: &CandidateEvalInput,
        now_ms: i64,
    ) -> Result<EvolutionEvaluationView, ContractError>;
    fn promote_evolution_candidate(
        &mut self,
        candidate_id: &str,
        expected_digest_sha256: &str,
        eval_id: &str,
        approval_expires_at_ms: i64,
        decided_by: &str,
        now_ms: i64,
    ) -> Result<EvolutionPromotionView, ContractError>;
    fn rollback_evolution_promotion(
        &mut self,
        promotion_id: &str,
        now_ms: i64,
    ) -> Result<EvolutionPromotionView, ContractError>;
    fn list_evolution_candidates(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<EvolutionCandidateView>, ContractError>;
    fn list_evolution_promotions(&self) -> Result<Vec<EvolutionPromotionView>, ContractError>;
    fn run_autonomous_micro_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        budget_tokens: i64,
        now_ms: i64,
    ) -> Result<(DreamRunView, LearningProposalView, bool), ContractError>;
    fn get_active_evolution_candidate(
        &self,
        kind: &str,
        scope: &str,
        name: &str,
    ) -> Result<Option<(EvolutionCandidateView, String)>, ContractError>;
    fn diagnose_runtime_faults(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<FaultCluster>, ContractError>;
    fn run_consolidation_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        budget_tokens: i64,
        now_ms: i64,
    ) -> Result<(DreamRunView, LearningProposalView, bool), ContractError>;
    fn run_forgetting_compaction_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        max_age_ms: i64,
        now_ms: i64,
    ) -> Result<(DreamRunView, usize, usize), ContractError>;
    fn tick_scheduled_dreams(&mut self, now_ms: i64) -> Result<Vec<String>, ContractError>;
    fn metacognition_dashboard_summary(
        &self,
    ) -> Result<cognitive_memory::metacognition_store::MetacognitionDashboardSummary, ContractError>;
    fn record_metacognitive_outcome(
        &mut self,
        req: &cognitive_memory::metacognition_store::RecordMetacognitiveOutcomeRequest,
        now_ms: i64,
    ) -> Result<cognitive_memory::metacognition_store::MetacognitiveRecordView, ContractError>;
    fn world_model_dashboard_summary(
        &self,
    ) -> Result<cognitive_memory::world_model_wm3::WorldModelDashboardSummary, ContractError>;
    fn load_asda_registry_with_revision(
        &self,
    ) -> Result<(u64, cognitive_cognition::skill_acquisition::SkillAcquisitionRegistry), ContractError>;
    fn list_active_evolution_candidates(
        &self,
    ) -> Result<Vec<ActiveCandidateSummary>, ContractError>;
}

// --- Route builders ---

pub(crate) fn extended_dashboard_routes() -> Router<ApiServerState> {
    Router::new()
        .route("/dashboard/search", get(handle_dash_search))
        .route("/dashboard/memory", get(handle_dash_memory))
        .route("/dashboard/memory/record", post(handle_dash_memory_record))
        .route("/dashboard/memory/forget", post(handle_dash_memory_forget))
        .route("/dashboard/workspace", get(handle_dash_workspace))
        .route("/dashboard/assistant/new", get(handle_dash_assistant_new))
        .route("/dashboard/assistant/start", post(handle_dash_assistant_start))
        .route("/dashboard/tasks", get(handle_dash_tasks))
        .route("/dashboard/tasks/workbook", post(handle_dash_queue_workbook))
        .route("/dashboard/threads", post(handle_dash_create_thread))
        .route("/dashboard/threads/new", post(handle_dash_new_conversation))
        .route("/dashboard/threads/message", post(handle_dash_thread_message))
        .route("/dashboard/threads/send", post(handle_dash_thread_send))
        .route("/dashboard/threads/branch", post(handle_dash_branch_thread))
        .route("/dashboard/artifacts", post(handle_dash_save_artifact))
        .route("/dashboard/artifacts/verify", post(handle_dash_verify_artifact))
        .route("/dashboard/artifacts/download", get(handle_dash_download_workbook))
        .route("/dashboard/connectors", get(handle_dash_connectors))
        .route("/dashboard/compartments", post(handle_dash_create_compartment))
        .route("/dashboard/compartments/grant", post(handle_dash_grant_compartment))
        .route("/dashboard/connectors/install", post(handle_dash_install_connector))
        .route("/dashboard/connectors/action", post(handle_dash_connector_action))
        .route("/dashboard/connectors/sync", post(handle_dash_connector_sync))
        .route("/dashboard/workflows", get(handle_dash_workflows).post(handle_dash_save_workflow))
        .route("/dashboard/workflows/{id}/{ver}", get(handle_dash_workflow_graph))
        .route("/dashboard/workflows/action", post(handle_dash_workflow_action))
        .route("/dashboard/projects", get(handle_dash_projects).post(handle_dash_create_project))
        .route("/dashboard/projects/items", post(handle_dash_add_project_item))
        .route("/dashboard/projects/items/move", post(handle_dash_move_project_item))
        .route("/dashboard/intelligence", get(handle_dash_intelligence))
        .route("/dashboard/research", post(handle_dash_ingest_research))
        .route("/dashboard/decisions", post(handle_dash_record_decision))
        .route("/dashboard/models", get(handle_dash_models))
        .route("/dashboard/observatory", get(handle_dash_observatory))
        .route("/dashboard/evolution", get(handle_dash_evolution))
        .route("/dashboard/evolution/pause", post(handle_dash_evolution_pause))
        .route(
            "/dashboard/evolution/proposals/decide",
            post(handle_dash_evolution_proposal_decide),
        )
        .route(
            "/dashboard/evolution/dreams/consolidate",
            post(handle_dash_consolidation_dream),
        )
        .route(
            "/dashboard/evolution/dreams/compact",
            post(handle_dash_compaction_dream),
        )
}

pub(crate) fn extended_v1_routes() -> Router<ApiServerState> {
    Router::new()
        .route("/v1/search", get(handle_v1_search))
        .route("/v1/notifications", get(handle_v1_list_notifications))
        .route(
            "/v1/notifications/{id}/read",
            post(handle_v1_read_notification),
        )
        .route(
            "/v1/notifications/{id}/dismiss",
            post(handle_v1_dismiss_notification),
        )
        .route(
            "/v1/routines",
            get(handle_v1_list_routines).post(handle_v1_create_routine),
        )
        .route(
            "/v1/routines/{id}",
            get(handle_v1_get_routine)
                .put(handle_v1_edit_routine)
                .delete(handle_v1_delete_routine),
        )
        .route("/v1/routines/{id}/validate", post(handle_v1_validate_routine))
        .route("/v1/routines/{id}/test", post(handle_v1_test_routine))
        .route("/v1/routines/{id}/activate-task-briefing", post(handle_activate_task_briefing))
        .route("/v1/routines/{id}/activate", post(handle_v1_activate_routine))
        .route("/v1/routines/{id}/pause", post(handle_v1_pause_routine))
        .route("/v1/routines/{id}/resume", post(handle_v1_resume_routine))
        .route("/v1/routines/{id}/disable", post(handle_v1_disable_routine))
        .route(
            "/v1/routines/{id}/versions",
            get(handle_v1_list_routine_versions),
        )
        .route("/v1/routines/{id}/run-now", post(handle_v1_run_routine_now))
        .route("/v1/routines/{id}/runs", get(handle_v1_list_routine_runs))
        .route(
            "/v1/routines/{id}/runs/{run_id}/cancel",
            post(handle_v1_cancel_routine_run),
        )
        .route(
            "/v1/responsibilities",
            get(handle_v1_list_responsibilities).post(handle_v1_create_responsibility),
        )
        .route(
            "/v1/responsibilities/{id}",
            get(handle_v1_get_responsibility)
                .put(handle_v1_edit_responsibility)
                .delete(handle_v1_delete_responsibility),
        )
        .route(
            "/v1/responsibilities/{id}/validate",
            post(handle_v1_validate_responsibility),
        )
        .route(
            "/v1/responsibilities/{id}/activate",
            post(handle_v1_activate_responsibility),
        )
        .route(
            "/v1/responsibilities/{id}/activate-followup",
            post(handle_activate_responsibility_followup),
        )
        .route(
            "/v1/responsibilities/{id}/pause",
            post(handle_v1_pause_responsibility),
        )
        .route(
            "/v1/responsibilities/{id}/resume",
            post(handle_v1_resume_responsibility),
        )
        .route(
            "/v1/responsibilities/{id}/complete",
            post(handle_v1_complete_responsibility),
        )
        .route(
            "/v1/responsibilities/{id}/disable",
            post(handle_v1_disable_responsibility),
        )
        .route(
            "/v1/responsibilities/{id}/versions",
            get(handle_v1_list_responsibility_versions),
        )
        .route(
            "/v1/compartments",
            get(handle_v1_list_compartments).post(handle_v1_create_compartment),
        )
        .route("/v1/compartments/grant", post(handle_v1_grant_compartment))
        .route(
            "/v1/connectors",
            get(handle_v1_list_connectors).post(handle_v1_install_connector),
        )
        .route("/v1/connectors/{id}/enable", post(handle_v1_enable_connector))
        .route("/v1/connectors/{id}/disable", post(handle_v1_disable_connector))
        .route("/v1/connectors/{id}/revoke", post(handle_v1_revoke_connector))
        .route("/v1/connectors/{id}/sync", post(handle_v1_sync_connector))
        .route("/v1/threads", get(handle_v1_list_threads).post(handle_v1_create_thread))
        .route(
            "/v1/threads/{id}/messages",
            get(handle_v1_list_thread_messages).post(handle_v1_append_thread_message),
        )
        .route(
            "/v1/threads/{id}/branch",
            get(handle_v1_get_thread_branch).post(handle_v1_branch_thread),
        )
        .route("/v1/threads/{id}/send", post(handle_v1_thread_send))
        .route(
            "/v1/artifacts",
            get(handle_v1_list_artifacts).post(handle_v1_save_artifact),
        )
        .route(
            "/v1/artifacts/{id}/{ver}/verify",
            post(handle_v1_verify_artifact),
        )
        .route(
            "/v1/workflows",
            get(handle_v1_list_workflows).post(handle_v1_save_workflow),
        )
        .route(
            "/v1/workflows/{id}/{ver}/test",
            post(handle_v1_test_workflow),
        )
        .route(
            "/v1/workflows/{id}/{ver}/activate",
            post(handle_v1_activate_workflow),
        )
        .route("/v1/workflows/{id}/trigger", post(handle_v1_trigger_workflow))
        .route(
            "/v1/projects",
            get(handle_v1_list_projects).post(handle_v1_create_project),
        )
        .route("/v1/projects/{id}/items", post(handle_v1_add_project_item))
        .route(
            "/v1/projects/items/{item_id}/move",
            post(handle_v1_move_project_item),
        )
        .route(
            "/v1/research",
            get(handle_v1_research_report).post(handle_v1_ingest_research),
        )
        .route(
            "/v1/decisions",
            get(handle_v1_list_decisions).post(handle_v1_record_decision),
        )
        .route("/v1/review/period", get(handle_v1_period_review))
        .route("/v1/webhooks/{source}", post(handle_v1_webhook_ingress))
        .route("/v1/events/stream", get(handle_v1_events_stream))
        .route("/v1/evolution/status", get(handle_v1_evolution_status))
        .route("/v1/evolution/pause", post(handle_v1_evolution_pause))
        .route(
            "/v1/evolution/episodes",
            get(handle_v1_list_episodes).post(handle_v1_record_episode),
        )
        .route(
            "/v1/evolution/episodes/{id}/delete",
            post(handle_v1_delete_episode),
        )
        .route("/v1/evolution/dreams/run", post(handle_v1_run_micro_dream))
        .route(
            "/v1/evolution/dreams/autonomous",
            post(handle_v1_run_autonomous_dream),
        )
        .route(
            "/v1/evolution/dreams/consolidate",
            post(handle_v1_run_consolidation_dream),
        )
        .route(
            "/v1/evolution/dreams/compact",
            post(handle_v1_run_compaction_dream),
        )
        .route("/v1/evolution/dreams/tick", post(handle_v1_tick_dreams))
        .route("/v1/evolution/faults", get(handle_v1_diagnose_faults))
        .route(
            "/v1/evolution/metacognition",
            get(handle_v1_metacognition_summary),
        )
        .route(
            "/v1/evolution/metacognition/record",
            post(handle_v1_record_metacognitive_outcome),
        )
        .route(
            "/v1/evolution/world-model",
            get(handle_v1_world_model_summary),
        )
        .route(
            "/v1/evolution/active/{kind}/{scope}/{name}",
            get(handle_v1_active_candidate),
        )
        .route(
            "/v1/evolution/dreams/{id}/cancel",
            post(handle_v1_cancel_dream),
        )
        .route("/v1/evolution/proposals", get(handle_v1_list_proposals))
        .route(
            "/v1/evolution/proposals/decide",
            post(handle_v1_decide_proposal),
        )
        .route(
            "/v1/evolution/candidates",
            get(handle_v1_list_candidates).post(handle_v1_register_candidate),
        )
        .route(
            "/v1/evolution/candidates/{id}/evaluate",
            post(handle_v1_evaluate_candidate),
        )
        .route(
            "/v1/evolution/promotions",
            get(handle_v1_list_promotions).post(handle_v1_promote_candidate),
        )
        .route(
            "/v1/evolution/promotions/{id}/rollback",
            post(handle_v1_rollback_promotion),
        )
        .route("/v1/worker/capabilities", get(handle_v1_worker_capabilities))
}

// --- Wire & query types ---

#[derive(Debug, Default, Deserialize)]
struct SearchQuery {
    q: Option<String>,
    scope: Option<String>,
    scopes: Option<String>,
    limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
struct NotificationListQuery {
    limit: Option<usize>,
}

/// List filter for routines / responsibilities: optional exact state
/// (`draft`, `tested`, `scheduled`, `paused`, `active`, `completed`,
/// `disabled`, `deleted`).
#[derive(Debug, Default, Deserialize)]
struct RoutineListQuery {
    state: Option<String>,
    limit: Option<usize>,
}

/// Supply the version read from the record to reject a stale definition edit.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DefinitionEditQuery {
    expected_version: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
struct WorkspaceQuery {
    thread_id: Option<String>,
    scope: Option<String>,
    view: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ScopeQuery {
    scope: Option<String>,
    topic: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct PeriodReviewQuery {
    scope: Option<String>,
    topic: Option<String>,
    period: Option<String>,
    timezone: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DashThreadForm {
    thread_id: String,
    scope: String,
    title: String,
    model_id: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashThreadMsgForm {
    thread_id: String,
    role: String,
    content: String,
    now_ms: Option<i64>,
}

/// Send form for the browser "Send & Generate Reply" action (DOT-QA-005).
/// Unlike `DashThreadMsgForm` (manual appends), this has no `role`: the owner
/// message is always role `owner` and the reply is always model-generated.
#[derive(Debug, Deserialize)]
struct DashThreadSendForm {
    thread_id: String,
    content: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashBranchThreadForm {
    thread_id: String,
    message_id: String,
    new_thread_id: Option<String>,
    title: Option<String>,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashArtifactForm {
    artifact_id: String,
    scope: String,
    title: String,
    format: String,
    content: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashArtifactVerifyForm {
    artifact_id: String,
    expected_sha256: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashCompartmentForm {
    compartment_id: String,
    name: String,
    kind: String,
    scope: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashGrantForm {
    from_id: String,
    to_id: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashInstallConnectorForm {
    connector_id: String,
    kind: String,
    display_name: String,
    scopes: Option<String>,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashConnectorActionForm {
    connector_id: String,
    action: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashWorkflowSaveForm {
    definition_json: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashWorkflowActionForm {
    workflow_id: String,
    version: i64,
    action: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashProjectForm {
    project_id: String,
    scope: String,
    name: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashProjectItemForm {
    project_id: String,
    item_id: String,
    title: String,
    lane: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashMoveProjectItemForm {
    item_id: String,
    new_lane: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashResearchForm {
    scope: String,
    url: String,
    excerpt: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashDecisionForm {
    decision_id: String,
    scope: String,
    choice: String,
    alternatives: Option<String>,
    evidence_refs: Option<String>,
    now_ms: Option<i64>,
}

// --- JSON payloads ---

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateCompartmentWire {
    pub compartment_id: String,
    pub name: String,
    pub kind: CompartmentKind,
    pub scope: String,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GrantCompartmentWire {
    pub from_id: String,
    pub to_id: String,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct InstallConnectorWire {
    pub connector_id: String,
    pub kind: String,
    pub display_name: String,
    pub scopes: Vec<String>,
    pub token_ref: Option<String>,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ClockBodyWire {
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateThreadWire {
    pub thread_id: String,
    pub scope: String,
    pub title: String,
    pub model_id: String,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AppendMessageWire {
    pub role: String,
    pub content: String,
    pub model_id: Option<String>,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BranchThreadWire {
    pub message_id: String,
    pub thread_id: Option<String>,
    pub title: Option<String>,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BranchThreadResponse {
    pub thread: ConversationThreadView,
    pub branch: ThreadBranchView,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveArtifactWire {
    pub artifact_id: String,
    pub scope: String,
    pub title: String,
    pub format: String,
    pub content: String,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct VerifyArtifactWire {
    pub expected_sha256: String,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveWorkflowWire {
    pub definition: WorkflowDefinition,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct TestWorkflowWire {
    #[serde(default)]
    pub fixture_ctx: BTreeMap<String, String>,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TriggerWorkflowWire {
    pub trigger_event_id: String,
    pub state_json: String,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateProjectWire {
    pub project_id: String,
    pub scope: String,
    pub name: String,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AddProjectItemWire {
    pub item_id: String,
    pub title: String,
    pub lane: String,
    pub goal_id: Option<String>,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MoveProjectItemWire {
    pub new_lane: String,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct IngestResearchWire {
    pub scope: String,
    pub url: String,
    pub published_at_ms: i64,
    pub excerpt: String,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RecordDecisionWire {
    pub decision_id: String,
    pub scope: String,
    pub choice: String,
    #[serde(default)]
    pub alternatives: Vec<String>,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    pub outcome_note: Option<String>,
    pub revision_of_id: Option<String>,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectorSyncRequest {
    pub base_url: String,
    pub path_or_repo: String,
    pub allowed_host: String,
    pub scope: String,
    pub owner_tz: Option<String>,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashConnectorSyncForm {
    connector_id: String,
    base_url: String,
    allowed_host: String,
    path_or_repo: Option<String>,
    scope: String,
    owner_tz: Option<String>,
    now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WebhookIngressWire {
    pub event_id: String,
    pub workflow_id: Option<String>,
    pub state_json: Option<String>,
    pub capture_inbox_text: Option<String>,
    pub scope: Option<String>,
    pub now_ms: Option<i64>,
}

// --- Dashboard HTML handlers ---

fn parse_csv_list(raw: Option<&str>, default_if_empty: &[&str]) -> Vec<String> {
    let parsed: Vec<String> = raw
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    if parsed.is_empty() {
        default_if_empty.iter().map(|s| (*s).to_string()).collect()
    } else {
        parsed
    }
}

async fn handle_dash_search(
    State(state): State<ApiServerState>,
    Query(q): Query<SearchQuery>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let query_str = q.q.as_deref().unwrap_or("");
    let scopes = parse_csv_list(
        q.scopes.as_deref().or(q.scope.as_deref()), &["personal", "inbox.personal"],
    );
    let scope_str = scopes.join(",");
    let scope_refs: Vec<&str> = scopes.iter().map(String::as_str).collect();
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let hits = if query_str.trim().is_empty() {
        Vec::new()
    } else {
        ctl.universal_search(&scope_refs, query_str, q.limit.unwrap_or(50))
            .map_err(map_error_response)?
    };
    Ok(Html(render_search_html(query_str, &scope_str, &hits, None)))
}

#[derive(Deserialize, Default)]
struct DashboardTasksQuery {
    goal: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueueWorkbookForm {
    request_token: String,
    table: String,
}

fn browser_request_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    cognitive_contracts::sha256_hex(format!("{}:{}:{sequence}", std::process::id(), clock_or_system_ms(None)).as_bytes())[..32].into()
}

async fn handle_dash_tasks(
    State(state): State<ApiServerState>,
    Query(q): Query<DashboardTasksQuery>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let goals = ctl.recent_dashboard_goals().map_err(map_error_response)?;
    let selected = if let Some(id) = q.goal {
        let goal = ctl.query_goal(&id).map_err(map_error_response)?;
        if !matches!(goal.scope.as_str(), "personal" | "notes.local") {
            return Err(map_error_response(ContractError::NotFound("task in the dashboard scopes".into())));
        }
        Some(goal)
    } else {
        None
    };
    Ok(Html(render_tasks_html(&goals, selected.as_ref(), &browser_request_token(), None)))
}

async fn handle_dash_queue_workbook(
    State(state): State<ApiServerState>,
    Form(form): Form<QueueWorkbookForm>,
) -> Result<Response, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    // Native form submission sends CRLF for multiline text; normalize the
    // record before binding its idempotency token to the exact goal bytes.
    let normalized = form.table.replace("\r\n", "\n").replace('\r', "\n");
    let table = normalized.trim();
    if table.is_empty() || table.len() > 32_768 || form.request_token.len() != 32
        || !form.request_token.bytes().all(|b| b.is_ascii_hexdigit())
    {
        let goals = ctl.recent_dashboard_goals().map_err(map_error_response)?;
        let page = render_tasks_html(&goals, None, &browser_request_token(),
            Some("Enter a CSV or Markdown table up to 32 KB, then submit again."));
        return Ok((StatusCode::UNPROCESSABLE_ENTITY, Html(page)).into_response());
    }
    let goal = ctl.submit_goal_request(&cognitive_contracts::SubmitGoalRequest {
        request_id: format!("rune-workbook-{}", form.request_token),
        owner: "owner".into(),
        scope: "notes.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: "browser:rune-table".into(),
        input_bytes: format!("asda:table_to_xlsx\n{table}\n").into_bytes(),
        priority: 50,
    }, clock_or_system_ms(None)).map_err(map_error_response)?;
    Ok(axum::response::Redirect::to(&format!("/dashboard/tasks?goal={}", goal.goal_id)).into_response())
}

fn render_workspace_for(
    ctl: &dyn ExtendedWorkspaceHost,
    scope: Option<&str>,
    selected_thread: Option<&str>,
    announcement: Option<&str>,
    chat_label: Option<String>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let threads = ctl.list_threads(scope, false).map_err(map_error_response)?;
    if selected_thread.is_some_and(|id| !threads.iter().any(|t| t.thread_id == id)) {
        return Err(map_error_response(ContractError::NotFound("conversation in scope".into())));
    }
    let chosen_id = selected_thread.or_else(|| threads.first().map(|t| t.thread_id.as_str()));
    let messages = match chosen_id {
        Some(tid) => ctl.get_thread_messages(tid).map_err(map_error_response)?,
        None => Vec::new(),
    };
    Ok(Html(render_workspace_html_with_start(
        &threads,
        chosen_id,
        &messages,
        &[],
        announcement,
        chat_label.as_deref(),
        &browser_request_token(),
    )))
}

fn chat_label_for(state: &ApiServerState) -> Option<String> {
    state
        .chat_inference_config()
        .map(|cfg| format!("llama_http:{}", cfg.model_id))
}

async fn handle_dash_workspace(
    State(state): State<ApiServerState>,
    Query(q): Query<WorkspaceQuery>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    if q.view.as_deref() == Some("artifacts") {
        return render_artifacts_for(ctl.as_ref(), q.scope.as_deref(), None);
    }
    render_workspace_for(
        ctl.as_ref(),
        q.scope.as_deref(),
        q.thread_id.as_deref(),
        None,
        chat_label_for(&state),
    )
}

async fn handle_dash_assistant_new(
    State(state): State<ApiServerState>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let threads = ctl.list_threads(None, false).map_err(map_error_response)?;
    Ok(Html(render_workspace_html_with_start(&threads, None, &[], &[], None,
        chat_label_for(&state).as_deref(), &browser_request_token())))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantStartForm {
    content: String,
    request_token: String,
}

async fn handle_dash_assistant_start(
    State(state): State<ApiServerState>,
    Form(form): Form<AssistantStartForm>,
) -> Result<Response, (StatusCode, Json<ApiErrorEnvelope>)> {
    let content = form.content.trim();
    if content.is_empty() || content.len() > 12_000 || form.request_token.len() != 32
        || !form.request_token.bytes().all(|b| b.is_ascii_hexdigit())
    {
        let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
        let threads = ctl.list_threads(None, false).map_err(map_error_response)?;
        return Ok((StatusCode::UNPROCESSABLE_ENTITY, Html(render_workspace_html_with_start(
            &threads, None, &[], &[], Some("Enter a message of up to 12 KB."),
            chat_label_for(&state).as_deref(), &browser_request_token(),
        ))).into_response());
    }
    let id = format!("assistant-{}", form.request_token);
    {
        let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
        let threads = ctl.list_threads(Some("personal"), true).map_err(map_error_response)?;
        if threads.iter().any(|thread| thread.thread_id == id) {
            return Ok(axum::response::Redirect::to(&format!("/dashboard/workspace?thread_id={id}")).into_response());
        }
        let title: String = content.lines().next().unwrap_or_default().chars().take(72).collect();
        let model = state.chat_inference_config().map(|cfg| cfg.model_id);
        ctl.create_thread(&id, "personal", &title, model.as_deref().unwrap_or("unconfigured"), clock_or_system_ms(None))
            .map_err(map_error_response)?;
    }
    // Reuse the same existing owner-message and real local-inference path.
    handle_dash_thread_send(State(state), Form(DashThreadSendForm {
        thread_id: id, content: content.to_owned(), now_ms: None,
    })).await.map(IntoResponse::into_response)
}

#[derive(Deserialize)]
struct NewConversationForm {
    title: String,
}

async fn handle_dash_new_conversation(
    State(state): State<ApiServerState>,
    Form(form): Form<NewConversationForm>,
) -> Result<Response, (StatusCode, Json<ApiErrorEnvelope>)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let title = form.title.trim();
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    if title.is_empty() || title.chars().count() > 120 {
        let page = render_workspace_for(ctl.as_ref(), None, None,
            Some("Enter a conversation title between 1 and 120 characters."), chat_label_for(&state))?;
        return Ok((StatusCode::UNPROCESSABLE_ENTITY, page).into_response());
    }
    let now_ms = clock_or_system_ms(None);
    let thread_id = format!("conversation-{now_ms}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
    let model = state.chat_inference_config().map(|cfg| cfg.model_id);
    ctl.create_thread(&thread_id, "personal", title, model.as_deref().unwrap_or("unconfigured"), now_ms)
        .map_err(map_error_response)?;
    Ok(axum::response::Redirect::to(&format!("/dashboard/workspace?thread_id={thread_id}")).into_response())
}

async fn handle_dash_create_thread(
    State(state): State<ApiServerState>,
    Form(form): Form<DashThreadForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let created = ctl
        .create_thread(&form.thread_id, &form.scope, &form.title, &form.model_id, now_ms)
        .map_err(map_error_response)?;
    let msg = format!("Created thread {}", created.thread_id);
    render_workspace_for(
        ctl.as_ref(),
        None,
        Some(&created.thread_id),
        Some(&msg),
        chat_label_for(&state),
    )
}

async fn handle_dash_thread_message(
    State(state): State<ApiServerState>,
    Form(form): Form<DashThreadMsgForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let appended = ctl
        .append_thread_message(&form.thread_id, &form.role, &form.content, None, now_ms)
        .map_err(map_error_response)?;
    let msg = format!("Added message {} to {}", appended.message_id, form.thread_id);
    render_workspace_for(
        ctl.as_ref(),
        None,
        Some(&form.thread_id),
        Some(&msg),
        chat_label_for(&state),
    )
}

/// DOT-QA-005: browser Send. Appends the owner message, then routes to the
/// explicitly configured isolated loopback inference backend for a model reply
/// (stored with the backend id as provenance). When no backend is configured,
/// or generation fails, the owner message stays saved and the page says so
/// honestly — no reply is ever fabricated. The controller lock is released
/// while inference runs so a slow model cannot block other dashboard requests.
async fn handle_dash_thread_send(
    State(state): State<ApiServerState>,
    Form(form): Form<DashThreadSendForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let content = form.content.trim().to_string();
    let cfg = state.chat_inference_config();
    let history: Vec<(String, String)> = {
        let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
        ctl.append_thread_message(&form.thread_id, "owner", &content, None, now_ms)
            .map_err(map_error_response)?;
        if cfg.is_some() && ctl.health_snapshot(clock_or_system_ms(None))
            .map_err(map_error_response)?.global_pause_active
        {
            return render_workspace_for(
                ctl.as_ref(),
                None,
                Some(&form.thread_id),
                Some("Message saved. Model replies are paused."),
                None,
            );
        }
        let messages = ctl
            .get_thread_messages(&form.thread_id)
            .map_err(map_error_response)?;
        let mut history = vec![(
            "system".to_string(),
            "You are the local CognitiveOS assistant. Answer briefly and only from the conversation; do not invent facts.".to_string(),
        )];
        for m in messages.iter().rev().take(8).rev() {
            history.push((m.role.clone(), m.content.clone()));
        }
        history
    };
    let Some(cfg) = cfg else {
        let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
        return render_workspace_for(
            ctl.as_ref(),
            None,
            Some(&form.thread_id),
            Some(
                "Message saved. Model reply unavailable: no isolated inference endpoint is \
                 configured for this controller — no reply was fabricated.",
            ),
            None,
        );
    };
    let generated = tokio::task::spawn_blocking(move || {
        let backend = cognitive_inference::LocalHttpLlamaBackend::new_loopback(
            cfg.endpoint,
            cfg.model_id,
            256,
            std::time::Duration::from_secs(120),
        )?;
        let (text, _usage) = backend.complete_chat(&history)?;
        Ok::<(String, String), ContractError>((text, backend.backend_id().to_string()))
    })
    .await;
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let msg: String = match generated {
        Ok(Ok(_)) if ctl.health_snapshot(clock_or_system_ms(None))
            .map_err(map_error_response)?.global_pause_active =>
        {
            "Message saved. Model replies are paused.".into()
        }
        Ok(Ok((reply, backend_id))) => {
            match ctl.append_thread_message(
                &form.thread_id,
                "assistant",
                &reply,
                Some(&backend_id),
                clock_or_system_ms(None).max(now_ms),
            ) {
                Ok(_) => "Reply saved.".into(),
                Err(_) => "Your message was saved, but the model reply could not be stored.".into(),
            }
        }
        Ok(Err(_)) | Err(_) => "The local model did not return a reply. Your message was saved. Check Model Lab before trying again.".into(),
    };
    render_workspace_for(
        ctl.as_ref(),
        None,
        Some(&form.thread_id),
        Some(&msg),
        chat_label_for(&state),
    )
}

async fn handle_dash_branch_thread(
    State(state): State<ApiServerState>,
    Form(form): Form<DashBranchThreadForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let new_thread_id = form
        .new_thread_id
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| format!("branch-{}-{}", form.thread_id, form.message_id));
    let (branch, origin) = ctl
        .branch_thread(
            &form.thread_id,
            &form.message_id,
            &new_thread_id,
            form.title.as_deref(),
            clock_or_system_ms(form.now_ms),
        )
        .map_err(map_error_response)?;
    let msg = format!(
        "Branched thread {} from message {} of {}",
        branch.thread_id, origin.branched_from_message_id, origin.parent_thread_id
    );
    render_workspace_for(
        ctl.as_ref(),
        None,
        Some(&branch.thread_id),
        Some(&msg),
        chat_label_for(&state),
    )
}

fn render_artifacts_for(
    ctl: &dyn ExtendedWorkspaceHost,
    scope: Option<&str>,
    notice: Option<&str>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let items = ctl.list_workspace_artifacts(scope).map_err(map_error_response)?;
    let metadata = ctl.list_dashboard_workbooks(scope).map_err(map_error_response)?;
    Ok(Html(render_artifacts_html(&items, &metadata, notice)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkbookDownloadQuery {
    id: String,
    scope: String,
    revision: i64,
    digest: String,
}

async fn handle_dash_download_workbook(
    State(state): State<ApiServerState>,
    Query(q): Query<WorkbookDownloadQuery>,
) -> Result<Response, (StatusCode, Json<ApiErrorEnvelope>)> {
    if q.id.len() > 256 || q.scope.len() > 128 || q.scope.is_empty()
        || q.revision < 1 || q.digest.len() != 64 || !q.digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(map_error_response(ContractError::NotFound("verified workbook".into())));
    }
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let bytes = ctl.read_downloadable_workbook(&q.id, &q.scope, q.revision, &q.digest)
        .map_err(map_error_response)?;
    Ok((
        [
            (header::CONTENT_TYPE, cognitive_memory::workbook::WORKBOOK_MIME),
            (header::CONTENT_DISPOSITION, "attachment; filename=cognitiveos-workbook.xlsx"),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    ).into_response())
}

async fn handle_dash_save_artifact(
    State(state): State<ApiServerState>,
    Form(form): Form<DashArtifactForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let art = ctl
        .save_workspace_artifact(
            &form.artifact_id,
            &form.scope,
            &form.title,
            &form.format,
            &form.content,
            now_ms,
        )
        .map_err(map_error_response)?;
    let msg = format!("Saved artifact {} v{} ({})", art.artifact_id, art.version, art.status);
    render_artifacts_for(ctl.as_ref(), None, Some(&msg))
}

async fn handle_dash_verify_artifact(
    State(state): State<ApiServerState>,
    Form(form): Form<DashArtifactVerifyForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let art = ctl
        .verify_workspace_artifact(&form.artifact_id, &form.expected_sha256, now_ms)
        .map_err(map_error_response)?;
    let msg = format!("Verified artifact {} v{}", art.artifact_id, art.version);
    render_artifacts_for(ctl.as_ref(), None, Some(&msg))
}

/// DOT-QA-006: browser memory inspection, correction and deletion. All three
/// actions use the same store operations as the CLI, so outcomes agree.
#[derive(Debug, Default, Deserialize)]
struct MemoryQuery {
    scope: Option<String>,
    subject: Option<String>,
    relation: Option<String>,
    q: Option<String>,
    search_scope: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DashMemoryRecordForm {
    scope: String,
    subject: String,
    relation: String,
    statement: String,
    source_ref: String,
    replaces: Option<String>,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashMemoryForgetForm {
    record_id: String,
    now_ms: Option<i64>,
}

fn render_memory_for(
    ctl: &dyn ExtendedWorkspaceHost,
    scope: &str,
    subject: &str,
    relation: &str,
    search_query: &str,
    search_scope: &str,
    announcement: Option<&str>,
    now_ms: i64,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let answer = if !subject.trim().is_empty() && !relation.trim().is_empty() {
        Some(
            ctl.lookup_world_fact(scope, subject, relation, now_ms)
                .map_err(map_error_response)?,
        )
    } else {
        None
    };
    let scopes = parse_csv_list(Some(search_scope), &["personal", "inbox.personal"]);
    let scope_refs: Vec<&str> = scopes.iter().map(String::as_str).collect();
    let results = if search_query.trim().is_empty() {
        Vec::new()
    } else {
        ctl.search_memory_scoped(search_query, &scope_refs, now_ms, 50)
            .map_err(map_error_response)?
    };
    Ok(Html(render_memory_html(
        scope,
        subject,
        relation,
        answer.as_ref(),
        search_query,
        search_scope,
        &results,
        announcement,
    )))
}

async fn handle_dash_memory(
    State(state): State<ApiServerState>,
    Query(q): Query<MemoryQuery>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    render_memory_for(
        ctl.as_ref(),
        q.scope.as_deref().unwrap_or("personal"),
        q.subject.as_deref().unwrap_or(""),
        q.relation.as_deref().unwrap_or(""),
        q.q.as_deref().unwrap_or(""),
        q.search_scope.as_deref().unwrap_or("personal,inbox.personal"),
        None,
        now_ms,
    )
}

async fn handle_dash_memory_record(
    State(state): State<ApiServerState>,
    Form(form): Form<DashMemoryRecordForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let fact = FactInput {
        subject: form.subject.clone(),
        relation: form.relation.clone(),
        statement: form.statement.clone(),
        source_ref: form.source_ref.clone(),
        scope: form.scope.clone(),
        expires_at_ms: None,
    };
    let replaces = form.replaces.clone().filter(|r| !r.trim().is_empty());
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let (msg, scope, subject, relation) = match ctl
        .record_owner_fact(&fact, replaces.as_deref(), now_ms)
    {
        Ok(record_id) => (
            match &replaces {
                Some(old) => format!(
                    "Correction recorded as {record_id}; it supersedes source {old}. Look the fact up again to confirm the sources now agree."
                ),
                None => format!("Recorded fact {record_id}."),
            },
            form.scope.clone(),
            form.subject.clone(),
            form.relation.clone(),
        ),
        Err(err) => (
            format!("Could not record fact: {err}"),
            form.scope.clone(),
            form.subject.clone(),
            form.relation.clone(),
        ),
    };
    render_memory_for(
        ctl.as_ref(),
        &scope,
        &subject,
        &relation,
        "",
        "personal,inbox.personal",
        Some(&msg),
        now_ms,
    )
}

async fn handle_dash_memory_forget(
    State(state): State<ApiServerState>,
    Form(form): Form<DashMemoryForgetForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let msg = match ctl.forget_owner_fact(&form.record_id, now_ms) {
        Ok(purged) => format!(
            "Forgot record {} ({} record(s) purged, including derivatives). A tombstone was recorded so restored backups purge it before retrieval.",
            form.record_id,
            purged.len()
        ),
        Err(err) => format!("Could not forget record {}: {err}", form.record_id),
    };
    render_memory_for(
        ctl.as_ref(),
        "personal",
        "",
        "",
        "",
        "personal,inbox.personal",
        Some(&msg),
        now_ms,
    )
}

fn render_connectors_for(
    ctl: &dyn ExtendedWorkspaceHost,
    announcement: Option<&str>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let compartments = ctl.list_compartments().map_err(map_error_response)?;
    let connectors = ctl.list_connectors().map_err(map_error_response)?;
    let notifications = ctl.list_notifications(25).map_err(map_error_response)?;
    Ok(Html(render_connectors_html(
        &compartments,
        &connectors,
        &notifications,
        announcement,
    )))
}

async fn handle_dash_connectors(
    State(state): State<ApiServerState>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    render_connectors_for(ctl.as_ref(), None)
}

async fn handle_dash_create_compartment(
    State(state): State<ApiServerState>,
    Form(form): Form<DashCompartmentForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let kind = CompartmentKind::parse(&form.kind).map_err(map_error_response)?;
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let comp = ctl
        .create_compartment(&form.compartment_id, &form.name, kind, &form.scope, now_ms)
        .map_err(map_error_response)?;
    render_connectors_for(ctl.as_ref(), Some(&format!("Created compartment {}", comp.compartment_id)))
}

async fn handle_dash_grant_compartment(
    State(state): State<ApiServerState>,
    Form(form): Form<DashGrantForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.grant_compartment_read(&form.from_id, &form.to_id, now_ms)
        .map_err(map_error_response)?;
    render_connectors_for(
        ctl.as_ref(),
        Some(&format!("Granted {} read visibility to {}", form.from_id, form.to_id)),
    )
}

async fn handle_dash_install_connector(
    State(state): State<ApiServerState>,
    Form(form): Form<DashInstallConnectorForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let scopes = parse_csv_list(form.scopes.as_deref(), &["research"]);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let conn = ctl
        .install_connector(
            &form.connector_id,
            &form.kind,
            &form.display_name,
            &scopes,
            None,
            now_ms,
        )
        .map_err(map_error_response)?;
    render_connectors_for(
        ctl.as_ref(),
        Some(&format!("Installed connector {} (disabled)", conn.connector_id)),
    )
}

async fn handle_dash_connector_action(
    State(state): State<ApiServerState>,
    Form(form): Form<DashConnectorActionForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let conn = match form.action.as_str() {
        "enable" => ctl
            .set_connector_enabled(&form.connector_id, true, now_ms)
            .map_err(map_error_response)?,
        "disable" => ctl
            .set_connector_enabled(&form.connector_id, false, now_ms)
            .map_err(map_error_response)?,
        "revoke" => ctl
            .revoke_connector(&form.connector_id, now_ms)
            .map_err(map_error_response)?,
        other => {
            return Err(map_error_response(ContractError::InvalidState(format!(
                "unknown connector action '{other}'"
            ))));
        }
    };
    render_connectors_for(
        ctl.as_ref(),
        Some(&format!(
            "Connector {} updated (enabled={}, revoked={})",
            conn.connector_id, conn.enabled, conn.revoked
        )),
    )
}

async fn handle_dash_connector_sync(
    State(state): State<ApiServerState>,
    Form(form): Form<DashConnectorSyncForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let req = ConnectorSyncRequest {
        base_url: form.base_url,
        path_or_repo: form.path_or_repo.unwrap_or_default(),
        allowed_host: form.allowed_host,
        scope: form.scope,
        owner_tz: form.owner_tz,
        now_ms: form.now_ms,
    };
    let cid = form.connector_id.clone();
    let controller = std::sync::Arc::clone(&state.controller);
    tokio::task::spawn_blocking(move || {
        let mut ctl = lock_controller(&controller).map_err(map_error_response)?;
        let _summary = ctl
            .sync_external_connector(&cid, &req, now_ms)
            .map_err(map_error_response)?;
        render_connectors_for(
            ctl.as_ref(),
            Some(&format!("Read-only sync completed for connector {cid}")),
        )
    })
    .await
    .map_err(|e| map_error_response(ContractError::Storage(format!("sync task join: {e}"))))?
}

fn render_workflows_for(
    ctl: &dyn ExtendedWorkspaceHost,
    graph_html: Option<&str>,
    announcement: Option<&str>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let versions = ctl.list_workflow_versions().map_err(map_error_response)?;
    let runs = ctl.list_workflow_runs(None).map_err(map_error_response)?;
    Ok(Html(render_workflows_html(
        &versions,
        &runs,
        graph_html,
        announcement,
    )))
}

async fn handle_dash_workflows(
    State(state): State<ApiServerState>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    render_workflows_for(ctl.as_ref(), None, None)
}

async fn handle_dash_workflow_graph(
    State(state): State<ApiServerState>,
    AxumPath((workflow_id, ver)): AxumPath<(String, i64)>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let def = ctl
        .get_workflow_definition(&workflow_id, ver)
        .map_err(map_error_response)?;
    let graph = render_workflow_graph_html(&def).map_err(map_error_response)?;
    render_workflows_for(ctl.as_ref(), Some(&graph), None)
}

async fn handle_dash_save_workflow(
    State(state): State<ApiServerState>,
    Form(form): Form<DashWorkflowSaveForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let def: WorkflowDefinition = serde_json::from_str(&form.definition_json)
        .map_err(|e| map_error_response(ContractError::Serialization(e.to_string())))?;
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let view = ctl
        .save_workflow_version(&def, now_ms)
        .map_err(map_error_response)?;
    let graph = render_workflow_graph_html(&def).map_err(map_error_response)?;
    render_workflows_for(
        ctl.as_ref(),
        Some(&graph),
        Some(&format!("Saved workflow {} v{} ({})", view.workflow_id, view.version, view.status)),
    )
}

async fn handle_dash_workflow_action(
    State(state): State<ApiServerState>,
    Form(form): Form<DashWorkflowActionForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let msg = match form.action.as_str() {
        "test" => {
            let report = ctl
                .test_workflow_version(&form.workflow_id, form.version, &BTreeMap::new(), now_ms)
                .map_err(map_error_response)?;
            format!(
                "Tested {} v{} ({} steps)",
                form.workflow_id,
                form.version,
                report.executed_steps.len()
            )
        }
        "activate" => {
            let v = ctl
                .activate_workflow_version(&form.workflow_id, form.version, now_ms)
                .map_err(map_error_response)?;
            format!("Activated {} v{}", v.workflow_id, v.version)
        }
        other => {
            return Err(map_error_response(ContractError::InvalidState(format!(
                "unknown workflow action '{other}'"
            ))));
        }
    };
    render_workflows_for(ctl.as_ref(), None, Some(&msg))
}

fn render_projects_for(
    ctl: &dyn ExtendedWorkspaceHost,
    announcement: Option<&str>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let boards = ctl.list_projects().map_err(map_error_response)?;
    Ok(Html(render_projects_html(&boards, announcement)))
}

async fn handle_dash_projects(
    State(state): State<ApiServerState>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    render_projects_for(ctl.as_ref(), None)
}

async fn handle_dash_create_project(
    State(state): State<ApiServerState>,
    Form(form): Form<DashProjectForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let board = ctl
        .create_project(&form.project_id, &form.scope, &form.name, now_ms)
        .map_err(map_error_response)?;
    render_projects_for(ctl.as_ref(), Some(&format!("Created project {}", board.project_id)))
}

async fn handle_dash_add_project_item(
    State(state): State<ApiServerState>,
    Form(form): Form<DashProjectItemForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.add_project_item(
        &form.item_id,
        &form.project_id,
        &form.title,
        &form.lane,
        None,
        now_ms,
    )
    .map_err(map_error_response)?;
    render_projects_for(
        ctl.as_ref(),
        Some(&format!("Added item {} to {}", form.item_id, form.project_id)),
    )
}

async fn handle_dash_move_project_item(
    State(state): State<ApiServerState>,
    Form(form): Form<DashMoveProjectItemForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.move_project_item_lane(&form.item_id, &form.new_lane, now_ms)
        .map_err(map_error_response)?;
    render_projects_for(
        ctl.as_ref(),
        Some(&format!("Moved item {} to {}", form.item_id, form.new_lane)),
    )
}

fn render_intelligence_for(
    ctl: &dyn ExtendedWorkspaceHost,
    scope: &str,
    topic: &str,
    period: &str,
    timezone: &str,
    announcement: Option<&str>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let sources = ctl
        .list_research_sources(Some(scope))
        .map_err(map_error_response)?;
    let claims: Vec<(String, Option<String>)> = sources
        .iter()
        .map(|s| (s.excerpt.clone(), Some(s.source_id.clone())))
        .collect();
    let report = ctl
        .build_cited_research_report(scope, topic, &claims)
        .map_err(map_error_response)?;
    let decisions = ctl.list_decisions(scope).map_err(map_error_response)?;
    let review = ctl.generate_period_review(scope, period, timezone, clock_or_system_ms(None))
        .map_err(map_error_response)?;
    Ok(Html(render_intelligence_html(
        scope,
        &report,
        &sources,
        &decisions,
        &review,
        announcement,
    )))
}

async fn handle_dash_intelligence(
    State(state): State<ApiServerState>,
    Query(q): Query<PeriodReviewQuery>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let scope = q.scope.as_deref().unwrap_or("personal");
    let topic = q.topic.as_deref().unwrap_or("Workspace Synthesis");
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    render_intelligence_for(
        ctl.as_ref(),
        scope,
        topic,
        q.period.as_deref().unwrap_or("weekly"),
        q.timezone.as_deref().unwrap_or("Etc/UTC"),
        None,
    )
}

async fn handle_dash_ingest_research(
    State(state): State<ApiServerState>,
    Form(form): Form<DashResearchForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let res = ctl
        .ingest_research_source(&form.scope, &form.url, now_ms, &form.excerpt, now_ms)
        .map_err(map_error_response)?;
    render_intelligence_for(
        ctl.as_ref(),
        &form.scope,
        "Workspace Synthesis",
        "weekly",
        "Etc/UTC",
        Some(&format!("Ingested {} rev {}", res.source_id, res.revision)),
    )
}

async fn handle_dash_record_decision(
    State(state): State<ApiServerState>,
    Form(form): Form<DashDecisionForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let alts = parse_csv_list(form.alternatives.as_deref(), &[]);
    let evs = parse_csv_list(form.evidence_refs.as_deref(), &[]);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.record_decision(
        &form.decision_id,
        &form.scope,
        &form.choice,
        &alts,
        &evs,
        None,
        None,
        now_ms,
    )
    .map_err(map_error_response)?;
    render_intelligence_for(
        ctl.as_ref(),
        &form.scope,
        "Workspace Synthesis",
        "weekly",
        "Etc/UTC",
        Some(&format!("Recorded decision {}", form.decision_id)),
    )
}

// --- JSON `/v1/*` handlers ---

async fn handle_v1_search(
    State(state): State<ApiServerState>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Vec<UniversalSearchHit>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let scopes = parse_csv_list(q.scopes.as_deref().or(q.scope.as_deref()), &["personal"]);
    let scope_refs: Vec<&str> = scopes.iter().map(String::as_str).collect();
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.universal_search(&scope_refs, q.q.as_deref().unwrap_or(""), q.limit.unwrap_or(50))
        .map(Json)
        .map_err(map_error_response)
}

/// Maps a stored notification to its JSON wire shape. `read` is derived
/// from the stored status (`acknowledged` or `dismissed`); nothing is
/// invented.
fn notification_item(view: &NotificationView) -> NotificationItem {
    NotificationItem {
        notification_id: view.notification_id.clone(),
        scope: view.scope.clone(),
        title: view.title.clone(),
        body: view.body.clone(),
        status: view.status.clone(),
        read: view.status == "acknowledged" || view.status == "dismissed",
        created_at_ms: view.created_at_ms,
        acked_at_ms: view.acked_at_ms,
        dismissed_at_ms: view.dismissed_at_ms,
    }
}

async fn handle_v1_list_notifications(
    State(state): State<ApiServerState>,
    Query(q): Query<NotificationListQuery>,
) -> Result<Json<Vec<NotificationItem>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let views = ctl
        .list_notifications(limit)
        .map_err(map_error_response)?;
    Ok(Json(views.iter().map(notification_item).collect()))
}

async fn handle_v1_read_notification(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<NotificationItem>, (StatusCode, Json<ApiErrorEnvelope>)> {
    // Server time only: no client clock is accepted here (SEC-P2-01).
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let view = ctl
        .acknowledge_notification(&id, now_ms)
        .map_err(map_error_response)?;
    Ok(Json(notification_item(&view)))
}

async fn handle_v1_dismiss_notification(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<NotificationItem>, (StatusCode, Json<ApiErrorEnvelope>)> {
    // Server time only: no client clock is accepted here (SEC-P2-01).
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let view = ctl
        .dismiss_notification(&id, now_ms)
        .map_err(map_error_response)?;
    Ok(Json(notification_item(&view)))
}

// --- Routines + responsibilities (Phase 3 slice A) ---
//
// All lifecycle posts use server time only: no client clock is accepted
// (SEC-P2-01). Creates/edits take a structured `RoutineDefinition`; the
// store rejects incomplete or ambiguous definitions (422, nothing
// persisted) and nothing here auto-activates. A PUT with
// `?expected_version=N` also rejects a stale definition with 422.

async fn handle_v1_create_routine(
    State(state): State<ApiServerState>,
    Json(body): Json<RoutineDefinition>,
) -> Result<Json<RoutineView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.create_routine(&body, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_routines(
    State(state): State<ApiServerState>,
    Query(q): Query<RoutineListQuery>,
) -> Result<Json<Vec<RoutineView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_routines(q.state.as_deref(), limit)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_get_routine(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<RoutineView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.get_routine(&id).map(Json).map_err(map_error_response)
}

async fn handle_v1_edit_routine(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<DefinitionEditQuery>,
    Json(body): Json<RoutineDefinition>,
) -> Result<Json<RoutineView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.edit_routine(&id, &body, query.expected_version, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_delete_routine(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<DeletionReceipt>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.delete_routine(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_validate_routine(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ValidationReport>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.validate_routine(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_test_routine(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<FixtureTestReport>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.test_routine(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_activate_routine(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<RoutineView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.activate_routine(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_activate_task_briefing(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Json(grant): Json<TaskBriefingActivation>,
) -> Result<Json<RoutineView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.activate_task_briefing(&id, &grant, clock_or_system_ms(None))
        .map(Json).map_err(map_error_response)
}

async fn handle_v1_pause_routine(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<RoutineView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.pause_routine(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_resume_routine(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<RoutineView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.resume_routine(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_disable_routine(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<RoutineView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.disable_routine(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_routine_versions(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<RoutineVersionView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_routine_versions(&id)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_run_routine_now(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<RoutineRunView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.run_routine_now(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_routine_runs(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<NotificationListQuery>,
) -> Result<Json<Vec<RoutineRunView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_routine_runs(&id, limit)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_cancel_routine_run(
    State(state): State<ApiServerState>,
    AxumPath((id, run_id)): AxumPath<(String, String)>,
) -> Result<Json<RoutineRunView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.cancel_routine_run(&id, &run_id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_create_responsibility(
    State(state): State<ApiServerState>,
    Json(body): Json<RoutineDefinition>,
) -> Result<Json<ResponsibilityView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.create_responsibility(&body, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_responsibilities(
    State(state): State<ApiServerState>,
    Query(q): Query<RoutineListQuery>,
) -> Result<Json<Vec<ResponsibilityView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_responsibilities(q.state.as_deref(), limit)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_get_responsibility(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ResponsibilityView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.get_responsibility(&id)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_edit_responsibility(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<DefinitionEditQuery>,
    Json(body): Json<RoutineDefinition>,
) -> Result<Json<ResponsibilityView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.edit_responsibility(&id, &body, query.expected_version, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_delete_responsibility(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<DeletionReceipt>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.delete_responsibility(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_validate_responsibility(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ValidationReport>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.validate_responsibility(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_activate_responsibility(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ResponsibilityView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.activate_responsibility(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_activate_responsibility_followup(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Json(grant): Json<cognitive_memory::routines::ResponsibilityFollowupActivation>,
) -> Result<Json<ResponsibilityView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.activate_responsibility_followup(&id, &grant, clock_or_system_ms(None))
        .map(Json).map_err(map_error_response)
}

async fn handle_v1_pause_responsibility(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ResponsibilityView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.pause_responsibility(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_resume_responsibility(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ResponsibilityView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.resume_responsibility(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_complete_responsibility(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ResponsibilityView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.complete_responsibility(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_disable_responsibility(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ResponsibilityView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.disable_responsibility(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_responsibility_versions(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<ResponsibilityVersionView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_responsibility_versions(&id)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_compartments(
    State(state): State<ApiServerState>,
) -> Result<Json<Vec<CompartmentView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_compartments().map(Json).map_err(map_error_response)
}

async fn handle_v1_create_compartment(
    State(state): State<ApiServerState>,
    Json(body): Json<CreateCompartmentWire>,
) -> Result<Json<CompartmentView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.create_compartment(
        &body.compartment_id,
        &body.name,
        body.kind,
        &body.scope,
        clock_or_system_ms(body.now_ms),
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_v1_grant_compartment(
    State(state): State<ApiServerState>,
    Json(body): Json<GrantCompartmentWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.grant_compartment_read(&body.from_id, &body.to_id, clock_or_system_ms(body.now_ms))
        .map(|()| Json(serde_json::json!({ "granted": true })))
        .map_err(map_error_response)
}

async fn handle_v1_list_connectors(
    State(state): State<ApiServerState>,
) -> Result<Json<Vec<ConnectorView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_connectors().map(Json).map_err(map_error_response)
}

async fn handle_v1_install_connector(
    State(state): State<ApiServerState>,
    Json(body): Json<InstallConnectorWire>,
) -> Result<Json<ConnectorView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.install_connector(
        &body.connector_id,
        &body.kind,
        &body.display_name,
        &body.scopes,
        body.token_ref.as_deref(),
        clock_or_system_ms(body.now_ms),
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_v1_enable_connector(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ClockBodyWire>>,
) -> Result<Json<ConnectorView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.and_then(|b| b.0.now_ms));
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.set_connector_enabled(&id, true, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_disable_connector(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ClockBodyWire>>,
) -> Result<Json<ConnectorView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.and_then(|b| b.0.now_ms));
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.set_connector_enabled(&id, false, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_revoke_connector(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ClockBodyWire>>,
) -> Result<Json<ConnectorView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.and_then(|b| b.0.now_ms));
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.revoke_connector(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_sync_connector(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<ConnectorSyncRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(req.now_ms);
    let controller = std::sync::Arc::clone(&state.controller);
    tokio::task::spawn_blocking(move || {
        let mut ctl = lock_controller(&controller).map_err(map_error_response)?;
        ctl.sync_external_connector(&id, &req, now_ms)
            .map(Json)
            .map_err(map_error_response)
    })
    .await
    .map_err(|e| map_error_response(ContractError::Storage(format!("sync task join: {e}"))))?
}

async fn handle_v1_list_threads(
    State(state): State<ApiServerState>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<Vec<ConversationThreadView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_threads(q.scope.as_deref(), false)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_create_thread(
    State(state): State<ApiServerState>,
    Json(body): Json<CreateThreadWire>,
) -> Result<Json<ConversationThreadView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.create_thread(
        &body.thread_id,
        &body.scope,
        &body.title,
        &body.model_id,
        clock_or_system_ms(body.now_ms),
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_v1_list_thread_messages(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<ConversationMessageView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.get_thread_messages(&id)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_append_thread_message(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<AppendMessageWire>,
) -> Result<Json<ConversationMessageView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.append_thread_message(
        &id,
        &body.role,
        &body.content,
        body.model_id.as_deref(),
        clock_or_system_ms(body.now_ms),
    )
    .map(Json)
    .map_err(map_error_response)
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ThreadSendWire {
    pub content: String,
    pub idempotency_key: Option<String>,
    /// Request mode (Phase 1 slice B): `ask` / `research` / `work` /
    /// `automate` / `learn` / `auto`. Defaults to `auto` when absent.
    /// `learn` is rejected (422) — no learning backend exists yet.
    /// `automate` (Phase 3 slice A) creates a routine DRAFT only: the owner
    /// message is persisted, a draft routine is recorded, and no task is
    /// submitted, nothing is scheduled, nothing is activated.
    pub mode: Option<String>,
    pub now_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ThreadSendResponse {
    pub message: ConversationMessageView,
    pub goal_id: String,
    pub task_id: String,
    pub task_status: TaskStatus,
    pub replayed: bool,
    pub idempotency_key: String,
    /// The mode recorded for the task (the original mode on replay).
    pub mode: String,
    pub note: String,
    /// Routine draft created by `automate` mode (Phase 3 slice A); `None`
    /// for every other mode. A draft is never activated or scheduled here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_draft_id: Option<String>,
}

/// Monotonic suffix so auto-generated idempotency keys are unique even for
/// two sends inside the same nanosecond.
static THREAD_SEND_AUTO_KEY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// `POST /v1/threads/{id}/send` (Phase 1 slice A): persists the owner message
/// and submits it as a durable cognitive goal/task via the executive bridge.
/// Returns the task id + state; the task stays `queued` until a worker claims
/// it, and this endpoint never returns a fabricated assistant reply. A
/// client-supplied idempotency key (`Idempotency-Key` header wins over the
/// `idempotency_key` body field) makes re-POSTs return the original persisted
/// message + task without duplicating either.
/// Phase 1 slice B: `mode` selects the reply contract (`ask` / `research` /
/// `work` / `auto`, default `auto`); `learn` is rejected with an honest
/// unavailable reason (422) and creates no task.
/// Phase 3 slice A: `automate` creates a routine DRAFT only (no task, no
/// schedule, no activation) and reports it via `routine_draft_id`.
async fn handle_v1_thread_send(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
    Json(body): Json<ThreadSendWire>,
) -> Result<Json<ThreadSendResponse>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mode = body.mode.as_deref().unwrap_or("auto");
    let mode = ThreadMode::parse(mode).map_err(map_error_response)?;
    if let Some(reason) = mode.unavailable_reason() {
        return Err(map_error_response(ContractError::InvalidState(
            reason.to_string(),
        )));
    }
    let idempotency_key = headers
        .get("Idempotency-Key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| body.idempotency_key.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let n = THREAD_SEND_AUTO_KEY_COUNTER.fetch_add(1, Ordering::Relaxed);
            format!("auto-{id}-{nanos}-{n}")
        });
    if mode == ThreadMode::Automate {
        let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
        let (message, draft_id, replayed) = ctl
            .send_automate_draft(&id, &body.content, &idempotency_key, now_ms)
            .map_err(map_error_response)?;
        return Ok(Json(ThreadSendResponse {
            message,
            goal_id: String::new(),
            task_id: String::new(),
            task_status: TaskStatus::Blocked,
            replayed,
            idempotency_key,
            mode: mode.as_str().to_string(),
            routine_draft_id: Some(draft_id.clone()),
            note: if replayed {
                format!("automate mode: replayed the original send for routine draft {draft_id}")
            } else {
                format!(
                    "automate mode: created routine draft {draft_id} (state draft, definition incomplete -- complete it, fixture-test it, and explicitly activate it before anything runs); no task was submitted and nothing is scheduled"
                )
            },
        }));
    }
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let outcome = ctl
        .submit_thread_message_task(&id, &body.content, &idempotency_key, mode.as_str(), now_ms)
        .map_err(map_error_response)?;
    let note = match outcome.task_status {
        TaskStatus::Queued => {
            format!(
                "queued (mode: {}): no worker has claimed this task yet; no assistant reply has been generated",
                outcome.mode
            )
        }
        other => format!(
            "task is {}; no assistant reply is returned by this endpoint",
            other.as_str()
        ),
    };
    Ok(Json(ThreadSendResponse {
        message: outcome.message,
        goal_id: outcome.goal_id,
        task_id: outcome.task_id,
        task_status: outcome.task_status,
        replayed: outcome.replayed,
        idempotency_key,
        mode: outcome.mode,
        note,
        routine_draft_id: None,
    }))
}

async fn handle_v1_branch_thread(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<BranchThreadWire>,
) -> Result<Json<BranchThreadResponse>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let new_thread_id = body
        .thread_id
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| format!("branch-{id}-{}", body.message_id));
    let (thread, branch) = ctl
        .branch_thread(
            &id,
            &body.message_id,
            &new_thread_id,
            body.title.as_deref(),
            clock_or_system_ms(body.now_ms),
        )
        .map_err(map_error_response)?;
    Ok(Json(BranchThreadResponse { thread, branch }))
}

async fn handle_v1_get_thread_branch(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Option<ThreadBranchView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.get_thread_branch(&id)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_artifacts(
    State(state): State<ApiServerState>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<Vec<WorkspaceArtifactView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_workspace_artifacts(q.scope.as_deref())
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_save_artifact(
    State(state): State<ApiServerState>,
    Json(body): Json<SaveArtifactWire>,
) -> Result<Json<WorkspaceArtifactView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.save_workspace_artifact(
        &body.artifact_id,
        &body.scope,
        &body.title,
        &body.format,
        &body.content,
        clock_or_system_ms(body.now_ms),
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_v1_verify_artifact(
    State(state): State<ApiServerState>,
    AxumPath((id, _ver)): AxumPath<(String, i64)>,
    Json(body): Json<VerifyArtifactWire>,
) -> Result<Json<WorkspaceArtifactView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.verify_workspace_artifact(&id, &body.expected_sha256, clock_or_system_ms(body.now_ms))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_workflows(
    State(state): State<ApiServerState>,
) -> Result<Json<Vec<WorkflowVersionView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_workflow_versions()
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_save_workflow(
    State(state): State<ApiServerState>,
    Json(body): Json<SaveWorkflowWire>,
) -> Result<Json<WorkflowVersionView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.save_workflow_version(&body.definition, clock_or_system_ms(body.now_ms))
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_test_workflow(
    State(state): State<ApiServerState>,
    AxumPath((id, ver)): AxumPath<(String, i64)>,
    body: Option<Json<TestWorkflowWire>>,
) -> Result<Json<WorkflowDryRunReport>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let (ctx, now_ms) = match body {
        Some(Json(w)) => (w.fixture_ctx, clock_or_system_ms(w.now_ms)),
        None => (BTreeMap::new(), clock_or_system_ms(None)),
    };
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.test_workflow_version(&id, ver, &ctx, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_activate_workflow(
    State(state): State<ApiServerState>,
    AxumPath((id, ver)): AxumPath<(String, i64)>,
    body: Option<Json<ClockBodyWire>>,
) -> Result<Json<WorkflowVersionView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.and_then(|b| b.0.now_ms));
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.activate_workflow_version(&id, ver, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_trigger_workflow(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<TriggerWorkflowWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let (run, created_new) = ctl
        .trigger_workflow_run(
            &id,
            &body.trigger_event_id,
            &body.state_json,
            clock_or_system_ms(body.now_ms),
        )
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!({
        "run": run,
        "created_new": created_new
    })))
}

async fn handle_v1_list_projects(
    State(state): State<ApiServerState>,
) -> Result<Json<Vec<ProjectBoardView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_projects().map(Json).map_err(map_error_response)
}

async fn handle_v1_create_project(
    State(state): State<ApiServerState>,
    Json(body): Json<CreateProjectWire>,
) -> Result<Json<ProjectBoardView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.create_project(
        &body.project_id,
        &body.scope,
        &body.name,
        clock_or_system_ms(body.now_ms),
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_v1_add_project_item(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<AddProjectItemWire>,
) -> Result<Json<ProjectBoardView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.add_project_item(
        &body.item_id,
        &id,
        &body.title,
        &body.lane,
        body.goal_id.as_deref(),
        clock_or_system_ms(body.now_ms),
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_v1_move_project_item(
    State(state): State<ApiServerState>,
    AxumPath(item_id): AxumPath<String>,
    Json(body): Json<MoveProjectItemWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.move_project_item_lane(&item_id, &body.new_lane, clock_or_system_ms(body.now_ms))
        .map(|()| Json(serde_json::json!({ "moved": true, "item_id": item_id, "new_lane": body.new_lane })))
        .map_err(map_error_response)
}

async fn handle_v1_research_report(
    State(state): State<ApiServerState>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<CitedResearchReport>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let scope = q.scope.as_deref().unwrap_or("personal");
    let topic = q.topic.as_deref().unwrap_or("Workspace Synthesis");
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let sources = ctl
        .list_research_sources(Some(scope))
        .map_err(map_error_response)?;
    let claims: Vec<(String, Option<String>)> = sources
        .into_iter()
        .map(|s| (s.excerpt, Some(s.source_id)))
        .collect();
    ctl.build_cited_research_report(scope, topic, &claims)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_ingest_research(
    State(state): State<ApiServerState>,
    Json(body): Json<IngestResearchWire>,
) -> Result<Json<ResearchIngestResult>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.ingest_research_source(
        &body.scope,
        &body.url,
        body.published_at_ms,
        &body.excerpt,
        clock_or_system_ms(body.now_ms),
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_v1_list_decisions(
    State(state): State<ApiServerState>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<Vec<DecisionJournalEntry>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let scope = q.scope.as_deref().unwrap_or("personal");
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_decisions(scope)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_record_decision(
    State(state): State<ApiServerState>,
    Json(body): Json<RecordDecisionWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.record_decision(
        &body.decision_id,
        &body.scope,
        &body.choice,
        &body.alternatives,
        &body.evidence_refs,
        body.outcome_note.as_deref(),
        body.revision_of_id.as_deref(),
        clock_or_system_ms(body.now_ms),
    )
    .map(|()| Json(serde_json::json!({ "recorded": true, "decision_id": body.decision_id })))
    .map_err(map_error_response)
}

async fn handle_v1_period_review(
    State(state): State<ApiServerState>,
    Query(q): Query<PeriodReviewQuery>,
) -> Result<Json<PeriodReviewSummary>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let scope = q.scope.as_deref().unwrap_or("personal");
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.generate_period_review(
        scope,
        q.period.as_deref().unwrap_or("weekly"),
        q.timezone.as_deref().unwrap_or("Etc/UTC"),
        clock_or_system_ms(None),
    )
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_webhook_ingress(
    State(state): State<ApiServerState>,
    AxumPath(source): AxumPath<String>,
    Json(body): Json<WebhookIngressWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    if body.event_id.trim().is_empty() {
        return Err(map_error_response(ContractError::InvalidState(
            "webhook event_id must be non-empty".into(),
        )));
    }
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;

    let mut workflow_result = None;
    let mut replay_deduped = false;
    if let Some(wf_id) = body.workflow_id.as_deref() {
        let dedup_key = format!("webhook:{source}:{}", body.event_id);
        let state_json = body.state_json.as_deref().unwrap_or("{}");
        let (run, created_new) = ctl
            .trigger_workflow_run(wf_id, &dedup_key, state_json, now_ms)
            .map_err(map_error_response)?;
        replay_deduped = !created_new;
        workflow_result = Some(run);
    }

    let mut inbox_id = None;
    if let Some(text) = body.capture_inbox_text.as_deref() {
        if !replay_deduped {
            let item = ctl
                .capture_inbox_item(
                    &CaptureInboxRequest {
                        request_id: format!("wh-{}-{}", source, body.event_id),
                        raw_text: text.to_string(),
                        source: format!("webhook:{source}"),
                        scope: body.scope.clone().unwrap_or_else(|| "inbox.personal".into()),
                        url_ref: None,
                        owner_timezone: "America/Chicago".to_string(),
                    },
                    now_ms,
                )
                .map_err(map_error_response)?;
            inbox_id = Some(item.inbox_id);
        }
    }

    if workflow_result.is_none() && inbox_id.is_none() && !replay_deduped {
        return Err(map_error_response(ContractError::InvalidState(
            "webhook must specify workflow_id or capture_inbox_text".into(),
        )));
    }

    Ok(Json(serde_json::json!({
        "source": source,
        "event_id": body.event_id,
        "deduplicated_replay": replay_deduped,
        "workflow_run": workflow_result,
        "inbox_id": inbox_id
    })))
}

fn parse_models_lock_file(path: &std::path::Path) -> Vec<ModelLabEntry> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    let mut cur: Option<BTreeMap<String, String>> = None;
    let flush = |cur: Option<BTreeMap<String, String>>, out: &mut Vec<ModelLabEntry>| {
        if let Some(map) = cur {
            if let Some(id) = map.get("id") {
                let size_bytes: u64 = map
                    .get("size_bytes")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let ctx: u64 = map
                    .get("default_context_tokens")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                out.push(ModelLabEntry {
                    id: id.clone(),
                    tier: map.get("tier").cloned().unwrap_or_else(|| "-".into()),
                    target_node: map
                        .get("target_node")
                        .cloned()
                        .unwrap_or_else(|| "-".into()),
                    format: map.get("format").cloned().unwrap_or_else(|| "-".into()),
                    size_mib: size_bytes / (1024 * 1024),
                    default_context_tokens: ctx,
                    status: map.get("status").cloned().unwrap_or_else(|| "-".into()),
                });
            }
        }
    };
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t == "[[models]]" {
            flush(cur.take(), &mut entries);
            cur = Some(BTreeMap::new());
            continue;
        }
        if let Some(map) = cur.as_mut() {
            if let Some((k, v)) = t.split_once('=') {
                let key = k.trim().to_string();
                let val = v.trim().trim_matches('"').to_string();
                map.insert(key, val);
            }
        }
    }
    flush(cur, &mut entries);
    entries
}

fn load_eval_summaries(path: &std::path::Path) -> Vec<EvalRecordSummary> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(t) else {
            continue;
        };
        out.push(EvalRecordSummary {
            run_id: v["run_id"].as_str().unwrap_or("-").to_string(),
            model_id: v["model_id"].as_str().unwrap_or("-").to_string(),
            runtime: v["runtime"].as_str().unwrap_or("-").to_string(),
            task_suite: v["task_suite"].as_str().unwrap_or("-").to_string(),
            passed: v["passed"].as_u64().unwrap_or(0),
            total: v["total"].as_u64().unwrap_or(0),
            decode_tok_s: v["decode_tok_s"].as_f64(),
            peak_vram_mib: v["peak_vram_mib"].as_f64(),
            oom_events: v["oom_events"].as_u64().unwrap_or(0),
        });
    }
    out
}

fn load_soak_tail(path: &std::path::Path, max_rows: usize) -> Vec<SoakSampleSummary> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(t) else {
            continue;
        };
        let ts = v["timestamp_utc"]
            .as_str()
            .or_else(|| v["ts_utc"].as_str())
            .unwrap_or("-")
            .to_string();
        let ctl = v["controller_active"]
            .as_str()
            .or_else(|| v["service_active"].as_str())
            .unwrap_or("unknown")
            .to_string();
        let mem = v["mem_available_mib"]
            .as_f64()
            .map(|n| format!("{n:.0}"))
            .or_else(|| v["mem_avail_mib"].as_i64().map(|n| n.to_string()))
            .unwrap_or_else(|| "n/a".into());
        let thr = v["throttled"]
            .as_str()
            .unwrap_or("n/a")
            .to_string();
        let tmp = v["temp_c"]
            .as_f64()
            .map(|n| format!("{n:.1}"))
            .or_else(|| v["temp_c"].as_str().map(|s| s.to_string()))
            .unwrap_or_else(|| "n/a".into());
        rows.push(SoakSampleSummary {
            timestamp_utc: ts,
            controller_active: ctl,
            mem_avail_mib: mem,
            throttled: thr,
            temp_c: tmp,
        });
    }
    if rows.len() > max_rows {
        rows.split_off(rows.len() - max_rows)
    } else {
        rows
    }
}

async fn handle_dash_models() -> Html<String> {
    let models = parse_models_lock_file(std::path::Path::new("models.lock"));
    let evals = load_eval_summaries(std::path::Path::new(
        "evals/results/baseline-2026-12-09.jsonl",
    ));
    Html(render_models_html(&models, &evals, None))
}

async fn handle_dash_observatory(
    State(state): State<ApiServerState>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let (health, review_count) = {
        let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
        let health = ctl.health_snapshot(now_ms).map_err(map_error_response)?;
        let review_count = ctl
            .build_needs_review_view(now_ms)
            .map_err(map_error_response)?
            .items
            .len();
        (health, review_count)
    };
    let soak = load_soak_tail(std::path::Path::new("var/pi-soak.jsonl"), 12);
    Ok(Html(render_observatory_html(
        &health,
        review_count,
        &soak,
        None,
    )))
}

/// Authenticated Server-Sent Events endpoint (`GET /v1/events/stream`).
/// Honors `Last-Event-ID` and emits a live controller posture + review queue snapshot event.
async fn handle_v1_events_stream(
    State(state): State<ApiServerState>,
    headers: HeaderMap,
) -> Response {
    let now_ms = clock_or_system_ms(None);
    let last_event_id = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    // H-04: a poisoned controller mutex fails closed here via the `Err`
    // arm below, which the pre-existing match maps through
    // `map_error_response` (500 envelope); no state is touched.
    let snapshot_result = match lock_controller(&state.controller) {
        Ok(ctl) => ctl.health_snapshot(now_ms).and_then(|health| {
            let review_count = ctl.build_needs_review_view(now_ms)?.items.len();
            Ok((health, review_count))
        }),
        Err(err) => Err(err),
    };

    let (health, review_count) = match snapshot_result {
        Ok(pair) => pair,
        Err(err) => return map_error_response(err).into_response(),
    };

    let data = serde_json::json!({
        "cursor_ms": now_ms,
        "resumed_from_event_id": last_event_id,
        "global_pause_active": health.global_pause_active,
        "schema_version": health.schema_version,
        "controller_protocol_version": health.controller_protocol_version,
        "nodes_count": health.nodes.len(),
        "review_count": review_count,
    });
    let sse_body = format!(
        "retry: 5000\nid: {now_ms}\nevent: status\ndata: {}\n\n",
        data
    );

    let mut resp = Response::new(Body::from(sse_body));
    *resp.status_mut() = StatusCode::OK;
    let hdrs = resp.headers_mut();
    hdrs.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    hdrs.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    );
    hdrs.insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    resp
}

// --- Phases E1-E2 Evolution Center & API Handlers ---

#[derive(Debug, Deserialize)]
struct DashEvolutionPauseForm {
    paused: String,
    reason: Option<String>,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashProposalDecideForm {
    proposal_id: String,
    expected_version: i64,
    choice: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct EvolutionPauseWire {
    paused: bool,
    reason: Option<String>,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct RecordEpisodeWire {
    #[serde(flatten)]
    input: ExperienceEpisodeInput,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct MicroDreamWire {
    #[serde(flatten)]
    req: MicroDreamRequest,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DecideProposalWire {
    proposal_id: String,
    expected_version: i64,
    approve: bool,
    decided_by: Option<String>,
    now_ms: Option<i64>,
}

fn render_evolution_page(
    ctl: &dyn crate::FullControllerHost,
    announcement: Option<&str>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let st = ctl.evolution_status().map_err(map_error_response)?;
    let eps = ctl
        .list_experience_episodes(None, 50)
        .map_err(map_error_response)?;
    let dreams = ctl.list_dream_runs(None).map_err(map_error_response)?;
    let props = ctl
        .list_learning_proposals(None)
        .map_err(map_error_response)?;
    let candidates = ctl
        .list_evolution_candidates(None)
        .map_err(map_error_response)?;
    let faults = ctl
        .diagnose_runtime_faults(None)
        .map_err(map_error_response)?;
    let metacognition = ctl
        .metacognition_dashboard_summary()
        .map_err(map_error_response)?;
    let world_model = ctl
        .world_model_dashboard_summary()
        .map_err(map_error_response)?;
    Ok(Html(render_evolution_html(
        &st,
        &eps,
        &dreams,
        &props,
        &candidates,
        &faults,
        &metacognition,
        &world_model,
        announcement,
    )))
}

async fn handle_dash_evolution(
    State(state): State<ApiServerState>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    render_evolution_page(ctl.as_ref(), None)
}

async fn handle_dash_evolution_pause(
    State(state): State<ApiServerState>,
    Form(form): Form<DashEvolutionPauseForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let paused = form.paused == "true";
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.set_evolution_pause(paused, form.reason.as_deref(), now_ms)
        .map_err(map_error_response)?;
    let msg = if paused {
        "Evolution experiments paused."
    } else {
        "Evolution opt-in experiments enabled."
    };
    render_evolution_page(ctl.as_ref(), Some(msg))
}

async fn handle_dash_evolution_proposal_decide(
    State(state): State<ApiServerState>,
    Form(form): Form<DashProposalDecideForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let approve = match form.choice.as_str() {
        "approve" => true,
        "reject" => false,
        other => {
            return Err(map_error_response(ContractError::InvalidState(format!(
                "unsupported proposal choice '{other}'"
            ))));
        }
    };
    let now_ms = clock_or_system_ms(form.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let res = ctl
        .decide_learning_proposal(
            &form.proposal_id,
            form.expected_version,
            approve,
            "dashboard_owner",
            now_ms,
        )
        .map_err(map_error_response)?;
    let msg = format!(
        "Proposal {} ({}): committed={}",
        res.proposal_id, res.note, res.committed
    );
    render_evolution_page(ctl.as_ref(), Some(&msg))
}

async fn handle_v1_evolution_status(
    State(state): State<ApiServerState>,
) -> Result<Json<EvolutionStatusView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.evolution_status().map(Json).map_err(map_error_response)
}

async fn handle_v1_evolution_pause(
    State(state): State<ApiServerState>,
    Json(body): Json<EvolutionPauseWire>,
) -> Result<Json<EvolutionStatusView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.set_evolution_pause(body.paused, body.reason.as_deref(), now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_episodes(
    State(state): State<ApiServerState>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<Vec<ExperienceEpisodeView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_experience_episodes(q.scope.as_deref(), 100)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_record_episode(
    State(state): State<ApiServerState>,
    Json(body): Json<RecordEpisodeWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let (ep, created) = ctl
        .record_experience_episode(&body.input, now_ms)
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!({
        "episode": ep,
        "created_new": created
    })))
}

async fn handle_v1_delete_episode(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let invalidated = ctl
        .delete_experience_episode(&id, now_ms)
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!({
        "episode_id": id,
        "invalidated_proposals": invalidated
    })))
}

async fn handle_v1_run_micro_dream(
    State(state): State<ApiServerState>,
    Json(body): Json<MicroDreamWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let (run, proposal, created) = ctl
        .run_micro_dream(&body.req, now_ms)
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!({
        "dream_run": run,
        "proposal": proposal,
        "created_new": created
    })))
}

async fn handle_v1_cancel_dream(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<DreamRunView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.cancel_dream_run(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_proposals(
    State(state): State<ApiServerState>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<Vec<LearningProposalView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_learning_proposals(q.scope.as_deref())
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_decide_proposal(
    State(state): State<ApiServerState>,
    Json(body): Json<DecideProposalWire>,
) -> Result<Json<ProposalDecisionResult>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.decide_learning_proposal(
        &body.proposal_id,
        body.expected_version,
        body.approve,
        body.decided_by.as_deref().unwrap_or("api_owner"),
        now_ms,
    )
    .map(Json)
    .map_err(map_error_response)
}

#[derive(Debug, Deserialize)]
struct RegisterCandidateWire {
    #[serde(flatten)]
    input: CandidateInput,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct EvaluateCandidateWire {
    #[serde(flatten)]
    eval: CandidateEvalInput,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct PromoteCandidateWire {
    candidate_id: String,
    expected_digest_sha256: String,
    eval_id: String,
    approval_expires_at_ms: i64,
    decided_by: Option<String>,
    now_ms: Option<i64>,
}

async fn handle_v1_list_candidates(
    State(state): State<ApiServerState>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<Vec<EvolutionCandidateView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_evolution_candidates(q.scope.as_deref())
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_register_candidate(
    State(state): State<ApiServerState>,
    Json(body): Json<RegisterCandidateWire>,
) -> Result<Json<EvolutionCandidateView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.register_evolution_candidate(&body.input, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_evaluate_candidate(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<EvaluateCandidateWire>,
) -> Result<Json<EvolutionEvaluationView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.evaluate_evolution_candidate(&id, &body.eval, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_list_promotions(
    State(state): State<ApiServerState>,
) -> Result<Json<Vec<EvolutionPromotionView>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.list_evolution_promotions()
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_promote_candidate(
    State(state): State<ApiServerState>,
    Json(body): Json<PromoteCandidateWire>,
) -> Result<Json<EvolutionPromotionView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.promote_evolution_candidate(
        &body.candidate_id,
        &body.expected_digest_sha256,
        &body.eval_id,
        body.approval_expires_at_ms,
        body.decided_by.as_deref().unwrap_or("api_owner"),
        now_ms,
    )
    .map(Json)
    .map_err(map_error_response)
}

async fn handle_v1_rollback_promotion(
    State(state): State<ApiServerState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<EvolutionPromotionView>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.rollback_evolution_promotion(&id, now_ms)
        .map(Json)
        .map_err(map_error_response)
}

#[derive(Debug, Deserialize)]
struct AutonomousDreamWire {
    scope: String,
    idempotency_key: String,
    budget_tokens: i64,
    now_ms: Option<i64>,
}

async fn handle_v1_run_autonomous_dream(
    State(state): State<ApiServerState>,
    Json(body): Json<AutonomousDreamWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let (run, proposal, created) = ctl
        .run_autonomous_micro_dream(&body.scope, &body.idempotency_key, body.budget_tokens, now_ms)
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!({
        "dream_run": run,
        "proposal": proposal,
        "created_new": created
    })))
}

async fn handle_v1_diagnose_faults(
    State(state): State<ApiServerState>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<Vec<FaultCluster>>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    ctl.diagnose_runtime_faults(q.scope.as_deref())
        .map(Json)
        .map_err(map_error_response)
}

async fn handle_v1_active_candidate(
    State(state): State<ApiServerState>,
    AxumPath((kind, scope, name)): AxumPath<(String, String, String)>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    match ctl
        .get_active_evolution_candidate(&kind, &scope, &name)
        .map_err(map_error_response)?
    {
        Some((cand, content_json)) => Ok(Json(serde_json::json!({
            "active": true,
            "candidate": cand,
            "content_json": content_json
        }))),
        None => Ok(Json(serde_json::json!({
            "active": false,
            "candidate": null,
            "content_json": null
        }))),
    }
}

#[derive(Debug, Deserialize)]
struct DashConsolidateForm {
    scope: String,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct DashCompactForm {
    scope: String,
    max_age_ms: i64,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct CompactionDreamWire {
    scope: String,
    idempotency_key: String,
    max_age_ms: i64,
    now_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct TickDreamsWire {
    now_ms: Option<i64>,
}

/// DOT-QA-004: turns an expected dream denial into a clear, actionable
/// in-page message. The caller stays on the Evolution page and no dream run
/// starts, so the denial never discards navigation to raw JSON.
fn evolution_denial_message(err: &ContractError, action: &str, scope: &str) -> String {
    match err {
        ContractError::PolicyDenied { reason }
            if reason.contains("paused") || reason.contains("global_pause") =>
        {
            format!(
                "{action} denied by policy: {reason}. No dream run was started. Enable opt-in \
                 experiments (and clear any global pause) to run dreams."
            )
        }
        ContractError::PolicyDenied { reason } if reason.contains("budget") => format!(
            "{action} denied by policy: {reason}. No dream run was started."
        ),
        ContractError::InvalidState(reason) if reason.contains("no active episodes") => {
            format!(
                "{action}: no active experience episodes in scope '{scope}' to dream on. \
                 Record episodes in this scope first — for example, complete a verified task — \
                 then run {action} again."
            )
        }
        other => format!("{action} did not run: {other}. No dream run was started."),
    }
}

async fn handle_dash_consolidation_dream(
    State(state): State<ApiServerState>,
    Form(form): Form<DashConsolidateForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let key = format!("dash-consolidation:{}:{now_ms}", form.scope);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let msg = match ctl.run_consolidation_dream(&form.scope, &key, 256, now_ms) {
        Ok((run, _, _)) => run.summary,
        Err(err) => evolution_denial_message(&err, "Consolidation", &form.scope),
    };
    render_evolution_page(ctl.as_ref(), Some(&msg))
}

async fn handle_dash_compaction_dream(
    State(state): State<ApiServerState>,
    Form(form): Form<DashCompactForm>,
) -> Result<Html<String>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(form.now_ms);
    let key = format!("dash-compaction:{}:{now_ms}", form.scope);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let msg = match ctl.run_forgetting_compaction_dream(&form.scope, &key, form.max_age_ms, now_ms)
    {
        Ok((run, _, _)) => run.summary,
        Err(err) => evolution_denial_message(&err, "Compaction", &form.scope),
    };
    render_evolution_page(ctl.as_ref(), Some(&msg))
}

async fn handle_v1_run_consolidation_dream(
    State(state): State<ApiServerState>,
    Json(body): Json<AutonomousDreamWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let (run, proposal, created) = ctl
        .run_consolidation_dream(&body.scope, &body.idempotency_key, body.budget_tokens, now_ms)
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!({
        "dream_run": run,
        "proposal": proposal,
        "created_new": created
    })))
}

async fn handle_v1_run_compaction_dream(
    State(state): State<ApiServerState>,
    Json(body): Json<CompactionDreamWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let (run, expired, invalidated) = ctl
        .run_forgetting_compaction_dream(&body.scope, &body.idempotency_key, body.max_age_ms, now_ms)
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!({
        "dream_run": run,
        "expired_episodes": expired,
        "invalidated_proposals": invalidated
    })))
}

async fn handle_v1_tick_dreams(
    State(state): State<ApiServerState>,
    Json(body): Json<TickDreamsWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let runs = ctl
        .tick_scheduled_dreams(now_ms)
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!({
        "created_dream_runs": runs
    })))
}

#[derive(Debug, Deserialize)]
struct RecordMetacogWire {
    #[serde(flatten)]
    req: cognitive_memory::metacognition_store::RecordMetacognitiveOutcomeRequest,
    now_ms: Option<i64>,
}

async fn handle_v1_metacognition_summary(
    State(state): State<ApiServerState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let summary = ctl
        .metacognition_dashboard_summary()
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!(summary)))
}

async fn handle_v1_record_metacognitive_outcome(
    State(state): State<ApiServerState>,
    Json(body): Json<RecordMetacogWire>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(body.now_ms);
    let mut ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let rec = ctl
        .record_metacognitive_outcome(&body.req, now_ms)
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!(rec)))
}

async fn handle_v1_world_model_summary(
    State(state): State<ApiServerState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let summary = ctl
        .world_model_dashboard_summary()
        .map_err(map_error_response)?;
    Ok(Json(serde_json::json!(summary)))
}

/// Active promoted `evolution_candidates` entry with its verified `content_json` (`§4`, `CLOSE-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveCandidateSummary {
    pub candidate_id: String,
    pub kind: String,
    pub scope: String,
    pub name: String,
    pub version: i64,
    pub digest_sha256: String,
    pub content_json: String,
}

/// Active promoted prompt surfaced over `GET /v1/worker/capabilities` (`§4`, `CLOSE-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivePromptCapability {
    pub scope: String,
    pub name: String,
    pub version: i64,
    pub digest_sha256: String,
    pub prompt_body: String,
}

/// Active promoted deterministic skill surfaced over `GET /v1/worker/capabilities` (`§4`, `CLOSE-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveSkillCapability {
    pub scope: String,
    pub name: String,
    pub version: i64,
    pub digest_sha256: String,
    pub skill_body_json: String,
}

/// Controller-authoritative capability and control-plane snapshot returned by
/// `GET /v1/worker/capabilities` (`CLOSE-02`).
///
/// Workers consume this read-only endpoint over authenticated HTTP so they never
/// open the authoritative remote SQLite database directly.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerCapabilitiesResponse {
    pub schema_version: u32,
    pub global_paused: bool,
    pub evolution_paused: bool,
    pub active_asda_skills: Vec<cognitive_cognition::skill_acquisition::CandidateAssessment>,
    pub asda_registry_revision: u64,
    pub asda_checkpoint_json: String,
    #[serde(default)]
    pub active_prompts: Vec<ActivePromptCapability>,
    #[serde(default)]
    pub active_skills: Vec<ActiveSkillCapability>,
}

/// Converts active `evolution_candidates` rows into typed prompt and skill capabilities.
pub fn split_active_evolution_capabilities(
    candidates: Vec<ActiveCandidateSummary>,
) -> (Vec<ActivePromptCapability>, Vec<ActiveSkillCapability>) {
    let mut active_prompts = Vec::new();
    let mut active_skills = Vec::new();
    for cand in candidates {
        match cand.kind.as_str() {
            "prompt" => {
                let prompt_body = serde_json::from_str::<serde_json::Value>(&cand.content_json)
                    .ok()
                    .and_then(|v| {
                        v.get("system_prompt")
                            .and_then(|s| s.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .map(|s| s.to_string())
                    })
                    .unwrap_or(cand.content_json);
                active_prompts.push(ActivePromptCapability {
                    scope: cand.scope,
                    name: cand.name,
                    version: cand.version,
                    digest_sha256: cand.digest_sha256,
                    prompt_body,
                });
            }
            "skill" => {
                active_skills.push(ActiveSkillCapability {
                    scope: cand.scope,
                    name: cand.name,
                    version: cand.version,
                    digest_sha256: cand.digest_sha256,
                    skill_body_json: cand.content_json,
                });
            }
            _ => {}
        }
    }
    (active_prompts, active_skills)
}

#[derive(Debug, Deserialize)]
struct AsdaCheckpointExtract {
    #[serde(default)]
    candidates: BTreeMap<String, cognitive_cognition::skill_acquisition::CandidateAssessment>,
    #[serde(default)]
    active_by_capability: BTreeMap<String, String>,
}

async fn handle_v1_worker_capabilities(
    State(state): State<ApiServerState>,
) -> Result<Json<WorkerCapabilitiesResponse>, (StatusCode, Json<ApiErrorEnvelope>)> {
    let now_ms = clock_or_system_ms(None);
    let ctl = lock_controller(&state.controller).map_err(map_error_response)?;
    let health = ctl.health_snapshot(now_ms).map_err(map_error_response)?;
    let evo = ctl.evolution_status().map_err(map_error_response)?;
    let (asda_registry_revision, registry) = ctl
        .load_asda_registry_with_revision()
        .map_err(map_error_response)?;
    let asda_checkpoint_json = registry.to_checkpoint_json().map_err(map_error_response)?;

    let extracted: AsdaCheckpointExtract = serde_json::from_str(&asda_checkpoint_json)
        .map_err(|e| map_error_response(ContractError::Serialization(e.to_string())))?;
    let active_asda_skills = extracted
        .active_by_capability
        .values()
        .filter_map(|cand_id| extracted.candidates.get(cand_id))
        .filter(|cand| {
            cand.state
                == cognitive_cognition::skill_acquisition::SkillLifecycleState::Active
        })
        .cloned()
        .collect();

    let active_candidates = ctl
        .list_active_evolution_candidates()
        .map_err(map_error_response)?;
    let (active_prompts, active_skills) = split_active_evolution_capabilities(active_candidates);

    let schema_version = u32::try_from(health.schema_version).unwrap_or(0);

    Ok(Json(WorkerCapabilitiesResponse {
        schema_version,
        global_paused: health.global_pause_active,
        evolution_paused: evo.evolution_paused,
        active_asda_skills,
        asda_registry_revision,
        asda_checkpoint_json,
        active_prompts,
        active_skills,
    }))
}
