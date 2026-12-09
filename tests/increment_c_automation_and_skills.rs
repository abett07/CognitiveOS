//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Increment C Complete (T-034, T-035, T-036):
//! - AUT-01/02/05/06/07 + AGT-10: Versioned workflow templates, fixture dry-run gate, event dedup,
//!   human takeover pause/resume, ambiguous block, and safe rollback without effect replay
//! - AGT-02/04/09: Subtask delegation blocking authority/token escalation, scoped task workspace,
//!   and compensation blocking irreversible external effects while requiring fresh approval for undo
//! - JOB-05/06 + LRN-02/04: Correspondence reconciliation (including ambiguity) + follow-up cadence
//!   limits + skill registry blocking promotion on failed regression suite

use std::collections::BTreeMap;

use cognitive_career::{
    draft_application_followup, reconcile_application_correspondence, ApplicationSnapshotSummary,
    CorrespondenceMessage,
};
use cognitive_cognition::{
    export_workflow_template, import_workflow_template, ConditionRule, WorkflowDefinition,
    WorkflowStep,
};
use cognitive_contracts::{ContractError, SubmitGoalRequest};
use cognitive_memory::automation::DelegationRequest;
use cognitive_memory::DurableStore;

fn sample_workflow(version: i64) -> WorkflowDefinition {
    WorkflowDefinition {
        workflow_id: "wf-digest".into(),
        version,
        schema_version: 1,
        trigger_event_kind: "inbox_batch".into(),
        required_scopes: vec!["notes.local".into()],
        max_loop_iterations: 4,
        steps: vec![
            WorkflowStep {
                step_id: "prepare".into(),
                action_kind: "stage_note".into(),
                condition: None,
                depends_on: vec![],
                irreversible_external: false,
                compensating_action: Some("unstage_note".into()),
            },
            WorkflowStep {
                step_id: "notify".into(),
                action_kind: "send_digest".into(),
                condition: Some(ConditionRule::Equals {
                    key: "mode".into(),
                    value: "notify".into(),
                }),
                depends_on: vec!["prepare".into()],
                irreversible_external: true,
                compensating_action: None,
            },
        ],
    }
}

