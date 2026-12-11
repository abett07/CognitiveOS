//! Workstation worker executing leased tasks across isolated inference and sandboxed tools.
//! Operates identically over in-process `ControllerService` or remote `RemoteControllerClient`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cognitive_cognition::{
    assess_task,
    skill_acquisition::{
        SkillAcquisitionRegistry, SkillLifecycleState,
    },
    symbolic_planner::{
        plan_goap_astar, validate_deterministic_plan, DeterministicPlan, GoapPlanRequest,
        SymbolicFact, SymbolicKnowledgeBase, SymbolicRule, TypedAction,
    },
    CognitiveBudget, CognitiveSelfModel, ExecutiveMetaController, MetaAction,
    NaiveBayesTextClassifier, ProgressEvent,
};
use cognitive_contracts::{
    sha256_hex, ActionType, ContractError, ControllerEndpoint, GoalSummary, IssuedApproval,
    LeasedTask, NoteCategory, NoteClassificationOutput, ProposedAction, RetrievedContextItem, ThreadMode,
    ThreadReplyCompletion, ThreadReplyContext, WriteArtifactArgs,
    ACTION_SCHEMA_VERSION, THREAD_MESSAGE_GOAL_KIND,
};
use cognitive_controller::ControllerService;
use cognitive_inference::{
    classify_note_bounded, InferenceBackend, LocalHttpLlamaBackend, TokenUsage,
    ValidatedClassification, STRATA_COMPLETION_TOKENS, STRATA_CONTEXT_TOKENS, STRATA_MAX_NOTE_BYTES,
};
use cognitive_policy::{PolicyConfig, PolicyEngine};
use cognitive_tools::{
    asda_vertical_slice::{
        build_valid_xlsx_from_rows, extract_pipe_or_csv_table, verify_xlsx_with_def004,
    },
    ExecutionFault, WriteClassificationArtifactTool,
};
use serde::{Deserialize, Serialize};

/// An owner-approved, exact-digest-verified deterministic skill loaded from `evolution_candidates`
/// (`status = 'active'`) and consumed directly by `WorkerRuntime` (`§12`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveLearnedSkill {
    pub name: String,
    pub version: i64,
    pub artifact_digest_sha256: String,
    pub match_keyword: String,
    pub output_category: NoteCategory,
}

impl ActiveLearnedSkill {
    /// Parses a verified active `deterministic_note_classifier` skill JSON + digest.
    pub fn from_candidate_json(
        name: &str,
        version: i64,
        artifact_digest_sha256: &str,
        content_json: &str,
    ) -> Result<Self, ContractError> {
        let v: serde_json::Value = serde_json::from_str(content_json)
            .map_err(|e| ContractError::InvalidState(format!("invalid skill json: {e}")))?;
        let kw = v["match_keyword"]
            .as_str()
            .ok_or_else(|| ContractError::InvalidState("missing match_keyword".into()))?
            .to_ascii_lowercase();
        let cat = match v["output_category"].as_str().unwrap_or("") {
            "project" => NoteCategory::Project,
            "reminder" => NoteCategory::Reminder,
            "other" => NoteCategory::Other,
            other => {
                return Err(ContractError::InvalidState(format!(
                    "unsupported skill output_category '{other}'"
                )));
            }
        };
        Ok(Self {
            name: name.to_string(),
            version,
            artifact_digest_sha256: artifact_digest_sha256.to_string(),
            match_keyword: kw,
            output_category: cat,
        })
    }

    pub fn trace_backend_id(&self) -> String {
        let short = &self.artifact_digest_sha256[..12.min(self.artifact_digest_sha256.len())];
        format!("learned_skill:{}:v{}:{short}", self.name, self.version)
    }
}

/// An owner-approved, exact-digest-verified active prompt loaded from `evolution_candidates`
/// (`kind = 'prompt'`, `status = 'active'`) and consumed by `WorkerRuntime` (`DI1`/`DI2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveLearnedPrompt {
    pub name: String,
    pub version: i64,
    pub artifact_digest_sha256: String,
    pub system_prompt: String,
}

impl ActiveLearnedPrompt {
    pub fn from_candidate_json(
        name: &str,
        version: i64,
        artifact_digest_sha256: &str,
        content_json: &str,
    ) -> Result<Self, ContractError> {
        let v: serde_json::Value = serde_json::from_str(content_json)
            .map_err(|e| ContractError::InvalidState(format!("invalid prompt json: {e}")))?;
        let prompt = v["system_prompt"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| ContractError::InvalidState("missing system_prompt".into()))?
            .to_string();
        Ok(Self {
            name: name.to_string(),
            version,
            artifact_digest_sha256: artifact_digest_sha256.to_string(),
            system_prompt: prompt,
        })
    }

    pub fn trace_tag(&self) -> String {
        let short = &self.artifact_digest_sha256[..12.min(self.artifact_digest_sha256.len())];
        format!("prompt:{}:v{}:{short}", self.name, self.version)
    }
}

/// Outcome of a real, durable, 2-step sandboxed composed workflow (`DI5`, `DI-T13/T14`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DurableComposedOutcome {
    pub composition_digest_sha256: String,
    pub normalized_input_path: String,
    pub normalized_input_sha256: String,
    pub goal_summary: GoalSummary,
    pub replayed_idempotently: bool,
}

/// Outcome of deterministic symbolic deduction + GOAP/A* planning in `WorkerRuntime` (`MA5`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoapRuntimeOutcome {
    pub derived_facts_count: usize,
    pub plan: DeterministicPlan,
    pub backend_id: String,
    pub llm_tokens_used: u64,
    pub llm_calls: usize,
}

/// Outcome of executing an active, verified offline ASDA acquired skill in `WorkerRuntime` (`§9`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsdaRuntimeExecutionOutcome {
    pub capability_name: String,
    pub version: String,
    pub skill_digest_sha256: String,
    pub backend_id: String,
    pub output_bytes: Vec<u8>,
    pub verified_cells: usize,
    pub llm_calls: usize,
    pub llm_tokens_used: u64,
}

/// Parse an optional `normalize:<capability>` directive line from a table task body.
/// At most one directive is allowed and the capability name must be a single token.
/// Directive lines are task routing, not table data, and are stripped before extraction.
fn normalize_directive(table_body: &str) -> Result<Option<String>, ContractError> {
    let mut found: Option<String> = None;
    for line in table_body.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("normalize:") else {
            continue;
        };
        let capability = rest.trim();
        if capability.is_empty()
            || capability.chars().any(|c| c.is_whitespace())
            || found.is_some()
        {
            return Err(ContractError::InvalidState(
                "malformed normalize directive in table task".into(),
            ));
        }
        found = Some(capability.to_string());
    }
    Ok(found)
}

