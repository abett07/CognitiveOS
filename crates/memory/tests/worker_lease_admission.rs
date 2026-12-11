//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]

use std::path::Path;

use cognitive_contracts::ops::{
    ReviewDecisionRequest, WorkerRegistration, ACTIVE_PROTOCOL_VERSION, NO_LLM_CAPABILITY,
    SYSTEM2_CAPABILITY,
};
use cognitive_contracts::{ContractError, SubmitGoalRequest};
use cognitive_memory::DurableStore;
use rusqlite::Connection;

fn submit(store: &mut DurableStore, id: &str, priority: i32, now_ms: i64) -> String {
    store
        .submit_goal(
            &SubmitGoalRequest {
                request_id: id.into(),
                owner: "owner".into(),
                scope: "notes.local".into(),
                goal_kind: "classify_note".into(),
                input_ref: format!("note:{id}"),
                input_bytes: b"Project notes".to_vec(),
                priority,
            },
            now_ms,
        )
        .unwrap()
        .task_id
}

fn reroute(store: &mut DurableStore, task_id: &str, capability: &str, now_ms: i64) {
    let decision = store
        .apply_review_decision(
            &ReviewDecisionRequest::RerouteOrCancelTask {
                task_id: task_id.into(),
                expected_version: 1,
                action: "select_fallback".into(),
                fallback_capability: Some(capability.into()),
                decided_by: "owner_console".into(),
            },
            now_ms,
        )
        .unwrap();
    assert!(decision.committed);
}

fn register(store: &mut DurableStore, capability: &str, now_ms: i64) {
    store
        .register_worker_heartbeat(
            &WorkerRegistration {
                worker_id: "worker".into(),
                protocol_version: ACTIVE_PROTOCOL_VERSION,
                capabilities: vec!["classify_note".into(), capability.into()],
                model_ready: capability != NO_LLM_CAPABILITY,
                suspended_reason: None,
                free_storage_bytes: 1024 * 1024 * 1024,
                sampled_at_ms: now_ms,
                heartbeat_ttl_ms: 1_000,
            },
            now_ms,
        )
        .unwrap();
}

fn assert_no_lease_rows(db: &Connection, task_id: &str) {
    let (status, attempts, generation, has_lease, has_artifact): (String, i64, i64, bool, bool) =
        db.query_row(
            "SELECT status, attempt_count, lease_generation,
                    active_attempt_id IS NOT NULL OR lease_worker_id IS NOT NULL
                        OR lease_deadline_ms IS NOT NULL,
                    result_artifact_ref IS NOT NULL OR result_digest_sha256 IS NOT NULL
             FROM tasks WHERE task_id = ?1",
            [task_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .unwrap();
    assert_eq!(
        (status.as_str(), attempts, generation, has_lease, has_artifact),
        ("queued", 0, 0, false, false),
        "task {task_id}"
    );

    let (attempt_rows, history_rows, approval_rows, effect_rows): (i64, i64, i64, i64) = db
        .query_row(
            "SELECT (SELECT COUNT(*) FROM task_attempts WHERE task_id = ?1),
                    (SELECT COUNT(*) FROM task_history WHERE task_id = ?1),
                    (SELECT COUNT(*) FROM approvals WHERE task_id = ?1),
                    (SELECT COUNT(*) FROM effects WHERE task_id = ?1)",
            [task_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (attempt_rows, history_rows, approval_rows, effect_rows),
        (0, 1, 0, 0), // Only the original submission writes a history row.
        "task {task_id}"
    );
}

fn reopen_for_inspection(path: &Path) -> Connection {
    Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

#[test]
fn capable_fifo_task_does_not_authorize_the_incompatible_priority_winner() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = temp.path().join("admission.db");
    let mut store = DurableStore::open(&path).unwrap();
    let fifo = submit(&mut store, "fifo", 10, 1_000);
    let winner = submit(&mut store, "priority", 90, 2_000);
    reroute(&mut store, &winner, NO_LLM_CAPABILITY, 2_100);
    register(&mut store, SYSTEM2_CAPABILITY, 2_200);

    assert!(store
        .claim_next_task_for_registered_worker("worker", 30_000, 2_300)
        .unwrap()
        .is_none());
    drop(store);

    let db = reopen_for_inspection(&path);
    assert_no_lease_rows(&db, &fifo);
    assert_no_lease_rows(&db, &winner);
}

#[test]
fn no_llm_worker_can_claim_the_aged_winner_with_incompatible_neighbors() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = temp.path().join("admission.db");
    let mut store = DurableStore::open(&path).unwrap();
    let fifo = submit(&mut store, "fifo", 1, 1_000);
    reroute(&mut store, &fifo, "inference.local_http", 1_050);
    let aged = submit(&mut store, "aged", 20, 1_100);
    let newer = submit(&mut store, "newer", 65, 3_601_000);
    reroute(&mut store, &newer, "inference.local_http", 3_601_010);
    register(&mut store, NO_LLM_CAPABILITY, 3_601_020);

    // FIFO scores 51, the default System 2 route scores 70, and the newest task scores 65.
    let lease = store
        .claim_next_task_for_registered_worker("worker", 30_000, 3_601_030)
        .unwrap()
        .unwrap();
    assert_eq!(lease.task_id, aged);
    assert_eq!(lease.scope, "notes.local");
    assert_eq!(lease.lease_generation, 1);
    drop(store);

    let db = reopen_for_inspection(&path);
    assert_no_lease_rows(&db, &fifo);
    assert_no_lease_rows(&db, &newer);
    let (attempt_count, attempt_task_id): (i64, String) = db
        .query_row("SELECT COUNT(*), MIN(task_id) FROM task_attempts", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!((attempt_count, attempt_task_id), (1, aged));
}

#[test]
fn expired_registration_leaves_matching_task_untouched_until_heartbeat_refresh() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = temp.path().join("admission.db");
    let mut store = DurableStore::open(&path).unwrap();
    let task = submit(&mut store, "matching", 90, 1_000);
    register(&mut store, SYSTEM2_CAPABILITY, 2_000);
    let err = store
        .claim_next_task_for_registered_worker("worker", 30_000, 3_001)
        .unwrap_err();
    assert!(
        matches!(err, ContractError::PolicyDenied { reason } if reason.contains("heartbeat expired"))
    );
    drop(store);

    let db = reopen_for_inspection(&path);
    assert_no_lease_rows(&db, &task);
    drop(db);

    let mut store = DurableStore::open(&path).unwrap();
    register(&mut store, SYSTEM2_CAPABILITY, 3_002);
    let lease = store
        .claim_next_task_for_registered_worker("worker", 30_000, 3_002)
        .unwrap()
        .unwrap();
    assert_eq!(lease.task_id, task);
    assert_eq!(lease.lease_generation, 1);
}
