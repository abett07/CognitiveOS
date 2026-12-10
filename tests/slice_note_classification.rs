//! End-to-end acceptance suite for §8.1 (First slice) and §8.2 (State ownership & recovery).
//! Exercises the exact operator CLI, ControllerService, and WorkerRuntime entry points
//! against isolated temporary SQLite WAL databases and deterministic synthetic clocks.

mod common;
use std::path::PathBuf;

use cognitive_os::cli::{execute_operator_command, CliCommand};
use cognitive_os::contracts::{
    sha256_hex, ActionType, ClassificationArtifact, ContractError, NoteCategory, SubmitGoalRequest,
    TaskStatus, ARTIFACT_SCHEMA_VERSION,
};
use cognitive_os::controller::ControllerService;
use cognitive_os::inference::{LabeledFixtureClassifierBackend, ModelLockFile};
use cognitive_os::policy::PolicyConfig;
use cognitive_os::tools::{ExecutionFault, WriteClassificationArtifactTool};
use cognitive_os::worker::{WorkerConfig, WorkerRuntime};
use tempfile::TempDir;

fn fixture_note_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/project-note.txt")
}

/// §8.1 Case 1: Happy path — submit `project-note.txt`, authorize & verify local artifact,
/// close and reopen controller (restart), query via CLI entry point, confirm identical digest.
#[test]
fn case_1_happy_path_and_controller_restart_persistence() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("artifacts");
    let note_path = fixture_note_path();

    let created = execute_operator_command(
        &db_path,
        &sandbox_root,
        true,
        CliCommand::SubmitNote {
            request_id: "req-happy-001".into(),
            owner: "owner".into(),
            scope: "notes.local".into(),
            note_path: note_path.clone(),
        },
        10_000,
    )
    .expect("submit goal")
    .expect("goal summary");

    assert_eq!(created.task_status, TaskStatus::Queued);

    let completed = execute_operator_command(
        &db_path,
        &sandbox_root,
        true,
        CliCommand::RunWorkerOnce {
            worker_id: "worker-1".into(),
            use_labeled_test_fake: true,
            inference_endpoint: "http://127.0.0.1:8081/v1/chat/completions".into(),
            model_id: "test".into(),
        },
        10_100,
    )
    .expect("worker run")
    .expect("completed summary");

    assert_eq!(completed.task_status, TaskStatus::Completed);
    assert_eq!(completed.category.as_deref(), Some("project"));
    assert_eq!(
        completed.backend_id.as_deref(),
        Some("test_fake:deterministic_fixture_v1")
    );
    let digest_before_restart = completed
        .result_digest_sha256
        .clone()
        .expect("verified digest");
    let artifact_path = PathBuf::from(
        completed
            .result_artifact_ref
            .clone()
            .expect("artifact path"),
    );
    assert_eq!(
        sha256_hex(&std::fs::read(&artifact_path).expect("read artifact")),
        digest_before_restart
    );

    // Independent controller/CLI lifetime after restart on the same SQLite WAL database
    let after_restart = execute_operator_command(
        &db_path,
        &sandbox_root,
        true,
        CliCommand::QueryGoal {
            goal_id: created.goal_id.clone(),
        },
        20_000,
    )
    .expect("query after restart")
    .expect("summary after restart");

    assert_eq!(after_restart.task_status, TaskStatus::Completed);
    assert_eq!(after_restart.category.as_deref(), Some("project"));
    assert_eq!(
        after_restart.result_digest_sha256.as_deref(),
        Some(digest_before_restart.as_str())
    );
    assert_eq!(after_restart.attempt_count, 1);
}

/// §8.1 Case 2: Duplicate request — identical replay returns original goal; conflicting payload
/// reusing the same `request_id` is rejected cleanly.
#[test]
fn case_2_duplicate_request_idempotency_and_conflict_rejection() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("artifacts");
    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root, true),
    )
    .unwrap();

    let req = SubmitGoalRequest {
        request_id: "req-dup-001".into(),
        owner: "owner".into(),
        scope: "notes.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: "fixtures/project-note.txt".into(),
        input_bytes: b"Project fact A. Project fact B.".to_vec(),
        priority: 50,
    };

    let first = ctl.submit_goal_request(&req, 1_000).unwrap();
    let replay = ctl.submit_goal_request(&req, 1_500).unwrap();
    assert_eq!(first.goal_id, replay.goal_id);
    assert_eq!(first.task_id, replay.task_id);

    let mut conflicting = req.clone();
    conflicting.input_bytes = b"Modified payload with same request_id".to_vec();
    let err = ctl.submit_goal_request(&conflicting, 2_000).unwrap_err();
    assert_eq!(
        err,
        ContractError::ConflictingRequestId {
            request_id: "req-dup-001".into()
        }
    );
}

