//! Executable WM6 & WM8 Acceptance Suite (`§9`, `§10`, `§14`, `§16`, `§22`):
//! - WM6: Empirical task prediction refuses to fabricate probabilities for `n < 3`, never
//!   authorizes actions, scores predictions against subsequent outcomes, and runs zero-side-effect
//!   counterfactual replay.
//! - WM8: Typed skill composition validates I/O compatibility, permission ceilings, acyclicity,
//!   parent-child budgets, and deterministic dry-run simulation (`0` external side effects).

use std::collections::BTreeSet;

use cognitive_cognition::{
    evaluate_counterfactual_replay, evaluate_predictions_against_outcomes, predict_task_outcome,
    simulate_composed_workflow, validate_and_compose_skills, ComposableSkillSpec,
    HistoricalObservation,
};

#[test]
fn wm6_empirical_prediction_calibration_and_zero_side_effect_counterfactual() {
    // 1. Insufficient data (n < 3) refuses to invent a probability and never authorizes action.
    let sparse = predict_task_outcome(
        "new_domain",
        &[HistoricalObservation {
            verified_success: true,
            latency_ms: 200,
            tokens_used: 80,
        }],
    );
    assert!(sparse.insufficient_data);
    assert!(sparse.predicted_success_prob.is_none());
    assert!(!sparse.authorizes_action);

    // 2. Representative history (n = 5) yields calibrated probability + uncertainty, never authorizes.
    let history = vec![
        HistoricalObservation { verified_success: true, latency_ms: 220, tokens_used: 90 },
        HistoricalObservation { verified_success: true, latency_ms: 240, tokens_used: 95 },
        HistoricalObservation { verified_success: true, latency_ms: 210, tokens_used: 85 },
        HistoricalObservation { verified_success: false, latency_ms: 300, tokens_used: 120 },
        HistoricalObservation { verified_success: true, latency_ms: 230, tokens_used: 90 },
    ];
    let pred = predict_task_outcome("note_classification", &history);
    assert!(!pred.insufficient_data);
    assert_eq!(pred.predicted_success_prob, Some(0.8));
    assert!(pred.uncertainty_half_width.unwrap() > 0.0);
    assert!(!pred.authorizes_action);

    // 3. Evaluate predictions against actual subsequent outcomes.
    let score = evaluate_predictions_against_outcomes(&[
        (0.80, 240, true, 225),
        (0.80, 240, true, 250),
        (0.80, 240, false, 280),
        (0.20, 400, false, 390),
    ]);
    assert_eq!(score.sample_size, 4);
    assert!(score.brier_score.unwrap() < 0.20);
    assert!(score.mean_abs_latency_error_ms.unwrap() > 0.0);

    // 4. Counterfactual replay: WM1 Config A vs Config B with zero external side effects.
    let base_trace = vec![
        HistoricalObservation { verified_success: false, latency_ms: 1000, tokens_used: 52 },
        HistoricalObservation { verified_success: true, latency_ms: 1050, tokens_used: 51 },
        HistoricalObservation { verified_success: false, latency_ms: 980, tokens_used: 52 },
        HistoricalObservation { verified_success: false, latency_ms: 1020, tokens_used: 50 },
    ];
    let alt_trace = vec![
        HistoricalObservation { verified_success: true, latency_ms: 1400, tokens_used: 133 },
        HistoricalObservation { verified_success: true, latency_ms: 1450, tokens_used: 134 },
        HistoricalObservation { verified_success: true, latency_ms: 1380, tokens_used: 132 },
        HistoricalObservation { verified_success: true, latency_ms: 1420, tokens_used: 135 },
    ];
    let cf = evaluate_counterfactual_replay(
        "4b_terse_baseline",
        "4b_explicit_class_defs_json",
        &base_trace,
        &alt_trace,
    )
    .unwrap();
    assert!(cf.simulated_only);
    assert_eq!(cf.external_side_effects_executed, 0);
    assert!((cf.delta_accuracy - 0.75).abs() < 1e-6);
    assert!(cf.recommendation.starts_with("propose_improvement_candidate"));
}

