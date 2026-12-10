//! Integrated Autonomous Evolution Runtime Acceptance Suite (`T-081..T-083`):
//! 1. Automatic experience capture from real `ControllerService` task lifecycles (zero manual
//!    `POST /v1/evolution/episodes` calls; zero collection while disabled by default).
//! 2. Automatic runtime fault clustering (`GET /v1/evolution/faults`) respecting `unknown_outcome`.
//! 3. Autonomous micro dream (`POST /v1/evolution/dreams/autonomous`) reading real episodes.
//! 4. 3-Generation Controlled Recursive Loop (Gen 0 -> Gen 1 [promoted & consumed] ->
//!    Gen 2 [honest negative held-out failure, rejected] -> Gen 3 [promoted & consumed] ->
//!    rollback restores Gen 1 cleanly across controller restart).

mod common;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use cognitive_os::api::{build_authenticated_router, ApiServerState};
use cognitive_os::contracts::{
    ActionType, NoteCategory, ProposedAction, SubmitGoalRequest, VerifiedEffectEvidence,
    WriteArtifactArgs, ACTION_SCHEMA_VERSION,
};
use cognitive_os::controller::ControllerService;
use cognitive_os::policy::PolicyConfig;
use reqwest::blocking::Client;
use reqwest::StatusCode;
use tempfile::TempDir;

const TOKEN: &str = "cogos-integrated-evolution-runtime-token-2026";

fn spawn_on_db(
    rt: &tokio::runtime::Runtime,
    db_path: &Path,
    sandbox: &Path,
) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let svc = ControllerService::open(
        db_path,
        PolicyConfig::strict_local_slice(sandbox.to_path_buf(), true),
    )
    .expect("open controller");
    let app = build_authenticated_router(ApiServerState::new(svc, TOKEN.to_string()));
    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .expect("serve");
        });
        (addr, tx)
    })
}

fn goal_req(id: &str, scope: &str) -> SubmitGoalRequest {
    SubmitGoalRequest {
        request_id: id.into(),
        owner: "owner".into(),
        scope: scope.into(),
        goal_kind: "classify_note".into(),
        input_ref: format!("fixtures/{id}.txt"),
        input_bytes: format!("Synthetic runtime payload for {id}").into_bytes(),
        priority: 50,
    }
}