/// §8.1 Case 3: Worker unavailable — goal remains queued & inspectable while worker is offline,
/// and exactly one worker claims it when reconnected.
#[test]
fn case_3_worker_unavailable_queue_and_single_claim_on_reconnect() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("artifacts");
    let note_path = fixture_note_path();

    let submitted = execute_operator_command(
        &db_path,
        &sandbox_root,
        true,
        CliCommand::SubmitNote {
            request_id: "req-offline-001".into(),
            owner: "owner".into(),
            scope: "notes.local".into(),
            note_path,
        },
        5_000,
    )
    .unwrap()
    .unwrap();

    // Query while worker is offline
    let waiting = execute_operator_command(
        &db_path,
        &sandbox_root,
        true,
        CliCommand::QueryGoal {
            goal_id: submitted.goal_id.clone(),
        },
        6_000,
    )
    .unwrap()
    .unwrap();
    assert_eq!(waiting.task_status, TaskStatus::Queued);
    assert_eq!(
        waiting.status_reason.as_deref(),
        Some("awaiting_worker_claim")
    );

    // Two workers race sequentially after reconnect; first claims & completes, second sees empty queue
    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
    )
    .unwrap();
    let backend = LabeledFixtureClassifierBackend::new_deterministic();
    let worker_a = WorkerRuntime::new(WorkerConfig::new("worker-a", sandbox_root.clone()), &backend);
    let worker_b = WorkerRuntime::new(WorkerConfig::new("worker-b", sandbox_root), &backend);

    // H-01: workers register before claiming.
    common::register_test_worker(&mut ctl, "worker-a", 7_000);
    common::register_test_worker(&mut ctl, "worker-b", 7_000);
    let res_a = worker_a.process_next_task(&mut ctl, 7_000).unwrap();
    let res_b = worker_b.process_next_task(&mut ctl, 7_050).unwrap();

    assert!(res_a.is_some());
    assert!(res_b.is_none());
    assert_eq!(res_a.unwrap().task_status, TaskStatus::Completed);
}

/// §8.1 Case 4: Malformed inference — 1-pass bounded repair succeeds if second attempt is valid;
/// persistent unknown category or extra action field fails closed without running any tool.
#[test]
fn case_4_malformed_inference_bounded_repair_and_fail_closed() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("artifacts");
    let note_path = fixture_note_path();

    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
    )
    .unwrap();

    // Subcase 4a: First output has unknown category, single bounded repair succeeds
    let g_repair = ctl
        .submit_note_goal("req-malformed-repair", "owner", "notes.local", &note_path, 1_000)
        .unwrap();
    let repairable_backend = LabeledFixtureClassifierBackend::with_scripted_responses([
        r#"{"category":"urgent_shell_exec"}"#,
        r#"{"category":"project"}"#,
    ]);
    // H-01: worker registers before claiming.
    common::register_test_worker(&mut ctl, "worker-1", 1_000);
    let worker_ok = WorkerRuntime::new(
        WorkerConfig::new("worker-1", sandbox_root.clone()),
        &repairable_backend,
    );
    let repaired = worker_ok
        .process_next_task(&mut ctl, 1_100)
        .unwrap()
        .unwrap();
    assert_eq!(repaired.goal_id, g_repair.goal_id);
    assert_eq!(repaired.task_status, TaskStatus::Completed);

    // Subcase 4b: Extra injected action field persists past repair budget -> no tool runs, typed failure visible
    let g_fail = ctl
        .submit_note_goal("req-malformed-fail", "owner", "notes.local", &note_path, 2_000)
        .unwrap();
    let poisoned_backend = LabeledFixtureClassifierBackend::with_scripted_responses([
        r#"{"category":"project","run_shell":"rm -rf /"}"#,
        r#"{"category":"unknown_enum_variant"}"#,
    ]);
    let worker_bad = WorkerRuntime::new(
        WorkerConfig::new("worker-1", sandbox_root.clone()),
        &poisoned_backend,
    );
    let err = worker_bad.process_next_task(&mut ctl, 2_100).unwrap_err();
    assert!(matches!(err, ContractError::MalformedInference { attempts: 2, .. }));

    let expected_artifact =
        WriteClassificationArtifactTool::canonical_target_path(&sandbox_root, &g_fail.task_id);
    assert!(
        !expected_artifact.exists(),
        "no tool side effect may execute on malformed inference"
    );

    let failed_summary = ctl.query_goal(&g_fail.goal_id).unwrap();
    assert_eq!(failed_summary.task_status, TaskStatus::Failed);
    assert!(failed_summary
        .status_reason
        .unwrap_or_default()
        .contains("malformed inference"));
}

