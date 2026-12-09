//! Executable MA2 & MA3 Acceptance Suite:
//! - Model-bound candidate registration & exact-digest promotion
//! - Cross-model promotion denial (`ContractError::PolicyDenied`)
//! - Cross-model transfer audit rejecting unverified (`None`) and regressed (`0.40 < 0.80`), approving verified
//! - Rollback restoring previous active candidate
//! - Model-agnostic scorecard ranking by verified accuracy, then tokens/latency efficiency,
//!   with LLM-independent rows explicitly tagged (`llm_calls == 0`).

use cognitive_cognition::model_agnostic_eval::{
    compute_candidate_digest, ModelAgnosticRegistry, ModelAgnosticScorecard, ModelEvalRow,
    ModelIdentity,
};
use cognitive_contracts::{sha256_hex, ContractError};

fn sample_model(model_id: &str, family: &str, quant: &str, hw: &str) -> ModelIdentity {
    ModelIdentity {
        model_id: model_id.into(),
        family: family.into(),
        quantization: quant.into(),
        backend_kind: "local_llm".into(),
        hardware_target: hw.into(),
        file_digest_sha256: sha256_hex(model_id.as_bytes()),
        context_window: 8192,
        structured_output_supported: true,
    }
}

#[test]
fn ma3_model_bound_registration_and_exact_digest_promotion() {
    let mut reg = ModelAgnosticRegistry::new();
    let m4b = sample_model(
        "ternary-bonsai-2-4b-ptq1_0",
        "ternary-bonsai-2",
        "PTQ1_0",
        "cpu_x86_64",
    );
    reg.register_model(m4b.clone());
    assert_eq!(reg.get_model(&m4b.model_id), Some(&m4b));

    let prompt = "Classify note into project, reminder, other, or abstain.";
    let cand = reg
        .register_candidate(
            "cand-4b-v1",
            &m4b.model_id,
            "Level4_4B_CPU",
            "note_classification",
            prompt,
            0,
            0.90,
            0.896,
            1134.8,
            6379,
        )
        .expect("registration should succeed for registered model");

    let expected_digest = compute_candidate_digest(
        &m4b.model_id,
        "Level4_4B_CPU",
        "note_classification",
        prompt,
    );
    assert_eq!(cand.prompt_template_digest_sha256, expected_digest);
    assert_eq!(cand.prompt_template_digest_sha256.len(), 64);
    assert!(!cand.promoted);

    // Wrong digest must be rejected with PolicyDenied.
    let err = reg
        .promote_candidate_for_model(&m4b.model_id, "cand-4b-v1", "0000bad_digest")
        .expect_err("digest mismatch must fail closed");
    assert!(matches!(err, ContractError::PolicyDenied { .. }));
    assert!(reg.active_candidate(&m4b.model_id, "note_classification").is_none());

    // Exact digest promotion succeeds.
    reg.promote_candidate_for_model(&m4b.model_id, "cand-4b-v1", &expected_digest)
        .expect("exact digest promotion should succeed");

    let active = reg
        .active_candidate(&m4b.model_id, "note_classification")
        .expect("active candidate must exist after promotion");
    assert_eq!(active.candidate_id, "cand-4b-v1");
    assert!(active.promoted);
    assert_eq!(active.rollback_from_id, None);
}

#[test]
fn ma3_cross_model_promotion_denied_without_independent_verification() {
    let mut reg = ModelAgnosticRegistry::new();
    let m4b_id = "ternary-bonsai-2-4b-ptq1_0";
    let m9b_id = "qwen3.5-9b-q4_k_m";
    reg.register_model(sample_model(m4b_id, "ternary-bonsai-2", "PTQ1_0", "cpu_x86_64"));
    reg.register_model(sample_model(m9b_id, "qwen3.5", "Q4_K_M", "vulkan_rtx4050"));

    let cand_4b = reg
        .register_candidate(
            "cand-4b-di1",
            m4b_id,
            "Level4_4B_CPU",
            "note_classification",
            "DI1 prompt tuned specifically for 4B",
            0,
            0.90,
            0.896,
            1130.0,
            6379,
        )
        .unwrap();

    // Attempting to activate the 4B candidate on the 9B model MUST fail closed with PolicyDenied.
    let err = reg
        .promote_candidate_for_model(m9b_id, &cand_4b.candidate_id, &cand_4b.prompt_template_digest_sha256)
        .expect_err("cannot promote 4B candidate onto 9B model");
    match err {
        ContractError::PolicyDenied { reason } => {
            assert!(reason.contains("cross-model promotion denied"));
        }
        other => panic!("expected PolicyDenied, got {other:?}"),
    }
    assert!(reg.active_candidate(m9b_id, "note_classification").is_none());
}