#[test]
fn integrated_auto_capture_fault_clustering_autonomous_dream_and_3gen_recursive_loop() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("sandbox");

    // Step 1: Run real ControllerService task lifecycles:
    // - While evolution is paused by default -> 0 episodes captured (`EVO-T01`)
    // - After owner opt-in -> completed, 2 malformed failures, and 1 unknown_outcome are
    //   AUTOMATICALLY captured into `experience_episodes` with zero manual episode calls!
    {
        let mut ctl = ControllerService::open(
            &db_path,
            PolicyConfig::strict_local_slice(sandbox.clone(), true),
        )
        .expect("open ctl");

        // H-01: worker registers before claiming.
        common::register_test_worker(&mut ctl, "worker-1", 1_000);

        // Disabled by default: complete a goal -> 0 episodes captured
        let g0 = ctl
            .submit_goal_request(&goal_req("req-paused-0", "notes.local"), 1_000)
            .unwrap();
        let l0 = ctl.claim_next_task("worker-1", 30_000, 1_100).unwrap().unwrap();
        ctl.report_malformed_inference(&l0.task_id, l0.lease_generation, "malformed json", 1_200)
            .unwrap();
        assert_eq!(ctl.store().list_experience_episodes(None, 50).unwrap().len(), 0);
        let _ = g0;

        // Owner opts in
        ctl.store_mut()
            .set_evolution_pause(false, Some("owner_opt_in_runtime"), 2_000)
            .unwrap();

        // Real task 1: Verified completion
        let g1 = ctl
            .submit_goal_request(&goal_req("req-auto-ok", "notes.local"), 2_100)
            .unwrap();
        let l1 = ctl.claim_next_task("worker-1", 30_000, 2_200).unwrap().unwrap();
        let art_path = sandbox.join(&l1.task_id).join("classification.json");
        std::fs::create_dir_all(art_path.parent().unwrap()).unwrap();
        std::fs::write(&art_path, r#"{"category":"project"}"#).unwrap();
        let proposal = ProposedAction {
            task_id: l1.task_id.clone(),
            attempt_id: l1.attempt_id.clone(),
            lease_generation: l1.lease_generation,
            scope: "notes.local".into(),
            action_type: ActionType::WriteClassificationArtifact,
            schema_version: ACTION_SCHEMA_VERSION,
            args: WriteArtifactArgs {
                goal_id: g1.goal_id.clone(),
                task_id: l1.task_id.clone(),
                source_ref: "fixtures/req-auto-ok.txt".into(),
                source_sha256: g1.input_sha256.clone(),
                category: NoteCategory::Project,
                backend_id: "test_fake:v1".into(),
                is_test_fake: true,
            },
            target_path: art_path.to_string_lossy().into_owned(),
        };
        let approval = ctl.authorize_action(&proposal, 2_300).unwrap();
        let digest = proposal.action_digest_sha256().unwrap();
        ctl.revalidate_before_dispatch(
            &l1.task_id,
            l1.lease_generation,
            &approval.approval_id,
            &digest,
            2_350,
        )
        .unwrap();
        ctl.complete_verified(
            &l1.task_id,
            l1.lease_generation,
            &VerifiedEffectEvidence {
                effect_key: format!("eff-{}", l1.task_id),
                approval_id: approval.approval_id.clone(),
                action_digest_sha256: digest.clone(),
                artifact_path: art_path.to_string_lossy().into_owned(),
                artifact_sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                    .into(),
                category: NoteCategory::Project,
                backend_id: "test_fake:v1".into(),
                adopted_from_prior_attempt: false,
                verifier_version: "v1".into(),
            },
            2_400,
        )
        .unwrap();

        // Real tasks 2 & 3: Repeated malformed schema failures
        for (idx, ts) in [(2, 3_000i64), (3, 4_000i64)] {
            let _g = ctl
                .submit_goal_request(&goal_req(&format!("req-auto-fail-{idx}"), "notes.local"), ts)
                .unwrap();
            let l = ctl.claim_next_task("worker-1", 30_000, ts + 100).unwrap().unwrap();
            ctl.report_malformed_inference(
                &l.task_id,
                l.lease_generation,
                "malformed schema output from model",
                ts + 200,
            )
            .unwrap();
        }

        // Real task 4: Ambiguous external effect (`unknown_outcome`)
        let _g4 = ctl
            .submit_goal_request(&goal_req("req-auto-ambig", "notes.local"), 5_000)
            .unwrap();
        let l4 = ctl.claim_next_task("worker-1", 30_000, 5_100).unwrap().unwrap();
        ctl.report_ambiguous_effect(
            &l4.task_id,
            l4.lease_generation,
            "eff-ambig-4",
            "lost external receipt after write",
            5_200,
        )
        .unwrap();
    }

    // Step 2: Launch live HTTP router over the populated DB and verify auto-capture, faults, dream & Gen 0-3!
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let (addr, shutdown) = spawn_on_db(&rt, &db_path, &sandbox);
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .expect("client");
    let base = format!("http://{addr}");

    // Verify 4 episodes were automatically captured without manual episode POSTs
    let eps: Vec<serde_json::Value> = client
        .get(format!("{base}/v1/evolution/episodes?scope=notes.local"))
        .bearer_auth(TOKEN)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(eps.len(), 4, "Expected 4 automatically captured episodes");

    // Verify runtime fault clustering (`GET /v1/evolution/faults`)
    let faults: Vec<serde_json::Value> = client
        .get(format!("{base}/v1/evolution/faults?scope=notes.local"))
        .bearer_auth(TOKEN)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert!(
        faults
            .iter()
            .any(|f| f["recommended_action"] == "reconcile_unknown_outcome"),
        "Unknown outcome must recommend reconciliation, never retry: {faults:?}"
    );
    assert!(
        faults
            .iter()
            .any(|f| f["recommended_action"] == "propose_isolated_source_patch" && f["count"] == 2),
        "2 repeated malformed schema failures must cluster into propose_isolated_source_patch: {faults:?}"
    );

    // Step 3: Autonomous micro dream reads real SQLite episodes with zero manual refs/claims
    let auto_dream: serde_json::Value = client
        .post(format!("{base}/v1/evolution/dreams/autonomous"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "scope": "notes.local",
            "idempotency_key": "auto-dream-runtime-1",
            "budget_tokens": 256
        }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(auto_dream["created_new"], true);
    assert_eq!(
        auto_dream["proposal"]["source_refs"].as_array().unwrap().len(),
        4
    );

    // Step 4: 3-Generation Controlled Recursive Loop (Gen 0 -> Gen 1 -> Gen 2 [negative] -> Gen 3 -> Rollback)
    // Gen 0: No active prompt override yet
    let act0: serde_json::Value = client
        .get(format!("{base}/v1/evolution/active/prompt/notes.local/classifier"))
        .bearer_auth(TOKEN)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(act0["active"], false);

    // Gen 1: Tightened schema prompt passes held-out (9/10) -> promoted & consumed!
    let g1_c: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "parent_digest": "gen0-baseline",
            "kind": "prompt",
            "scope": "notes.local",
            "name": "classifier",
            "version": 1,
            "content_json": r#"{"generation":1,"instruction":"Return strict JSON schema only."}"#,
            "allowed_tools": []
        }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    let g1_id = g1_c["candidate_id"].as_str().unwrap().to_string();
    let g1_dig = g1_c["artifact_digest_sha256"].as_str().unwrap().to_string();
    let g1_ev: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates/{g1_id}/evaluate"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "baseline_digest_sha256": "gen0-baseline",
            "suite_version": "heldout-v1",
            "dev_passed": 9,
            "dev_total": 10,
            "held_out_passed": 9,
            "held_out_total": 10,
            "min_pass_rate_pct": 85
        }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(g1_ev["verdict"], "pass");
    let _p1: serde_json::Value = client
        .post(format!("{base}/v1/evolution/promotions"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "candidate_id": g1_id,
            "expected_digest_sha256": g1_dig,
            "eval_id": g1_ev["eval_id"].as_str().unwrap(),
            "approval_expires_at_ms": 9_999_999_999_999i64
        }))
        .send()
        .unwrap()
        .json()
        .unwrap();

    // Runtime consumes Gen 1 active prompt!
    let act1: serde_json::Value = client
        .get(format!("{base}/v1/evolution/active/prompt/notes.local/classifier"))
        .bearer_auth(TOKEN)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(act1["active"], true);
    assert_eq!(act1["candidate"]["version"], 1);

    // Gen 2: Over-compressed prompt fails held-out (6/10 < 85%) -> HONEST NEGATIVE RESULT, Gen 1 stays active!
    let g2_c: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "parent_digest": g1_dig,
            "kind": "prompt",
            "scope": "notes.local",
            "name": "classifier",
            "version": 2,
            "content_json": r#"{"generation":2,"instruction":"JSON."}"#,
            "allowed_tools": []
        }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    let g2_id = g2_c["candidate_id"].as_str().unwrap().to_string();
    let g2_ev: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates/{g2_id}/evaluate"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "baseline_digest_sha256": g1_dig,
            "suite_version": "heldout-v1",
            "dev_passed": 9,
            "dev_total": 10,
            "held_out_passed": 6,
            "held_out_total": 10,
            "min_pass_rate_pct": 85
        }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(g2_ev["verdict"], "fail");
    assert_eq!(g2_ev["failure_category"], "held_out_regression");

    // Gen 3: Learned from Gen 1 + Gen 2 failure -> passes 10/10 held-out -> promoted & consumed!
    let g3_c: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "parent_digest": g1_dig,
            "kind": "prompt",
            "scope": "notes.local",
            "name": "classifier",
            "version": 3,
            "content_json": r#"{"generation":3,"instruction":"Return strict JSON with category and provenance."}"#,
            "allowed_tools": []
        }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    let g3_id = g3_c["candidate_id"].as_str().unwrap().to_string();
    let g3_dig = g3_c["artifact_digest_sha256"].as_str().unwrap().to_string();
    let g3_ev: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates/{g3_id}/evaluate"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "baseline_digest_sha256": g1_dig,
            "suite_version": "heldout-v1",
            "dev_passed": 10,
            "dev_total": 10,
            "held_out_passed": 10,
            "held_out_total": 10,
            "min_pass_rate_pct": 85
        }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(g3_ev["verdict"], "pass");
    let p3: serde_json::Value = client
        .post(format!("{base}/v1/evolution/promotions"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "candidate_id": g3_id,
            "expected_digest_sha256": g3_dig,
            "eval_id": g3_ev["eval_id"].as_str().unwrap(),
            "approval_expires_at_ms": 9_999_999_999_999i64
        }))
        .send()
        .unwrap()
        .json()
        .unwrap();
    let p3_id = p3["promotion_id"].as_str().unwrap().to_string();

    // Runtime consumes Gen 3!
    let act3: serde_json::Value = client
        .get(format!("{base}/v1/evolution/active/prompt/notes.local/classifier"))
        .bearer_auth(TOKEN)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(act3["candidate"]["version"], 3);

    // Evolution Center HTML displays real fault clusters AND candidates with strict CSP
    let dash = client
        .get(format!("{base}/dashboard/evolution"))
        .bearer_auth(TOKEN)
        .send()
        .unwrap();
    assert_eq!(dash.status(), StatusCode::OK);
    let html = dash.text().unwrap();
    assert!(html.contains("Runtime Fault Clusters"));
    assert!(html.contains("Prompt &amp; Skill Candidates (3)"));

    // Rollback Gen 3 -> restores Gen 1 cleanly across controller restart!
    let rb = client
        .post(format!("{base}/v1/evolution/promotions/{p3_id}/rollback"))
        .bearer_auth(TOKEN)
        .send()
        .unwrap();
    assert_eq!(rb.status(), StatusCode::OK);

    let _ = shutdown.send(());
    let (addr2, shutdown2) = spawn_on_db(&rt, &db_path, &sandbox);
    let act_after: serde_json::Value = client
        .get(format!("http://{addr2}/v1/evolution/active/prompt/notes.local/classifier"))
        .bearer_auth(TOKEN)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(act_after["active"], true);
    assert_eq!(act_after["candidate"]["version"], 1);

    let _ = shutdown2.send(());
}
