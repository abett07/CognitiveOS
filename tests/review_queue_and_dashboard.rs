//! §16.3 Actionable Needs Review Queue, concurrent dashboard tab optimistic locking,
//! and live authenticated `/dashboard` HTML parity tests.

mod common;
use std::thread;
use std::time::Duration;

use cognitive_os::api::{build_authenticated_router, ApiServerState, RemoteControllerClient};
use cognitive_os::contracts::ops::{ReviewCategory, ReviewDecisionRequest};
use cognitive_os::contracts::{
    ActionType, ContractError, NoteCategory, ProposedAction, SubmitGoalRequest, TaskStatus,
    WriteArtifactArgs, ACTION_SCHEMA_VERSION,
};
use cognitive_os::controller::ControllerService;
use cognitive_os::memory::MemoryEntryInput;
use cognitive_os::policy::PolicyConfig;
use tempfile::TempDir;

const REVIEW_TOKEN: &str = "cogos-review-dashboard-token-0123456789abcdef";

fn goal_req(id: &str) -> SubmitGoalRequest {
    SubmitGoalRequest {
        request_id: id.into(),
        owner: "owner".into(),
        scope: "notes.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: "fixtures/project-note.txt".into(),
        input_bytes: b"Synthetic note payload".to_vec(),
        priority: 50,
    }
}

