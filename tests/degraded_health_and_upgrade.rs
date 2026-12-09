//! §10.1 Degraded-operation health snapshot, storage reserve/floor faults, protocol mismatch,
//! and schema upgrade / failed-migration recovery tests.

use cognitive_os::contracts::ops::{
    CaptureInboxRequest, WorkerRegistration, ACTIVE_PROTOCOL_VERSION,
};
use cognitive_os::contracts::{
    ActionType, ContractError, NoteCategory, ProposedAction, SubmitGoalRequest, TaskStatus,
    WriteArtifactArgs, ACTION_SCHEMA_VERSION,
};
use cognitive_os::memory::{DurableStore, MemoryEntryInput};
use tempfile::TempDir;

fn sample_goal_req(request_id: &str) -> SubmitGoalRequest {
    SubmitGoalRequest {
        request_id: request_id.into(),
        owner: "owner".into(),
        scope: "notes.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: "fixtures/project-note.txt".into(),
        input_bytes: b"Project milestone facts".to_vec(),
        priority: 50,
    }
}

/// §10.1 Rows 1 & 3: Asleep worker / model down continues Inbox capture & review on controller,
/// groups queued tasks by `required_capability`, requires capability re-registration after
/// heartbeat expiry, and stops incompatible protocol dispatch while keeping worker visible.
#[test]
fn degraded_worker_asleep_and_protocol_mismatch_health_and_recovery() {
    let tmp = TempDir::new().unwrap();
    let mut store = DurableStore::open(&tmp.path().join("controller.db")).unwrap();

    // Queue a System 2 task while worker has never connected
    let g = store
        .submit_goal(&sample_goal_req("req-health-1"), 10_000)
        .unwrap();

    // Offline Inbox capture still works while worker is asleep and inference is disabled!
    let inbox = store
        .capture_inbox_item(
            &CaptureInboxRequest {
                request_id: "inb-while-asleep".into(),
                raw_text: "Check Pi SD free space tomorrow".into(),
                source: "cli".into(),
                scope: "inbox.personal".into(),
                url_ref: None,
                owner_timezone: "America/Chicago".into(),
            },
            10_100,
        )
        .unwrap();
    assert_eq!(inbox.status, "open");

    // Unregistered worker cannot claim
    let unreg_err = store
        .claim_next_task_for_registered_worker("worker-pc", 30_000, 10_200)
        .unwrap_err();
    assert!(matches!(unreg_err, ContractError::PolicyDenied { .. }));

    // Worker registers with INCOMPATIBLE protocol version 99 -> visible in health, dispatch blocked
    store
        .register_worker_heartbeat(
            &WorkerRegistration {
                worker_id: "worker-pc".into(),
                protocol_version: 99,
                capabilities: vec!["inference.system2".into()],
                model_ready: true,
                suspended_reason: None,
                free_storage_bytes: 200_000_000_000,
                sampled_at_ms: 10_500,
                heartbeat_ttl_ms: 15_000,
            },
            10_500,
        )
        .unwrap();

    let snap_incompat = store.health_snapshot(11_000).unwrap();
    assert_eq!(
        snap_incompat.queued_by_capability.get("inference.system2"),
        Some(&1)
    );
    let w_node = snap_incompat
        .nodes
        .iter()
        .find(|n| n.node_id == "worker-pc")
        .expect("worker visible");
    assert!(!w_node.protocol_compatible);
    assert!(w_node
        .compatibility_reason
        .as_deref()
        .unwrap_or_default()
        .contains("protocol_version_mismatch"));

    let incompat_err = store
        .claim_next_task_for_registered_worker("worker-pc", 30_000, 11_100)
        .unwrap_err();
    assert!(incompat_err
        .to_string()
        .contains("protocol_version_mismatch"));

    // Worker upgrades to compatible protocol, but its heartbeat later expires (worker asleep)
    store
        .register_worker_heartbeat(
            &WorkerRegistration {
                worker_id: "worker-pc".into(),
                protocol_version: ACTIVE_PROTOCOL_VERSION,
                capabilities: vec!["inference.system2".into()],
                model_ready: true,
                suspended_reason: None,
                free_storage_bytes: 200_000_000_000,
                sampled_at_ms: 12_000,
                heartbeat_ttl_ms: 5_000,
            },
            12_000,
        )
        .unwrap();

    // At t = 90_000 (heartbeat expired & sample > 60s old), health shows offline + stale sample
    let snap_asleep = store.health_snapshot(90_000).unwrap();
    let w_asleep = snap_asleep
        .nodes
        .iter()
        .find(|n| n.node_id == "worker-pc")
        .unwrap();
    assert!(!w_asleep.reachable);
    assert!(w_asleep.sample_stale);
    assert!(store
        .claim_next_task_for_registered_worker("worker-pc", 30_000, 90_000)
        .is_err());

    // Re-registering capabilities with active model leases the original queued task cleanly
    store
        .register_worker_heartbeat(
            &WorkerRegistration {
                worker_id: "worker-pc".into(),
                protocol_version: ACTIVE_PROTOCOL_VERSION,
                capabilities: vec!["inference.system2".into()],
                model_ready: true,
                suspended_reason: None,
                free_storage_bytes: 200_000_000_000,
                sampled_at_ms: 91_000,
                heartbeat_ttl_ms: 30_000,
            },
            91_000,
        )
        .unwrap();
    let leased = store
        .claim_next_task_for_registered_worker("worker-pc", 30_000, 91_100)
        .unwrap()
        .expect("task leased after compatible capability re-registration");
    assert_eq!(leased.goal_id, g.goal_id);
}

