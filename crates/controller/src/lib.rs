//! Persistent cognitive controller owning SQLite durable state, System 0 policy, and task leases.

use std::path::Path;

use cognitive_career::{
    ApplicationSnapshotSummary, CandidateProfileSummary, CareerHost, InterviewBrief, JobPosting,
    MockApplicationView, MockDecisionWire, PreparedApplication,
};
use cognitive_contracts::ops::CommitmentRecord;
use cognitive_contracts::{
    ActionType, ContractError, ControllerEndpoint, ControllerHost, GoalSummary, IssuedApproval,
    LeasedTask, ProposedAction, SubmitGoalRequest, TaskCancelOutcome, TaskStatus,
    VerifiedEffectEvidence,
};
use cognitive_memory::career_ops::MockDecision;
use cognitive_memory::classical_dream::ClassicalDreamEvaluation;
use cognitive_memory::DurableStore;
use cognitive_policy::{PolicyConfig, PolicyEngine};

pub struct ControllerService {
    store: DurableStore,
    policy: PolicyEngine,
    classical_dream_evaluation: Option<ClassicalDreamEvaluation>,
}

impl ControllerService {
    /// Local owner preparation only: no browser or external submission effects.
    pub fn prepare_career_application(
        &mut self,
        profile_id: &str,
        job: &cognitive_career::JobPosting,
        now_ms: i64,
    ) -> Result<cognitive_career::PreparedApplication, ContractError> {
        use cognitive_career::*;
        let profile = self.store.candidate_profile(profile_id)?;
        let resume = build_tailored_resume(job, &profile);
        let snapshot = ApplicationSnapshot::freeze(job, &profile, &resume)?;
        let result = PreparedApplication {
            fit: evaluate_fit(job, &profile),
            form_plan: plan_form_fill(job, &profile, &resume),
            snapshot,
        };
        self.store.save_application_snapshot(profile_id, &result.snapshot, now_ms)?;
        Ok(result)
    }