/// Remove `normalize:` directive lines so table extraction sees only table rows.
fn strip_normalize_directives(table_body: &str) -> String {
    table_body
        .lines()
        .filter(|line| !line.trim_start().starts_with("normalize:"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Structured output returned by a real local-model `DRM-04` Deep Dream worker call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepDreamInferenceOutput {
    pub kind: String,
    pub claim: String,
    pub supporting_episode_ids: Vec<String>,
    pub confidence: String,
    pub uncertainty: String,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
}

/// Dispatches a `DRM-04` Deep Dream reflection prompt to an OpenAI-compatible **loopback-only**
/// local inference endpoint (`127.0.0.1` / `localhost`), validates strict JSON output, and rejects
/// malformed or non-JSON responses (`§5`, `§17`).
pub fn execute_deep_dream_http(
    endpoint_url: &str,
    model_id: &str,
    scope: &str,
    episode_lines: &[(String, String)],
    timeout_ms: u64,
) -> Result<DeepDreamInferenceOutput, ContractError> {
    let lower = endpoint_url.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://127.0.0.1:") || lower.starts_with("http://localhost:")) {
        return Err(ContractError::PolicyDenied {
            reason: format!("deep_dream_non_loopback_endpoint_denied: {endpoint_url}"),
        });
    }
    if episode_lines.is_empty() {
        return Err(ContractError::InvalidState(
            "deep dream requires >= 1 episode in snapshot".into(),
        ));
    }

    let evidence_block = episode_lines
        .iter()
        .map(|(id, sum)| format!("- [{id}]: {sum}"))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = format!(
        "You are CognitiveOS Deep Dream Processor (scope='{scope}'). \
         Analyze ONLY these recorded episodes and return ONLY valid JSON with keys: \
         {{\"kind\":\"memory_correction_proposal\",\"claim\":\"...\",\"supporting_episode_ids\":[\"...\"],\"confidence\":\"low|medium|high\",\"uncertainty\":\"...\"}}.\n\
         Episodes:\n{evidence_block}"
    );

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_millis(timeout_ms.clamp(500, 60_000)))
        .build()
        .map_err(|e| ContractError::Storage(format!("http client: {e}")))?;

    let resp = client
        .post(endpoint_url)
        .json(&serde_json::json!({
            "model": model_id,
            "messages": [{"role": "user", "content": prompt}],
            "temperature": 0.0,
            "max_tokens": 220,
            "chat_template_kwargs": {"enable_thinking": false}
        }))
        .send()
        .map_err(|e| ContractError::InvalidState(format!("deep_dream_inference_unavailable: {e}")))?;

    if !resp.status().is_success() {
        return Err(ContractError::InvalidState(format!(
            "deep_dream_inference_http_error: {}",
            resp.status()
        )));
    }

    let body: serde_json::Value = resp
        .json()
        .map_err(|e| ContractError::Serialization(format!("deep_dream_invalid_envelope: {e}")))?;
    let raw_content = body["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| ContractError::Serialization("deep_dream_missing_content".into()))?
        .trim();

    let cleaned = if raw_content.starts_with("```") {
        raw_content
            .lines()
            .filter(|l| !l.trim().starts_with("```"))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        raw_content.to_string()
    };

    let parsed: serde_json::Value = serde_json::from_str(cleaned.trim()).map_err(|e| {
        ContractError::Serialization(format!("deep_dream_malformed_model_json: {e}"))
    })?;

    let kind = parsed["kind"]
        .as_str()
        .ok_or_else(|| ContractError::Serialization("deep_dream_missing_kind".into()))?
        .to_string();
    let claim = parsed["claim"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ContractError::Serialization("deep_dream_missing_claim".into()))?
        .to_string();
    let supporting_episode_ids: Vec<String> = parsed["supporting_episode_ids"]
        .as_array()
        .ok_or_else(|| {
            ContractError::Serialization("deep_dream_missing_supporting_episode_ids".into())
        })?
        .iter()
        .filter_map(|v| v.as_str().map(|s| s.to_string()))
        .collect();
    if supporting_episode_ids.is_empty() {
        return Err(ContractError::Serialization(
            "deep_dream_empty_supporting_episode_ids".into(),
        ));
    }

    let confidence = parsed["confidence"].as_str().unwrap_or("low").to_string();
    let uncertainty = parsed["uncertainty"].as_str().unwrap_or("none").to_string();
    let prompt_tokens = body["usage"]["prompt_tokens"].as_i64().unwrap_or(0);
    let completion_tokens = body["usage"]["completion_tokens"].as_i64().unwrap_or(0);

    Ok(DeepDreamInferenceOutput {
        kind,
        claim,
        supporting_episode_ids,
        confidence,
        uncertainty,
        prompt_tokens,
        completion_tokens,
    })
}

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub worker_id: String,
    pub sandbox_root: PathBuf,
    pub lease_duration_ms: i64,
    pub max_schema_repair_attempts: u32,
}

impl WorkerConfig {
    pub fn new(worker_id: impl Into<String>, sandbox_root: PathBuf) -> Self {
        Self {
            worker_id: worker_id.into(),
            sandbox_root,
            lease_duration_ms: 30_000,
            max_schema_repair_attempts: 1,
        }
    }
}

fn check_strata_lease(
    controller: &mut ControllerService,
    lease: &LeasedTask,
    now_ms: i64,
) -> Result<(), ContractError> {
    if let Some(reason) = controller.store().global_pause_reason()? {
        return Err(ContractError::GlobalPauseActive { reason });
    }
    // Check the active attempt, generation and worker revocation without extending the lease.
    controller.heartbeat(
        &lease.task_id,
        &lease.attempt_id,
        lease.lease_generation,
        "strata_lease_checked",
        lease.deadline_ms.saturating_sub(now_ms),
        now_ms,
    )?;
    Ok(())
}

pub struct WorkerRuntime<'a> {
    config: WorkerConfig,
    backend: &'a dyn InferenceBackend,
    escalated_backend: Option<&'a dyn InferenceBackend>,
    fault: ExecutionFault,
    active_skill: Option<ActiveLearnedSkill>,
    active_prompt: Option<ActiveLearnedPrompt>,
    classical_classifier: Option<NaiveBayesTextClassifier>,
    asda_registry: Option<SkillAcquisitionRegistry>,
    meta_self_model: Option<CognitiveSelfModel>,
    meta_budget: CognitiveBudget,
}

impl<'a> WorkerRuntime<'a> {
    pub fn new(config: WorkerConfig, backend: &'a dyn InferenceBackend) -> Self {
        Self {
            config,
            backend,
            escalated_backend: None,
            fault: ExecutionFault::None,
            active_skill: None,
            active_prompt: None,
            classical_classifier: None,
            asda_registry: None,
            meta_self_model: None,
            meta_budget: CognitiveBudget::default(),
        }
    }

