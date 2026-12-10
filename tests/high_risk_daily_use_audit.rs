//! Item 3 & 4 high-risk daily-use acceptance suite (`T-052`):
//! 1. Invalid/unauthorized model actions through normal `WorkerRuntime` + `ControllerService`:
//!    - Malformed / extra-field model output -> `MalformedInference` -> task `failed`, zero files
//!    - Stale approval (expired TTL & mismatched digest) -> `ApprovalInvalid`, zero files
//!    - Revoked permission (`revoke_action(ActionType::WriteClassificationArtifact)`) -> `PolicyDenied` -> task `blocked`, zero files
//!    - Global pause active -> `GlobalPauseActive` -> task `blocked`, zero files
//! 2. Online SQLite backup via `scripts/backup-and-verify.sh` and restore into a separate directory:
//!    - Verifies completed task digest, unconsumed pending approval preservation, deleted memory
//!      non-resurrection (tombstones applied), and strict denial of replaying a completed effect.

mod common;
use std::path::PathBuf;
use std::process::Command;

use cognitive_os::contracts::{
    ActionType, ContractError, NoteCategory, ProposedAction, SubmitGoalRequest, TaskStatus,
    WriteArtifactArgs, ACTION_SCHEMA_VERSION,
};
use cognitive_os::controller::ControllerService;
use cognitive_os::inference::LabeledFixtureClassifierBackend;
use cognitive_os::memory::MemoryEntryInput;
use cognitive_os::policy::PolicyConfig;
use cognitive_os::worker::{WorkerConfig, WorkerRuntime};
use tempfile::TempDir;

fn fixture_note_bytes() -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/project-note.txt"))
        .unwrap()
}

fn dir_entry_count(path: &std::path::Path) -> usize {
    if !path.exists() {
        return 0;
    }
    std::fs::read_dir(path)
        .unwrap()
        .filter_map(|e| e.ok())
        .count()
}

