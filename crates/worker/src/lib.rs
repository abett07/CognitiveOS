//! Workstation worker executing leased tasks across isolated inference and sandboxed tools.
//! Operates identically over in-process `ControllerService` or remote `RemoteControllerClient`.

use std::path::{Path, PathBuf};

use cognitive_contracts::{
    sha256_hex, ActionType, ContractError, ControllerEndpoint, GoalSummary, IssuedApproval,
    LeasedTask, ProposedAction, WriteArtifactArgs, ACTION_SCHEMA_VERSION,
};
use cognitive_inference::{classify_note_bounded, InferenceBackend};
use cognitive_policy::{PolicyConfig, PolicyEngine};
use cognitive_tools::{ExecutionFault, WriteClassificationArtifactTool};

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

pub struct WorkerRuntime<'a> {
    config: WorkerConfig,
    backend: &'a dyn InferenceBackend,
    fault: ExecutionFault,
}

impl<'a> WorkerRuntime<'a> {
    pub fn new(config: WorkerConfig, backend: &'a dyn InferenceBackend) -> Self {
        Self {
            config,
            backend,
            fault: ExecutionFault::None,
        }
    }

    pub fn with_execution_fault(mut self, fault: ExecutionFault) -> Self {
        self.fault = fault;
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
        let classified = match classify_note_bounded(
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

        let canonical_root = self
            .config
            .sandbox_root
            .canonicalize()
            .unwrap_or_else(|_| self.config.sandbox_root.clone());
        let target_path =
            WriteClassificationArtifactTool::canonical_target_path(&canonical_root, &lease.task_id);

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
                backend_id: classified.backend_id,
                is_test_fake: classified.is_test_fake,
            },
            target_path: target_path.to_string_lossy().into_owned(),
        };

        let approval = controller.authorize_action(&proposal, now_ms + 4)?;

        before_dispatch(controller, &lease, &approval);

        controller.revalidate_before_dispatch(
            &lease.task_id,
            lease.lease_generation,
            &approval.approval_id,
            &approval.action_digest_sha256,
            now_ms + 5,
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
                    now_ms + 6,
                )?;
                return Err(ContractError::AmbiguousEffect { effect_key, reason });
            }
            Err(err) => return Err(err),
        };

        let summary = controller.complete_verified(
            &lease.task_id,
            lease.lease_generation,
            &evidence,
            now_ms + 7,
        )?;
        Ok(Some(summary))
    }
}