/// §8.1 Case 5: Permission changes — revoking action/approval or triggering global pause before
/// dispatch withholds the effect and records an operator-visible reason.
#[test]
fn case_5_permission_revocation_and_pause_before_dispatch_withhold_effect() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("artifacts");
    let note_path = fixture_note_path();

    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
    )
    .unwrap();
    let backend = LabeledFixtureClassifierBackend::new_deterministic();
    // H-01: worker registers before claiming.
    common::register_test_worker(&mut ctl, "worker-1", 1_000);
    let worker = WorkerRuntime::new(WorkerConfig::new("worker-1", sandbox_root.clone()), &backend);

    // Subcase 5a: Action revoked in policy before proposal evaluation
    let g1 = ctl
        .submit_note_goal("req-perm-policy", "owner", "notes.local", &note_path, 1_000)
        .unwrap();
    ctl.revoke_action(ActionType::WriteClassificationArtifact);
    let err1 = worker.process_next_task(&mut ctl, 1_100).unwrap_err();
    assert!(matches!(err1, ContractError::PolicyDenied { .. }));
    assert!(
        !WriteClassificationArtifactTool::canonical_target_path(&sandbox_root, &g1.task_id)
            .exists()
    );
    let s1 = ctl.query_goal(&g1.goal_id).unwrap();
    assert_eq!(s1.task_status, TaskStatus::Blocked);
    assert!(s1.status_reason.unwrap_or_default().contains("revoked"));

    // Subcase 5b: Action re-granted, but approval is revoked AFTER issuance and BEFORE dispatch
    ctl.grant_action(ActionType::WriteClassificationArtifact);
    let g2 = ctl
        .submit_note_goal("req-perm-revoke-midflight", "owner", "notes.local", &note_path, 2_000)
        .unwrap();
    let err2 = worker
        .process_next_task_with_pre_dispatch_hook(&mut ctl, 2_100, |c, _lease, appr| {
            c.revoke_approval(&appr.approval_id, "owner_revoked_prior_to_effect", 2_104)
                .unwrap();
        })
        .unwrap_err();
    assert!(matches!(err2, ContractError::ApprovalInvalid { .. }));
    assert!(
        !WriteClassificationArtifactTool::canonical_target_path(&sandbox_root, &g2.task_id)
            .exists()
    );
    let s2 = ctl.query_goal(&g2.goal_id).unwrap();
    assert_eq!(s2.task_status, TaskStatus::Blocked);
    assert!(s2
        .status_reason
        .unwrap_or_default()
        .contains("owner_revoked_prior_to_effect"));

    let revoked = ctl
        .submit_note_goal("req-perm-after-approval", "owner", "notes.local", &note_path, 2_500)
        .unwrap();
    let denial = worker.process_next_task_with_pre_dispatch_hook(&mut ctl, 2_510, |c, _, _| {
        c.revoke_action(ActionType::WriteClassificationArtifact);
    }).unwrap_err();
    assert!(matches!(denial, ContractError::PolicyDenied { .. }));
    assert_eq!(ctl.query_goal(&revoked.goal_id).unwrap().task_status, TaskStatus::Blocked);
    assert!(!WriteClassificationArtifactTool::canonical_target_path(&sandbox_root, &revoked.task_id).exists());
    ctl.grant_action(ActionType::WriteClassificationArtifact);

    // Subcase 5c: Emergency global pause activated immediately before effect boundary
    let g3 = ctl
        .submit_note_goal("req-perm-pause-midflight", "owner", "notes.local", &note_path, 3_000)
        .unwrap();
    let err3 = worker
        .process_next_task_with_pre_dispatch_hook(&mut ctl, 3_100, |c, _lease, _appr| {
            c.set_global_pause(true, Some("emergency_stop_test"), 3_104)
                .unwrap();
        })
        .unwrap_err();
    assert!(matches!(err3, ContractError::GlobalPauseActive { .. }));
    assert!(
        !WriteClassificationArtifactTool::canonical_target_path(&sandbox_root, &g3.task_id)
            .exists()
    );
    let s3 = ctl.query_goal(&g3.goal_id).unwrap();
    assert_eq!(s3.task_status, TaskStatus::Blocked);
    assert!(s3
        .status_reason
        .unwrap_or_default()
        .contains("emergency_stop_test"));
}