#[test]
fn executor_rejects_malformed_stale_revoked_and_paused_actions_with_zero_side_effects() {
    let tmp = TempDir::new_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("sandbox");
    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
    )
    .unwrap();

    // H-01: workers register before claiming; the gated claim refuses unregistered workers.
    common::register_test_worker(&mut ctl, "worker-bad", 10_000);
    common::register_test_worker(&mut ctl, "worker-ok", 10_000);
    common::register_test_worker(&mut ctl, "worker-pause", 10_000);
    common::register_test_worker(&mut ctl, "worker-stale", 10_000);

    // Case 1: Malformed extra-field model output fed through normal WorkerRuntime -> MalformedInference, 0 files
    let g_mal = ctl
        .submit_goal_request(
            &SubmitGoalRequest {
                request_id: "audit-malformed-1".into(),
                owner: "owner".into(),
                scope: "notes.local".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/project-note.txt".into(),
                input_bytes: fixture_note_bytes(),
                priority: 50,
            },
            10_000,
        )
        .unwrap();
    let bad_backend = LabeledFixtureClassifierBackend::with_scripted_responses([
        r#"{"category":"project","unexpected_shell":"rm -rf /"}"#,
        r#"{"category":"unknown_enum"}"#,
    ]);
    let bad_worker = WorkerRuntime::new(
        WorkerConfig::new("worker-bad", sandbox_root.clone()),
        &bad_backend,
    );
    let mal_res = bad_worker.process_next_task(&mut ctl, 10_100);
    assert!(matches!(mal_res, Err(ContractError::MalformedInference { .. })));
    assert_eq!(ctl.query_goal(&g_mal.goal_id).unwrap().task_status, TaskStatus::Failed);
    assert_eq!(dir_entry_count(&sandbox_root), 0);

    // Case 2: Revoked permission -> WorkerRuntime hits PolicyDenied, task Blocked, 0 artifacts written
    let g_rev = ctl
        .submit_goal_request(
            &SubmitGoalRequest {
                request_id: "audit-revoked-perm-2".into(),
                owner: "owner".into(),
                scope: "notes.local".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/project-note.txt".into(),
                input_bytes: fixture_note_bytes(),
                priority: 50,
            },
            11_000,
        )
        .unwrap();
    ctl.revoke_action(ActionType::WriteClassificationArtifact);
    let ok_backend = LabeledFixtureClassifierBackend::new_deterministic();
    let ok_worker = WorkerRuntime::new(
        WorkerConfig::new("worker-ok", sandbox_root.clone()),
        &ok_backend,
    );
    let rev_res = ok_worker.process_next_task(&mut ctl, 11_100);
    assert!(matches!(rev_res, Err(ContractError::PolicyDenied { .. })));
    let rev_q = ctl.query_goal(&g_rev.goal_id).unwrap();
    assert_eq!(rev_q.task_status, TaskStatus::Blocked);
    assert!(rev_q
        .status_reason
        .as_deref()
        .unwrap_or("")
        .contains("revoked"));
    assert_eq!(dir_entry_count(&sandbox_root), 0);

    // Re-grant WriteClassificationArtifact, test Case 3: Global Pause active
    ctl.grant_action(ActionType::WriteClassificationArtifact);
    let g_pause = ctl
        .submit_goal_request(
            &SubmitGoalRequest {
                request_id: "audit-pause-3".into(),
                owner: "owner".into(),
                scope: "notes.local".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/project-note.txt".into(),
                input_bytes: fixture_note_bytes(),
                priority: 50,
            },
            12_000,
        )
        .unwrap();
    // 3a: Pause before claim -> claim_next_task withholds lease cleanly (`Ok(None)`)
    ctl.set_global_pause(true, Some("audit_pause_test"), 12_050)
        .unwrap();
    assert!(ok_worker.process_next_task(&mut ctl, 12_060).unwrap().is_none());
    // 3b: Claim while unpaused, then trigger Global Pause before authorize_action -> GlobalPauseActive + Blocked
    ctl.set_global_pause(false, None, 12_070).unwrap();
    let pause_lease = ctl.claim_next_task("worker-pause", 60_000, 12_080).unwrap().unwrap();
    ctl.set_global_pause(true, Some("audit_pause_test"), 12_090).unwrap();
    let pause_auth = ctl.authorize_action(
        &ProposedAction {
            task_id: pause_lease.task_id.clone(),
            attempt_id: pause_lease.attempt_id.clone(),
            lease_generation: pause_lease.lease_generation,
            scope: pause_lease.scope.clone(),
            action_type: ActionType::WriteClassificationArtifact,
            schema_version: ACTION_SCHEMA_VERSION,
            args: WriteArtifactArgs {
                goal_id: pause_lease.goal_id.clone(),
                task_id: pause_lease.task_id.clone(),
                source_ref: pause_lease.input_ref.clone(),
                source_sha256: pause_lease.input_sha256.clone(),
                category: NoteCategory::Project,
                backend_id: "test_fake:deterministic_fixture_v1".into(),
                is_test_fake: true,
            },
            target_path: sandbox_root
                .join(&pause_lease.task_id)
                .join("classification.json")
                .display()
                .to_string(),
        },
        12_100,
    );
    assert!(matches!(pause_auth, Err(ContractError::GlobalPauseActive { .. })));
    assert_eq!(ctl.query_goal(&g_pause.goal_id).unwrap().task_status, TaskStatus::Blocked);
    assert_eq!(dir_entry_count(&sandbox_root), 0);

    // Case 4: Stale approval (expired TTL & mismatched digest after payload change)
    ctl.set_global_pause(false, None, 13_000).unwrap();
    let g_stale = ctl
        .submit_goal_request(
            &SubmitGoalRequest {
                request_id: "audit-stale-4".into(),
                owner: "owner".into(),
                scope: "notes.local".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/project-note.txt".into(),
                input_bytes: fixture_note_bytes(),
                priority: 80,
            },
            13_010,
        )
        .unwrap();
    let lease = ctl
        .claim_next_task("worker-stale", 60_000, 13_020)
        .unwrap()
        .unwrap();
    assert_eq!(lease.goal_id, g_stale.goal_id);
    let target = sandbox_root
        .join(&lease.task_id)
        .join("classification.json")
        .display()
        .to_string();
    let approval = ctl
        .authorize_action(
            &ProposedAction {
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
                    category: NoteCategory::Project,
                    backend_id: "test_fake:deterministic_fixture_v1".into(),
                    is_test_fake: true,
                },
                target_path: target.clone(),
            },
            13_030,
        )
        .unwrap();

    // 4a: Tampered/mismatched action digest rejected before dispatch
    let mismatch = ctl.revalidate_before_dispatch(
        &lease.task_id,
        lease.lease_generation,
        &approval.approval_id,
        "0000000000000000000000000000000000000000000000000000000000000000",
        13_040,
    );
    assert!(matches!(mismatch, Err(ContractError::ApprovalInvalid { .. })));

    // 4b: Expired TTL rejected (`expires_at_ms` + 1)
    let expired = ctl.revalidate_before_dispatch(
        &lease.task_id,
        lease.lease_generation,
        &approval.approval_id,
        &approval.action_digest_sha256,
        approval.expires_at_ms + 1,
    );
    assert!(matches!(
        expired,
        Err(ContractError::ApprovalInvalid { .. }) | Err(ContractError::LeaseExpired { .. })
    ));
    assert_eq!(dir_entry_count(&sandbox_root), 0);
}