#[test]
fn versioned_workflow_fixture_gate_dedup_human_resume_ambiguous_block_and_rollback() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("workflow.db");
    drop(DurableStore::open_up_to_version(&db_path, 9).unwrap());
    let mut store = DurableStore::open(&db_path).unwrap();
    assert!(store.current_schema_version().unwrap() >= 10);

    // 1. Export & reimport workflow template (v1) -> starts disabled, cannot activate untested.
    let exported = export_workflow_template(&sample_workflow(1)).unwrap();
    let imported = import_workflow_template(&exported).unwrap();
    let saved_v1 = store.save_workflow_version(&imported, 1_000).unwrap();
    assert_eq!(saved_v1.status, "disabled");
    assert!(matches!(
        store.activate_workflow_version("wf-digest", 1, 1_010),
        Err(ContractError::PolicyDenied { .. })
    ));

    // 2. Run deterministic dry-run fixture -> simulated with zero external effects, then activate.
    let ctx = BTreeMap::from([("mode".into(), "notify".into())]);
    let report = store
        .test_workflow_version("wf-digest", 1, &ctx, 1_020)
        .unwrap();
    assert!(report.simulated && !report.external_effects_executed);
    assert_eq!(report.executed_steps, vec!["prepare", "notify"]);
    assert_eq!(
        store
            .activate_workflow_version("wf-digest", 1, 1_030)
            .unwrap()
            .status,
        "active"
    );

    // 3. Duplicate event executes at most 1 logical run, survives restart, supports human resume.
    let (run1, created1) = store
        .trigger_workflow_run("wf-digest", "evt-900", r#"{"step":0}"#, 1_040)
        .unwrap();
    assert!(created1);
    assert_eq!(run1.workflow_version, 1);

    let (dup, created_dup) = store
        .trigger_workflow_run("wf-digest", "evt-900", r#"{"step":0}"#, 1_041)
        .unwrap();
    assert!(!created_dup);
    assert_eq!(dup.run_id, run1.run_id);

    store
        .pause_run_for_human(&run1.run_id, "owner review needed", 1_050)
        .unwrap();
    drop(store);
    let mut reopened = DurableStore::open(&db_path).unwrap();
    let resumed = reopened
        .resume_run_after_human(&run1.run_id, r#"{"owner_ok":true}"#, 1_060)
        .unwrap();
    assert_eq!(resumed.status, "running");

    // 4. Test & activate v2, trigger an ambiguous run (cannot be resumed), then rollback to v1.
    reopened
        .save_workflow_version(&sample_workflow(2), 1_070)
        .unwrap();
    reopened
        .test_workflow_version("wf-digest", 2, &ctx, 1_080)
        .unwrap();
    reopened
        .activate_workflow_version("wf-digest", 2, 1_090)
        .unwrap();

    let (run_v2, _) = reopened
        .trigger_workflow_run("wf-digest", "evt-901", r#"{"step":0}"#, 1_100)
        .unwrap();
    assert_eq!(run_v2.workflow_version, 2);
    reopened
        .mark_run_ambiguous(&run_v2.run_id, "lost external receipt", 1_110)
        .unwrap();
    assert!(matches!(
        reopened.resume_run_after_human(&run_v2.run_id, "{}", 1_120),
        Err(ContractError::PolicyDenied { .. })
    ));

    reopened
        .rollback_workflow_version("wf-digest", 1, 1_130)
        .unwrap();
    let (run_after_rb, _) = reopened
        .trigger_workflow_run("wf-digest", "evt-902", r#"{"step":0}"#, 1_140)
        .unwrap();
    assert_eq!(run_after_rb.workflow_version, 1);
    // Ambiguous v2 run stays pinned & ambiguous after rollback (no blind replay).
    assert_eq!(reopened.get_workflow_run(&run_v2.run_id).unwrap().status, "ambiguous");
}

#[test]
fn delegation_blocks_authority_escalation_workspace_scopes_and_compensation_gates() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&temp.path().join("delegation.db")).unwrap();

    let goal = store
        .submit_goal(
            &SubmitGoalRequest {
                request_id: "req-del-parent".into(),
                owner: "owner".into(),
                scope: "projects.cog".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/project-note.txt".into(),
                input_bytes: b"Project delegation test".to_vec(),
                priority: 50,
            },
            1_000,
        )
        .unwrap();

    // Child cannot escalate authority actions or exceed parent token budget.
    let bad_action = DelegationRequest {
        subtask_id: "sub-bad-act".into(),
        delegate_role: "critic".into(),
        scope: "projects.cog".into(),
        requested_actions: vec!["write_classification_artifact".into(), "shell_exec".into()],
        max_tokens: 256,
        deadline_ms: 10_000,
        input_json: "{}".into(),
    };
    assert!(matches!(
        store.delegate_subtask(
            &goal.goal_id,
            &["write_classification_artifact"],
            512,
            &bad_action,
            1_010
        ),
        Err(ContractError::PolicyDenied { .. })
    ));

    let bad_tokens = DelegationRequest {
        requested_actions: vec!["write_classification_artifact".into()],
        max_tokens: 1_024,
        ..bad_action.clone()
    };
    assert!(matches!(
        store.delegate_subtask(
            &goal.goal_id,
            &["write_classification_artifact"],
            512,
            &bad_tokens,
            1_011
        ),
        Err(ContractError::PolicyDenied { .. })
    ));

    let ok_req = DelegationRequest {
        subtask_id: "sub-ok".into(),
        requested_actions: vec!["write_classification_artifact".into()],
        max_tokens: 256,
        ..bad_action
    };
    let delegated = store
        .delegate_subtask(
            &goal.goal_id,
            &["write_classification_artifact"],
            512,
            &ok_req,
            1_012,
        )
        .unwrap();
    assert_eq!(delegated.status, "queued");

    // Shared task workspace keeps provenance & filters by allowed scopes.
    store
        .link_task_workspace_artifact(
            "lnk-1",
            &goal.task_id,
            "planner",
            "projects.cog",
            "plan",
            "art-plan-1",
            "source:owner",
            1_020,
        )
        .unwrap();
    assert_eq!(
        store
            .list_task_workspace_links(&goal.task_id, &["projects.cog"])
            .unwrap()
            .len(),
        1
    );
    assert!(store
        .list_task_workspace_links(&goal.task_id, &["other.scope"])
        .unwrap()
        .is_empty());

    // Compensation blocks irreversible external effects and requires fresh approval for reversible ones.
    let mut store2 = store;
    store2
        .save_workflow_version(&sample_workflow(1), 1_025)
        .unwrap();
    store2
        .test_workflow_version(
            "wf-digest",
            1,
            &BTreeMap::from([("mode".into(), "notify".into())]),
            1_026,
        )
        .unwrap();
    store2
        .activate_workflow_version("wf-digest", 1, 1_027)
        .unwrap();
    let (run, _) = store2
        .trigger_workflow_run("wf-digest", "evt-comp", "{}", 1_028)
        .unwrap();

    store2
        .register_compensation("comp-rev", &run.run_id, "prepare", false, Some("unstage_note"), 1_030)
        .unwrap();
    store2
        .register_compensation("comp-ext", &run.run_id, "notify", true, None, 1_031)
        .unwrap();

    assert!(matches!(
        store2.execute_compensation("comp-ext", "appr-undo-1", 1_035),
        Err(ContractError::PolicyDenied { .. })
    ));
    let undone = store2
        .execute_compensation("comp-rev", "appr-undo-2", 1_036)
        .unwrap();
    assert_eq!(undone.status, "executed");
}

#[test]
fn correspondence_reconciliation_followup_limits_and_skill_regression_gate() {
    let snap1 = ApplicationSnapshotSummary {
        snapshot_id: "snap-gh-1".into(),
        ats_platform: "greenhouse".into(),
        ats_job_id: "123".into(),
        company: "Helios Systems".into(),
        title: "Rust Kernel Engineer".into(),
        resume_sha256: "abc".into(),
        submission_state: "submitted".into(),
    };
    let snap2 = ApplicationSnapshotSummary {
        snapshot_id: "snap-gh-2".into(),
        title: "Distributed Storage Engineer".into(),
        ..snap1.clone()
    };

    // Single unambiguous match vs ambiguous multi-snapshot match.
    let msg = CorrespondenceMessage {
        message_id: "email-55".into(),
        from_domain: "helios.example".into(),
        subject: "Technical Interview Invitation at Helios Systems".into(),
        body: "We would love to schedule your interview.".into(),
        received_at_ms: 5_000,
    };
    let unique = reconcile_application_correspondence(&msg, &[snap1.clone()]);
    assert_eq!(unique.classification, "interview");
    assert!(!unique.ambiguous);
    assert_eq!(unique.matched_snapshot_id.as_deref(), Some("snap-gh-1"));

    let amb = reconcile_application_correspondence(&msg, &[snap1.clone(), snap2]);
    assert!(amb.ambiguous);
    assert!(amb.matched_snapshot_id.is_none());

    // Follow-up cadence rejects too-early (<7d) or capped (>=2 prior), permits 8d / 1 prior.
    assert!(matches!(
        draft_application_followup(&snap1, 3, 0),
        Err(ContractError::PolicyDenied { .. })
    ));
    assert!(matches!(
        draft_application_followup(&snap1, 14, 2),
        Err(ContractError::PolicyDenied { .. })
    ));
    let draft = draft_application_followup(&snap1, 8, 1).unwrap();
    assert_eq!(draft.status, "draft");

    // Skill registry blocks promotion when regression failed, allows after passing.
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&temp.path().join("skills.db")).unwrap();
    store
        .register_skill_version("skill-triage", 1, &["notes.local".into()], 2_000)
        .unwrap();
    store
        .record_skill_regression("skill-triage", 1, false, "1 assertion failed", 2_010)
        .unwrap();
    assert!(matches!(
        store.promote_skill_version("skill-triage", 1, 2_020),
        Err(ContractError::PolicyDenied { .. })
    ));

    store
        .register_skill_version("skill-triage", 2, &["notes.local".into()], 2_030)
        .unwrap();
    store
        .record_skill_regression("skill-triage", 2, true, "14/14 passed", 2_040)
        .unwrap();
    let promoted = store
        .promote_skill_version("skill-triage", 2, 2_050)
        .unwrap();
    assert!(promoted.enabled);
}