    /// Runs the local, single-shot Strata profile for one explicitly selected goal.
    pub fn process_strata_note_once(
        config: WorkerConfig,
        backend: &'a LocalHttpLlamaBackend,
        controller: &mut ControllerService,
        goal_id: &str,
        now_ms: impl Fn() -> i64,
    ) -> Result<Option<GoalSummary>, ContractError> {
        let started = Instant::now();
        let claimed_at = now_ms();
        let wall_clock = now_ms;
        let now_ms = || wall_clock().max(claimed_at.saturating_add(started.elapsed().as_millis() as i64));
        let deadline = started + Duration::from_secs(24);
        let runtime = Self::new(config, backend);
        let Some(lease) = controller.store_mut().claim_selected_note_for_registered_worker(
            &runtime.config.worker_id, goal_id, runtime.config.lease_duration_ms, now_ms(),
        )? else {
            return Ok(None);
        };
        let denied = |reason: &str| ContractError::PolicyDenied { reason: reason.into() };
        let input = lease.input_payload.as_deref()
            .filter(|bytes| bytes.len() <= STRATA_MAX_NOTE_BYTES && sha256_hex(bytes) == lease.input_sha256)
            .ok_or_else(|| denied("Strata requires bounded, digest-verified inline input"))?;
        let note = std::str::from_utf8(input).map_err(|_| denied("Strata note must be UTF-8"))?;
        let assessment = assess_task("note_classification", note, false, false, Vec::new(), true);
        if assessment.prompt_injection_detected
            || assessment.expected_tokens == 0
            || note.starts_with("asda:table_to_xlsx")
            || note.starts_with("goap:")
        {
            return Err(denied("Strata requires an ordinary note eligible for inference"));
        }

        let mut attempts_used = 0;
        let mut observed = TokenUsage::default();
        let classified = loop {
            check_strata_lease(controller, &lease, now_ms())?;
            let mut reserved = false;
            let response = backend.complete_strata_note(note, attempts_used > 0, deadline, |timeout| {
                check_strata_lease(controller, &lease, now_ms())?;
                // Reserve the entire verified 8K window, including all generated tokens.
                // A missing or rejected response cannot erase the cost of the attempt.
                controller.store_mut().reserve_goal_inference_budget(
                    &lease,
                    STRATA_CONTEXT_TOKENS - STRATA_COMPLETION_TOKENS,
                    STRATA_COMPLETION_TOKENS,
                    timeout.as_millis() as u64,
                    now_ms(),
                )?;
                check_strata_lease(controller, &lease, now_ms())?;
                reserved = true;
                Ok(())
            });
            if !reserved {
                return response.and(Err(denied("Strata charge was not recorded")));
            }
            attempts_used += 1;
            check_strata_lease(controller, &lease, now_ms())?;
            let parsed = response.and_then(|(text, usage)| {
                observed.prompt_tokens += usage.prompt_tokens;
                observed.completion_tokens += usage.completion_tokens;
                serde_json::from_str::<NoteClassificationOutput>(&text).map_err(|_| {
                    ContractError::MalformedInference {
                        attempts: attempts_used,
                        reason: "Strata classification did not match the closed schema".into(),
                    }
                })
            });
            match parsed {
                Ok(output) => break ValidatedClassification {
                    output,
                    backend_id: backend.backend_id().to_owned(),
                    is_test_fake: false,
                    attempts_used,
                    elapsed_micros: started.elapsed().as_micros(),
                    token_usage: observed,
                },
                Err(ContractError::MalformedInference { .. })
                    if attempts_used <= runtime.config.max_schema_repair_attempts.min(1) => {}
                Err(err) => {
                    controller.report_malformed_inference(
                        &lease.task_id, lease.lease_generation, &err.to_string(), now_ms(),
                    )?;
                    return Err(err);
                }
            }
        };

        tracing::info!(
            task_id = %lease.task_id,
            attempts = classified.attempts_used,
            observed_prompt_tokens = observed.prompt_tokens,
            observed_completion_tokens = observed.completion_tokens,
            "Strata classification validated"
        );
        runtime.complete_note_classification(controller, &lease, classified, |_| now_ms(), |_, _, _| {})
    }

    pub fn with_execution_fault(mut self, fault: ExecutionFault) -> Self {
        self.fault = fault;
        self
    }

    /// Attaches an owner-approved, exact-digest-verified active skill so `WorkerRuntime`
    /// executes it directly before falling back to the LLM (`§12`).
    pub fn with_active_skill(mut self, skill: Option<ActiveLearnedSkill>) -> Self {
        self.active_skill = skill;
        self
    }

    /// Attaches an owner-approved active prompt so its exact version + digest is stamped into
    /// execution provenance (`DI1`/`DI2`).
    pub fn with_active_prompt(mut self, prompt: Option<ActiveLearnedPrompt>) -> Self {
        self.active_prompt = prompt;
        self
    }

    /// Attaches a verified Level 3 Classical Naive Bayes classifier (`MA10`) that handles
    /// high-confidence notes in microseconds with `0` LLM tokens and escalates uncertain
    /// (abstained) notes automatically to the Level 4/5 LLM backend.
    pub fn with_classical_classifier(mut self, clf: Option<NaiveBayesTextClassifier>) -> Self {
        self.classical_classifier = clf;
        self
    }

    /// Attaches a persisted `SkillAcquisitionRegistry` (`§9`) so `WorkerRuntime` can
    /// dispatch active, independently verified offline ASDA skills with zero LLM calls.
    pub fn with_asda_registry(mut self, registry: SkillAcquisitionRegistry) -> Self {
        self.asda_registry = Some(registry);
        self
    }

    /// Attaches a more capable System 2 backend for justified metacognitive escalation (`META-T03`).
    pub fn with_escalated_backend(mut self, backend: &'a dyn InferenceBackend) -> Self {
        self.escalated_backend = Some(backend);
        self
    }

    /// Enables metacognitive pre-assessment, strategy routing, loop inhibition, and budget
    /// monitoring inside the production `WorkerRuntime::process_next_task` path (`MC1`).
    pub fn with_metacognitive_control(
        mut self,
        self_model: CognitiveSelfModel,
        budget: CognitiveBudget,
    ) -> Self {
        self.meta_self_model = Some(self_model);
        self.meta_budget = budget;
        self
    }

    /// Claims at most one eligible task and drives it through Observe -> Classify -> Authorize ->
    /// Revalidate -> Reconcile/Execute -> Verify -> Complete.
    pub fn process_next_task<E: ControllerEndpoint>(
        &self,
        controller: &mut E,
        now_ms: i64,
    ) -> Result<Option<GoalSummary>, ContractError> {
        self.process_next_task_with_pre_dispatch_hook(controller, now_ms, |_ctl, _lease, _appr| {})
    }

    /// Identical to `process_next_task`, with a deterministic hook right after approval issuance
    /// and before dispatch revalidation so fault tests can revoke approval or trigger pause (§8.1 Case 5).
    pub fn process_next_task_with_pre_dispatch_hook<E, F>(
        &self,
        controller: &mut E,
        now_ms: i64,
        before_dispatch: F,
    ) -> Result<Option<GoalSummary>, ContractError>
    where
        E: ControllerEndpoint,
        F: FnOnce(&mut E, &LeasedTask, &IssuedApproval),
    {
        std::fs::create_dir_all(&self.config.sandbox_root)
            .map_err(|e| ContractError::Storage(format!("mkdir worker sandbox_root: {e}")))?;

        let Some(lease) =
            controller.claim_next_task(&self.config.worker_id, self.config.lease_duration_ms, now_ms)?
        else {
            return Ok(None);
        };

        let note_bytes = match &lease.input_payload {
            Some(inline) => inline.clone(),
            None => std::fs::read(Path::new(&lease.input_ref)).map_err(|e| {
                ContractError::Storage(format!("worker read input '{}': {e}", lease.input_ref))
            })?,
        };
        let actual_input_sha = sha256_hex(&note_bytes);
        if actual_input_sha != lease.input_sha256 {
            let reason = format!(
                "frozen input digest mismatch (expected {}, got {})",
                lease.input_sha256, actual_input_sha
            );
            controller.report_malformed_inference(
                &lease.task_id,
                lease.lease_generation,
                &reason,
                now_ms + 1,
            )?;
            return Err(ContractError::SandboxViolation(reason));
        }

        let note_text = String::from_utf8_lossy(&note_bytes);

        // Phase 1 slice B: a `thread_message` task goes through the reply
        // path (retrieval + chat completion + append to the thread), not the
        // note-classification dispatch below.
        if lease.task_kind == THREAD_MESSAGE_GOAL_KIND {
            return self.process_thread_message_task(
                controller,
                &lease,
                &note_text,
                now_ms,
                before_dispatch,
            );
        }
        self.process_note_task(controller, &lease, &note_text, now_ms, before_dispatch)
    }