/// §8.1 Case 6: Crash after write — worker terminates after atomic publication and before ack.
/// Next worker lease reconciles and adopts matching artifact; conflicting digest enters `UnknownOutcome`.
#[test]
fn case_6_crash_after_write_reconciles_matching_and_flags_conflicting_artifact() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("artifacts");
    let note_path = fixture_note_path();

    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
    )
    .unwrap();
    let backend = LabeledFixtureClassifierBackend::new_deterministic();

    // Subcase 6a: Worker crashes right after writing valid artifact; lease expires; retry adopts it
    let g_adopt = ctl
        .submit_note_goal("req-crash-adopt", "owner", "notes.local", &note_path, 10_000)
        .unwrap();
    // H-01: workers register before claiming.
    common::register_test_worker(&mut ctl, "worker-crash", 10_000);
    common::register_test_worker(&mut ctl, "worker-recover", 10_000);
    let crashing_worker = WorkerRuntime::new(
        WorkerConfig::new("worker-crash", sandbox_root.clone()),
        &backend,
    )
    .with_execution_fault(ExecutionFault::CrashAfterAtomicWriteBeforeAck);

    let crash_err = crashing_worker.process_next_task(&mut ctl, 10_100).unwrap_err();
    assert!(crash_err.to_string().contains("simulated_worker_crash"));

    let canonical_root = sandbox_root.canonicalize().unwrap();
    let written_path =
        WriteClassificationArtifactTool::canonical_target_path(&canonical_root, &g_adopt.task_id);
    assert!(written_path.exists(), "artifact was written before crash");
    let crash_digest = sha256_hex(&std::fs::read(&written_path).unwrap());

    // Advance past 30s lease deadline so next worker claims generation 2 and reconciles
    let recovery_worker = WorkerRuntime::new(
        WorkerConfig::new("worker-recover", sandbox_root.clone()),
        &backend,
    );
    let adopted = recovery_worker
        .process_next_task(&mut ctl, 45_000)
        .unwrap()
        .unwrap();
    assert_eq!(adopted.task_status, TaskStatus::Completed);
    assert_eq!(adopted.lease_generation, 2);
    assert_eq!(
        adopted.status_reason.as_deref(),
        Some("reconciled_existing_verified_artifact")
    );
    assert_eq!(
        adopted.result_digest_sha256.as_deref(),
        Some(crash_digest.as_str())
    );

    // Subcase 6b: Conflicting artifact already present on disk -> suspends in UnknownOutcome for review
    let g_conflict = ctl
        .submit_note_goal("req-crash-conflict", "owner", "notes.local", &note_path, 50_000)
        .unwrap();
    let conflict_path =
        WriteClassificationArtifactTool::canonical_target_path(&canonical_root, &g_conflict.task_id);
    std::fs::create_dir_all(conflict_path.parent().unwrap()).unwrap();
    let tampered = ClassificationArtifact {
        schema_version: ARTIFACT_SCHEMA_VERSION,
        goal_id: g_conflict.goal_id.clone(),
        task_id: g_conflict.task_id.clone(),
        source_ref: note_path.to_string_lossy().into_owned(),
        source_sha256: "0000000000000000000000000000000000000000000000000000000000000000".into(),
        category: NoteCategory::Reminder,
        backend_id: "tampered".into(),
        is_test_fake: true,
    };
    std::fs::write(&conflict_path, serde_json::to_vec_pretty(&tampered).unwrap()).unwrap();

    let conflict_err = recovery_worker
        .process_next_task(&mut ctl, 50_100)
        .unwrap_err();
    assert!(matches!(conflict_err, ContractError::AmbiguousEffect { .. }));

    let conflict_summary = ctl.query_goal(&g_conflict.goal_id).unwrap();
    assert_eq!(conflict_summary.task_status, TaskStatus::UnknownOutcome);
    assert!(conflict_summary
        .status_reason
        .unwrap_or_default()
        .contains("requires operator review"));
}

#[test]
fn models_lock_parses_and_enforces_integrity_fields() {
    let raw = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("models.lock"),
    )
    .expect("read models.lock");
    let parsed = ModelLockFile::parse_toml(&raw).expect("parse models.lock");
    assert_eq!(parsed.schema_version, 1);
    assert!(parsed.models.len() >= 8);
    for m in &parsed.models {
        if m.status != "experimental_disabled" {
            assert_eq!(m.sha256.len(), 64, "model {} missing 64-hex sha256", m.id);
            assert!(m.size_bytes > 0);
        }
    }
}