    pub fn prepare_interview_brief(
        &mut self,
        snapshot_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_career::InterviewBrief, ContractError> {
        let snapshot = self.store.application_snapshot(snapshot_id)?;
        let brief = cognitive_career::prepare_interview_brief(&snapshot);
        self.store.save_interview_brief(&brief, now_ms)?;
        Ok(brief)
    }

    pub fn open(db_path: &Path, policy_config: PolicyConfig) -> Result<Self, ContractError> {
        if let Some(root_parent) = policy_config.sandbox_root.parent() {
            if !root_parent.as_os_str().is_empty() {
                std::fs::create_dir_all(root_parent)
                    .map_err(|e| ContractError::Storage(format!("mkdir sandbox parent: {e}")))?;
            }
        }
        std::fs::create_dir_all(&policy_config.sandbox_root)
            .map_err(|e| ContractError::Storage(format!("mkdir sandbox root: {e}")))?;

        let store = DurableStore::open(db_path)?;
        let policy = PolicyEngine::new(policy_config);
        Ok(Self { store, policy, classical_dream_evaluation: None })
    }

    pub fn configure_classical_dream(
        &mut self,
        evaluation: ClassicalDreamEvaluation,
    ) -> Result<(), ContractError> {
        evaluation.validate()?;
        self.classical_dream_evaluation = Some(evaluation);
        Ok(())
    }

    pub fn tick_classical_dream(
        &mut self,
        now_ms: i64,
    ) -> Result<Option<cognitive_memory::classical_dream::ConsumedClassicalDream>, ContractError> {
        let Some(evaluation) = &self.classical_dream_evaluation else {
            return Ok(None);
        };
        self.store.tick_classical_dream(evaluation, now_ms)
    }

    pub fn policy(&self) -> &PolicyEngine {
        &self.policy
    }

    pub fn store(&self) -> &DurableStore {
        &self.store
    }

    pub fn store_mut(&mut self) -> &mut DurableStore {
        &mut self.store
    }

    /// Production scheduling admission guard (`SEC-11`, `SEC-12`): fails closed before
    /// dispatching work when worker clock drift exceeds budget or free storage drops below floor.
    pub fn admit_worker_schedule(
        &self,
        reported_clock_ms: i64,
        controller_now_ms: i64,
        free_storage_bytes: u64,
        min_storage_bytes: u64,
        max_clock_drift_ms: i64,
    ) -> Result<(), ContractError> {
        let drift_ms = (reported_clock_ms - controller_now_ms).abs();
        if drift_ms > max_clock_drift_ms {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "clock_drift_exceeds_budget: drift={drift_ms}ms > max={max_clock_drift_ms}ms"
                ),
            });
        }
        if free_storage_bytes < min_storage_bytes {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "storage_pressure_below_floor: free={free_storage_bytes}B < min={min_storage_bytes}B"
                ),
            });
        }
        Ok(())
    }

    pub fn revoke_action(&mut self, action: ActionType) {
        self.policy.revoke_action(action);
    }

    pub fn grant_action(&mut self, action: ActionType) {
        self.policy.grant_action(action);
    }

    pub fn set_global_pause(
        &mut self,
        paused: bool,
        reason: Option<&str>,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.store.set_global_pause(paused, reason, now_ms)
    }

    pub fn revoke_approval(
        &mut self,
        approval_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.store.revoke_approval(approval_id, reason, now_ms)
    }

    pub fn submit_note_goal(
        &mut self,
        request_id: &str,
        owner: &str,
        scope: &str,
        note_path: &Path,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        let input_bytes = std::fs::read(note_path).map_err(|e| {
            ContractError::Storage(format!("read note '{}': {e}", note_path.display()))
        })?;
        let req = SubmitGoalRequest {
            request_id: request_id.to_string(),
            owner: owner.to_string(),
            scope: scope.to_string(),
            goal_kind: "classify_note".to_string(),
            input_ref: note_path.to_string_lossy().into_owned(),
            input_bytes,
            priority: 50,
        };
        self.store.submit_goal(&req, now_ms)
    }

    pub fn submit_goal_request(
        &mut self,
        req: &SubmitGoalRequest,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        self.store.submit_goal(req, now_ms)
    }

    /// Phase 1 slice A: thread owner message -> durable cognitive goal/task.
    /// Phase 1 slice B: `mode` is the request mode (`ask` / `research` /
    /// `work` / `automate` / `learn` / `auto`); unknown modes are rejected
    /// by the store, `automate`/`learn` are stored and failed closed by the
    /// worker (the send endpoint rejects them at intake).
    pub fn submit_thread_message_task(
        &mut self,
        thread_id: &str,
        content: &str,
        idempotency_key: &str,
        mode: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::workspace_ui::ThreadMessageTaskOutcome, ContractError> {
        self.store
            .submit_thread_message_task(thread_id, content, idempotency_key, mode, now_ms)
    }

    /// Phase 1 slice B: resolves the thread, mode, history, and retrieval
    /// for a `thread_message` task the worker has claimed.
    pub fn get_thread_reply_context(
        &mut self,
        task_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ThreadReplyContext, ContractError> {
        self.store.get_thread_reply_context(task_id, now_ms)
    }

    /// Phase 1 slice B: persists a worker-generated assistant reply to its
    /// thread and completes the `thread_message` task (one store
    /// transaction), then records the experience episode like the other
    /// completion paths.
    pub fn complete_thread_reply(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        completion: &cognitive_contracts::ThreadReplyCompletion,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        let summary =
            self.store
                .complete_thread_reply(task_id, lease_generation, completion, now_ms)?;
        self.auto_capture_task_episode(
            &summary,
            task_id,
            lease_generation,
            "verified_success",
            &completion.backend_id,
            &format!(
                "Assistant reply appended to thread ({} chars)",
                completion.reply_text.chars().count()
            ),
            now_ms,
        );
        // Phase 1 slice D: metacognitive telemetry for thread replies in
        // their own category (`thread_reply`), never `note_classification`.
        // Uses the strict bound recorder (DEF-010): every binding field is
        // validated against the completed tasks row (scope, lease
        // generation, lease worker, backend id, reply digest), and a
        // lost-ack replay is rejected as a duplicate -- both rejections are
        // ignored here, mirroring `complete_verified`, because the reply is
        // already durable and the completion must not fail after the fact.
        // No bound record is possible when the task was never leased
        // (`lease_worker_id` is NULL); that case is skipped, not faked.
        if let Ok(Some(worker_id)) = self.store.task_lease_worker_id(task_id) {
            let _ = self.store.record_verified_telemetry_bound(
                &cognitive_memory::metacognition_store::TrustedTelemetryBinding {
                    task_id: task_id.to_string(),
                    scope: summary.scope.clone(),
                    lease_generation,
                    worker_id,
                    model_id: completion.backend_id.clone(),
                    artifact_digest_sha256: cognitive_contracts::sha256_hex(
                        completion.reply_text.as_bytes(),
                    ),
                    task_category: cognitive_contracts::THREAD_REPLY_TASK_CATEGORY.to_string(),
                    strategy: "chat_reply".to_string(),
                    predicted_confidence: 0.85,
                    verified_correct: true,
                    tokens_used: 0,
                    latency_ms: 0,
                },
                now_ms,
            );
        }
        Ok(summary)
    }

    /// Phase 1 slice B: appends an assistant message to a task's thread
    /// without completing the task (outcome note after an executable
    /// contract ran and completed through its own path).
    pub fn append_thread_reply_message(
        &mut self,
        task_id: &str,
        content: &str,
        backend_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ThreadReplyMessage, ContractError> {
        self.store
            .append_thread_reply_message(task_id, content, backend_id, now_ms)
    }

    /// Phase 2 slice A: owner-submitted task through the existing
    /// executive (`submit_goal`: goal + queued task + history + outbox in
    /// one transaction). Only `classify_note` is accepted: the
    /// executive's single non-chat action type is note classification
    /// (`WriteClassificationArtifact`), so any other kind would queue a
    /// task no worker can ever complete honestly. The input is inline
    /// text, so the worker classifies the submitted bytes directly
    /// (no file read); `input_ref` is only the human-readable label.
    pub fn create_task(
        &mut self,
        req: &cognitive_contracts::ops::CreateTaskRequest,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::TaskListItem, ContractError> {
        if req.title.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "task title must not be empty".into(),
            ));
        }
        if req.input_text.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "task input_text must not be empty".into(),
            ));
        }
        if req.goal_kind != "classify_note" {
            return Err(ContractError::InvalidState(format!(
                "goal_kind '{}' is not executable: only 'classify_note' tasks can be created until routines/tools land (Phase 3)",
                req.goal_kind
            )));
        }
        let summary = self.store.submit_goal(
            &SubmitGoalRequest {
                request_id: req.request_id.clone(),
                owner: "owner".to_string(),
                scope: req.scope.clone(),
                goal_kind: req.goal_kind.clone(),
                input_ref: req
                    .input_ref
                    .clone()
                    .unwrap_or_else(|| req.title.clone()),
                input_bytes: req.input_text.clone().into_bytes(),
                priority: req.priority,
            },
            now_ms,
        )?;
        self.store.get_task(&summary.task_id)
    }

    /// Phase 1 slice A: owner-initiated task cancellation (RQ-29).
    pub fn cancel_task(
        &mut self,
        task_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<TaskCancelOutcome, ContractError> {
        self.store.cancel_task(task_id, reason, now_ms)
    }

    /// Phase 1 slice D: cooperative-cancellation probe for the worker --
    /// whether the task has been owner-cancelled. Read-only; unknown tasks
    /// are `NotFound`.
    pub fn is_task_cancelled(&mut self, task_id: &str) -> Result<bool, ContractError> {
        Ok(self.store.task_status(task_id)? == TaskStatus::Cancelled)
    }

    pub fn query_goal(&self, goal_id: &str) -> Result<GoalSummary, ContractError> {
        self.store.get_goal_summary(goal_id)
    }

    /// The single production lease-claim entry point (H-01): every claim — live HTTP
    /// (`POST /v1/leases/claim`), remote worker, and in-process single-node worker — is
    /// admitted here, through the capability- and protocol-gated contract
    /// (`claim_next_task_for_registered_worker`), which revalidates registration, protocol
    /// version, heartbeat freshness, `model_ready` (M-12 No-LLM-aware), revocation, and
    /// capability matching at claim time. There is no second production claim path.
    pub fn claim_next_task(
        &mut self,
        worker_id: &str,
        lease_duration_ms: i64,
        now_ms: i64,
    ) -> Result<Option<LeasedTask>, ContractError> {
        self.store
            .claim_next_task_for_registered_worker(worker_id, lease_duration_ms, now_ms)
    }

    pub fn expire_stale_leases(&mut self, now_ms: i64) -> Result<usize, ContractError> {
        self.store.expire_stale_leases(now_ms)
    }

    pub fn heartbeat(
        &mut self,
        task_id: &str,
        attempt_id: &str,
        lease_generation: i64,
        checkpoint: &str,
        extend_ms: i64,
        now_ms: i64,
    ) -> Result<i64, ContractError> {
        self.store.heartbeat(
            task_id,
            attempt_id,
            lease_generation,
            checkpoint,
            extend_ms,
            now_ms,
        )
    }

    /// Evaluates proposal against deterministic System 0 policy. On denial or active global pause,
    /// moves the task into `Blocked` with an operator-visible reason before returning the error.
    pub fn authorize_action(
        &mut self,
        proposal: &ProposedAction,
        now_ms: i64,
    ) -> Result<IssuedApproval, ContractError> {
        if let Err(err) = self
            .store
            .check_goal_budget_not_exhausted(&proposal.args.goal_id)
        {
            let reason = err.to_string();
            let _ = self.store.transition_task_terminal_or_blocked(
                &proposal.task_id,
                proposal.lease_generation,
                TaskStatus::Blocked,
                &reason,
                None,
                now_ms,
            );
            return Err(err);
        }
        let pause_reason = self.store.global_pause_reason()?;
        match self
            .policy
            .evaluate_proposal(pause_reason.as_deref(), proposal)
        {
            Ok(ttl_ms) => self.store.record_issued_approval(proposal, ttl_ms, now_ms),
            Err(err) => {
                let reason = err.to_string();
                let _ = self.store.transition_task_terminal_or_blocked(
                    &proposal.task_id,
                    proposal.lease_generation,
                    TaskStatus::Blocked,
                    &reason,
                    None,
                    now_ms,
                );
                Err(err)
            }
        }
    }

    /// Revalidates approval, revocation, and global pause immediately prior to tool execution (§8.2).
    pub fn revalidate_before_dispatch(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        approval_id: &str,
        expected_action_digest: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        match self.store.revalidate_and_consume_approval(
            task_id,
            lease_generation,
            approval_id,
            expected_action_digest,
            &self.policy.config().allowed_actions,
            now_ms,
        ) {
            Ok(()) => Ok(()),
            Err(err) => {
                if matches!(
                    err,
                    ContractError::GlobalPauseActive { .. } | ContractError::ApprovalInvalid { .. } | ContractError::PolicyDenied { .. }
                ) {
                    let reason = err.to_string();
                    let _ = self.store.transition_task_terminal_or_blocked(
                        task_id,
                        lease_generation,
                        TaskStatus::Blocked,
                        &reason,
                        None,
                        now_ms,
                    );
                }
                Err(err)
            }
        }
    }

    fn auto_capture_task_episode(
        &mut self,
        summary: &GoalSummary,
        task_id: &str,
        lease_generation: i64,
        outcome_class: &str,
        evidence_sha256: &str,
        detail: &str,
        now_ms: i64,
    ) {
        let Ok(st) = self.store.evolution_status() else {
            return;
        };
        if st.evolution_paused || st.global_pause_active {
            return;
        }
        let scope = self
            .store
            .get_goal_scope(&summary.goal_id)
            .unwrap_or_else(|_| "personal".into());
        let _ = self.store.record_experience_episode(
            &cognitive_memory::evolution::ExperienceEpisodeInput {
                source_event_key: format!("task:{task_id}:gen{lease_generation}:{outcome_class}"),
                goal_id: Some(summary.goal_id.clone()),
                task_id: Some(task_id.to_string()),
                scope,
                outcome_class: outcome_class.to_string(),
                evidence_sha256: evidence_sha256.to_string(),
                summary: detail.to_string(),
            },
            now_ms,
        );
    }

    pub fn complete_verified(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        evidence: &VerifiedEffectEvidence,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        let workbook = match self.store.completion_workbook_input(task_id, evidence)? {
            Some((input, source_digest, cognitive_memory::CompletionWorkbookKind::Builtin)) => {
                Some(build_completion_workbook(&input, source_digest, task_id)?)
            }
            Some((input, source_digest, cognitive_memory::CompletionWorkbookKind::SynthesizedProgram { program_digest })) => {
                let (program_json, digest) = self.store.synthesized_program_json(
                    cognitive_contracts::SYNTH_TABLE_CAPABILITY,
                )?;
                if digest != program_digest {
                    return Err(ContractError::PolicyDenied { reason: "synthesized program digest changed between dispatch and publication".into() });
                }
                let program = cognitive_cognition::bounded_synthesis::program_from_digest_bound_json(
                    &program_json, &digest,
                )?;
                Some(build_normalized_completion_workbook(
                    &input, source_digest, task_id, &program, &program_digest,
                )?)
            }
            None => None,
        };
        if workbook.is_none()
            && (evidence.backend_id.contains(":builtin-table-v1:")
                || evidence.backend_id.starts_with("asda_skill:expense_table_normalize_to_xlsx:"))
        {
            return Err(ContractError::PolicyDenied { reason: "missing approved workbook input".into() });
        }
        let summary = self.store.complete_task_with_workbook(
            task_id, lease_generation, evidence, workbook.as_ref(), now_ms,
        )?;
        self.auto_capture_task_episode(
            &summary,
            task_id,
            lease_generation,
            "verified_success",
            &evidence.artifact_sha256,
            &format!("Verified task completion (artifact={})", evidence.artifact_path),
            now_ms,
        );
        // §13 Trusted execution provenance: automatically persist verified metacognitive telemetry
        // from the controller's own verified completion rather than relying on manual HTTP POSTs.
        let backend_id = summary
            .backend_id
            .clone()
            .unwrap_or_else(|| "unknown".into());
        let is_deterministic = backend_id.starts_with("deterministic_rule:")
            || backend_id.starts_with("learned_skill:");
        let strategy = if backend_id.starts_with("learned_skill:") {
            "skill_reuse"
        } else if backend_id.starts_with("deterministic_rule:") {
            "deterministic_rule"
        } else {
            "lightweight_direct"
        };
        let _ = self.store.record_metacognitive_outcome_with_dream_bridge(
            &cognitive_memory::metacognition_store::RecordMetacognitiveOutcomeRequest {
                task_id: task_id.to_string(),
                scope: summary.scope.clone(),
                task_category: "note_classification".into(),
                model_id: backend_id,
                strategy: strategy.into(),
                predicted_confidence: if is_deterministic { 0.99 } else { 0.85 },
                verified_correct: true,
                tokens_used: 0,
                latency_ms: 0,
                revision_outcome: "none".into(),
                error_class: "none".into(),
            },
            false,
            now_ms,
        );
        Ok(summary)
    }

    pub fn report_malformed_inference(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        reason: &str,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        let summary = self.store.transition_task_terminal_or_blocked(
            task_id,
            lease_generation,
            TaskStatus::Failed,
            reason,
            None,
            now_ms,
        )?;
        self.auto_capture_task_episode(
            &summary,
            task_id,
            lease_generation,
            "failed",
            &cognitive_contracts::sha256_hex(reason.as_bytes()),
            &format!("Task failed: {reason}"),
            now_ms,
        );
        Ok(summary)
    }

    pub fn report_ambiguous_effect(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        effect_key: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        let summary = self.store.transition_task_terminal_or_blocked(
            task_id,
            lease_generation,
            TaskStatus::UnknownOutcome,
            reason,
            Some(effect_key),
            now_ms,
        )?;
        self.auto_capture_task_episode(
            &summary,
            task_id,
            lease_generation,
            "unknown_outcome",
            &cognitive_contracts::sha256_hex(effect_key.as_bytes()),
            &format!("Ambiguous external effect ({effect_key}): {reason}"),
            now_ms,
        );
        Ok(summary)
    }

    /// Lists all currently active promoted `evolution_candidates` (prompts and skills)
    /// along with their verified `content_json`, using existing `DurableStore` queries.
    pub fn list_active_evolution_candidates(
        &self,
    ) -> Result<Vec<cognitive_api::workspace_api::ActiveCandidateSummary>, ContractError> {
        let candidates = self.store.list_evolution_candidates(None)?;
        let mut seen = std::collections::BTreeSet::new();
        let mut active = Vec::new();
        for cand in candidates {
            if cand.status != "active" {
                continue;
            }
            let key = (cand.kind.clone(), cand.scope.clone(), cand.name.clone());
            if !seen.insert(key) {
                continue;
            }
            if let Some((view, content_json)) = self
                .store
                .get_active_evolution_candidate(&cand.kind, &cand.scope, &cand.name)?
            {
                active.push(cognitive_api::workspace_api::ActiveCandidateSummary {
                    candidate_id: view.candidate_id,
                    kind: view.kind,
                    scope: view.scope,
                    name: view.name,
                    version: view.version,
                    digest_sha256: view.artifact_digest_sha256,
                    content_json,
                });
            }
        }
        Ok(active)
    }
}