    /// Existing note-classification dispatch, extracted unchanged from
    /// `process_next_task_with_pre_dispatch_hook` in Phase 1 slice B so a
    /// `thread_message` task can reuse it for Auto/Work executable
    /// contracts: Observe -> Classify -> Authorize -> Revalidate ->
    /// Reconcile/Execute -> Verify -> Complete.
    fn process_note_task<E, F>(
        &self,
        controller: &mut E,
        lease: &LeasedTask,
        note_text: &str,
        now_ms: i64,
        before_dispatch: F,
    ) -> Result<Option<GoalSummary>, ContractError>
    where
        E: ControllerEndpoint,
        F: FnOnce(&mut E, &LeasedTask, &IssuedApproval),
    {
        let classified = if let Some(table_body) = note_text
            .strip_prefix("asda:table_to_xlsx\n")
            .or_else(|| note_text.strip_prefix("asda:table_to_xlsx\r\n"))
        {
            if lease.scope != "notes.local" {
                let reason = "table capability is restricted to notes.local";
                controller.report_malformed_inference(&lease.task_id, lease.lease_generation, reason, now_ms + 2)?;
                return Err(ContractError::PolicyDenied { reason: reason.into() });
            }
            if table_body.len() > 64 * 1024 {
                let reason = "table input exceeds 64 KiB";
                controller.report_malformed_inference(&lease.task_id, lease.lease_generation, reason, now_ms + 2)?;
                return Err(ContractError::PolicyDenied { reason: reason.into() });
            }
            // A `normalize:<capability>` directive line in the frozen task input routes
            // the table to a bounded-synthesized normalizer instead of the builtin
            // identity recipe. An unknown capability fails closed here (never a silent
            // builtin fallback); a known-but-inactive one defers through the ordinary
            // gap path below.
            let directive = match normalize_directive(table_body) {
                Ok(directive) => directive,
                Err(err) => {
                    let reason = err.to_string();
                    controller.report_malformed_inference(
                        &lease.task_id,
                        lease.lease_generation,
                        &reason,
                        now_ms + 2,
                    )?;
                    return Err(err);
                }
            };
            if let Some(other) = &directive {
                if other != cognitive_contracts::SYNTH_TABLE_CAPABILITY {
                    let reason = format!("unsupported normalize capability '{other}'");
                    controller.report_malformed_inference(
                        &lease.task_id,
                        lease.lease_generation,
                        &reason,
                        now_ms + 2,
                    )?;
                    return Err(ContractError::PolicyDenied { reason });
                }
            }
            let capability_name = directive
                .as_deref()
                .unwrap_or("table_to_xlsx_extractor");
            let mut granted = BTreeSet::new();
            granted.insert("fs.sandbox.write".to_string());
            let has_active_skill = self
                .asda_registry
                .as_ref()
                .and_then(|reg| reg.active_skill(capability_name))
                .is_some();

            if has_active_skill {
                match self.execute_acquired_offline_skill(
                    capability_name,
                    &lease.task_id,
                    table_body,
                    &granted,
                ) {
                    Ok(outcome) => ValidatedClassification {
                        output: cognitive_contracts::NoteClassificationOutput {
                            category: NoteCategory::Project,
                        },
                        backend_id: outcome.backend_id,
                        is_test_fake: false,
                        attempts_used: 1,
                        elapsed_micros: 100,
                        token_usage: TokenUsage {
                            prompt_tokens: 0,
                            completion_tokens: 0,
                        },
                    },
                    Err(err) => {
                        let reason = err.to_string();
                        controller.report_malformed_inference(
                            &lease.task_id,
                            lease.lease_generation,
                            &reason,
                            now_ms + 2,
                        )?;
                        return Err(err);
                    }
                }
            } else {
                return controller.defer_table_skill(
                    &lease.task_id, &lease.attempt_id, lease.lease_generation, now_ms + 2,
                ).map(Some);
            }
        } else if note_text.starts_with("goap:") {
            match self.dispatch_goap_ordinary_task(&note_text, &lease.scope) {
                Ok(outcome) => ValidatedClassification {
                    output: cognitive_contracts::NoteClassificationOutput {
                        category: NoteCategory::Project,
                    },
                    backend_id: outcome.backend_id,
                    is_test_fake: false,
                    attempts_used: 1,
                    elapsed_micros: 100,
                    token_usage: TokenUsage {
                        prompt_tokens: 0,
                        completion_tokens: 0,
                    },
                },
                Err(err) => {
                    let reason = err.to_string();
                    controller.report_malformed_inference(
                        &lease.task_id,
                        lease.lease_generation,
                        &reason,
                        now_ms + 2,
                    )?;
                    return Err(err);
                }
            }
        } else {
            let matching_skill = self
                .active_skill
                .as_ref()
                .filter(|s| note_text.to_ascii_lowercase().contains(&s.match_keyword));

            let classical_hit = self.classical_classifier.as_ref().and_then(|clf| {
                let pred = clf.predict(&note_text);
                if pred.abstained {
                    return None;
                }
                let cat = match pred.predicted_label.as_str() {
                    "project" => NoteCategory::Project,
                    "reminder" => NoteCategory::Reminder,
                    "other" => NoteCategory::Other,
                    _ => return None,
                };
                let short = &pred.model_digest_sha256[..12.min(pred.model_digest_sha256.len())];
                Some(ValidatedClassification {
                    output: cognitive_contracts::NoteClassificationOutput { category: cat },
                    backend_id: format!("classical_nb:{}:v{}:{short}", clf.model_name, clf.version),
                    is_test_fake: false,
                    attempts_used: 1,
                    elapsed_micros: 10,
                    token_usage: TokenUsage {
                        prompt_tokens: 0,
                        completion_tokens: 0,
                    },
                })
            });

            if let Some(self_model) = self.meta_self_model.clone() {
                let mut meta = ExecutiveMetaController::new(self_model, self.meta_budget);
                let assessment = assess_task(
                    "note_classification",
                    &note_text,
                    matching_skill.is_some(),
                    false,
                    Vec::new(),
                    true,
                );
                let decision = meta.decide_initial_strategy(&assessment, false);
                match decision.action {
                    MetaAction::UseLearnedSkill => {
                        let skill = matching_skill.expect("matching_skill verified");
                        ValidatedClassification {
                            output: cognitive_contracts::NoteClassificationOutput {
                                category: skill.output_category,
                            },
                            backend_id: skill.trace_backend_id(),
                            is_test_fake: false,
                            attempts_used: 1,
                            elapsed_micros: 40,
                            token_usage: TokenUsage {
                                prompt_tokens: 0,
                                completion_tokens: 0,
                            },
                        }
                    }
                    MetaAction::UseDeterministicRule => {
                        let lower = note_text.to_ascii_lowercase();
                        let cat =
                            if lower.starts_with("[reminder]") || lower.starts_with("reminder:") {
                                NoteCategory::Reminder
                            } else {
                                NoteCategory::Project
                            };
                        ValidatedClassification {
                            output: cognitive_contracts::NoteClassificationOutput { category: cat },
                            backend_id: "deterministic_rule:tag_prefix".into(),
                            is_test_fake: false,
                            attempts_used: 1,
                            elapsed_micros: 25,
                            token_usage: TokenUsage {
                                prompt_tokens: 0,
                                completion_tokens: 0,
                            },
                        }
                    }
                    MetaAction::Abstain
                    | MetaAction::RequestClarification
                    | MetaAction::SuspendGlobalPause
                    | MetaAction::DeferOptionalWork => {
                        let reason = format!("metacognitive_abstain: {}", decision.reason);
                        controller.report_malformed_inference(
                            &lease.task_id,
                            lease.lease_generation,
                            &reason,
                            now_ms + 2,
                        )?;
                        return Err(ContractError::InvalidState(reason));
                    }
                    _ if classical_hit.is_some() => classical_hit.expect("classical hit matched"),
                    _ => {
                        let chosen_backend = if decision.action == MetaAction::EscalateModel {
                            self.escalated_backend.unwrap_or(self.backend)
                        } else {
                            self.backend
                        };

                        // Bounded metacognitive monitoring loop: stops on repeated failure
                        // fingerprint or cognitive budget exhaustion (META-T09, META-T10, META-T17).
                        let mut final_res: Option<ValidatedClassification> = None;
                        let mut last_err_reason = String::new();
                        let max_attempts = self.meta_budget.max_steps.max(1)
                            .min(1 + self.config.max_schema_repair_attempts.min(1));
                        for step in 1..=max_attempts {
                            match classify_note_bounded(chosen_backend, &note_text, 0) {
                                Ok(res) => {
                                    let ev = ProgressEvent {
                                        step_index: step,
                                        fingerprint: format!("ok:{:?}", res.output.category),
                                        invalid_output: false,
                                        unknown_external_outcome: false,
                                        context_chars: note_text.len(),
                                        tokens_used: u64::from(
                                            res.token_usage.prompt_tokens
                                                + res.token_usage.completion_tokens,
                                        ),
                                        elapsed_ms: (res.elapsed_micros / 1_000) as u64,
                                        is_optional_experiment: false,
                                    };
                                    let _ = meta.monitor_and_decide(&ev);
                                    final_res = Some(res);
                                    break;
                                }
                                Err(err) => {
                                    last_err_reason = err.to_string();
                                    if matches!(err, ContractError::PolicyDenied { .. }) {
                                        controller.report_malformed_inference(
                                            &lease.task_id,
                                            lease.lease_generation,
                                            &last_err_reason,
                                            now_ms + 2,
                                        )?;
                                        return Err(err);
                                    }
                                    let ev = ProgressEvent {
                                        step_index: step,
                                        fingerprint: format!("err:{last_err_reason}"),
                                        invalid_output: true,
                                        unknown_external_outcome: false,
                                        context_chars: note_text.len(),
                                        tokens_used: 0,
                                        elapsed_ms: 1,
                                        is_optional_experiment: false,
                                    };
                                    let next = meta.monitor_and_decide(&ev);
                                    match next.action {
                                        MetaAction::TerminateLoopDetected
                                        | MetaAction::TerminateBudgetExhausted
                                        | MetaAction::EscalateOwnerReview
                                        | MetaAction::SuspendGlobalPause => {
                                            last_err_reason = format!(
                                                "metacognitive_stopped({:?}): {}",
                                                next.action, next.reason
                                            );
                                            break;
                                        }
                                        _ => continue,
                                    }
                                }
                            }
                        }

                        match final_res {
                            Some(res) => res,
                            None => {
                                controller.report_malformed_inference(
                                    &lease.task_id,
                                    lease.lease_generation,
                                    &last_err_reason,
                                    now_ms + 2,
                                )?;
                                return Err(ContractError::InvalidState(last_err_reason));
                            }
                        }
                    }
                }
            } else if let Some(skill) = matching_skill {
                ValidatedClassification {
                    output: cognitive_contracts::NoteClassificationOutput {
                        category: skill.output_category,
                    },
                    backend_id: skill.trace_backend_id(),
                    is_test_fake: false,
                    attempts_used: 1,
                    elapsed_micros: 50,
                    token_usage: TokenUsage {
                        prompt_tokens: 0,
                        completion_tokens: 0,
                    },
                }
            } else if let Some(nb_res) = classical_hit {
                nb_res
            } else {
                match classify_note_bounded(
                    self.backend,
                    &note_text,
                    self.config.max_schema_repair_attempts,
                ) {
                    Ok(res) => res,
                    Err(err) => {
                        let reason = err.to_string();
                        controller.report_malformed_inference(
                            &lease.task_id,
                            lease.lease_generation,
                            &reason,
                            now_ms + 2,
                        )?;
                        return Err(err);
                    }
                }
            }
        };

        let elapsed_ms = (classified.elapsed_micros / 1_000).min(u64::MAX as u128) as u64;
        controller.record_budget_usage(
            &lease.task_id,
            lease.lease_generation,
            classified.attempts_used,
            classified.token_usage.prompt_tokens,
            classified.token_usage.completion_tokens,
            elapsed_ms,
            now_ms + 3,
        )?;

        controller.heartbeat(
            &lease.task_id,
            &lease.attempt_id,
            lease.lease_generation,
            "inference_validated",
            self.config.lease_duration_ms,
            now_ms + 3,
        )?;

        self.complete_note_classification(
            controller, lease, classified, |offset| now_ms + offset, before_dispatch,
        )
    }