#[test]
fn wm8_compositional_skills_validate_types_permissions_cycles_budgets_and_dry_run() {
    let perms: BTreeSet<String> = ["read_doc", "write_summary", "create_reminder"]
        .into_iter()
        .map(String::from)
        .collect();

    let s1 = ComposableSkillSpec {
        skill_id: "doc_ingest".into(),
        version: 1,
        digest_sha256: "aaa111".into(),
        input_type: "Document".into(),
        output_type: "ExtractedText".into(),
        required_permissions: vec!["read_doc".into()],
        max_tokens: 0,
        max_wall_ms: 100,
        depends_on: vec![],
    };
    let s2 = ComposableSkillSpec {
        skill_id: "grounded_summarize".into(),
        version: 1,
        digest_sha256: "bbb222".into(),
        input_type: "ExtractedText".into(),
        output_type: "Summary".into(),
        required_permissions: vec!["write_summary".into()],
        max_tokens: 300,
        max_wall_ms: 1500,
        depends_on: vec!["doc_ingest".into()],
    };
    let s3 = ComposableSkillSpec {
        skill_id: "schedule_reminder".into(),
        version: 1,
        digest_sha256: "ccc333".into(),
        input_type: "Summary".into(),
        output_type: "Reminder".into(),
        required_permissions: vec!["create_reminder".into()],
        max_tokens: 50,
        max_wall_ms: 200,
        depends_on: vec!["grounded_summarize".into()],
    };

    // 1. Valid 3-skill composition succeeds and produces deterministic topological order + digest.
    let valid_skills = vec![s3.clone(), s1.clone(), s2.clone()];
    let wf = validate_and_compose_skills(&valid_skills, &perms, 500, 3_000).unwrap();
    assert_eq!(
        wf.execution_order,
        vec!["doc_ingest", "grounded_summarize", "schedule_reminder"]
    );
    assert_eq!(wf.total_max_tokens, 350);
    assert_eq!(wf.composition_digest_sha256.len(), 64);

    // Dry-run simulation: feasible with Document, infeasible without it (0 side effects).
    let with_doc: BTreeSet<String> = ["Document".into()].into_iter().collect();
    let sim_ok = simulate_composed_workflow(&wf, &valid_skills, &with_doc);
    assert!(sim_ok.feasible);
    assert!(sim_ok.simulated_only);
    assert_eq!(sim_ok.external_side_effects_executed, 0);
    assert_eq!(sim_ok.simulated_transitions.len(), 3);

    let sim_missing = simulate_composed_workflow(&wf, &valid_skills, &BTreeSet::new());
    assert!(!sim_missing.feasible);
    assert!(!sim_missing.missing_prerequisites.is_empty());

    // 2. Incompatible I/O type rejected fail-closed.
    let mut bad_type = s3.clone();
    bad_type.depends_on = vec!["doc_ingest".into()]; // ExtractedText != Summary
    assert!(validate_and_compose_skills(&[s1.clone(), bad_type], &perms, 500, 3_000)
        .unwrap_err()
        .contains("type_mismatch"));

    // 3. Permission escalation rejected fail-closed.
    let mut bad_perm = s2.clone();
    bad_perm.required_permissions.push("submit_external_application".into());
    assert!(validate_and_compose_skills(&[s1.clone(), bad_perm], &perms, 500, 3_000)
        .unwrap_err()
        .contains("permission_escalation_denied"));

    // 4. Cycle rejected fail-closed.
    let cyc_a = ComposableSkillSpec {
        skill_id: "a".into(),
        version: 1,
        digest_sha256: "d1".into(),
        input_type: "T".into(),
        output_type: "T".into(),
        required_permissions: vec![],
        max_tokens: 10,
        max_wall_ms: 10,
        depends_on: vec!["b".into()],
    };
    let cyc_b = ComposableSkillSpec {
        skill_id: "b".into(),
        version: 1,
        digest_sha256: "d2".into(),
        input_type: "T".into(),
        output_type: "T".into(),
        required_permissions: vec![],
        max_tokens: 10,
        max_wall_ms: 10,
        depends_on: vec!["a".into()],
    };
    assert!(validate_and_compose_skills(&[cyc_a, cyc_b], &perms, 500, 3_000)
        .unwrap_err()
        .contains("cycle_detected"));

    // 5. Parent token budget overflow rejected fail-closed.
    assert!(validate_and_compose_skills(&valid_skills, &perms, 100, 3_000)
        .unwrap_err()
        .contains("token_budget_exceeded"));
}