/// Build the completion workbook for a bounded-synthesized normalizer: the frozen
/// task table is extracted, the digest-bound program is applied (abstention fails
/// the completion honestly instead of publishing a partial table), and the
/// normalized rows are encoded and independently verified exactly like the builtin.
fn build_normalized_completion_workbook(
    input: &[u8], source_digest: String, task_id: &str,
    program: &cognitive_cognition::bounded_synthesis::Program, program_digest: &str,
) -> Result<cognitive_memory::workbook::Workbook, ContractError> {
    use cognitive_cognition::bounded_synthesis::apply_program;
    use cognitive_tools::{asda_vertical_slice as table, public_research::verify_xlsx_independently_with_python};
    let text = std::str::from_utf8(input)
        .map_err(|_| ContractError::InvalidState("invalid workbook input encoding".into()))?;
    let (_, body) = text.split_once('\n').filter(|(header, _)| header.trim_end_matches('\r') == "asda:table_to_xlsx")
        .ok_or_else(|| ContractError::InvalidState("invalid frozen workbook request".into()))?;
    let body: String = body
        .lines()
        .filter(|line| !line.trim_start().starts_with("normalize:"))
        .collect::<Vec<_>>()
        .join("\n");
    let rows = table::extract_pipe_or_csv_table(&body)?;
    let outcome = apply_program(program, &rows)?;
    let normalized = outcome.table;
    let provenance = format!("task:{task_id}|input:{source_digest}|program:{program_digest}");
    let bytes = table::build_typed_xlsx_from_rows("ExtractedTable", &provenance, &normalized)?;
    if bytes.len() > 524_288 {
        return Err(ContractError::PolicyDenied { reason: "workbook publication exceeds 512 KiB".into() });
    }
    let verified = verify_xlsx_independently_with_python(&bytes, &[])?;
    let header = format!("Provenance: {provenance}");
    let expected = ["Sheet: ExtractedTable", header.as_str()].into_iter()
        .chain(normalized.iter().flatten().map(|cell| cell.trim()).filter(|cell| !cell.is_empty()));
    if verified.sheet_count != 1 || verified.recovered_cells.iter().map(String::as_str).ne(expected) {
        return Err(ContractError::SandboxViolation("independent workbook values differ from the normalized table".into()));
    }
    Ok(cognitive_memory::workbook::Workbook::new(
        &bytes, source_digest, program_digest.to_string(),
        verified.recovered_cells.len(),
    ))
}