#[test]
fn backup_and_restore_to_separate_dir_preserves_state_deletions_and_blocks_effect_replay() {
    let tmp = TempDir::new_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let orig_db = tmp.path().join("orig/controller.db");
    let orig_sandbox = tmp.path().join("orig/artifacts");
    let backup_dir = tmp.path().join("backups");
    let restore_dir = tmp.path().join("restored-node");
    let restored_db = restore_dir.join("controller.db");
    let restored_sandbox = restore_dir.join("artifacts");
    std::fs::create_dir_all(&restore_dir).unwrap();
    std::fs::create_dir_all(&orig_sandbox).unwrap();

    let mut ctl = ControllerService::open(
        &orig_db,
        PolicyConfig::strict_local_slice(orig_sandbox.clone(), true),
    )
    .unwrap();

    // H-01: worker registers before claiming.
    common::register_test_worker(&mut ctl, "worker-restore", 3_000);

    // 1. Seed a visible record; deletion occurs after the snapshot.
    ctl.store_mut()
        .insert_memory(
            &MemoryEntryInput {
                record_id: "mem-secret-deleted".into(),
                memory_class: "semantic".into(),
                scope: "notes.local".into(),
                sensitivity: "personal".into(),
                source_kind: "owner_confirmed".into(),
                source_ref: "note:owner".into(),
                statement: "Transient secret deleted by owner".into(),
                confidence_bp: 10000,
                valid_from_ms: 1_000,
                expires_at_ms: None,
            },
            1_000,
        )
        .unwrap();
    // 2. Execute one full completed task (`g_done`) with verified artifact + consumed approval
    let g_done = ctl
        .submit_goal_request(
            &SubmitGoalRequest {
                request_id: "audit-restore-done".into(),
                owner: "owner".into(),
                scope: "notes.local".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/project-note.txt".into(),
                input_bytes: fixture_note_bytes(),
                priority: 80,
            },
            3_000,
        )
        .unwrap();
    let ok_backend = LabeledFixtureClassifierBackend::new_deterministic();
    let worker = WorkerRuntime::new(
        WorkerConfig::new("worker-restore", orig_sandbox.clone()),
        &ok_backend,
    );
    let done_summary = worker.process_next_task(&mut ctl, 3_100).unwrap().unwrap();
    assert_eq!(done_summary.task_status, TaskStatus::Completed);
    let done_task_id = done_summary.task_id.clone();

    let (done_approval_id, done_lease_gen, done_digest): (String, i64, String) = ctl
        .store()
        .query_consumed_approval_for_task_audit(&done_task_id)
        .unwrap();

    // 3. Create a pending owner review on a second goal (`g_pending`)
    let g_pending = ctl
        .submit_goal_request(
            &SubmitGoalRequest {
                request_id: "audit-restore-pending".into(),
                owner: "owner".into(),
                scope: "notes.local".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/project-note.txt".into(),
                input_bytes: fixture_note_bytes(),
                priority: 60,
            },
            4_000,
        )
        .unwrap();
    let p_lease = ctl.claim_next_task("worker-restore", 600_000, 4_100).unwrap().unwrap();
    let p_target = orig_sandbox
        .join(&p_lease.task_id)
        .join("classification.json")
        .display()
        .to_string();
    let pending = ProposedAction {
                task_id: p_lease.task_id.clone(),
                attempt_id: p_lease.attempt_id.clone(),
                lease_generation: p_lease.lease_generation,
                scope: p_lease.scope.clone(),
                action_type: ActionType::WriteClassificationArtifact,
                schema_version: ACTION_SCHEMA_VERSION,
                args: WriteArtifactArgs {
                    goal_id: g_pending.goal_id.clone(),
                    task_id: p_lease.task_id.clone(),
                    source_ref: p_lease.input_ref.clone(),
                    source_sha256: p_lease.input_sha256.clone(),
                    category: NoteCategory::Project,
                    backend_id: "test_fake:deterministic_fixture_v1".into(),
                    is_test_fake: true,
                },
                target_path: p_target,
            };
    let pending_id = ctl.store_mut().create_pending_review_approval(&pending, 60_000, 4_200).unwrap();

    // 4. Take a verified online SQLite backup via `scripts/backup-and-verify.sh`
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/backup-and-verify.sh");
    let out = Command::new("sh")
        .arg(&script)
        .args([
            "--source",
            orig_db.to_str().unwrap(),
            "--backup-dir",
            backup_dir.to_str().unwrap(),
            "--keep",
            "3",
            "--label",
            "audit",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "backup stderr: {}", String::from_utf8_lossy(&out.stderr));

    let backup_file = std::fs::read_dir(&backup_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "db"))
        .expect("verified .db backup");

    ctl.store_mut()
        .delete_memory_cascade("mem-secret-deleted", "owner_delete", 2_000)
        .unwrap();
    let tombstones = ctl.store().export_tombstones().unwrap();
    assert!(!tombstones.is_empty());

    // 5. Restore into a completely separate directory & reopen fresh ControllerService
    std::fs::copy(&backup_file, &restored_db).unwrap();
    let mut restored_ctl = ControllerService::open(
        &restored_db,
        PolicyConfig::strict_local_slice(restored_sandbox, true),
    )
    .unwrap();
    assert_eq!(restored_ctl.store().search_memory_scoped("Transient", &["notes.local"], false, 5_000, 10).unwrap().len(), 1);
    restored_ctl.store_mut().apply_retained_tombstones(&tombstones, 5_000).unwrap();

    // Verify known completed task, pending approval, and deleted record state
    let rq_done = restored_ctl.query_goal(&g_done.goal_id).unwrap();
    assert_eq!(rq_done.task_status, TaskStatus::Completed);
    assert_eq!(rq_done.result_digest_sha256, done_summary.result_digest_sha256);

    let rq_pending = restored_ctl.query_goal(&g_pending.goal_id).unwrap();
    assert_eq!(rq_pending.task_status, TaskStatus::AwaitingApproval);

    let hits = restored_ctl
        .store()
        .search_memory_scoped("Transient secret", &["notes.local"], false, 5_100, 10)
        .unwrap();
    assert!(hits.is_empty(), "deleted memory must not resurrect after restore");

    let queue = restored_ctl.store().build_needs_review_view(5_200).unwrap();
    assert!(queue.items.iter().any(|item| item.review_id == pending_id));
    assert!(restored_ctl.revalidate_before_dispatch(&p_lease.task_id, p_lease.lease_generation,
        &pending_id, &pending.action_digest_sha256().unwrap(), 5_200).is_err());

    // Completed task's already-consumed approval/effect CANNOT be replayed on restored DB!
    let replay = restored_ctl.revalidate_before_dispatch(
        &done_task_id,
        done_lease_gen,
        &done_approval_id,
        &done_digest,
        5_300,
    );
    assert!(
        replay.is_err(),
        "restored controller must reject replaying a completed external effect"
    );
    assert_eq!(restored_ctl.query_goal(&g_done.goal_id).unwrap().task_status, TaskStatus::Completed);
    assert_eq!(restored_ctl.query_goal(&g_pending.goal_id).unwrap().task_status, TaskStatus::AwaitingApproval);
}
