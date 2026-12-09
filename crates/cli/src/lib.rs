//! Operator CLI (`cogctl`) library and structured command dispatcher (§8.1, §10, §16).

use std::path::{Path, PathBuf};
use std::time::Duration;

use cognitive_api::RemoteControllerClient;
use cognitive_contracts::{ContractError, GoalSummary, SubmitGoalRequest};
use cognitive_controller::ControllerService;
use cognitive_inference::{
    InferenceBackend, LabeledFixtureClassifierBackend, LocalHttpLlamaBackend,
};
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};

#[derive(Debug, Clone)]
pub enum CliCommand {
    SubmitNote {
        request_id: String,
        owner: String,
        scope: String,
        note_path: PathBuf,
    },
    QueryGoal {
        goal_id: String,
    },
    SetPause {
        paused: bool,
        reason: Option<String>,
    },
    RunWorkerOnce {
        worker_id: String,
        use_labeled_test_fake: bool,
        inference_endpoint: String,
        model_id: String,
    },
}

pub fn execute_operator_command(
    db_path: &Path,
    sandbox_root: &Path,
    allow_labeled_test_fake: bool,
    cmd: CliCommand,
    now_ms: i64,
) -> Result<Option<GoalSummary>, ContractError> {
    std::fs::create_dir_all(sandbox_root)
        .map_err(|e| ContractError::Storage(format!("mkdir sandbox_root: {e}")))?;
    let policy =
        PolicyConfig::strict_local_slice(sandbox_root.to_path_buf(), allow_labeled_test_fake);
    let mut controller = ControllerService::open(db_path, policy)?;

    match cmd {
        CliCommand::SubmitNote {
            request_id,
            owner,
            scope,
            note_path,
        } => controller
            .submit_note_goal(&request_id, &owner, &scope, &note_path, now_ms)
            .map(Some),
        CliCommand::QueryGoal { goal_id } => controller.query_goal(&goal_id).map(Some),
        CliCommand::SetPause { paused, reason } => {
            controller.set_global_pause(paused, reason.as_deref(), now_ms)?;
            Ok(None)
        }
        CliCommand::RunWorkerOnce {
            worker_id,
            use_labeled_test_fake,
            inference_endpoint,
            model_id,
        } => {
            let backend: Box<dyn InferenceBackend> = if use_labeled_test_fake {
                Box::new(LabeledFixtureClassifierBackend::new_deterministic())
            } else {
                Box::new(LocalHttpLlamaBackend::new_loopback(
                    inference_endpoint,
                    model_id,
                    128,
                    Duration::from_secs(30),
                )?)
            };
            let runtime = WorkerRuntime::new(
                WorkerConfig::new(worker_id, sandbox_root.to_path_buf()),
                backend.as_ref(),
            );
            runtime.process_next_task(&mut controller, now_ms)
        }
    }
}

pub fn execute_remote_operator_command(
    controller_url: &str,
    bearer_token: &str,
    sandbox_root: &Path,
    cmd: CliCommand,
    now_ms: i64,
) -> Result<Option<GoalSummary>, ContractError> {
    let mut client =
        RemoteControllerClient::new(controller_url, bearer_token, Duration::from_secs(15))?;

    match cmd {
        CliCommand::SubmitNote {
            request_id,
            owner,
            scope,
            note_path,
        } => {
            let input_bytes = std::fs::read(&note_path).map_err(|e| {
                ContractError::Storage(format!("read note '{}': {e}", note_path.display()))
            })?;
            client
                .submit_goal(
                    SubmitGoalRequest {
                        request_id,
                        owner,
                        scope,
                        goal_kind: "classify_note".to_string(),
                        input_ref: note_path.to_string_lossy().into_owned(),
                        input_bytes,
                        priority: 50,
                    },
                    now_ms,
                )
                .map(Some)
        }
        CliCommand::QueryGoal { goal_id } => client.query_goal(&goal_id).map(Some),
        CliCommand::SetPause { paused, reason } => {
            client.set_global_pause(paused, reason, now_ms)?;
            Ok(None)
        }
        CliCommand::RunWorkerOnce {
            worker_id,
            use_labeled_test_fake,
            inference_endpoint,
            model_id,
        } => {
            std::fs::create_dir_all(sandbox_root)
                .map_err(|e| ContractError::Storage(format!("mkdir sandbox_root: {e}")))?;
            let backend: Box<dyn InferenceBackend> = if use_labeled_test_fake {
                Box::new(LabeledFixtureClassifierBackend::new_deterministic())
            } else {
                Box::new(LocalHttpLlamaBackend::new_loopback(
                    inference_endpoint,
                    model_id,
                    128,
                    Duration::from_secs(30),
                )?)
            };
            let runtime = WorkerRuntime::new(
                WorkerConfig::new(worker_id, sandbox_root.to_path_buf()),
                backend.as_ref(),
            );
            runtime.process_next_task(&mut client, now_ms)
        }
    }
}