fn build_completion_workbook(
    input: &[u8], source_digest: String, task_id: &str,
) -> Result<cognitive_memory::workbook::Workbook, ContractError> {
    use cognitive_tools::{asda_vertical_slice as table, public_research::verify_xlsx_independently_with_python};
    let text = std::str::from_utf8(input)
        .map_err(|_| ContractError::InvalidState("invalid workbook input encoding".into()))?;
    let (_, body) = text.split_once('\n').filter(|(header, _)| header.trim_end_matches('\r') == "asda:table_to_xlsx")
        .ok_or_else(|| ContractError::InvalidState("invalid frozen workbook request".into()))?;
    let rows = table::extract_pipe_or_csv_table(body)?;
    let provenance = format!("task:{task_id}|input:{source_digest}");
    let bytes = table::build_typed_xlsx_from_rows("ExtractedTable", &provenance, &rows)?;
    if bytes.len() > 524_288 {
        return Err(ContractError::PolicyDenied { reason: "workbook publication exceeds 512 KiB".into() });
    }
    let verified = verify_xlsx_independently_with_python(&bytes, &[])?;
    let header = format!("Provenance: {provenance}");
    let expected = ["Sheet: ExtractedTable", header.as_str()].into_iter()
        .chain(rows.iter().flatten().map(|cell| cell.trim()).filter(|cell| !cell.is_empty()));
    if verified.sheet_count != 1 || verified.recovered_cells.iter().map(String::as_str).ne(expected) {
        return Err(ContractError::SandboxViolation("independent workbook values differ from the frozen table".into()));
    }
    Ok(cognitive_memory::workbook::Workbook::new(
        &bytes, source_digest, cognitive_contracts::sha256_hex(cognitive_contracts::TABLE_SKILL_RECIPE.as_bytes()),
        verified.recovered_cells.len(),
    ))
}

impl ControllerEndpoint for ControllerService {
    fn claim_next_task(
        &mut self,
        worker_id: &str,
        lease_duration_ms: i64,
        now_ms: i64,
    ) -> Result<Option<LeasedTask>, ContractError> {
        Self::claim_next_task(self, worker_id, lease_duration_ms, now_ms)
    }

    fn heartbeat(
        &mut self,
        task_id: &str,
        attempt_id: &str,
        lease_generation: i64,
        checkpoint: &str,
        extend_ms: i64,
        now_ms: i64,
    ) -> Result<i64, ContractError> {
        Self::heartbeat(
            self,
            task_id,
            attempt_id,
            lease_generation,
            checkpoint,
            extend_ms,
            now_ms,
        )
    }

    fn authorize_action(
        &mut self,
        proposal: &ProposedAction,
        now_ms: i64,
    ) -> Result<IssuedApproval, ContractError> {
        Self::authorize_action(self, proposal, now_ms)
    }

    fn revalidate_before_dispatch(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        approval_id: &str,
        expected_action_digest: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        Self::revalidate_before_dispatch(
            self,
            task_id,
            lease_generation,
            approval_id,
            expected_action_digest,
            now_ms,
        )
    }

    fn complete_verified(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        evidence: &VerifiedEffectEvidence,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        Self::complete_verified(self, task_id, lease_generation, evidence, now_ms)
    }

    fn defer_table_skill(
        &mut self, task_id: &str, attempt_id: &str, generation: i64, now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        if !self.policy.config().allowed_scopes.contains("notes.local")
            || !self.policy.config().allowed_actions.contains("write_classification_artifact")
        {
            return Err(ContractError::PolicyDenied { reason: "table acquisition route disabled".into() });
        }
        self.store.defer_table_skill(task_id, attempt_id, generation, now_ms)
    }

    fn report_malformed_inference(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        reason: &str,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        Self::report_malformed_inference(self, task_id, lease_generation, reason, now_ms)
    }

    fn report_ambiguous_effect(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        effect_key: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        Self::report_ambiguous_effect(self, task_id, lease_generation, effect_key, reason, now_ms)
    }