    fn complete_note_classification<E, F>(
        &self,
        controller: &mut E,
        lease: &LeasedTask,
        classified: ValidatedClassification,
        timestamp: impl Fn(i64) -> i64,
        before_dispatch: F,
    ) -> Result<Option<GoalSummary>, ContractError>
    where
        E: ControllerEndpoint,
        F: FnOnce(&mut E, &LeasedTask, &IssuedApproval),
    {
        let canonical_root = self
            .config
            .sandbox_root
            .canonicalize()
            .unwrap_or_else(|_| self.config.sandbox_root.clone());
        let target_path =
            WriteClassificationArtifactTool::canonical_target_path(&canonical_root, &lease.task_id);

        let effective_backend_id = if let Some(ref ap) = self.active_prompt {
            if classified.backend_id.contains("prompt:") || classified.backend_id.starts_with("asda_skill:") {
                classified.backend_id
            } else {
                format!("{}|{}", classified.backend_id, ap.trace_tag())
            }
        } else {
            classified.backend_id
        };

        let proposal = ProposedAction {
            task_id: lease.task_id.clone(),
            attempt_id: lease.attempt_id.clone(),
            lease_generation: lease.lease_generation,
            scope: lease.scope.clone(),
            action_type: ActionType::WriteClassificationArtifact,
            schema_version: ACTION_SCHEMA_VERSION,
            args: WriteArtifactArgs {
                goal_id: lease.goal_id.clone(),
                task_id: lease.task_id.clone(),
                source_ref: lease.input_ref.clone(),
                source_sha256: lease.input_sha256.clone(),
                category: classified.output.category,
                backend_id: effective_backend_id,
                is_test_fake: classified.is_test_fake,
            },
            target_path: target_path.to_string_lossy().into_owned(),
        };

        let approval = controller.authorize_action(&proposal, timestamp(4))?;

        before_dispatch(controller, &lease, &approval);

        controller.revalidate_before_dispatch(
            &lease.task_id,
            lease.lease_generation,
            &approval.approval_id,
            &approval.action_digest_sha256,
            timestamp(5),
        )?;

        // Local sandbox boundary check on the worker's physical filesystem (defense in depth).
        let local_sandbox_policy = PolicyEngine::new(PolicyConfig::strict_local_slice(
            canonical_root,
            self.backend.is_test_fake(),
        ));

        let evidence = match WriteClassificationArtifactTool::execute_and_verify(
            &local_sandbox_policy,
            &proposal,
            &approval,
            self.fault,
        ) {
            Ok(ev) => ev,
            Err(ContractError::AmbiguousEffect { effect_key, reason }) => {
                controller.report_ambiguous_effect(
                    &lease.task_id,
                    lease.lease_generation,
                    &effect_key,
                    &reason,
                    timestamp(6),
                )?;
                return Err(ContractError::AmbiguousEffect { effect_key, reason });
            }
            Err(err) => return Err(err),
        };

        let summary = controller.complete_verified(
            &lease.task_id,
            lease.lease_generation,
            &evidence,
            timestamp(7),
        )?;
        Ok(Some(summary))
    }