/// §10.1 Row 2: Storage approaching reserve pauses optional indexing; breaching hard floor
/// fails durable commit without acknowledgement; freeing space and resubmitting the same
/// `request_id` produces exactly one saved item.
#[test]
fn storage_reserve_pauses_indexing_and_hard_floor_recovers_idempotently() {
    let tmp = TempDir::new().unwrap();
    let mut store = DurableStore::open(&tmp.path().join("controller.db")).unwrap();
    store.set_storage_thresholds(500_000_000, 100_000_000);

    // 1. Soft reserve breached (250 MB free < 500 MB soft reserve, >= 100 MB floor)
    store.set_simulated_free_storage_bytes(Some(250_000_000));
    let snap = store.health_snapshot(1_000).unwrap();
    assert!(snap.optional_indexing_paused);
    assert!(snap
        .storage_reserve_reason
        .unwrap_or_default()
        .contains("optional_indexing_paused"));

    // 2. Hard floor breached (20 MB free < 100 MB floor) -> durable save rejected & withheld
    store.set_simulated_free_storage_bytes(Some(20_000_000));
    let req = sample_goal_req("req-storage-retry-1");
    let err = store.submit_goal(&req, 2_000).unwrap_err();
    assert!(err.to_string().contains("storage_reserve_exhausted"));

    // 3. Free space restored -> resubmit identical request_id twice -> one saved goal
    store.set_simulated_free_storage_bytes(Some(2_000_000_000));
    let saved1 = store.submit_goal(&req, 3_000).unwrap();
    let saved2 = store.submit_goal(&req, 3_100).unwrap();
    assert_eq!(saved1.goal_id, saved2.goal_id);
}