#[test]
fn ma3_cross_model_transfer_audit_verdicts() {
    let mut reg = ModelAgnosticRegistry::new();
    let m4b_id = "ternary-bonsai-2-4b-ptq1_0";
    let m9b_id = "qwen3.5-9b-q4_k_m";
    reg.register_model(sample_model(m4b_id, "ternary-bonsai-2", "PTQ1_0", "cpu_x86_64"));
    reg.register_model(sample_model(m9b_id, "qwen3.5", "Q4_K_M", "vulkan_rtx4050"));

    reg.register_candidate(
        "cand-4b-di1",
        m4b_id,
        "Level4_4B_CPU",
        "note_classification",
        "DI1 prompt",
        0,
        0.90,
        0.896,
        1130.0,
        6379,
    )
    .unwrap();

    // 1. Unverified transfer (None) MUST be rejected.
    let unverified = reg.evaluate_cross_model_transfer("cand-4b-di1", m9b_id, None, 0.80);
    assert!(!unverified.independent_eval_passed);
    assert_eq!(unverified.verdict, "rejected_unverified");
    assert_eq!(unverified.target_accuracy, None);
    assert_eq!(unverified.source_model_id, m4b_id);
    assert_eq!(unverified.target_model_id, m9b_id);

    // 2. Regressed transfer (0.40 < 0.80) MUST be rejected.
    let regressed = reg.evaluate_cross_model_transfer("cand-4b-di1", m9b_id, Some(0.40), 0.80);
    assert!(!regressed.independent_eval_passed);
    assert_eq!(regressed.verdict, "rejected_regression");
    assert_eq!(regressed.target_accuracy, Some(0.40));
    assert_eq!(regressed.source_accuracy, 0.90);

    // 3. Verified transfer (0.88 >= 0.80) MUST be approved.
    let approved = reg.evaluate_cross_model_transfer("cand-4b-di1", m9b_id, Some(0.88), 0.80);
    assert!(approved.independent_eval_passed);
    assert_eq!(approved.verdict, "approved");
    assert_eq!(approved.target_accuracy, Some(0.88));
}

#[test]
fn ma3_rollback_restores_previous_active_candidate() {
    let mut reg = ModelAgnosticRegistry::new();
    let m4b_id = "ternary-bonsai-2-4b-ptq1_0";
    reg.register_model(sample_model(m4b_id, "ternary-bonsai-2", "PTQ1_0", "cpu_x86_64"));

    let c1 = reg
        .register_candidate(
            "cand-v1",
            m4b_id,
            "Level4_4B_CPU",
            "note_classification",
            "prompt v1",
            0,
            0.85,
            0.84,
            1100.0,
            6000,
        )
        .unwrap();
    let c2 = reg
        .register_candidate(
            "cand-v2",
            m4b_id,
            "Level4_4B_CPU",
            "note_classification",
            "prompt v2",
            0,
            0.92,
            0.91,
            1150.0,
            6200,
        )
        .unwrap();

    reg.promote_candidate_for_model(m4b_id, &c1.candidate_id, &c1.prompt_template_digest_sha256)
        .unwrap();
    reg.promote_candidate_for_model(m4b_id, &c2.candidate_id, &c2.prompt_template_digest_sha256)
        .unwrap();

    let active_v2 = reg.active_candidate(m4b_id, "note_classification").unwrap();
    assert_eq!(active_v2.candidate_id, "cand-v2");
    assert_eq!(active_v2.rollback_from_id.as_deref(), Some("cand-v1"));
    assert!(!reg.get_candidate("cand-v1").unwrap().promoted);

    // Rollback restores cand-v1 as active and demotes cand-v2.
    let restored_id = reg.rollback_model(m4b_id, "note_classification").unwrap();
    assert_eq!(restored_id, "cand-v1");
    assert_eq!(
        reg.active_candidate(m4b_id, "note_classification")
            .unwrap()
            .candidate_id,
        "cand-v1"
    );
    assert!(reg.get_candidate("cand-v1").unwrap().promoted);
    assert!(!reg.get_candidate("cand-v2").unwrap().promoted);
}