    /// Phase 1 slice D: cooperative cancellation probe. Returns true only
    /// when the endpoint positively reports the task cancelled. Any error
    /// (an endpoint that cannot answer, e.g. the fail-closed trait default)
    /// is treated as "unknown" -- the worker proceeds and the store's
    /// in-transaction terminal-status guard remains authoritative.
    fn task_was_cancelled<E: ControllerEndpoint>(
        controller: &mut E,
        task_id: &str,
    ) -> bool {
        controller.is_task_cancelled(task_id).unwrap_or(false)
    }

    /// Answers a `thread_message` task (Phase 1 slice B): resolve the
    /// thread/mode/history/retrieval via the controller, generate a reply
    /// with the chat backend, and persist it to the thread through the
    /// existing completion path. Never fabricates a reply: when inference
    /// is unavailable (or the mode is unavailable) the task ends failed
    /// with the honest reason recorded and no assistant message is appended.
    /// `Auto` / `Work` requests that match an existing executable contract
    /// (`asda:table_to_xlsx`, `goap:`) run that contract's dispatch
    /// instead, then leave an outcome note in the thread.
    fn process_thread_message_task<E, F>(
        &self,
        controller: &mut E,
        lease: &LeasedTask,
        note_text: &str,
        now_ms: i64,
        before_dispatch: F,
    ) -> Result<Option<GoalSummary>, ContractError>
    where
        E: ControllerEndpoint,
        F: FnOnce(&mut E, &LeasedTask, &IssuedApproval),
    {
        // Phase 1 slice D: cooperative cancellation -- an owner cancel that
        // landed after the claim stops the reply path before any further
        // work (no context use, no generation, no budget/heartbeat writes,
        // no append). The task is already terminal `cancelled` in the
        // store; returning `Ok(None)` leaves it there instead of failing
        // it (a `report_malformed_inference` here would flip `cancelled`
        // to `failed` -- `transition_task_terminal_or_blocked` does not
        // refuse terminal sources).
        if Self::task_was_cancelled(controller, &lease.task_id) {
            return Ok(None);
        }
        let ctx = match controller.get_thread_reply_context(&lease.task_id, now_ms) {
            Ok(ctx) => ctx,
            Err(err) => {
                if Self::task_was_cancelled(controller, &lease.task_id) {
                    return Ok(None);
                }
                let reason = format!("thread_reply_context_unavailable: {err}");
                controller.report_malformed_inference(
                    &lease.task_id,
                    lease.lease_generation,
                    &reason,
                    now_ms + 1,
                )?;
                return Err(ContractError::InvalidState(reason));
            }
        };

        // A task carrying `automate` or `learn` must fail closed here:
        // automate creates a routine draft at intake and never submits a
        // reply task, so executing one as a reply would be wrong (defense
        // in depth against stale/foreign tasks).
        if let Some(reason) = ctx.mode.reply_unavailable_reason() {
            if Self::task_was_cancelled(controller, &lease.task_id) {
                return Ok(None);
            }
            controller.report_malformed_inference(
                &lease.task_id,
                lease.lease_generation,
                &reason,
                now_ms + 1,
            )?;
            return Err(ContractError::InvalidState(reason));
        }

        if matches!(ctx.mode, ThreadMode::Auto | ThreadMode::Work) {
            if let Some(contract) = executable_contract_name(note_text) {
                let summary =
                    self.process_note_task(controller, lease, note_text, now_ms, before_dispatch)?;
                let outcome = match &summary {
                    Some(done) => format!(
                        "Ran the '{contract}' contract for this message. Task completed; result: {} (digest {}).",
                        done.result_artifact_ref.as_deref().unwrap_or("none"),
                        done.result_digest_sha256.as_deref().unwrap_or("none"),
                    ),
                    None => format!("No task was claimed for the '{contract}' contract."),
                };
                let backend_id = summary
                    .as_ref()
                    .and_then(|done| done.backend_id.clone())
                    .unwrap_or_else(|| "thread_reply".to_string());
                // Phase 1 slice D: a cancel that landed while the contract
                // ran leaves the task `cancelled` (or uncompleted); do not
                // append an outcome note to it. The store's append guard
                // backs this check.
                if Self::task_was_cancelled(controller, &lease.task_id) {
                    return Ok(summary);
                }
                // The task already completed through its own path; a failed
                // outcome note must not rewrite that, but it is an error the
                // operator should see rather than a silent loss.
                controller.append_thread_reply_message(
                    &lease.task_id,
                    &outcome,
                    &backend_id,
                    now_ms + 8,
                )?;
                return Ok(summary);
            }
        }

        let history = build_thread_reply_history(&ctx);
        let started = std::time::Instant::now();
        let (mut reply_text, usage) = match self.backend.complete_chat(&history) {
            Ok(ok) => ok,
            Err(err) => {
                if Self::task_was_cancelled(controller, &lease.task_id) {
                    return Ok(None);
                }
                let reason = format!("inference_unavailable: {err}");
                controller.report_malformed_inference(
                    &lease.task_id,
                    lease.lease_generation,
                    &reason,
                    now_ms + 1,
                )?;
                return Err(err);
            }
        };
        // Phase 1 slice D: the pre-append check -- a cancel that landed
        // during generation stops the reply here, before budget/heartbeat
        // writes and before the store's completion guard would reject it.
        // No assistant message is appended; the task stays `cancelled`.
        if Self::task_was_cancelled(controller, &lease.task_id) {
            return Ok(None);
        }
        if ctx.mode == ThreadMode::Research {
            reply_text.push_str(&research_provenance_footer(&ctx.retrieval));
        }

        controller.record_budget_usage(
            &lease.task_id,
            lease.lease_generation,
            1,
            usage.prompt_tokens,
            usage.completion_tokens,
            started.elapsed().as_millis() as u64,
            now_ms + 2,
        )?;
        controller.heartbeat(
            &lease.task_id,
            &lease.attempt_id,
            lease.lease_generation,
            "thread_reply_generated",
            self.config.lease_duration_ms,
            now_ms + 3,
        )?;
        let summary = controller.complete_thread_reply(
            &lease.task_id,
            lease.lease_generation,
            &ThreadReplyCompletion {
                reply_text,
                backend_id: self.backend.backend_id().to_string(),
                retrieval: ctx.retrieval.clone(),
            },
            now_ms + 4,
        )?;
        Ok(Some(summary))
    }