/// §10.1 Row 4 & Upgrade Drill: Upgrade from schema v1 -> v2 preserving a pending prospective
/// reminder, an approved draft, and an `unknown_outcome` task with distinct permissions;
/// verify separate backup vs. restore-drill timestamps; then simulate a failed v3 migration
/// and verify execution stays paused, pre-upgrade snapshot is retained, and restore drill reconciles.
#[test]
fn schema_v1_to_v2_upgrade_preserves_records_and_failed_v3_retains_snapshot() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("upgrade.db");
    let v2_backup = tmp.path().join("backups/post-v2.db");
    let v3_pre_snap = tmp.path().join("backups/pre-v3.db");

    // 1. Initialize at schema version 1 ONLY
    {
        let mut v1 = DurableStore::open_up_to_version(&db_path, 1).unwrap();
        assert_eq!(v1.current_schema_version().unwrap(), 1);

        // (a) Pending prospective reminder memory in v1
        v1.insert_memory(
            &MemoryEntryInput {
                record_id: "rem-v1-pending".into(),
                memory_class: "prospective".into(),
                scope: "reminders.personal".into(),
                sensitivity: "personal".into(),
                source_kind: "owner_confirmed".into(),
                source_ref: "cli:v1".into(),
                statement: "Renew passport before autumn trip".into(),
                confidence_bp: 10_000,
                valid_from_ms: 1_000,
                expires_at_ms: Some(900_000),
            },
            1_000,
        )
        .unwrap();

        // (b) Approved draft task in v1
        let g_approved = v1
            .submit_goal(&sample_goal_req("req-v1-approved"), 2_000)
            .unwrap();
        let lease_a = v1.claim_next_task("worker-v1", 30_000, 2_100).unwrap().unwrap();
        let prop_a = ProposedAction {
            task_id: lease_a.task_id.clone(),
            attempt_id: lease_a.attempt_id.clone(),
            lease_generation: lease_a.lease_generation,
            scope: "notes.local".into(),
            action_type: ActionType::WriteClassificationArtifact,
            schema_version: ACTION_SCHEMA_VERSION,
            args: WriteArtifactArgs {
                goal_id: g_approved.goal_id.clone(),
                task_id: lease_a.task_id.clone(),
                source_ref: lease_a.input_ref.clone(),
                source_sha256: lease_a.input_sha256.clone(),
                category: NoteCategory::Project,
                backend_id: "test_fake:v1".into(),
                is_test_fake: true,
            },
            target_path: "/tmp/v1/classification.json".into(),
        };
        let appr_a = v1.record_issued_approval(&prop_a, 60_000, 2_200).unwrap();
        assert!(!appr_a.approval_id.is_empty());

        // (c) Uncertain outcome (`unknown_outcome`) task in v1
        let g_uncertain = v1
            .submit_goal(&sample_goal_req("req-v1-uncertain"), 3_000)
            .unwrap();
        let lease_u = v1.claim_next_task("worker-v1", 30_000, 3_100).unwrap().unwrap();
        v1.transition_task_terminal_or_blocked(
            &lease_u.task_id,
            lease_u.lease_generation,
            TaskStatus::UnknownOutcome,
            "missing_submission_receipt_v1",
            None,
            3_200,
        )
        .unwrap();
        assert_eq!(
            v1.get_goal_summary(&g_uncertain.goal_id).unwrap().task_status,
            TaskStatus::UnknownOutcome
        );
    }

    // 2. Reopen with full v2 migration -> verify all 3 v1 records & separate backup/drill timestamps
    let mut v2 = DurableStore::open_up_to_version(&db_path, 2).unwrap();
    assert_eq!(v2.current_schema_version().unwrap(), 2);

    let rem_hits = v2
        .search_memory_scoped("passport", &["reminders.personal"], false, 5_000, 5)
        .unwrap();
    assert_eq!(rem_hits.len(), 1);
    assert!(v2
        .search_memory_scoped("passport", &["notes.local"], false, 5_000, 5)
        .unwrap()
        .is_empty());

    let review = v2.build_needs_review_view(5_000).unwrap();
    assert!(
        review
            .items
            .iter()
            .any(|i| i.summary.contains("missing_submission_receipt_v1")),
        "v1 unknown_outcome preserved and visible in v2 Needs Review"
    );

    v2.record_verified_backup(&v2_backup, 10_000).unwrap();
    let verified_tasks = v2
        .record_restore_drill(&v2_backup, "drill_ok", 15_500)
        .unwrap();
    assert_eq!(verified_tasks, 2);

    let health_ok = v2.health_snapshot(16_000).unwrap();
    assert_eq!(health_ok.backup.last_backup_at_ms, Some(10_000));
    assert_eq!(health_ok.backup.last_restore_drill_at_ms, Some(15_500));

    // 3. Inject failing v3 migration -> pauses execution, retains pre-v3 snapshot, surfaces v3 failure
    let bad_v3_sql = "ALTER TABLE tasks ADD COLUMN broken_col INTEGER; INVALID_SQL_SYNTAX_HERE;";
    let mig_err = v2
        .apply_upgrade_with_snapshot(3, "0003_broken_upgrade", bad_v3_sql, &v3_pre_snap, 20_000)
        .unwrap_err();
    assert!(mig_err.to_string().contains("migration_v3_failed"));
    assert!(v3_pre_snap.exists(), "pre-upgrade snapshot retained");

    let health_failed = v2.health_snapshot(20_100).unwrap();
    assert_eq!(health_failed.schema_version, 2);
    assert_eq!(health_failed.failed_migration_version, Some(3));
    assert!(health_failed.global_pause_active);

    // Restore copy with compatible v2 binary and verify task count parity (2 tasks)
    let restored_count = v2
        .record_restore_drill(&v3_pre_snap, "pre_v3_recovery_drill", 21_000)
        .unwrap();
    assert_eq!(restored_count, 2);
}
