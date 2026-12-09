//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Increment A (Addendum COG-01, COG-02, AGT-01, AGT-08, SEC-02):
//! - Hierarchical Goal DAG validation, cycle rejection, restart persistence & failure blocking
//! - Dry-run plan preview with zero side effects
//! - Dynamic replanning retaining completed steps and invalidating changed approvals
//! - Device/worker revocation blocking registration and task claims after reconnect

use cognitive_cognition::{preview_plan, validate_dag, GoalNodeSpec, GoalNodeStatus, GoalPlanSpec};
use cognitive_contracts::ops::{WorkerRegistration, ACTIVE_PROTOCOL_VERSION};
use cognitive_contracts::{ContractError, SubmitGoalRequest};
use cognitive_memory::DurableStore;

fn sample_goal_req(request_id: &str) -> SubmitGoalRequest {
    SubmitGoalRequest {
        request_id: request_id.into(),
        owner: "owner".into(),
        scope: "projects.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: "fixtures/project-note.txt".into(),
        input_bytes: b"Project milestone: verify Increment A DAG and revocation.".to_vec(),
        priority: 50,
    }
}

#[test]
fn dag_rejects_cycles_and_dry_run_preview_has_no_side_effects() {
    let cyclic = GoalPlanSpec {
        nodes: vec![
            GoalNodeSpec {
                node_id: "step-a".into(),
                parent_node_id: None,
                title: "Step A".into(),
                action_kind: "analyze".into(),
                payload_json: "{}".into(),
                depends_on: vec!["step-b".into()],
            },
            GoalNodeSpec {
                node_id: "step-b".into(),
                parent_node_id: None,
                title: "Step B".into(),
                action_kind: "build".into(),
                payload_json: "{}".into(),
                depends_on: vec!["step-a".into()],
            },
        ],
    };
    assert!(matches!(
        validate_dag(&cyclic),
        Err(ContractError::InvalidState(_))
    ));

    let valid = GoalPlanSpec {
        nodes: vec![
            GoalNodeSpec {
                node_id: "root".into(),
                parent_node_id: None,
                title: "Research deadline".into(),
                action_kind: "inspect".into(),
                payload_json: r#"{"deadline":"2026-12-10"}"#.into(),
                depends_on: vec![],
            },
            GoalNodeSpec {
                node_id: "child-1".into(),
                parent_node_id: Some("root".into()),
                title: "Execute action".into(),
                action_kind: "write_artifact".into(),
                payload_json: r#"{"target":"summary.json"}"#.into(),
                depends_on: vec!["root".into()],
            },
        ],
    };
    let preview = preview_plan(&valid).unwrap();
    assert!(preview.simulated);
    assert!(!preview.effects_executed);
    assert_eq!(preview.estimated_steps, 2);
    assert_eq!(preview.topological_order, vec!["root", "child-1"]);
}

#[test]
fn hierarchical_goal_dag_unblocks_successors_survives_restart_and_blocks_on_failure() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("dag.db");

    // Verify clean v6 -> v7 upgrade.
    drop(DurableStore::open_up_to_version(&db_path, 6).unwrap());
    let mut store = DurableStore::open(&db_path).unwrap();
    assert!(store.current_schema_version().unwrap() >= 7);

    let goal = store.submit_goal(&sample_goal_req("req-dag-1"), 1_000).unwrap();
    let spec = GoalPlanSpec {
        nodes: vec![
            GoalNodeSpec {
                node_id: "prep".into(),
                parent_node_id: None,
                title: "Gather inputs".into(),
                action_kind: "collect".into(),
                payload_json: r#"{"src":"inbox"}"#.into(),
                depends_on: vec![],
            },
            GoalNodeSpec {
                node_id: "draft".into(),
                parent_node_id: Some("prep".into()),
                title: "Draft plan".into(),
                action_kind: "draft".into(),
                payload_json: r#"{"mode":"safe"}"#.into(),
                depends_on: vec!["prep".into()],
            },
            GoalNodeSpec {
                node_id: "verify".into(),
                parent_node_id: Some("prep".into()),
                title: "Verify draft".into(),
                action_kind: "verify".into(),
                payload_json: r#"{"strict":true}"#.into(),
                depends_on: vec!["draft".into()],
            },
        ],
    };

    let created = store.create_goal_plan(&goal.goal_id, &spec, 1_010).unwrap();
    let status_of = |plan: &cognitive_cognition::GoalPlanView, id: &str| {
        plan.nodes
            .iter()
            .find(|n| n.node_id == id)
            .unwrap()
            .status
    };
    assert_eq!(status_of(&created, "prep"), GoalNodeStatus::Ready);
    assert_eq!(status_of(&created, "draft"), GoalNodeStatus::Pending);
    assert_eq!(status_of(&created, "verify"), GoalNodeStatus::Pending);

    // Completing 'pending' successor before prerequisite must fail.
    assert!(store.complete_goal_node("draft", "{}", 1_011).is_err());

    // Complete prerequisite -> unblocks 'draft', while 'verify' remains pending.
    let after_prep = store
        .complete_goal_node("prep", r#"{"ok":true}"#, 1_020)
        .unwrap();
    assert_eq!(status_of(&after_prep, "prep"), GoalNodeStatus::Completed);
    assert_eq!(status_of(&after_prep, "draft"), GoalNodeStatus::Ready);
    assert_eq!(status_of(&after_prep, "verify"), GoalNodeStatus::Pending);

    // Restart DurableStore and confirm persisted DAG state & failure propagation.
    drop(store);
    let mut reopened = DurableStore::open(&db_path).unwrap();
    let after_fail = reopened
        .fail_goal_node("draft", "missing upstream confirmation", 1_030)
        .unwrap();
    assert_eq!(status_of(&after_fail, "prep"), GoalNodeStatus::Completed);
    assert_eq!(status_of(&after_fail, "draft"), GoalNodeStatus::Failed);
    assert_eq!(status_of(&after_fail, "verify"), GoalNodeStatus::Blocked);
    let verify_node = after_fail
        .nodes
        .iter()
        .find(|n| n.node_id == "verify")
        .unwrap();
    assert!(verify_node
        .status_reason
        .as_deref()
        .unwrap()
        .contains("prerequisite failed: draft"));
}