#[test]
fn ma2_scorecard_ranks_by_verified_accuracy_then_efficiency_and_tags_llm_independent() {
    let rows = vec![
        ModelEvalRow {
            backend_id: "NoLlm".into(),
            model_id: "no_llm_mode".into(),
            backend_kind: "no_llm".into(),
            llm_independent: false, // intentionally wrong to verify scorecard normalizes it
            llm_calls: 0,
            total_cases: 12,
            correct_cases: 0,
            refusal_cases: 12,
            verified_accuracy: 0.0,
            verified_macro_f1: 0.0,
            real_prompt_tokens: 0,
            real_completion_tokens: 0,
            real_total_tokens: 0,
            total_latency_ms: 0.2,
            mean_latency_ms: 0.017,
            vram_overhead_mib: 0,
        },
        ModelEvalRow {
            backend_id: "Level4_4B_CPU".into(),
            model_id: "ternary-bonsai-2-4b-ptq1_0".into(),
            backend_kind: "local_llm_cpu".into(),
            llm_independent: false,
            llm_calls: 12,
            total_cases: 12,
            correct_cases: 11,
            refusal_cases: 0,
            verified_accuracy: 0.917,
            verified_macro_f1: 0.915,
            real_prompt_tokens: 1800,
            real_completion_tokens: 24,
            real_total_tokens: 1824,
            total_latency_ms: 13200.0,
            mean_latency_ms: 1100.0,
            vram_overhead_mib: 0,
        },
        ModelEvalRow {
            backend_id: "Hybrid_NB_to_4B".into(),
            model_id: "note_nb+ternary-bonsai-2-4b-ptq1_0".into(),
            backend_kind: "hybrid_classical_llm".into(),
            llm_independent: false,
            llm_calls: 5,
            total_cases: 12,
            correct_cases: 11,
            refusal_cases: 0,
            verified_accuracy: 0.917,
            verified_macro_f1: 0.915,
            real_prompt_tokens: 750,
            real_completion_tokens: 10,
            real_total_tokens: 760,
            total_latency_ms: 5500.0,
            mean_latency_ms: 458.33,
            vram_overhead_mib: 0,
        },
        ModelEvalRow {
            backend_id: "Level3_NaiveBayes".into(),
            model_id: "note_nb_dev40_v1".into(),
            backend_kind: "classical_ml".into(),
            llm_independent: false, // intentionally false to verify normalization
            llm_calls: 0,
            total_cases: 12,
            correct_cases: 9,
            refusal_cases: 0,
            verified_accuracy: 0.750,
            verified_macro_f1: 0.740,
            real_prompt_tokens: 0,
            real_completion_tokens: 0,
            real_total_tokens: 0,
            total_latency_ms: 0.4,
            mean_latency_ms: 0.033,
            vram_overhead_mib: 0,
        },
    ];

    let scorecard = ModelAgnosticScorecard::rank_by_verified_efficiency("di1-balanced-12", rows);
    let order: Vec<&str> = scorecard
        .ranked_rows
        .iter()
        .map(|r| r.backend_id.as_str())
        .collect();
    // Hybrid_NB_to_4B ties Level4_4B_CPU on accuracy & macro-F1, wins on fewer tokens & lower latency.
    assert_eq!(
        order,
        vec![
            "Hybrid_NB_to_4B",
            "Level4_4B_CPU",
            "Level3_NaiveBayes",
            "NoLlm"
        ]
    );
    assert_eq!(
        scorecard.llm_independent_backends,
        vec!["Level3_NaiveBayes".to_string(), "NoLlm".to_string()]
    );
    for row in &scorecard.ranked_rows {
        assert_eq!(row.llm_independent, row.llm_calls == 0);
    }
}