    /// `DI5` Durable Compositional Execution (`DI-T13`, `DI-T14`):
    /// Runs a real 2-step sandboxed workflow (`normalize_note_file` -> `classify_and_write_artifact`)
    /// through real filesystem I/O inside `sandbox_root`, `ControllerService` durable leases,
    /// and idempotent `request_id` deduplication so crash/retry never creates duplicate effects.
    pub fn execute_durable_composed_note_pipeline(
        &self,
        controller: &mut cognitive_controller::ControllerService,
        request_id: &str,
        owner: &str,
        scope: &str,
        raw_input_path: &Path,
        now_ms: i64,
    ) -> Result<DurableComposedOutcome, ContractError> {
        std::fs::create_dir_all(&self.config.sandbox_root)
            .map_err(|e| ContractError::Storage(format!("mkdir sandbox: {e}")))?;

        // Step 1 (Real FS tool): Read raw note, trim/normalize whitespace, write inside sandbox_root.
        let raw_bytes = std::fs::read(raw_input_path)
            .map_err(|e| ContractError::Storage(format!("read raw note: {e}")))?;
        let normalized = String::from_utf8_lossy(&raw_bytes)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let norm_sha = sha256_hex(normalized.as_bytes());
        let norm_path = self
            .config
            .sandbox_root
            .join(format!("normalized-{}.txt", &norm_sha[..12]));
        std::fs::write(&norm_path, normalized.as_bytes())
            .map_err(|e| ContractError::Storage(format!("write normalized note: {e}")))?;

        // Step 2 (Durable Controller + Worker Lease): Submit with idempotent `request_id`.
        let submitted = controller.submit_note_goal(request_id, owner, scope, &norm_path, now_ms)?;
        let (summary, replayed) = if submitted.goal_status == "completed" {
            (submitted, true)
        } else {
            let done = self
                .process_next_task(controller, now_ms + 10)?
                .ok_or_else(|| {
                    ContractError::InvalidState("composed durable step failed to claim task".into())
                })?;
            (done, false)
        };

        let comp_digest = sha256_hex(
            format!(
                "normalize_note_file:{}|classify_artifact:{}",
                norm_sha,
                summary.result_digest_sha256.as_deref().unwrap_or("")
            )
            .as_bytes(),
        );
        Ok(DurableComposedOutcome {
            composition_digest_sha256: comp_digest,
            normalized_input_path: norm_path.to_string_lossy().into_owned(),
            normalized_input_sha256: norm_sha,
            goal_summary: summary,
            replayed_idempotently: replayed,
        })
    }

    /// `MA5` Deterministic Symbolic Deduction + GOAP/A* Multi-Step Planning:
    /// Runs bounded forward chaining over `kb` to enrich `req.initial_state` with derived
    /// symbolic facts (`predicate(arg1,arg2)` format, or bare `predicate` for 0-ary facts),
    /// plans via `plan_goap_astar`, and independently verifies the plan via
    /// `validate_deterministic_plan` with zero LLM calls and zero LLM tokens.
    pub fn execute_goap_symbolic_plan(
        &self,
        kb: &SymbolicKnowledgeBase,
        actions: &[TypedAction],
        req: &GoapPlanRequest,
        max_rule_iters: usize,
        max_rule_facts: usize,
    ) -> Result<GoapRuntimeOutcome, ContractError> {
        let report = kb.derive_fixpoint(max_rule_iters, max_rule_facts);
        let mut enriched_req = req.clone();
        for fact in &report.derived_facts {
            let rendered = if fact.args.is_empty() {
                fact.predicate.clone()
            } else {
                format!("{}({})", fact.predicate, fact.args.join(","))
            };
            enriched_req.initial_state.insert(rendered);
        }

        let plan = plan_goap_astar(actions, &enriched_req)?;
        validate_deterministic_plan(actions, &enriched_req, &plan)?;

        let short = &plan.plan_digest_sha256[..12.min(plan.plan_digest_sha256.len())];
        Ok(GoapRuntimeOutcome {
            derived_facts_count: report.derived_facts.len(),
            backend_id: format!("goap_plan:{short}"),
            plan,
            llm_tokens_used: 0,
            llm_calls: 0,
        })
    }

    fn dispatch_goap_ordinary_task(
        &self,
        note_text: &str,
        scope: &str,
    ) -> Result<GoapRuntimeOutcome, ContractError> {
        #[derive(Debug, Deserialize)]
        struct StructuredGoapTaskSpec {
            #[serde(default)]
            facts: Vec<SymbolicFact>,
            #[serde(default)]
            rules: Vec<SymbolicRule>,
            actions: Vec<TypedAction>,
            request: GoapPlanRequest,
        }

        if note_text.starts_with("goap:backup_and_verify") {
            let mut kb = SymbolicKnowledgeBase::new();
            kb.add_fact(SymbolicFact {
                predicate: "source_ready".into(),
                args: vec!["primary_db".into()],
                provenance: "worker:goap_dispatch".into(),
                scope: scope.to_string(),
            });
            kb.add_fact(SymbolicFact {
                predicate: "checksum_tool_ready".into(),
                args: vec!["primary_db".into()],
                provenance: "worker:goap_dispatch".into(),
                scope: scope.to_string(),
            });
            kb.add_rule(SymbolicRule {
                rule_id: "r_backup_prereq".into(),
                premises: vec![
                    ("source_ready".into(), vec!["?db".into()]),
                    ("checksum_tool_ready".into(), vec!["?db".into()]),
                ],
                conclusion: ("backup_prereqs_met".into(), vec!["?db".into()]),
                scope: scope.to_string(),
                modifies_policy: false,
            })?;

            let actions = vec![
                TypedAction {
                    action_id: "create_backup".into(),
                    preconditions: BTreeSet::from(["backup_prereqs_met(primary_db)".into()]),
                    effects_add: BTreeSet::from(["backup_created(primary_db)".into()]),
                    effects_del: BTreeSet::new(),
                    required_permission: "ops.backup".into(),
                    cost: 2,
                    estimated_wall_ms: 150,
                    reversible: true,
                },
                TypedAction {
                    action_id: "verify_backup_checksum".into(),
                    preconditions: BTreeSet::from(["backup_created(primary_db)".into()]),
                    effects_add: BTreeSet::from(["backup_verified(primary_db)".into()]),
                    effects_del: BTreeSet::new(),
                    required_permission: "ops.verify".into(),
                    cost: 1,
                    estimated_wall_ms: 80,
                    reversible: true,
                },
            ];

            let req = GoapPlanRequest {
                initial_state: BTreeSet::new(),
                goal_state: BTreeSet::from(["backup_verified(primary_db)".into()]),
                granted_permissions: BTreeSet::from(["ops.backup".into(), "ops.verify".into()]),
                max_steps: 4,
                max_cost: 10,
                max_expansions: 64,
            };

            self.execute_goap_symbolic_plan(&kb, &actions, &req, 16, 128)
        } else {
            let spec_raw = note_text
                .strip_prefix("goap:")
                .unwrap_or("")
                .trim();
            let spec: StructuredGoapTaskSpec = serde_json::from_str(spec_raw).map_err(|e| {
                ContractError::InvalidState(format!("invalid goap task spec json: {e}"))
            })?;
            let mut kb = SymbolicKnowledgeBase::new();
            for fact in spec.facts {
                kb.add_fact(fact);
            }
            for rule in spec.rules {
                kb.add_rule(rule)?;
            }
            self.execute_goap_symbolic_plan(&kb, &spec.actions, &spec.request, 16, 128)
        }
    }