#[test]
fn dynamic_replanning_retains_completed_steps_and_invalidates_changed_approval() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&temp.path().join("replan.db")).unwrap();

    let goal = store
        .submit_goal(&sample_goal_req("req-replan-1"), 2_000)
        .unwrap();
    let spec = GoalPlanSpec {
        nodes: vec![
            GoalNodeSpec {
                node_id: "step-1".into(),
                parent_node_id: None,
                title: "Initial baseline".into(),
                action_kind: "scan".into(),
                payload_json: r#"{"deadline":"2026-12-12"}"#.into(),
                depends_on: vec![],
            },
            GoalNodeSpec {
                node_id: "step-2".into(),
                parent_node_id: None,
                title: "Submit report".into(),
                action_kind: "write_artifact".into(),
                payload_json: r#"{"deadline":"2026-12-12"}"#.into(),
                depends_on: vec!["step-1".into()],
            },
        ],
    };

    store.create_goal_plan(&goal.goal_id, &spec, 2_010).unwrap();
    store
        .complete_goal_node("step-1", r#"{"scanned":3}"#, 2_020)
        .unwrap();

    // Approve step-2 with original deadline payload.
    let approved = store.approve_goal_node("step-2", 2_030).unwrap();
    assert_eq!(
        approved.approval_digest_sha256.as_deref(),
        Some(approved.payload_sha256.as_str())
    );

    // Completed step-1 cannot be replanned (retains completed effect).
    assert!(matches!(
        store.replan_goal_node("step-1", r#"{"deadline":"2026-12-15"}"#, 2_040),
        Err(ContractError::InvalidState(_))
    ));

    // Mid-plan changed deadline on unfinished step-2 updates version and clears approval.
    let replanned = store
        .replan_goal_node("step-2", r#"{"deadline":"2026-12-15"}"#, 2_050)
        .unwrap();
    assert_eq!(replanned.version, 2);
    assert!(
        replanned.approval_digest_sha256.is_none(),
        "changed payload must invalidate prior approval"
    );
}

#[test]
fn revoked_worker_cannot_register_or_claim_tasks_after_reconnect() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("revocation.db");
    let mut store = DurableStore::open(&db_path).unwrap();

    let reg = WorkerRegistration {
        worker_id: "laptop-worker-1".into(),
        protocol_version: ACTIVE_PROTOCOL_VERSION,
        capabilities: vec!["classify_note".into()],
        model_ready: true,
        suspended_reason: None,
        free_storage_bytes: 1024 * 1024 * 1024,
        sampled_at_ms: 1_000,
        heartbeat_ttl_ms: 30_000,
    };
    store.register_worker_heartbeat(&reg, 1_000).unwrap();
    store
        .submit_goal(&sample_goal_req("req-revoke-1"), 1_001)
        .unwrap();

    // Revoke device; survives restart and blocks reconnect registration & lease claim.
    store
        .revoke_worker("laptop-worker-1", "key rotation test", 1_002)
        .unwrap();
    drop(store);

    let mut reopened = DurableStore::open(&db_path).unwrap();
    let reg_err = reopened
        .register_worker_heartbeat(&reg, 1_010)
        .expect_err("revoked worker must not re-register");
    assert!(matches!(reg_err, ContractError::Unauthorized(_)));

    let claim_err = reopened
        .claim_next_task("laptop-worker-1", 30_000, 1_011)
        .expect_err("revoked worker must not claim tasks");
    assert!(matches!(claim_err, ContractError::Unauthorized(_)));

    let reg_claim_err = reopened
        .claim_next_task_for_registered_worker("laptop-worker-1", 30_000, 1_012)
        .expect_err("revoked worker must not dispatch via registered claim");
    assert!(matches!(reg_claim_err, ContractError::Unauthorized(_)));
}