/// Exercises all 4 rows of the §16.3 table + concurrent 2-tab version race + live `/dashboard` HTML view.
#[test]
fn needs_review_all_four_situations_concurrent_tabs_and_live_dashboard_parity() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("controller.db");
    let sandbox_root = tmp.path().join("artifacts");
    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
    )
    .unwrap();

    // H-01: worker registers before claiming.
    common::register_test_worker(&mut ctl, "worker-1", 1_000);

    // --- Situation 1: Pending application/action draft changed after preview ---
    let g_draft = ctl.submit_goal_request(&goal_req("req-rev-draft"), 1_000).unwrap();
    let proposal = ProposedAction {
        task_id: g_draft.task_id.clone(),
        attempt_id: "att-preview-1".into(),
        lease_generation: 0,
        scope: "notes.local".into(),
        action_type: ActionType::WriteClassificationArtifact,
        schema_version: ACTION_SCHEMA_VERSION,
        args: WriteArtifactArgs {
            goal_id: g_draft.goal_id.clone(),
            task_id: g_draft.task_id.clone(),
            source_ref: "fixtures/project-note.txt".into(),
            source_sha256: g_draft.input_sha256.clone(),
            category: NoteCategory::Project,
            backend_id: "test_fake:v1".into(),
            is_test_fake: true,
        },
        target_path: sandbox_root
            .join(&g_draft.task_id)
            .join("classification.json")
            .to_string_lossy()
            .into_owned(),
    };
    let original_digest = proposal.action_digest_sha256().unwrap();
    let approval_id = ctl
        .store_mut()
        .create_pending_review_approval(&proposal, 300_000, 1_100)
        .unwrap();

    // Attempting to approve against a CHANGED draft payload digest MUST fail closed!
    let changed_err = ctl
        .store_mut()
        .apply_review_decision(
            &ReviewDecisionRequest::DecideApproval {
                approval_id: approval_id.clone(),
                expected_version: 1,
                approve: true,
                current_action_digest: "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
                    .into(),
                decided_by: "owner_tab_1".into(),
            },
            1_200,
        )
        .unwrap_err();
    assert!(matches!(changed_err, ContractError::ApprovalInvalid { .. }));

    // --- Situation 2: Uncertain external outcome (missing receipt) ---
    let g_uncertain = ctl
        .submit_goal_request(&goal_req("req-rev-uncertain"), 2_000)
        .unwrap();
    let lease_u = ctl.claim_next_task("worker-1", 30_000, 2_100).unwrap().unwrap();
    ctl.report_ambiguous_effect(
        &lease_u.task_id,
        lease_u.lease_generation,
        "eff-missing-receipt",
        "submission_receipt_missing_after_timeout",
        2_200,
    )
    .unwrap();

    // --- Situation 3: Two sources disagree on a profile fact ---
    ctl.store_mut()
        .insert_topic_memory(
            "candidate.work_location",
            &MemoryEntryInput {
                record_id: "mem-loc-resume-old".into(),
                memory_class: "semantic".into(),
                scope: "profile.general".into(),
                sensitivity: "personal".into(),
                source_kind: "model_inferred".into(),
                source_ref: "parsed_old_doc".into(),
                statement: "Candidate requires on-site Seattle office".into(),
                confidence_bp: 7000,
                valid_from_ms: 1_000,
                expires_at_ms: None,
            },
            2_500,
        )
        .unwrap();
    ctl.store_mut()
        .insert_topic_memory(
            "candidate.work_location",
            &MemoryEntryInput {
                record_id: "mem-loc-notes-new".into(),
                memory_class: "semantic".into(),
                scope: "profile.general".into(),
                sensitivity: "personal".into(),
                source_kind: "model_inferred".into(),
                source_ref: "recent_note".into(),
                statement: "Candidate prefers remote US Central timezone".into(),
                confidence_bp: 8000,
                valid_from_ms: 2_000,
                expires_at_ms: None,
            },
            2_600,
        )
        .unwrap();

    // --- Situation 4: Worker cannot start a task (queued/blocked capability) ---
    let g_blocked = ctl
        .submit_goal_request(&goal_req("req-rev-missing-cap"), 3_000)
        .unwrap();

    // Spin up live authenticated `/dashboard` + `/v1/review` server and verify UI & concurrent tabs
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let (addr, shutdown_tx) = rt.block_on(async move {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router =
            build_authenticated_router(ApiServerState::new(ctl, REVIEW_TOKEN.to_string()));
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });
        (addr, tx)
    });

    let base_url = format!("http://{addr}");
    let approval_id_clone = approval_id.clone();
    let uncertain_tid = g_uncertain.task_id.clone();
    let blocked_tid = g_blocked.task_id.clone();

    thread::spawn(move || {
        let client_tab_a =
            RemoteControllerClient::new(&base_url, REVIEW_TOKEN, Duration::from_secs(5)).unwrap();
        let client_tab_b =
            RemoteControllerClient::new(&base_url, REVIEW_TOKEN, Duration::from_secs(5)).unwrap();

        // Compare live `/dashboard` HTML against persisted `/v1/review` state (§13.1 Verification rule!)
        let review = client_tab_a.needs_review(4_000).unwrap();
        assert!(review
            .items
            .iter()
            .any(|i| i.category == ReviewCategory::PendingApproval && i.review_id == approval_id_clone));
        assert!(review
            .items
            .iter()
            .any(|i| i.category == ReviewCategory::UncertainOutcome && i.review_id == uncertain_tid));
        assert!(review.items.iter().any(|i| {
            i.category == ReviewCategory::DisputedMemoryFact
                && i.review_id == "candidate.work_location"
        }));
        assert!(review
            .items
            .iter()
            .any(|i| i.category == ReviewCategory::BlockedWorkerCapability && i.review_id == blocked_tid));

        let html = client_tab_a
            .fetch_dashboard_html("America/Chicago", 4_000)
            .unwrap();
        assert!(html.contains("role=\"status\" aria-live=\"polite\""));
        assert!(html.contains(&format!("id=\"review-row-{approval_id_clone}\"")));
        assert!(html.contains(&format!("aria-label=\"approve for review item {approval_id_clone}\"")));
        assert!(html.contains("submission_receipt_missing_after_timeout"));
        assert!(html.contains("candidate.work_location"));

        // Concurrent two-tab race on the same `expected_version = 1` approval:
        // Tab A approves unmodified digest; Tab B rejects stale version 1 -> Tab A commits, Tab B sees recorded state!
        let res_tab_a = client_tab_a
            .decide_review(
                ReviewDecisionRequest::DecideApproval {
                    approval_id: approval_id_clone.clone(),
                    expected_version: 1,
                    approve: true,
                    current_action_digest: original_digest,
                    decided_by: "owner_tab_a".into(),
                },
                4_100,
            )
            .unwrap();
        let res_tab_b = client_tab_b
            .decide_review(
                ReviewDecisionRequest::DecideApproval {
                    approval_id: approval_id_clone,
                    expected_version: 1,
                    approve: false,
                    current_action_digest: String::new(),
                    decided_by: "owner_tab_b".into(),
                },
                4_105,
            )
            .unwrap();
        assert!(res_tab_a.committed);
        assert!(!res_tab_b.committed);
        assert_eq!(res_tab_b.current_state_note, "already_decided:approved");

        // Situation 2: Dismissing uncertain outcome notice NEVER re-submits or leaves `unknown_outcome`
        let uncertain_item = review
            .items
            .iter()
            .find(|i| i.review_id == uncertain_tid)
            .unwrap();
        let res_uncertain = client_tab_a
            .decide_review(
                ReviewDecisionRequest::HandleUncertainOutcome {
                    task_id: uncertain_tid.clone(),
                    expected_version: uncertain_item.version,
                    action: "dismiss_notice".into(),
                    decided_by: "owner".into(),
                },
                4_200,
            )
            .unwrap();
        assert!(res_uncertain.committed);
        assert_eq!(res_uncertain.task_status, Some(TaskStatus::UnknownOutcome));

        // Situation 3: Resolve disputed memory fact -> future queries return confirmed fact + provenance
        let mem_item = review
            .items
            .iter()
            .find(|i| i.review_id == "candidate.work_location")
            .unwrap();
        let res_mem = client_tab_a
            .decide_review(
                ReviewDecisionRequest::ResolveDisputedMemory {
                    topic_key: "candidate.work_location".into(),
                    expected_version: mem_item.version,
                    selected_or_corrected_statement:
                        "Candidate confirmed remote US Central timezone".into(),
                    decided_by: "owner".into(),
                },
                4_300,
            )
            .unwrap();
        assert!(res_mem.committed);

        // Situation 4: Select fallback route on queued/blocked worker task -> preserves goal & records selector
        let blocked_item = review
            .items
            .iter()
            .find(|i| i.review_id == blocked_tid)
            .unwrap();
        let res_reroute = client_tab_a
            .decide_review(
                ReviewDecisionRequest::RerouteOrCancelTask {
                    task_id: blocked_tid,
                    expected_version: blocked_item.version,
                    action: "select_fallback".into(),
                    fallback_capability: Some("system1.pi_cpu".into()),
                    decided_by: "owner_console".into(),
                },
                4_400,
            )
            .unwrap();
        assert!(res_reroute.committed);
        assert!(res_reroute
            .current_state_note
            .contains("rerouted_to:system1.pi_cpu_by:owner_console"));
    })
    .join()
    .unwrap();

    let _ = shutdown_tx.send(());
    drop(rt);

    // Reopen SQLite DB directly to verify confirmed memory provenance & preserved unknown_outcome
    let reopened = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root, true),
    )
    .unwrap();
    let hits = reopened
        .store()
        .search_memory_scoped("timezone", &["profile.general"], false, 5_000, 5)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].source_kind, "owner_confirmed");
    assert!(hits[0].source_ref.starts_with("review_resolution:owner:"));
    assert_eq!(
        reopened.query_goal(&g_uncertain.goal_id).unwrap().task_status,
        TaskStatus::UnknownOutcome
    );
}
