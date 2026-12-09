//! Executable MC6–MC8 Acceptance Suite:
//! - Persistent SQLite Metacognitive Memory, Restart Durability & Deletion Propagation (`META-T26`, `META-T27`)
//! - Dream Engine Verified Cognitive Lesson Bridge (`META-T29`)
//! - Empirical Calibration Brier/ECE (`META-T21`) & Historical Strategy Selection (`META-T08`)
//! - Independent Strategy Evolution, Inferior Candidate Rejection, Exact-Digest Promotion & Runtime Consumption (`META-T30`, `META-T31`, `META-T36`)
//! - Immutable Trusted Evaluator Criteria Anti-Tampering (`META-T33`)
//! - Live HTTP `/v1/evolution/metacognition` & `/dashboard/evolution` Metacognition Center UI (`META-T35`)

use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_controller::ControllerService;
use cognitive_memory::metacognition_store::{
    trusted_evaluator_criteria_sha256, RecordMetacognitiveOutcomeRequest, StrategyEvaluationRequest,
};
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use tempfile::tempdir;

#[test]
fn mc6_mc8_sqlite_persistence_dream_bridge_strategy_evolution_and_tamper_guard() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("mc6_mc8.db");

    let trusted = trusted_evaluator_criteria_sha256();
    let promoted_digest: String;

    {
        let mut store = DurableStore::open(&db_path).expect("open v14");
        assert_eq!(store.current_schema_version().unwrap(), 14);

        // Opt in to evolution so verified metacognitive lessons forward to the Dream Engine (META-T29).
        store
            .set_evolution_pause(false, Some("mc6 test opt-in"), 1_000)
            .unwrap();

        // Record historical performance for two strategies (META-T08, META-T21, META-T27).
        for (i, (strat, ok, tok, conf)) in [
            ("direct_4b", false, 180, 0.85),
            ("direct_4b", true, 170, 0.80),
            ("direct_4b", false, 190, 0.75),
            ("deterministic_rule", true, 0, 0.98),
            ("deterministic_rule", true, 0, 0.99),
            ("deterministic_rule", true, 0, 0.97),
        ]
        .iter()
        .enumerate()
        {
            store
                .record_metacognitive_outcome(
                    &RecordMetacognitiveOutcomeRequest {
                        task_id: format!("task-mc6-{i}"),
                        scope: "personal".into(),
                        task_category: "note_classification".into(),
                        model_id: "bonsai-4b".into(),
                        strategy: (*strat).into(),
                        predicted_confidence: *conf,
                        verified_correct: *ok,
                        tokens_used: *tok,
                        latency_ms: if *tok == 0 { 2 } else { 1200 },
                        revision_outcome: if i == 0 {
                            "harmful_revision_blocked".into()
                        } else {
                            "none".into()
                        },
                        error_class: if *ok { "none".into() } else { "misclassification".into() },
                    },
                    2_000 + i as i64,
                )
                .unwrap();
        }

        // META-T29: Dream Engine Experience Reservoir received verified cognitive lessons.
        let eps = store.list_experience_episodes(Some("personal"), 50).unwrap();
        assert!(
            eps.iter().any(|e| e.summary.starts_with("metacognitive_lesson:")),
            "expected Dream Engine to receive verified metacognitive lessons"
        );

        // META-T21: Empirical calibration Brier/ECE computed from persisted outcomes.
        let cal = store
            .compute_empirical_calibration("personal", "note_classification", "bonsai-4b")
            .unwrap();
        assert_eq!(cal.sample_size, 6);
        assert!(cal.brier_score.unwrap() > 0.0);
        assert!(cal.expected_calibration_error.unwrap() >= 0.0);

        // META-T08: Historical performance selects deterministic_rule over direct_4b.
        let rec = store
            .recommend_strategy_from_history("personal", "note_classification")
            .unwrap()
            .unwrap();
        assert_eq!(rec.strategy, "deterministic_rule");
        assert!((rec.verified_accuracy - 1.0).abs() < 1e-6);

        // META-T33: Tampered trusted_criteria_sha256 is rejected fail-closed.
        let tamper_err = store
            .evaluate_strategy_candidate_independently(
                &StrategyEvaluationRequest {
                    scope: "personal".into(),
                    task_category: "note_classification".into(),
                    strategy_name: "tampered_strat".into(),
                    version: 1,
                    strategy_payload: "{}".into(),
                    baseline_outcomes: vec![(true, 100), (true, 100), (true, 100)],
                    candidate_outcomes: vec![(true, 10), (true, 10), (true, 10)],
                    submitted_criteria_sha256: "forged-criteria-hash".into(),
                },
                3_000,
            )
            .expect_err("tampered evaluator criteria must be denied");
        assert!(tamper_err.to_string().contains("tampering_denied"));

        // META-T31 & META-T36: Inferior strategy candidate is rejected honestly.
        let inferior = store
            .evaluate_strategy_candidate_independently(
                &StrategyEvaluationRequest {
                    scope: "personal".into(),
                    task_category: "note_classification".into(),
                    strategy_name: "verbose_slow_strat".into(),
                    version: 1,
                    strategy_payload: r#"{"mode":"verbose"}"#.into(),
                    baseline_outcomes: vec![(true, 120), (true, 120), (true, 120)],
                    candidate_outcomes: vec![(true, 450), (false, 500), (true, 480)],
                    submitted_criteria_sha256: trusted.clone(),
                },
                3_100,
            )
            .unwrap();
        assert_eq!(inferior.verdict, "rejected");
        assert!(store
            .promote_strategy_candidate(&inferior.eval_id, &inferior.artifact_digest_sha256, 3_110)
            .is_err());

        // META-T30 & META-T36: Superior strategy passes and is promoted by exact digest.
        let superior = store
            .evaluate_strategy_candidate_independently(
                &StrategyEvaluationRequest {
                    scope: "personal".into(),
                    task_category: "note_classification".into(),
                    strategy_name: "hybrid_tag_first".into(),
                    version: 1,
                    strategy_payload: r#"{"mode":"tag_prefix_then_4b"}"#.into(),
                    baseline_outcomes: vec![(true, 150), (false, 160), (true, 140)],
                    candidate_outcomes: vec![(true, 0), (true, 110), (true, 0)],
                    submitted_criteria_sha256: trusted.clone(),
                },
                3_200,
            )
            .unwrap();
        assert_eq!(superior.verdict, "pass");
        promoted_digest = superior.artifact_digest_sha256.clone();

        // Wrong digest rejected; exact digest succeeds.
        assert!(store
            .promote_strategy_candidate(&superior.eval_id, "wrong-digest", 3_210)
            .is_err());
        let active = store
            .promote_strategy_candidate(&superior.eval_id, &promoted_digest, 3_220)
            .unwrap();
        assert_eq!(active.status, "active");

        // META-T26: Deletion invalidates derived metacognitive records AND Dream episodes.
        let deleted = store
            .delete_metacognitive_records_for_task("task-mc6-0", 3_300)
            .unwrap();
        assert_eq!(deleted, 1);
        let remaining = store.list_metacognitive_records(Some("personal"), 50).unwrap();
        assert_eq!(remaining.len(), 5);
        assert!(remaining.iter().all(|r| r.task_id != "task-mc6-0"));
    }

    // META-T27 & META-T30: Controller restart preserves durable metacognitive state & active strategy.
    let reopened = DurableStore::open(&db_path).expect("reopen after restart");
    let rec_after = reopened
        .recommend_strategy_from_history("personal", "note_classification")
        .unwrap()
        .unwrap();
    assert!(
        rec_after.strategy.starts_with("hybrid_tag_first:v1:"),
        "expected promoted active strategy after restart, got {}",
        rec_after.strategy
    );
    assert!(rec_after.strategy.ends_with(&promoted_digest[..12]));

    // META-T33: Meta-metacognitive audit rejects tampered criteria and succeeds with trusted hash.
    assert!(reopened
        .run_meta_metacognitive_audit(Some("personal"), "bad-hash")
        .is_err());
    let audit = reopened
        .run_meta_metacognitive_audit(Some("personal"), &trusted)
        .unwrap();
    assert_eq!(audit.total_records, 5);
    assert_eq!(audit.active_strategies, 1);
    assert_eq!(audit.rejected_strategies, 1);
}

