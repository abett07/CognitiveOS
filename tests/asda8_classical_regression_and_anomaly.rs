//! ASDA8 — Expanded Pure-Rust Classical ML Beyond Classification Acceptance Suite:
//! - Proves `NoLlmInferenceBackend` is active (`0` LLM calls, `0` network).
//! - Trains `LinearDurationRegressor` (4x4 OLS with partial pivoting), verifies held-out
//!   `mae_ms < 5.0` and `rmse_ms < 6.0`, OOD abstention, and fail-closed `< 5` samples.
//! - Fits `ZScoreAnomalyDetector` on Raspberry Pi latency baseline (~40–50 ms), verifies
//!   normal values pass and a 450 ms spike is caught (`z_score > 3.0`).
//! - Updates `BayesianFailurePredictor` (Beta-Binomial conjugate updater), verifying
//!   `sufficient_evidence == false` for `n < 5`, calibrated posterior mean, and shrinking
//!   95% credible half-width as `n` grows.

use cognitive_cognition::classical_regression::{
    BayesianFailurePredictor, DurationSample, LinearDurationRegressor, ZScoreAnomalyDetector,
};
use cognitive_contracts::ContractError;
use cognitive_inference::{InferenceBackend, NoLlmInferenceBackend};

#[test]
fn asda8_no_llm_classical_regression_anomaly_and_bayesian_risk() {
    // 0. Prove NoLlmInferenceBackend is active (0 LLM calls, 0 network).
    let no_llm = NoLlmInferenceBackend;
    assert!(no_llm.health_check().is_err());
    let llm_probe = no_llm.complete_structured_note("estimate task duration", None);
    assert!(matches!(llm_probe, Err(ContractError::PolicyDenied { .. })));

    // 1. LinearDurationRegressor: fails closed on < 5 samples.
    let too_few = vec![
        DurationSample {
            input_kib: 10.0,
            step_count: 2.0,
            tool_calls: 1.0,
            observed_ms: 105.0,
        },
        DurationSample {
            input_kib: 20.0,
            step_count: 3.0,
            tool_calls: 2.0,
            observed_ms: 185.0,
        },
        DurationSample {
            input_kib: 30.0,
            step_count: 4.0,
            tool_calls: 2.0,
            observed_ms: 240.0,
        },
        DurationSample {
            input_kib: 40.0,
            step_count: 5.0,
            tool_calls: 3.0,
            observed_ms: 320.0,
        },
    ];
    let err = LinearDurationRegressor::train("pi-duration-v1", &too_few)
        .expect_err("regressor must fail closed with < 5 samples");
    assert!(matches!(err, ContractError::InvalidState(_)));

    // Train on verified synthetic task durations: y ≈ 10 + 4*kib + 15*steps + 25*tools
    // with small deterministic noise (<= 1.5 ms).
    let train_samples = vec![
        DurationSample {
            input_kib: 5.0,
            step_count: 1.0,
            tool_calls: 0.0,
            observed_ms: 45.8,
        },
        DurationSample {
            input_kib: 12.0,
            step_count: 2.0,
            tool_calls: 1.0,
            observed_ms: 112.4,
        },
        DurationSample {
            input_kib: 25.0,
            step_count: 3.0,
            tool_calls: 1.0,
            observed_ms: 181.2,
        },
        DurationSample {
            input_kib: 18.0,
            step_count: 4.0,
            tool_calls: 2.0,
            observed_ms: 191.1,
        },
        DurationSample {
            input_kib: 40.0,
            step_count: 2.0,
            tool_calls: 3.0,
            observed_ms: 274.3,
        },
        DurationSample {
            input_kib: 60.0,
            step_count: 5.0,
            tool_calls: 2.0,
            observed_ms: 376.0,
        },
        DurationSample {
            input_kib: 80.0,
            step_count: 6.0,
            tool_calls: 4.0,
            observed_ms: 519.2,
        },
        DurationSample {
            input_kib: 35.0,
            step_count: 7.0,
            tool_calls: 1.0,
            observed_ms: 280.9,
        },
        DurationSample {
            input_kib: 100.0,
            step_count: 4.0,
            tool_calls: 5.0,
            observed_ms: 594.5,
        },
        DurationSample {
            input_kib: 50.0,
            step_count: 8.0,
            tool_calls: 3.0,
            observed_ms: 406.1,
        },
    ];

    let regressor = LinearDurationRegressor::train("pi-duration-v1", &train_samples)
        .expect("train OLS duration regressor");
    let regressor_again = LinearDurationRegressor::train("pi-duration-v1", &train_samples)
        .expect("deterministic re-train");
    assert_eq!(regressor.model_digest_sha256.len(), 64);
    assert_eq!(
        regressor.model_digest_sha256,
        regressor_again.model_digest_sha256
    );
    assert_eq!(regressor.max_input_kib, 100.0);
    assert_eq!(regressor.max_steps, 8.0);
    assert_eq!(regressor.max_tools, 5.0);

    // Held-out evaluation: verify MAE < 5.0 ms and RMSE < 6.0 ms.
    let held_out = vec![
        DurationSample {
            input_kib: 15.0,
            step_count: 2.0,
            tool_calls: 1.0,
            observed_ms: 125.5,
        },
        DurationSample {
            input_kib: 45.0,
            step_count: 5.0,
            tool_calls: 2.0,
            observed_ms: 314.2,
        },
        DurationSample {
            input_kib: 70.0,
            step_count: 3.0,
            tool_calls: 4.0,
            observed_ms: 436.1,
        },
        DurationSample {
            input_kib: 90.0,
            step_count: 6.0,
            tool_calls: 3.0,
            observed_ms: 534.0,
        },
        DurationSample {
            input_kib: 30.0,
            step_count: 4.0,
            tool_calls: 0.0,
            observed_ms: 190.4,
        },
    ];
    let metrics = regressor.evaluate(&held_out);
    assert_eq!(metrics.sample_count, held_out.len());
    assert_eq!(metrics.abstained_count, 0);
    assert!(
        metrics.mae_ms < 5.0,
        "expected mae_ms < 5.0, got {}",
        metrics.mae_ms
    );
    assert!(
        metrics.rmse_ms < 6.0,
        "expected rmse_ms < 6.0, got {}",
        metrics.rmse_ms
    );

    // Calibrated OOD abstention on extreme input_kib = 10_000.0 (> 3.0 * 100.0).
    let ood_pred = regressor.predict(10_000.0, 2.0, 1.0);
    assert!(ood_pred.abstained);
    assert!(ood_pred.predicted_ms.is_none());
    assert!(ood_pred
        .reason
        .as_deref()
        .is_some_and(|r| r.contains("ood_feature:input_kib")));

    // Negative and non-finite features also abstain cleanly.
    let neg_pred = regressor.predict(-1.0, 2.0, 1.0);
    assert!(neg_pred.abstained);
    assert!(neg_pred.predicted_ms.is_none());

    let nan_pred = regressor.predict(f64::NAN, 2.0, 1.0);
    assert!(nan_pred.abstained);
    assert!(nan_pred.predicted_ms.is_none());

    // 2. ZScoreAnomalyDetector on normal Raspberry Pi latency (~40-50 ms).
    let bad_baseline = [42.0, 44.0, 46.0, 48.0];
    assert!(matches!(
        ZScoreAnomalyDetector::fit("pi_latency_ms", &bad_baseline, 3.0),
        Err(ContractError::InvalidState(_))
    ));
    assert!(matches!(
        ZScoreAnomalyDetector::fit("pi_latency_ms", &[42.0, 44.0, 45.0, 46.0, 48.0], 0.0),
        Err(ContractError::InvalidState(_))
    ));

    let pi_baseline_ms = [
        41.2, 43.5, 44.8, 45.1, 46.0, 44.2, 47.3, 42.9, 45.6, 48.4, 43.1, 46.7,
    ];
    let detector = ZScoreAnomalyDetector::fit("pi_latency_ms", &pi_baseline_ms, 3.0)
        .expect("fit Z-score anomaly detector");
    assert_eq!(detector.model_digest_sha256.len(), 64);
    assert!((detector.mean - 44.9).abs() < 1.0);
    assert!(detector.std_dev > 0.0);

    // Normal latencies pass.
    for normal_ms in [42.0, 45.0, 48.5] {
        let assess = detector.score(normal_ms);
        assert!(
            !assess.is_anomaly,
            "normal latency {normal_ms} ms must not be flagged (z={})",
            assess.z_score
        );
        assert!(assess.reason.is_none());
    }

    // 450 ms spike is caught with z_score > 3.0.
    let spike = detector.score(450.0);
    assert!(spike.is_anomaly);
    assert!(
        spike.z_score > 3.0,
        "expected z_score > 3.0 for 450 ms spike, got {}",
        spike.z_score
    );
    assert!(spike.reason.is_some());

    // 3. BayesianFailurePredictor: Beta-Binomial conjugate updater.
    let mut predictor = BayesianFailurePredictor::new("xlsx_export_skill", 1.0, 1.0);
    let est0 = predictor.predict_failure_risk();
    assert_eq!(est0.task_class, "xlsx_export_skill");
    assert_eq!(est0.observations, 0);
    assert!(!est0.sufficient_evidence);
    assert!((est0.posterior_mean - 0.5).abs() < 1e-9);

    // Under-sampled regime (n = 1..4): sufficient_evidence MUST remain false.
    let early_outcomes = [false, false, true, false];
    for (i, &failed) in early_outcomes.iter().enumerate() {
        predictor.observe(failed);
        let est = predictor.predict_failure_risk();
        assert_eq!(est.observations, i + 1);
        assert!(
            !est.sufficient_evidence,
            "must not claim sufficient evidence at n={}",
            est.observations
        );
    }

    // Cross threshold n = 5.
    predictor.observe(false);
    let est5 = predictor.predict_failure_risk();
    assert_eq!(est5.observations, 5);
    assert!(est5.sufficient_evidence);
    // Prior (1, 1) + 1 failure + 4 successes => Beta(2, 5), mean = 2/7 ≈ 0.2857.
    assert!((est5.posterior_mean - (2.0 / 7.0)).abs() < 1e-9);
    assert!(est5.half_width_95 < est0.half_width_95);

    // Observe 45 more outcomes with 20% failure rate (9 failures, 36 successes).
    // Total: 10 failures, 40 successes => Beta(11, 41), mean = 11/52 ≈ 0.2115.
    for i in 0..45 {
        predictor.observe(i % 5 == 0);
    }
    let est50 = predictor.predict_failure_risk();
    assert_eq!(est50.observations, 50);
    assert!(est50.sufficient_evidence);
    assert!((est50.posterior_mean - (11.0 / 52.0)).abs() < 1e-9);
    assert!(
        est50.half_width_95 < est5.half_width_95,
        "credible interval must shrink as n grows: {} vs {}",
        est50.half_width_95,
        est5.half_width_95
    );
    assert!(est50.half_width_95 < 0.15);
}