    fn get_thread_reply_context(
        &mut self,
        task_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ThreadReplyContext, ContractError> {
        Self::get_thread_reply_context(self, task_id, now_ms)
    }

    fn complete_thread_reply(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        completion: &cognitive_contracts::ThreadReplyCompletion,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        Self::complete_thread_reply(self, task_id, lease_generation, completion, now_ms)
    }

    fn append_thread_reply_message(
        &mut self,
        task_id: &str,
        content: &str,
        backend_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ThreadReplyMessage, ContractError> {
        Self::append_thread_reply_message(self, task_id, content, backend_id, now_ms)
    }

    fn is_task_cancelled(&mut self, task_id: &str) -> Result<bool, ContractError> {
        Self::is_task_cancelled(self, task_id)
    }

    fn record_budget_usage(
        &mut self,
        task_id: &str,
        lease_generation: i64,
        steps_delta: u32,
        prompt_tokens_delta: u32,
        completion_tokens_delta: u32,
        wall_ms_delta: u64,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.store
            .record_goal_budget_consumption(
                task_id,
                lease_generation,
                steps_delta,
                prompt_tokens_delta,
                completion_tokens_delta,
                wall_ms_delta,
                now_ms,
            )
            .map(|_| ())
    }
}

impl ControllerHost for ControllerService {
    fn consolidate_world(&mut self, now_ms: i64) -> Result<usize, ContractError> {
        self.store.consolidate_world(now_ms)
    }

    fn tick_standing_notes(&mut self, now_ms: i64) -> Result<Vec<String>, ContractError> {
        self.store.tick_standing_notes(now_ms)
    }


    fn submit_goal_request(
        &mut self,
        req: &SubmitGoalRequest,
        now_ms: i64,
    ) -> Result<GoalSummary, ContractError> {
        Self::submit_goal_request(self, req, now_ms)
    }

    fn query_goal(&self, goal_id: &str) -> Result<GoalSummary, ContractError> {
        Self::query_goal(self, goal_id)
    }

    fn cancel_task(
        &mut self,
        task_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<TaskCancelOutcome, ContractError> {
        Self::cancel_task(self, task_id, reason, now_ms)
    }

    fn create_task(
        &mut self,
        req: &cognitive_contracts::ops::CreateTaskRequest,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::TaskListItem, ContractError> {
        Self::create_task(self, req, now_ms)
    }

    fn list_tasks(
        &self,
        status: Option<TaskStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<cognitive_contracts::ops::TaskListItem>, ContractError> {
        self.store.list_tasks(status, limit, offset)
    }

    fn get_task(&self, task_id: &str) -> Result<cognitive_contracts::ops::TaskListItem, ContractError> {
        self.store.get_task(task_id)
    }

    fn list_commitments(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<cognitive_contracts::ops::CommitmentRecord>, ContractError> {
        self.store.list_commitments(status, limit, offset)
    }

    fn snooze_commitment(
        &mut self,
        commitment_id: &str,
        snooze_ms: i64,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::CommitmentRecord, ContractError> {
        self.store.snooze_commitment(commitment_id, snooze_ms, now_ms)
    }

    fn reschedule_commitment(
        &mut self,
        commitment_id: &str,
        due_local_date: Option<&str>,
        due_at_ms: Option<i64>,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::CommitmentRecord, ContractError> {
        self.store
            .reschedule_commitment(commitment_id, due_local_date, due_at_ms, now_ms)
    }

    fn cancel_commitment(
        &mut self,
        commitment_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::CommitmentRecord, ContractError> {
        self.store.cancel_commitment(commitment_id, now_ms)
    }

    fn list_approvals(
        &self,
        state: Option<&str>,
        limit: i64,
        offset: i64,
        now_ms: i64,
    ) -> Result<Vec<cognitive_contracts::ops::ApprovalRecord>, ContractError> {
        self.store.list_approvals(state, limit, offset, now_ms)
    }

    fn decide_approval(
        &mut self,
        approval_id: &str,
        decision: cognitive_contracts::ops::ApprovalDecision,
        expected_version: Option<i64>,
        current_action_digest: Option<&str>,
        decided_by: &str,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::ApprovalDecisionResult, ContractError> {
        self.store.decide_approval(
            approval_id,
            decision,
            expected_version,
            current_action_digest,
            decided_by,
            now_ms,
        )
    }

    fn set_global_pause(
        &mut self,
        paused: bool,
        reason: Option<&str>,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        Self::set_global_pause(self, paused, reason, now_ms)
    }

    fn health_snapshot(
        &self,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::SystemHealthSnapshot, ContractError> {
        self.store.health_snapshot(now_ms)
    }

    fn register_worker_heartbeat(
        &mut self,
        reg: &cognitive_contracts::ops::WorkerRegistration,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::NodeHealthView, ContractError> {
        self.store.register_worker_heartbeat(reg, now_ms)
    }

    fn capture_inbox_item(
        &mut self,
        req: &cognitive_contracts::ops::CaptureInboxRequest,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::InboxItem, ContractError> {
        self.store.capture_inbox_item(req, now_ms)
    }

    fn list_inbox_items(&self) -> Result<Vec<cognitive_contracts::ops::InboxItem>, ContractError> {
        self.store.list_inbox_items()
    }

    fn confirm_inbox_commitment(
        &mut self,
        req: &cognitive_contracts::ops::ConfirmCommitmentRequest,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::CommitmentRecord, ContractError> {
        self.store.confirm_inbox_commitment(req, now_ms)
    }

    fn complete_commitment(
        &mut self,
        commitment_id: &str,
        outcome_note: &str,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::CommitmentRecord, ContractError> {
        self.store
            .complete_commitment(commitment_id, outcome_note, now_ms)
    }

    fn build_today_view(
        &self,
        owner_timezone: &str,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::TodayView, ContractError> {
        self.store.build_today_view(owner_timezone, now_ms)
    }

    fn build_needs_review_view(
        &self,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::NeedsReviewView, ContractError> {
        self.store.build_needs_review_view(now_ms)
    }

    fn apply_review_decision(
        &mut self,
        decision: &cognitive_contracts::ops::ReviewDecisionRequest,
        now_ms: i64,
    ) -> Result<cognitive_contracts::ops::ReviewDecisionResult, ContractError> {
        self.store.apply_review_decision(decision, now_ms)
    }
}

impl CareerHost for ControllerService {
    fn list_candidate_profiles(&self) -> Result<Vec<CandidateProfileSummary>, ContractError> {
        self.store.list_candidate_profiles()
    }

    fn list_application_snapshots(
        &self,
    ) -> Result<Vec<ApplicationSnapshotSummary>, ContractError> {
        self.store.list_application_snapshots()
    }

    fn list_mock_applications(&self) -> Result<Vec<MockApplicationView>, ContractError> {
        self.store.list_mock_applications()
    }

    fn prepare_career_application(
        &mut self,
        profile_id: &str,
        job: &JobPosting,
        now_ms: i64,
    ) -> Result<PreparedApplication, ContractError> {
        Self::prepare_career_application(self, profile_id, job, now_ms)
    }

    fn start_mock_application(
        &mut self,
        profile_id: &str,
        snapshot_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_career::mock_ats::Draft, ContractError> {
        self.store
            .start_mock_application(profile_id, snapshot_id, now_ms)
    }

    fn inspect_mock_application(&self, id: &str) -> Result<MockApplicationView, ContractError> {
        let (draft, receipt) = self.store.inspect_mock_application(id)?;
        Ok(MockApplicationView { draft, receipt })
    }

    fn decide_mock_application(
        &mut self,
        id: &str,
        expected_version: i64,
        decision: MockDecisionWire,
        now_ms: i64,
    ) -> Result<MockApplicationView, ContractError> {
        let (draft, receipt) = match decision {
            MockDecisionWire::Revise { answers } => self.store.decide_mock_application(
                id,
                expected_version,
                MockDecision::Revise(&answers),
                now_ms,
            )?,
            MockDecisionWire::Approve { preview_sha256 } => self.store.decide_mock_application(
                id,
                expected_version,
                MockDecision::Approve(&preview_sha256),
                now_ms,
            )?,
            MockDecisionWire::Submit { lose_receipt } => self.store.decide_mock_application(
                id,
                expected_version,
                MockDecision::Submit { lose_receipt },
                now_ms,
            )?,
            MockDecisionWire::Reconcile => self.store.decide_mock_application(
                id,
                expected_version,
                MockDecision::Reconcile,
                now_ms,
            )?,
        };
        Ok(MockApplicationView { draft, receipt })
    }

    fn prepare_interview_brief(
        &mut self,
        snapshot_id: &str,
        now_ms: i64,
    ) -> Result<InterviewBrief, ContractError> {
        Self::prepare_interview_brief(self, snapshot_id, now_ms)
    }

    fn record_interview_followup(
        &mut self,
        snapshot_id: &str,
        title: Option<&str>,
        due_local_date: &str,
        timezone: &str,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        self.store
            .record_interview_followup(snapshot_id, title, due_local_date, timezone, now_ms)
    }
}

impl cognitive_api::ExtendedWorkspaceHost for ControllerService {
    fn universal_search(
        &self,
        allowed_scopes: &[&str],
        query: &str,
        limit: usize,
    ) -> Result<Vec<cognitive_memory::ingestion::UniversalSearchHit>, ContractError> {
        self.store.universal_search(allowed_scopes, query, limit)
    }

    fn list_compartments(
        &self,
    ) -> Result<Vec<cognitive_memory::compartments::CompartmentView>, ContractError> {
        self.store.list_compartments()
    }

    fn create_compartment(
        &mut self,
        compartment_id: &str,
        name: &str,
        kind: cognitive_memory::compartments::CompartmentKind,
        scope: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::compartments::CompartmentView, ContractError> {
        self.store
            .create_compartment(compartment_id, name, kind, scope, now_ms)
    }

    fn grant_compartment_read(
        &mut self,
        from_id: &str,
        to_id: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.store.grant_compartment_read(from_id, to_id, now_ms)
    }

    fn revoke_compartment_read(&mut self, from_id: &str, to_id: &str) -> Result<(), ContractError> {
        self.store.revoke_compartment_read(from_id, to_id)
    }

    fn list_connectors(
        &self,
    ) -> Result<Vec<cognitive_memory::compartments::ConnectorView>, ContractError> {
        self.store.list_connectors()
    }

    fn get_connector(
        &self,
        connector_id: &str,
    ) -> Result<cognitive_memory::compartments::ConnectorView, ContractError> {
        self.store.get_connector(connector_id)
    }

    fn install_connector(
        &mut self,
        connector_id: &str,
        kind: &str,
        display_name: &str,
        scopes: &[String],
        token_ref: Option<&str>,
        now_ms: i64,
    ) -> Result<cognitive_memory::compartments::ConnectorView, ContractError> {
        self.store.install_connector(
            connector_id,
            kind,
            display_name,
            scopes,
            token_ref,
            now_ms,
        )
    }

    fn set_connector_enabled(
        &mut self,
        connector_id: &str,
        enabled: bool,
        now_ms: i64,
    ) -> Result<cognitive_memory::compartments::ConnectorView, ContractError> {
        self.store
            .set_connector_enabled(connector_id, enabled, now_ms)
    }

    fn revoke_connector(
        &mut self,
        connector_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::compartments::ConnectorView, ContractError> {
        self.store.revoke_connector(connector_id, now_ms)
    }

    fn list_notifications(
        &self,
        limit: usize,
    ) -> Result<Vec<cognitive_memory::sync_assistant::NotificationView>, ContractError> {
        self.store.list_notifications(limit)
    }

    fn acknowledge_notification(
        &mut self,
        notification_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::sync_assistant::NotificationView, ContractError> {
        self.store.acknowledge_notification(notification_id, now_ms)
    }

    fn dismiss_notification(
        &mut self,
        notification_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::sync_assistant::NotificationView, ContractError> {
        self.store.dismiss_notification(notification_id, now_ms)
    }

    // --- Routines + responsibilities (Phase 3 slice A): thin delegation to
    // the store; the lifecycle rules live in `cognitive-memory::routines`.

    fn create_routine(
        &mut self,
        def: &cognitive_memory::routines::RoutineDefinition,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::RoutineView, ContractError> {
        self.store.create_routine(def, now_ms)
    }

    fn get_routine(
        &self,
        routine_id: &str,
    ) -> Result<cognitive_memory::routines::RoutineView, ContractError> {
        self.store.get_routine(routine_id)
    }

    fn list_routines(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<cognitive_memory::routines::RoutineView>, ContractError> {
        self.store.list_routines(state, limit)
    }

    fn validate_routine(
        &self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::ValidationReport, ContractError> {
        self.store.validate_routine(routine_id, now_ms)
    }

    fn test_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::FixtureTestReport, ContractError> {
        self.store.test_routine(routine_id, now_ms)
    }

    fn activate_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::RoutineView, ContractError> {
        self.store.activate_routine(routine_id, now_ms)
    }

    fn activate_task_briefing(
        &mut self, id: &str, grant: &cognitive_memory::routines::TaskBriefingActivation, now_ms: i64,
    ) -> Result<cognitive_memory::routines::RoutineView, ContractError> {
        self.store.activate_task_briefing(id, grant, now_ms)
    }

    fn tick_task_briefings(&mut self, now_ms: i64) -> Result<(), ContractError> {
        self.store.tick_task_briefings(now_ms)
    }

    fn pause_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::RoutineView, ContractError> {
        self.store.pause_routine(routine_id, now_ms)
    }

    fn resume_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::RoutineView, ContractError> {
        self.store.resume_routine(routine_id, now_ms)
    }

    fn edit_routine(
        &mut self,
        routine_id: &str,
        def: &cognitive_memory::routines::RoutineDefinition,
        expected_version: Option<i64>,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::RoutineView, ContractError> {
        self.store.edit_routine(routine_id, def, expected_version, now_ms)
    }

    fn list_routine_versions(
        &self,
        routine_id: &str,
    ) -> Result<Vec<cognitive_memory::routines::RoutineVersionView>, ContractError> {
        self.store.list_routine_versions(routine_id)
    }

    fn run_routine_now(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::RoutineRunView, ContractError> {
        self.store.run_routine_now(routine_id, now_ms)
    }

    fn list_routine_runs(
        &self,
        routine_id: &str,
        limit: usize,
    ) -> Result<Vec<cognitive_memory::routines::RoutineRunView>, ContractError> {
        self.store.list_routine_runs(routine_id, limit)
    }

    fn cancel_routine_run(
        &mut self,
        routine_id: &str,
        run_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::RoutineRunView, ContractError> {
        self.store.cancel_routine_run(routine_id, run_id, now_ms)
    }

    fn disable_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::RoutineView, ContractError> {
        self.store.disable_routine(routine_id, now_ms)
    }

    fn delete_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::DeletionReceipt, ContractError> {
        self.store.delete_routine(routine_id, now_ms)
    }

    fn send_automate_draft(
        &mut self,
        thread_id: &str,
        content: &str,
        idempotency_key: &str,
        now_ms: i64,
    ) -> Result<(cognitive_memory::workspace_ui::ConversationMessageView, String, bool), ContractError> {
        self.store.send_automate_draft(thread_id, content, idempotency_key, now_ms)
    }

    fn create_responsibility(
        &mut self,
        def: &cognitive_memory::routines::RoutineDefinition,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::ResponsibilityView, ContractError> {
        self.store.create_responsibility(def, now_ms)
    }

    fn get_responsibility(
        &self,
        responsibility_id: &str,
    ) -> Result<cognitive_memory::routines::ResponsibilityView, ContractError> {
        self.store.get_responsibility(responsibility_id)
    }

    fn list_responsibilities(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<cognitive_memory::routines::ResponsibilityView>, ContractError> {
        self.store.list_responsibilities(state, limit)
    }

    fn validate_responsibility(
        &self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::ValidationReport, ContractError> {
        self.store.validate_responsibility(responsibility_id, now_ms)
    }

    fn activate_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::ResponsibilityView, ContractError> {
        self.store.activate_responsibility(responsibility_id, now_ms)
    }

    fn activate_responsibility_followup(&mut self, id: &str,
        grant: &cognitive_memory::routines::ResponsibilityFollowupActivation, now_ms: i64)
        -> Result<cognitive_memory::routines::ResponsibilityView, ContractError> {
        self.store.activate_responsibility_followup(id,grant,now_ms)
    }

    fn tick_responsibility_followups(&mut self, now_ms: i64) -> Result<(), ContractError> {
        self.store.tick_responsibility_followups(now_ms)
    }

    fn pause_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::ResponsibilityView, ContractError> {
        self.store.pause_responsibility(responsibility_id, now_ms)
    }

    fn resume_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::ResponsibilityView, ContractError> {
        self.store.resume_responsibility(responsibility_id, now_ms)
    }

    fn complete_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::ResponsibilityView, ContractError> {
        self.store.complete_responsibility(responsibility_id, now_ms)
    }

    fn disable_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::ResponsibilityView, ContractError> {
        self.store.disable_responsibility(responsibility_id, now_ms)
    }

    fn edit_responsibility(
        &mut self,
        responsibility_id: &str,
        def: &cognitive_memory::routines::RoutineDefinition,
        expected_version: Option<i64>,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::ResponsibilityView, ContractError> {
        self.store.edit_responsibility(responsibility_id, def, expected_version, now_ms)
    }

    fn list_responsibility_versions(
        &self,
        responsibility_id: &str,
    ) -> Result<Vec<cognitive_memory::routines::ResponsibilityVersionView>, ContractError> {
        self.store.list_responsibility_versions(responsibility_id)
    }

    fn delete_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::routines::DeletionReceipt, ContractError> {
        self.store.delete_responsibility(responsibility_id, now_ms)
    }

    fn list_threads(
        &self,
        scope: Option<&str>,
        include_archived: bool,
    ) -> Result<Vec<cognitive_memory::workspace_ui::ConversationThreadView>, ContractError> {
        self.store.list_threads(scope, include_archived)
    }

    fn create_thread(
        &mut self,
        thread_id: &str,
        scope: &str,
        title: &str,
        model_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::workspace_ui::ConversationThreadView, ContractError> {
        self.store
            .create_thread(thread_id, scope, title, model_id, now_ms)
    }

    fn append_thread_message(
        &mut self,
        thread_id: &str,
        role: &str,
        content: &str,
        model_id: Option<&str>,
        now_ms: i64,
    ) -> Result<cognitive_memory::workspace_ui::ConversationMessageView, ContractError> {
        self.store
            .append_thread_message(thread_id, role, content, model_id, now_ms)
    }

    fn get_thread_messages(
        &self,
        thread_id: &str,
    ) -> Result<Vec<cognitive_memory::workspace_ui::ConversationMessageView>, ContractError> {
        self.store.get_thread_messages(thread_id)
    }

    fn branch_thread(
        &mut self,
        parent_thread_id: &str,
        message_id: &str,
        new_thread_id: &str,
        title: Option<&str>,
        now_ms: i64,
    ) -> Result<
        (
            cognitive_memory::workspace_ui::ConversationThreadView,
            cognitive_memory::workspace_ui::ThreadBranchView,
        ),
        ContractError,
    > {
        self.store
            .branch_thread(parent_thread_id, message_id, new_thread_id, title, now_ms)
    }

    fn get_thread_branch(
        &self,
        thread_id: &str,
    ) -> Result<Option<cognitive_memory::workspace_ui::ThreadBranchView>, ContractError> {
        self.store.get_thread_branch(thread_id)
    }

    fn submit_thread_message_task(
        &mut self,
        thread_id: &str,
        content: &str,
        idempotency_key: &str,
        mode: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::workspace_ui::ThreadMessageTaskOutcome, ContractError> {
        self.store
            .submit_thread_message_task(thread_id, content, idempotency_key, mode, now_ms)
    }

    fn lookup_world_fact(
        &self,
        scope: &str,
        subject: &str,
        relation: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::world::WorldAnswer, ContractError> {
        self.store.world_answer(scope, subject, relation, now_ms)
    }

    fn search_memory_scoped(
        &self,
        query: &str,
        allowed_scopes: &[&str],
        now_ms: i64,
        limit: usize,
    ) -> Result<Vec<cognitive_memory::RetrievedMemory>, ContractError> {
        self.store
            .search_memory_scoped(query, allowed_scopes, false, now_ms, limit)
    }

    fn record_owner_fact(
        &mut self,
        fact: &cognitive_memory::world::FactInput,
        replaces: Option<&str>,
        now_ms: i64,
    ) -> Result<String, ContractError> {
        self.store.record_owner_fact(fact, replaces, now_ms)
    }

    fn forget_owner_fact(
        &mut self,
        record_id: &str,
        now_ms: i64,
    ) -> Result<Vec<String>, ContractError> {
        self.store.forget_owner_fact(record_id, now_ms)
    }

    fn list_workspace_artifacts(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<cognitive_memory::workspace_ui::WorkspaceArtifactView>, ContractError> {
        self.store.list_workspace_artifacts(scope)
    }

    fn recent_dashboard_goals(&self) -> Result<Vec<GoalSummary>, ContractError> {
        self.store.recent_dashboard_goals()
    }

    fn list_dashboard_workbooks(
        &self, scope: Option<&str>,
    ) -> Result<Vec<cognitive_memory::workbook::WorkbookListing>, ContractError> {
        self.store.list_dashboard_workbooks(scope)
    }

    fn read_downloadable_workbook(
        &self, artifact_id: &str, scope: &str, revision: i64, digest: &str,
    ) -> Result<Vec<u8>, ContractError> {
        let item = self.store.get_workspace_artifact(artifact_id)?;
        if item.scope != scope || item.version != revision || item.content_sha256 != digest {
            return Err(ContractError::NotFound("verified workbook revision in scope".into()));
        }
        let workbook = self.store.workspace_workbook(artifact_id, scope)?;
        if workbook.sha256 != digest {
            return Err(ContractError::NotFound("verified workbook revision in scope".into()));
        }
        workbook.bytes()
    }

    fn save_workspace_artifact(
        &mut self,
        artifact_id: &str,
        scope: &str,
        title: &str,
        format: &str,
        content: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::workspace_ui::WorkspaceArtifactView, ContractError> {
        self.store
            .save_workspace_artifact(artifact_id, scope, title, format, content, now_ms)
    }

    fn verify_workspace_artifact(
        &mut self,
        artifact_id: &str,
        expected_sha256: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::workspace_ui::WorkspaceArtifactView, ContractError> {
        self.store
            .verify_workspace_artifact(artifact_id, expected_sha256, now_ms)
    }

    fn list_workflow_versions(
        &self,
    ) -> Result<Vec<cognitive_memory::automation::WorkflowVersionView>, ContractError> {
        self.store.list_workflow_versions()
    }

    fn get_workflow_definition(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> Result<cognitive_cognition::WorkflowDefinition, ContractError> {
        self.store.get_workflow_definition(workflow_id, version)
    }

    fn save_workflow_version(
        &mut self,
        def: &cognitive_cognition::WorkflowDefinition,
        now_ms: i64,
    ) -> Result<cognitive_memory::automation::WorkflowVersionView, ContractError> {
        self.store.save_workflow_version(def, now_ms)
    }

    fn test_workflow_version(
        &mut self,
        workflow_id: &str,
        version: i64,
        fixture_ctx: &std::collections::BTreeMap<String, String>,
        now_ms: i64,
    ) -> Result<cognitive_cognition::WorkflowDryRunReport, ContractError> {
        self.store
            .test_workflow_version(workflow_id, version, fixture_ctx, now_ms)
    }

    fn activate_workflow_version(
        &mut self,
        workflow_id: &str,
        version: i64,
        now_ms: i64,
    ) -> Result<cognitive_memory::automation::WorkflowVersionView, ContractError> {
        self.store
            .activate_workflow_version(workflow_id, version, now_ms)
    }

    fn trigger_workflow_run(
        &mut self,
        workflow_id: &str,
        trigger_event_id: &str,
        state_json: &str,
        now_ms: i64,
    ) -> Result<(cognitive_memory::automation::WorkflowRunView, bool), ContractError> {
        self.store
            .trigger_workflow_run(workflow_id, trigger_event_id, state_json, now_ms)
    }

    fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
    ) -> Result<Vec<cognitive_memory::automation::WorkflowRunView>, ContractError> {
        self.store.list_workflow_runs(workflow_id)
    }

    fn list_projects(
        &self,
    ) -> Result<Vec<cognitive_memory::research_and_projects::ProjectBoardView>, ContractError> {
        self.store.list_projects()
    }

    fn create_project(
        &mut self,
        project_id: &str,
        scope: &str,
        name: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::research_and_projects::ProjectBoardView, ContractError> {
        self.store.create_project(project_id, scope, name, now_ms)
    }

    fn add_project_item(
        &mut self,
        item_id: &str,
        project_id: &str,
        title: &str,
        lane: &str,
        goal_id: Option<&str>,
        now_ms: i64,
    ) -> Result<cognitive_memory::research_and_projects::ProjectBoardView, ContractError> {
        self.store
            .add_project_item(item_id, project_id, title, lane, goal_id, now_ms)
    }

    fn move_project_item_lane(
        &mut self,
        item_id: &str,
        new_lane: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.store
            .move_project_item_lane(item_id, new_lane, now_ms)
    }

    fn get_project_board(
        &self,
        project_id: &str,
    ) -> Result<cognitive_memory::research_and_projects::ProjectBoardView, ContractError> {
        self.store.get_project_board(project_id)
    }

    fn ingest_research_source(
        &mut self,
        scope: &str,
        url: &str,
        published_at_ms: i64,
        excerpt: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::research_and_projects::ResearchIngestResult, ContractError> {
        self.store
            .ingest_research_source(scope, url, published_at_ms, excerpt, now_ms)
    }

    fn list_research_sources(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<cognitive_memory::research_and_projects::ResearchSourceSummary>, ContractError> {
        self.store.list_research_sources(scope)
    }

    fn build_cited_research_report(
        &self,
        scope: &str,
        topic: &str,
        claims: &[(String, Option<String>)],
    ) -> Result<cognitive_memory::research_and_projects::CitedResearchReport, ContractError> {
        self.store.build_cited_research_report(scope, topic, claims)
    }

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
    ) -> Result<(), ContractError> {
        self.store.record_decision(
            decision_id,
            scope,
            choice,
            alternatives,
            evidence_refs,
            outcome_note,
            revision_of_id,
            now_ms,
        )
    }

    fn list_decisions(
        &self,
        scope: &str,
    ) -> Result<Vec<cognitive_memory::intelligence_d::DecisionJournalEntry>, ContractError> {
        self.store.list_decisions(scope)
    }

    fn generate_period_review(
        &self,
        scope: &str,
        period: &str,
        timezone: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::research_and_projects::PeriodReviewSummary, ContractError> {
        self.store.generate_period_review(scope, period, timezone, now_ms)
    }

    fn sync_external_connector(
        &mut self,
        connector_id: &str,
        req: &cognitive_api::workspace_api::ConnectorSyncRequest,
        now_ms: i64,
    ) -> Result<serde_json::Value, ContractError> {
        let conn = self.store.get_connector(connector_id)?;
        let cfg = cognitive_connectors::ConnectorHttpConfig {
            connector_id: connector_id.to_string(),
            base_url: req.base_url.clone(),
            allowed_hosts: vec![req.allowed_host.clone()],
            allow_writes: false,
            ..Default::default()
        };
        match conn.kind.as_str() {
            "rss" => {
                let rep = cognitive_connectors::rss::sync_rss_or_atom_feed(
                    &mut self.store,
                    &cfg,
                    &req.path_or_repo,
                    &req.scope,
                    now_ms,
                )?;
                serde_json::to_value(rep).map_err(|e| ContractError::Serialization(e.to_string()))
            }
            "git_forge" => {
                let (owner, repo) = req.path_or_repo.split_once('/').ok_or_else(|| {
                    ContractError::InvalidState(
                        "git_forge path_or_repo must be 'owner/repo'".into(),
                    )
                })?;
                let rep = cognitive_connectors::git_forge::sync_repo_issues(
                    &mut self.store,
                    &cfg,
                    owner.trim(),
                    repo.trim(),
                    &req.scope,
                    now_ms,
                )?;
                serde_json::to_value(rep).map_err(|e| ContractError::Serialization(e.to_string()))
            }
            "home_assistant" => {
                let states = cognitive_connectors::home_assistant::fetch_entity_states(
                    &mut self.store,
                    &cfg,
                    &req.scope,
                    now_ms,
                )?;
                serde_json::to_value(states)
                    .map_err(|e| ContractError::Serialization(e.to_string()))
            }
            "ics" => {
                let tz = req.owner_tz.as_deref().unwrap_or("UTC");
                let rep = cognitive_connectors::caldav::sync_ics_feed(
                    &mut self.store,
                    &cfg,
                    &req.path_or_repo,
                    &req.scope,
                    tz,
                    now_ms,
                )?;
                serde_json::to_value(rep).map_err(|e| ContractError::Serialization(e.to_string()))
            }
            other => Err(ContractError::InvalidState(format!(
                "unsupported external connector kind '{other}'"
            ))),
        }
    }

    fn evolution_status(
        &self,
    ) -> Result<cognitive_memory::evolution::EvolutionStatusView, ContractError> {
        self.store.evolution_status()
    }

    fn set_evolution_pause(
        &mut self,
        paused: bool,
        reason: Option<&str>,
        now_ms: i64,
    ) -> Result<cognitive_memory::evolution::EvolutionStatusView, ContractError> {
        self.store.set_evolution_pause(paused, reason, now_ms)
    }

    fn record_experience_episode(
        &mut self,
        input: &cognitive_memory::evolution::ExperienceEpisodeInput,
        now_ms: i64,
    ) -> Result<(cognitive_memory::evolution::ExperienceEpisodeView, bool), ContractError> {
        self.store.record_experience_episode(input, now_ms)
    }

    fn list_experience_episodes(
        &self,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<cognitive_memory::evolution::ExperienceEpisodeView>, ContractError> {
        self.store.list_experience_episodes(scope, limit)
    }

    fn delete_experience_episode(
        &mut self,
        episode_id: &str,
        now_ms: i64,
    ) -> Result<usize, ContractError> {
        self.store.delete_experience_episode(episode_id, now_ms)
    }

    fn run_micro_dream(
        &mut self,
        req: &cognitive_memory::evolution::MicroDreamRequest,
        now_ms: i64,
    ) -> Result<
        (
            cognitive_memory::evolution::DreamRunView,
            cognitive_memory::evolution::LearningProposalView,
            bool,
        ),
        ContractError,
    > {
        self.store.run_micro_dream(req, now_ms)
    }

    fn cancel_dream_run(
        &mut self,
        run_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::evolution::DreamRunView, ContractError> {
        self.store.cancel_dream_run(run_id, now_ms)
    }

    fn list_dream_runs(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<cognitive_memory::evolution::DreamRunView>, ContractError> {
        self.store.list_dream_runs(scope)
    }

    fn list_learning_proposals(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<cognitive_memory::evolution::LearningProposalView>, ContractError> {
        self.store.list_learning_proposals(scope)
    }

    fn decide_learning_proposal(
        &mut self,
        proposal_id: &str,
        expected_version: i64,
        approve: bool,
        decided_by: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::evolution::ProposalDecisionResult, ContractError> {
        self.store
            .decide_learning_proposal(proposal_id, expected_version, approve, decided_by, now_ms)
    }

    fn register_evolution_candidate(
        &mut self,
        input: &cognitive_memory::evolution_e3::CandidateInput,
        now_ms: i64,
    ) -> Result<cognitive_memory::evolution_e3::EvolutionCandidateView, ContractError> {
        self.store.register_evolution_candidate(input, now_ms)
    }

    fn evaluate_evolution_candidate(
        &mut self,
        candidate_id: &str,
        eval: &cognitive_memory::evolution_e3::CandidateEvalInput,
        now_ms: i64,
    ) -> Result<cognitive_memory::evolution_e3::EvolutionEvaluationView, ContractError> {
        self.store
            .evaluate_evolution_candidate(candidate_id, eval, now_ms)
    }

    fn promote_evolution_candidate(
        &mut self,
        candidate_id: &str,
        expected_digest_sha256: &str,
        eval_id: &str,
        approval_expires_at_ms: i64,
        decided_by: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::evolution_e3::EvolutionPromotionView, ContractError> {
        self.store.promote_evolution_candidate(
            candidate_id,
            expected_digest_sha256,
            eval_id,
            approval_expires_at_ms,
            decided_by,
            now_ms,
        )
    }

    fn rollback_evolution_promotion(
        &mut self,
        promotion_id: &str,
        now_ms: i64,
    ) -> Result<cognitive_memory::evolution_e3::EvolutionPromotionView, ContractError> {
        self.store.rollback_evolution_promotion(promotion_id, now_ms)
    }

    fn list_evolution_candidates(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<cognitive_memory::evolution_e3::EvolutionCandidateView>, ContractError> {
        self.store.list_evolution_candidates(scope)
    }

    fn list_evolution_promotions(
        &self,
    ) -> Result<Vec<cognitive_memory::evolution_e3::EvolutionPromotionView>, ContractError> {
        self.store.list_evolution_promotions()
    }

    fn run_autonomous_micro_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        budget_tokens: i64,
        now_ms: i64,
    ) -> Result<
        (
            cognitive_memory::evolution::DreamRunView,
            cognitive_memory::evolution::LearningProposalView,
            bool,
        ),
        ContractError,
    > {
        self.store
            .run_autonomous_micro_dream(scope, idempotency_key, budget_tokens, now_ms)
    }

    fn get_active_evolution_candidate(
        &self,
        kind: &str,
        scope: &str,
        name: &str,
    ) -> Result<Option<(cognitive_memory::evolution_e3::EvolutionCandidateView, String)>, ContractError>
    {
        self.store
            .get_active_evolution_candidate(kind, scope, name)
    }

    fn diagnose_runtime_faults(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<cognitive_engineering::self_rewrite::FaultCluster>, ContractError> {
        let eps = self.store.list_experience_episodes(scope, 200)?;
        let obs: Vec<cognitive_engineering::self_rewrite::FaultObservation> = eps
            .into_iter()
            .filter(|e| matches!(e.outcome_class.as_str(), "failed" | "blocked" | "unknown_outcome"))
            .map(|e| {
                let err_cls = if e.outcome_class == "unknown_outcome" {
                    "ambiguous_external_effect"
                } else if e.summary.contains("malformed") || e.summary.contains("schema") {
                    "pure_logic_defect"
                } else {
                    "transient_service_down"
                };
                cognitive_engineering::self_rewrite::FaultObservation {
                    component: format!("scope:{}", e.scope),
                    version: "v3".into(),
                    error_class: err_cls.into(),
                    state_transition: e.outcome_class.clone(),
                    outcome_class: e.outcome_class,
                }
            })
            .collect();
        Ok(cognitive_engineering::self_rewrite::cluster_faults_and_diagnose(&obs))
    }

    fn run_consolidation_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        budget_tokens: i64,
        now_ms: i64,
    ) -> Result<
        (
            cognitive_memory::evolution::DreamRunView,
            cognitive_memory::evolution::LearningProposalView,
            bool,
        ),
        ContractError,
    > {
        self.store
            .run_consolidation_dream(scope, idempotency_key, budget_tokens, now_ms)
    }

    fn run_forgetting_compaction_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        max_age_ms: i64,
        now_ms: i64,
    ) -> Result<(cognitive_memory::evolution::DreamRunView, usize, usize), ContractError> {
        self.store
            .run_forgetting_compaction_dream(scope, idempotency_key, max_age_ms, now_ms)
    }

    fn tick_scheduled_dreams(&mut self, now_ms: i64) -> Result<Vec<String>, ContractError> {
        let mut completed = self.store.tick_scheduled_dreams(now_ms)?;
        if let Some(run) = self.tick_classical_dream(now_ms)? {
            if run.dream_status == "completed" {
                completed.push(run.run_id);
            }
        }
        Ok(completed)
    }

    fn metacognition_dashboard_summary(
        &self,
    ) -> Result<cognitive_memory::metacognition_store::MetacognitionDashboardSummary, ContractError>
    {
        self.store.metacognition_dashboard_summary()
    }

    fn record_metacognitive_outcome(
        &mut self,
        req: &cognitive_memory::metacognition_store::RecordMetacognitiveOutcomeRequest,
        now_ms: i64,
    ) -> Result<cognitive_memory::metacognition_store::MetacognitiveRecordView, ContractError> {
        self.store.record_metacognitive_outcome_checked(req, now_ms)
    }

    fn world_model_dashboard_summary(
        &self,
    ) -> Result<cognitive_memory::world_model_wm3::WorldModelDashboardSummary, ContractError> {
        self.store.world_model_dashboard_summary()
    }

    fn load_asda_registry_with_revision(
        &self,
    ) -> Result<(u64, cognitive_cognition::skill_acquisition::SkillAcquisitionRegistry), ContractError> {
        self.store.load_asda_registry_with_revision()
    }

    fn list_active_evolution_candidates(
        &self,
    ) -> Result<Vec<cognitive_api::workspace_api::ActiveCandidateSummary>, ContractError> {
        ControllerService::list_active_evolution_candidates(self)
    }
}
