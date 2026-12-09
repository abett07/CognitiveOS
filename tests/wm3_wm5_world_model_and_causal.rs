//! Executable WM3 & WM5 Acceptance Suite (`§5`, `§6`, `§7`, `§8`, `§21`, `§22`):
//! - Temporal `as-of` world-model queries distinguishing yesterday's model, today's active model,
//!   and a `planned_change` that is never represented as completed reality.
//! - Owner-confirmed facts cannot be silently overwritten by contradictory observations.
//! - Unsupported `observed_fact` with empty `source_ref` downgrades fail-closed to `hypothesis`.
//! - Source deletion cascades to invalidate dependent observations AND causal hypotheses.
//! - Bounded causal reasoning distinguishes correlation, temporal association, confounders,
//!   and controlled intervention-supported causation (e.g. `WM1` 4B prompt recovery).
//! - Live HTTP `GET /v1/evolution/world-model` and `/dashboard/evolution` strict-CSP rendering.

use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_controller::ControllerService;
use cognitive_memory::world_model_wm3::{CausalHypothesisInput, WorldObservationInput};
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use tempfile::tempdir;

#[test]
fn wm3_temporal_as_of_contradiction_grounding_and_source_cascade() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("wm3.db");
    let mut store = DurableStore::open(&db_path).expect("open v15");
    assert_eq!(store.current_schema_version().unwrap(), 15);

    // 1. Yesterday's installed model (valid from t=1000).
    let yday = store
        .record_world_observation(
            &WorldObservationInput {
                scope: "workstation".into(),
                entity_kind: "model".into(),
                entity_id: "rtx4050-primary".into(),
                attribute: "active_model".into(),
                value_json: r#""ternary-bonsai-2-4b""#.into(),
                evidence_state: "observed_fact".into(),
                source_ref: "systemd:bonsai-llama-8080@t1000".into(),
                event_time_ms: 1_000,
                observed_at_ms: 1_050,
                valid_from_ms: 1_000,
                valid_until_ms: None,
                owner_confirmed: true,
            },
            1_050,
        )
        .unwrap();
    assert_eq!(yday.evidence_state, "observed_fact");

    // 2. Today's owner-confirmed model upgrade (valid from t=5000) supersedes yesterday cleanly.
    let today = store
        .record_world_observation(
            &WorldObservationInput {
                scope: "workstation".into(),
                entity_kind: "model".into(),
                entity_id: "rtx4050-primary".into(),
                attribute: "active_model".into(),
                value_json: r#""ternary-bonsai-2-9b""#.into(),
                evidence_state: "observed_fact".into(),
                source_ref: "systemd:bonsai-llama-8080@t5000".into(),
                event_time_ms: 5_000,
                observed_at_ms: 5_010,
                valid_from_ms: 5_000,
                valid_until_ms: None,
                owner_confirmed: true,
            },
            5_010,
        )
        .unwrap();
    assert_eq!(today.evidence_state, "observed_fact");

    // 3. Proposed future model recorded as `planned_change` — must NEVER appear as active reality.
    let planned = store
        .record_world_observation(
            &WorldObservationInput {
                scope: "workstation".into(),
                entity_kind: "model".into(),
                entity_id: "rtx4050-primary".into(),
                attribute: "active_model".into(),
                value_json: r#""ternary-bonsai-2-27b-next""#.into(),
                evidence_state: "planned_change".into(),
                source_ref: "proposal:prop-upgrade-1".into(),
                event_time_ms: 9_000,
                observed_at_ms: 6_000,
                valid_from_ms: 6_000,
                valid_until_ms: None,
                owner_confirmed: false,
            },
            6_000,
        )
        .unwrap();
    assert_eq!(planned.evidence_state, "planned_change");

    // Temporal as-of queries return exact historical vs current state, ignoring planned_change.
    let at_yday = store
        .query_world_state_as_of("workstation", "rtx4050-primary", "active_model", 2_500)
        .unwrap()
        .unwrap();
    assert_eq!(at_yday.value_json, r#""ternary-bonsai-2-4b""#);

    let at_today = store
        .query_world_state_as_of("workstation", "rtx4050-primary", "active_model", 7_500)
        .unwrap()
        .unwrap();
    assert_eq!(at_today.value_json, r#""ternary-bonsai-2-9b""#);

    // 4. Contradictory non-owner observation cannot silently overwrite owner-confirmed fact.
    let contra = store
        .record_world_observation(
            &WorldObservationInput {
                scope: "workstation".into(),
                entity_kind: "model".into(),
                entity_id: "rtx4050-primary".into(),
                attribute: "active_model".into(),
                value_json: r#""hallucinated-70b""#.into(),
                evidence_state: "observed_fact".into(),
                source_ref: "untrusted:web-snippet".into(),
                event_time_ms: 7_600,
                observed_at_ms: 7_600,
                valid_from_ms: 7_600,
                valid_until_ms: None,
                owner_confirmed: false,
            },
            7_600,
        )
        .unwrap();
    assert_eq!(contra.evidence_state, "contradicted");
    // Confirmed truth remains unchanged!
    let still_9b = store
        .query_world_state_as_of("workstation", "rtx4050-primary", "active_model", 8_000)
        .unwrap()
        .unwrap();
    assert_eq!(still_9b.value_json, r#""ternary-bonsai-2-9b""#);

    // 5. Unsupported observed_fact with empty source_ref downgrades fail-closed to hypothesis.
    let ungrounded = store
        .record_world_observation(
            &WorldObservationInput {
                scope: "workstation".into(),
                entity_kind: "device".into(),
                entity_id: "pi4b".into(),
                attribute: "temp_c".into(),
                value_json: "99".into(),
                evidence_state: "observed_fact".into(),
                source_ref: "   ".into(),
                event_time_ms: 8_100,
                observed_at_ms: 8_100,
                valid_from_ms: 8_100,
                valid_until_ms: None,
                owner_confirmed: false,
            },
            8_100,
        )
        .unwrap();
    assert_eq!(ungrounded.evidence_state, "hypothesis");

    // 6. Source deletion cascades to dependent observations AND causal hypotheses.
    store
        .record_causal_hypothesis(
            &CausalHypothesisInput {
                scope: "workstation".into(),
                cause_desc: "Upgraded to 9B model".into(),
                effect_desc: "Golden accuracy rose".into(),
                preconditions: vec!["same_dataset".into()],
                uncontrolled_confounders: vec![],
                cause_event_ms: 5_000,
                effect_event_ms: 5_500,
                intervention_evidence_ref: Some("systemd:bonsai-llama-8080@t5000".into()),
                uncertainty: "low".into(),
            },
            5_600,
        )
        .unwrap();

    let (obs_del, causal_del) = store
        .invalidate_world_records_by_source("systemd:bonsai-llama-8080@t5000", 9_000)
        .unwrap();
    assert_eq!(obs_del, 1);
    assert_eq!(causal_del, 1);
    assert!(store
        .query_world_state_as_of("workstation", "rtx4050-primary", "active_model", 8_000)
        .unwrap()
        .is_none());
}

#[test]
fn wm5_bounded_causal_reasoning_distinguishes_correlation_confounders_and_intervention() {
    let dir = tempdir().expect("tempdir");
    let mut store = DurableStore::open(&dir.path().join("wm5.db")).unwrap();

    // 1. Reversed timestamps (cause >= effect) -> correlation_only, strictly hypothesis.
    let rev = store
        .record_causal_hypothesis(
            &CausalHypothesisInput {
                scope: "wm1".into(),
                cause_desc: "Late log flush".into(),
                effect_desc: "Earlier latency spike".into(),
                preconditions: vec![],
                uncontrolled_confounders: vec![],
                cause_event_ms: 2_000,
                effect_event_ms: 1_000,
                intervention_evidence_ref: Some("exp:invalid".into()),
                uncertainty: "high".into(),
            },
            2_100,
        )
        .unwrap();
    assert!(!rev.temporal_order_verified);
    assert_eq!(rev.relation_strength, "correlation_only");
    assert_eq!(rev.status, "hypothesis");

    // 2. Co-occurring temporal events WITHOUT controlled intervention -> temporal_association, hypothesis.
    let no_iv = store
        .record_causal_hypothesis(
            &CausalHypothesisInput {
                scope: "wm1".into(),
                cause_desc: "Backup timer ran".into(),
                effect_desc: "4B misclassified note".into(),
                preconditions: vec![],
                uncontrolled_confounders: vec![],
                cause_event_ms: 1_000,
                effect_event_ms: 2_000,
                intervention_evidence_ref: None,
                uncertainty: "medium".into(),
            },
            2_200,
        )
        .unwrap();
    assert!(no_iv.temporal_order_verified);
    assert_eq!(no_iv.relation_strength, "temporal_association");
    assert_eq!(no_iv.status, "hypothesis");

    // 3. Controlled intervention WITH uncontrolled confounder -> still stays hypothesis!
    let conf = store
        .record_causal_hypothesis(
            &CausalHypothesisInput {
                scope: "wm1".into(),
                cause_desc: "Changed prompt".into(),
                effect_desc: "Latency dropped".into(),
                preconditions: vec![],
                uncontrolled_confounders: vec!["kv_cache_warmed_simultaneously".into()],
                cause_event_ms: 1_000,
                effect_event_ms: 2_000,
                intervention_evidence_ref: Some("bench:ab-1".into()),
                uncertainty: "medium".into(),
            },
            2_300,
        )
        .unwrap();
    assert_eq!(conf.status, "hypothesis");

    // 4. Controlled WM1 intervention (temporal order + evidence + zero uncontrolled confounders) -> verified!
    let verified = store
        .record_causal_hypothesis(
            &CausalHypothesisInput {
                scope: "wm1".into(),
                cause_desc: "Added explicit class definitions + JSON schema to 4B system prompt".into(),
                effect_desc: "Held-out accuracy jumped 35.0% -> 92.5% on same 4B model".into(),
                preconditions: vec!["same_4b_model".into(), "same_40_held_out_notes".into()],
                uncontrolled_confounders: vec![],
                cause_event_ms: 1_000,
                effect_event_ms: 2_000,
                intervention_evidence_ref: Some("var/audit-evolution/wm1-4b-classification-experiment.json".into()),
                uncertainty: "low (n=40 held-out)".into(),
            },
            2_400,
        )
        .unwrap();
    assert!(verified.temporal_order_verified);
    assert_eq!(verified.relation_strength, "intervention_supported");
    assert_eq!(verified.status, "verified");
}

#[tokio::test]
async fn wm3_wm5_world_model_api_and_dashboard_render_real_state() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("wm_ui.db");
    let sandbox_root = dir.path().join("sandbox");
    let token = "wm3-ui-token-0123456789abcdef";

    {
        let mut store = DurableStore::open(&db_path).unwrap();
        store
            .record_world_observation(
                &WorldObservationInput {
                    scope: "workstation".into(),
                    entity_kind: "service".into(),
                    entity_id: "bonsai-18083".into(),
                    attribute: "vram_mib".into(),
                    value_json: "0".into(),
                    evidence_state: "observed_fact".into(),
                    source_ref: "nvidia-smi:2026-12-09".into(),
                    event_time_ms: 1_000,
                    observed_at_ms: 1_000,
                    valid_from_ms: 1_000,
                    valid_until_ms: None,
                    owner_confirmed: true,
                },
                1_000,
            )
            .unwrap();
        store
            .record_causal_hypothesis(
                &CausalHypothesisInput {
                    scope: "wm1".into(),
                    cause_desc: "Explicit class defs".into(),
                    effect_desc: "92.5% 4B accuracy".into(),
                    preconditions: vec![],
                    uncontrolled_confounders: vec![],
                    cause_event_ms: 1_000,
                    effect_event_ms: 2_000,
                    intervention_evidence_ref: Some("wm1-exp".into()),
                    uncertainty: "low".into(),
                },
                2_000,
            )
            .unwrap();
    }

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
    let api_resp = client
        .get(format!("http://{addr}/v1/evolution/world-model"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(api_resp.status(), 200);
    let json: serde_json::Value = api_resp.json().await.unwrap();
    assert_eq!(json["total_active_observations"], 1);
    assert_eq!(json["verified_causal_count"], 1);

    let dash = client
        .get(format!("http://{addr}/dashboard/evolution"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(dash.status(), 200);
    let csp = dash
        .headers()
        .get("content-security-policy")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(csp.contains("default-src 'none'"));
    let html = dash.text().await.unwrap();
    assert!(html.contains("Dynamic World Model"));
    assert!(html.contains("bonsai-18083"));
    assert!(html.contains("Explicit class defs"));
    assert!(!html.contains("<script"));
}