    /// Executes an active, independently verified offline ASDA skill directly inside
    /// `WorkerRuntime` (`§9`) with zero LLM calls and strict permission verification.
    ///
    /// Fails closed with `ContractError::PolicyDenied` if:
    /// - No registry is attached or `capability_name` is missing, suspended, or revoked.
    /// - The active skill is not in `Active` state or not independently verified.
    /// - Any permission in `declared_permissions` is absent from `granted_permissions`
    ///   (declared permissions are requests, never authorization).
    pub fn execute_acquired_offline_skill(
        &self,
        capability_name: &str,
        task_id: &str,
        input_report: &str,
        granted_permissions: &BTreeSet<String>,
    ) -> Result<AsdaRuntimeExecutionOutcome, ContractError> {
        let registry = self.asda_registry.as_ref().ok_or_else(|| {
            ContractError::PolicyDenied {
                reason: format!("asda_registry_not_attached:{capability_name}"),
            }
        })?;

        let skill = registry
            .active_skill(capability_name)
            .ok_or_else(|| ContractError::PolicyDenied {
                reason: format!("asda_skill_not_active:{capability_name}"),
            })?;

        if skill.state != SkillLifecycleState::Active || !skill.independent_eval_passed {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "asda_skill_not_verified_active:{capability_name}:{:?}",
                    skill.state
                ),
            });
        }

        for required_perm in &skill.declared_permissions {
            if !granted_permissions.contains(required_perm) {
                return Err(ContractError::PolicyDenied {
                    reason: format!(
                        "asda_skill_missing_permission:{capability_name}:{required_perm}"
                    ),
                });
            }
        }

        let digest = if skill.version == cognitive_contracts::TABLE_SKILL_VERSION {
            if skill.artifact_digest_sha256 != sha256_hex(cognitive_contracts::TABLE_SKILL_RECIPE.as_bytes()) {
                return Err(ContractError::PolicyDenied { reason: "unrecognized built-in recipe digest".into() });
            }
            skill.artifact_digest_sha256.as_str()
        } else {
            &skill.artifact_digest_sha256[..12.min(skill.artifact_digest_sha256.len())]
        };
        let backend_id = format!(
            "asda_skill:{}:{}:{}",
            skill.capability_name, skill.version, digest
        );

        match capability_name {
            "table_to_xlsx_extractor" => {
                let rows = extract_pipe_or_csv_table(input_report)?;
                let provenance = format!(
                    "task:{task_id}|skill:{}:{}",
                    skill.capability_name, skill.version
                );
                let output_bytes =
                    build_valid_xlsx_from_rows("ExtractedTable", &provenance, &rows)?;
                let mut expected_substrings = vec![provenance.as_str()];
                if let Some(first_cell) = rows
                    .first()
                    .and_then(|r| r.first())
                    .map(|s| s.as_str())
                    .filter(|s| !s.is_empty())
                {
                    expected_substrings.push(first_cell);
                }
                let report = verify_xlsx_with_def004(&output_bytes, &expected_substrings)?;

                Ok(AsdaRuntimeExecutionOutcome {
                    capability_name: skill.capability_name.clone(),
                    version: skill.version.clone(),
                    skill_digest_sha256: skill.artifact_digest_sha256.clone(),
                    backend_id,
                    output_bytes,
                    verified_cells: report.recovered_cell_count,
                    llm_calls: 0,
                    llm_tokens_used: 0,
                })
            }
            cognitive_contracts::SYNTH_TABLE_CAPABILITY => {
                use cognitive_cognition::bounded_synthesis::{
                    apply_program, program_from_digest_bound_json,
                };
                let content = skill.artifact_content_json.as_deref().ok_or_else(|| {
                    ContractError::PolicyDenied {
                        reason: "synthesized program content missing from active candidate".into(),
                    }
                })?;
                let program = program_from_digest_bound_json(
                    content,
                    &skill.artifact_digest_sha256,
                )?;
                // Full program digest in the backend id: the controller re-checks it
                // exactly at workbook publication time.
                let backend_id = format!(
                    "asda_skill:{}:{}:{}",
                    skill.capability_name, skill.version, skill.artifact_digest_sha256
                );
                let body = strip_normalize_directives(input_report);
                let rows = extract_pipe_or_csv_table(&body)?;
                let outcome = apply_program(&program, &rows)?;
                let provenance = format!(
                    "task:{task_id}|skill:{}:{}",
                    skill.capability_name, skill.version
                );
                let output_bytes =
                    build_valid_xlsx_from_rows("ExtractedTable", &provenance, &outcome.table)?;
                let mut expected_substrings = vec![provenance.as_str()];
                if let Some(first_cell) = outcome
                    .table
                    .first()
                    .and_then(|r| r.first())
                    .map(|s| s.as_str())
                    .filter(|s| !s.is_empty())
                {
                    expected_substrings.push(first_cell);
                }
                let report = verify_xlsx_with_def004(&output_bytes, &expected_substrings)?;

                Ok(AsdaRuntimeExecutionOutcome {
                    capability_name: skill.capability_name.clone(),
                    version: skill.version.clone(),
                    skill_digest_sha256: skill.artifact_digest_sha256.clone(),
                    backend_id,
                    output_bytes,
                    verified_cells: report.recovered_cell_count,
                    llm_calls: 0,
                    llm_tokens_used: 0,
                })
            }
            other => Err(ContractError::PolicyDenied {
                reason: format!("asda_skill_runtime_unsupported:{other}"),
            }),
        }
    }
}

/// Existing executable contracts a thread message can match (Phase 1 slice
/// B): the literal-prefix dispatches the worker already runs for notes.
/// Only these count for `Auto` / `Work` contract matching — the general
/// note-classification fallback is not a contract the request matches.
fn executable_contract_name(note_text: &str) -> Option<&'static str> {
    if note_text.starts_with("asda:table_to_xlsx\n")
        || note_text.starts_with("asda:table_to_xlsx\r\n")
    {
        Some("asda:table_to_xlsx")
    } else if note_text.starts_with("goap:") {
        Some("goap")
    } else {
        None
    }
}

/// Builds the chat history for a thread reply (Phase 1 slice B): a system
/// instruction that binds the model to the conversation + labeled retrieved
/// context (never presenting excerpts as live browsing), the retrieval block
/// (or an explicit "none found" line), then the thread history.
fn build_thread_reply_history(ctx: &ThreadReplyContext) -> Vec<(String, String)> {
    let mut history = vec![(
        "system".to_string(),
        "You are the local CognitiveOS assistant. Answer briefly and only from the conversation history and the retrieved context below. Retrieved items are labeled by provenance: 'local memory' means a fact the owner stored locally; 'imported docs' means content from a document or artifact the owner imported; 'model inference' means your own reasoning, not a retrieved fact. Never present a retrieved excerpt as something you browsed or fetched live. Never invent a source. If the retrieved context does not answer the question, say so and answer from the thread context only.".to_string(),
    )];
    if ctx.retrieval.is_empty() {
        history.push((
            "system".to_string(),
            "Retrieved context: none found in local memory or prior conversations; answer from the thread context only.".to_string(),
        ));
    } else {
        let mut block = String::from("Retrieved context (provenance-labeled):");
        for item in &ctx.retrieval {
            block.push_str(&format!(
                "\n- [{} | {}] {}: {}",
                item.provenance, item.source_kind, item.source_ref, item.snippet
            ));
        }
        history.push(("system".to_string(), block));
    }
    for message in &ctx.history {
        history.push((message.role.clone(), message.content.clone()));
    }
    history
}

/// Provenance footer appended to a `research`-mode reply (Phase 1 slice B):
/// every retrieved source the reply was generated from, labeled by
/// provenance, or an explicit "none found" line — never a fabricated source.
fn research_provenance_footer(retrieval: &[RetrievedContextItem]) -> String {
    if retrieval.is_empty() {
        "\n\nSources: none found in local memory or prior conversations; this reply uses only the thread context and model inference.".to_string()
    } else {
        let mut footer = String::from("\n\nSources:");
        for item in retrieval {
            footer.push_str(&format!(
                "\n- [{}] {} ({})",
                item.provenance, item.source_ref, item.source_kind
            ));
        }
        footer
    }
}