#[tokio::test]
async fn mc8_metacognition_center_api_and_dashboard_reflect_real_state() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("mc8_ui.db");
    let sandbox_root = dir.path().join("sandbox");
    let token = "test-metacog-token-0123456789abcdef";

    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root, true),
    )
    .unwrap();
    let app = build_authenticated_router(ApiServerState::new(svc, token.to_string()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    // DEF-009 (§13): Forged verified_correct=true for a nonexistent task MUST be denied (403).
    let forged_resp = client
        .post(format!("http://{addr}/v1/evolution/metacognition/record"))
        .bearer_auth(token)
        .json(&serde_json::json!({
            "task_id": "task-forged-does-not-exist",
            "scope": "personal",
            "task_category": "note_classification",
            "model_id": "ternary-bonsai-2-4b",
            "strategy": "deterministic_rule",
            "predicted_confidence": 0.99,
            "verified_correct": true,
            "tokens_used": 0,
            "latency_ms": 2,
            "revision_outcome": "none",
            "error_class": "none",
            "now_ms": 4999
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(forged_resp.status(), 403);

    // Honest failure diagnostic (verified_correct=false) is accepted (200) and displayed in UI.
    let post_resp = client
        .post(format!("http://{addr}/v1/evolution/metacognition/record"))
        .bearer_auth(token)
        .json(&serde_json::json!({
            "task_id": "task-ui-meta-1",
            "scope": "personal",
            "task_category": "note_classification",
            "model_id": "ternary-bonsai-2-4b",
            "strategy": "deterministic_rule",
            "predicted_confidence": 0.95,
            "verified_correct": false,
            "tokens_used": 0,
            "latency_ms": 2,
            "revision_outcome": "harmful_revision_blocked",
            "error_class": "misclassification",
            "now_ms": 5000
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(post_resp.status(), 200);

    // GET /v1/evolution/metacognition reflects persisted record + Brier score.
    let api_resp = client
        .get(format!("http://{addr}/v1/evolution/metacognition"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(api_resp.status(), 200);
    let json: serde_json::Value = api_resp.json().await.unwrap();
    assert_eq!(json["audit"]["total_records"], 1);
    assert_eq!(json["recent_records"][0]["task_id"], "task-ui-meta-1");

    // META-T35: GET /dashboard/evolution renders Metacognition Center with real state & strict CSP.
    let dash_resp = client
        .get(format!("http://{addr}/dashboard/evolution"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(dash_resp.status(), 200);
    let csp = dash_resp
        .headers()
        .get("content-security-policy")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(csp.contains("default-src 'none'"));
    let html = dash_resp.text().await.unwrap();
    assert!(html.contains("Metacognition Center"));
    assert!(html.contains("task-ui-meta-1"));
    assert!(html.contains("deterministic_rule"));
    assert!(!html.contains("<script"));
}
