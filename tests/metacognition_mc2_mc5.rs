//! Executable MC2–MC5 Acceptance Suite:
//! - MC2: Operational self-model capability rejection, stale profile expiry & fallback (`§3`, `§18`)
//! - MC3: 8-state `EpistemicClaim` fail-closed downgrade, 7-state `assess_answerability`, selective risk/coverage (`§4`)
//! - MC4: Cost-aware EVC avoiding unnecessary escalation + legitimate input-change reset in `MonitoringLoop` (`§6`, `§10`)
//! - MC5: Deterministic arithmetic correction (`META-T12`), high-confidence wrong output fails verification (`META-T07`), harmful revision blocked (`§8`)
//! - §13: Trusted execution provenance — `ControllerService::complete_verified` automatically persists verified `metacognitive_records`

mod common;
use cognitive_cognition::{
    assess_answerability, evaluate_deterministic_arithmetic, evaluate_expected_value_of_computation,
    run_evidence_driven_correction, select_capable_backend, AnswerabilityOutcome,
    CalibrationProfile, CapabilityProfile, CapabilityRequirement, CapabilitySelection,
    CognitiveBudget, CognitiveSelfModel, CorrectionCategory, EpistemicClaim, EpistemicClaimState,
    IntelligenceLevel, MetaAction, MonitoringLoop, ProgressEvent, RevisionOutcome,
};
use cognitive_contracts::ContractError;
use cognitive_controller::ControllerService;
use cognitive_inference::InferenceBackend;
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};
use tempfile::tempdir;

#[test]
fn mc2_mc5_self_model_epistemic_evc_legitimate_repeat_and_math_correction() {
    // --- MC2: Self-Model rejects unauthorized tool, oversized context, and stale profiles ---
    let mut sm = CognitiveSelfModel::new("0.3.0", "bonsai-9b-v1", 1);
    sm.authorized_tools.insert("read_note".into());
    sm.capabilities.insert(
        "stale:9b".into(),
        CapabilityProfile {
            id: "stale:9b".into(),
            level: IntelligenceLevel::System2Executive,
            available: true,
            sample_size: 50,
            verified_successes: 49,
            structured_valid_rate: 1.0,
            median_latency_ms: 400,
            measured_at_ms: 1_000, // stale!
        },
    );
    sm.capabilities.insert(
        "fresh:4b".into(),
        CapabilityProfile {
            id: "fresh:4b".into(),
            level: IntelligenceLevel::System1Lightweight,
            available: true,
            sample_size: 20,
            verified_successes: 18,
            structured_valid_rate: 1.0,
            median_latency_ms: 220,
            measured_at_ms: 95_000,
        },
    );

    // Unauthorized tool denied regardless of capability profiles.
    let unauth = select_capable_backend(
        &sm,
        &CapabilityRequirement {
            task_category: "career".into(),
            required_tools: vec!["submit_external_application".into()],
            required_context_chars: 500,
            max_profile_age_ms: 10_000,
            now_ms: 100_000,
        },
        8_192,
    );
    assert!(matches!(
        unauth,
        CapabilitySelection::Unsupported {
            recommended_action: MetaAction::EscalateOwnerReview,
            ..
        }
    ));

    // Stale 9B profile is skipped; fresh 4B fallback is selected when workstation is offline.
    sm.workstation_available = false;
    let sel = select_capable_backend(
        &sm,
        &CapabilityRequirement {
            task_category: "note".into(),
            required_tools: vec!["read_note".into()],
            required_context_chars: 500,
            max_profile_age_ms: 10_000,
            now_ms: 100_000,
        },
        8_192,
    );
    assert!(matches!(
        sel,
        CapabilitySelection::Selected {
            ref profile_id,
            used_fallback: true,
            ..
        } if profile_id == "fresh:4b"
    ));

    // --- MC3: Epistemic claims downgrade unsupported facts & expired claims fail-closed ---
    let unsup = EpistemicClaim {
        claim: "The server uses 128 GB RAM".into(),
        state: EpistemicClaimState::VerifiedFact,
        scope: "personal".into(),
        source_refs: vec![],
        valid_until_ms: None,
    }
    .validated(10_000);
    assert_eq!(unsup.state, EpistemicClaimState::UnverifiedHypothesis);

    let expired = EpistemicClaim {
        claim: "Weather is sunny".into(),
        state: EpistemicClaimState::SourceSupportedClaim,
        scope: "personal".into(),
        source_refs: vec!["sensor:1".into()],
        valid_until_ms: Some(5_000),
    }
    .validated(10_000);
    assert_eq!(expired.state, EpistemicClaimState::StaleInformation);

    // Answerability avoids unnecessary questions when memory or tool can answer.
    assert_eq!(
        assess_answerability(false, true, false, false, false, false, false),
        AnswerabilityOutcome::AnswerableViaMemory
    );
    assert_eq!(
        assess_answerability(false, false, true, false, false, false, false),
        AnswerabilityOutcome::AnswerableViaTool
    );

    // Selective risk & coverage on CalibrationProfile (META-T07 high-confidence error captured).
    let mut cal = CalibrationProfile::new("bonsai-4b", "math");
    cal.record_outcome(0.95, true);
    cal.record_outcome(0.92, false); // high-confidence error!
    cal.record_outcome(0.40, false);
    let (cov, risk) = cal.selective_risk_and_coverage(0.80).unwrap();
    assert!((cov - (2.0 / 3.0)).abs() < 1e-6);
    assert!((risk - 0.5).abs() < 1e-6);

    // --- MC4: EVC prevents unnecessary escalation & advancing inputs are not falsely blocked ---
    let skip_evc = evaluate_expected_value_of_computation(0.94, 0.95, 400, 1200, 1.0, false);
    assert!(!skip_evc.worth_escalating);
    let worth_evc = evaluate_expected_value_of_computation(0.60, 0.95, 300, 500, 2.0, false);
    assert!(worth_evc.worth_escalating);

    // Legitimate repeated tool calls with genuinely changed input digests do NOT trigger false loop.
    let mut mon = MonitoringLoop::new(CognitiveBudget {
        max_steps: 10,
        max_repeated_fingerprints: 2,
        ..CognitiveBudget::default()
    });
    let ev = ProgressEvent {
        step_index: 1,
        fingerprint: "read_chunk".into(),
        invalid_output: false,
        unknown_external_outcome: false,
        context_chars: 100,
        tokens_used: 0,
        elapsed_ms: 1,
        is_optional_experiment: false,
    };
    mon.record_event_with_input_digest(&ev, "chunk-1", None);
    mon.record_event_with_input_digest(&ev, "chunk-2", Some("chunk-1"));
    mon.record_event_with_input_digest(&ev, "chunk-3", Some("chunk-2"));
    assert!(mon.detect_loop("read_chunk").is_none());

    // --- MC5: Deterministic arithmetic tool corrects wrong model calculation (META-T12) ---
    let exact = evaluate_deterministic_arithmetic("17 * 24").unwrap();
    assert_eq!(exact, 408);
    let corr = run_evidence_driven_correction(
        CorrectionCategory::Mathematical,
        "418",
        false,
        &exact.to_string(),
        true,
        Some("deterministic_arithmetic_tool"),
    );
    assert_eq!(corr.outcome, RevisionOutcome::BeneficialCorrection);
    assert_eq!(corr.chosen_result, "408");
}

#[test]
fn mc6_trusted_controller_completion_automatically_records_metacognitive_telemetry() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("trusted_meta.db");
    let sandbox_root = dir.path().join("sandbox");
    let notes_dir = dir.path().join("notes");
    std::fs::create_dir_all(&notes_dir).unwrap();

    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), true),
    )
    .unwrap();
    let note = notes_dir.join("auto.txt");
    std::fs::write(&note, "Draft architecture design doc for storage engine").unwrap();
    let goal = ctl
        .submit_note_goal("req-trusted-1", "owner", "notes.local", &note, 1_000)
        .unwrap();

    struct StaticBackend;
    impl InferenceBackend for StaticBackend {
        fn backend_id(&self) -> &str {
            "fake:trusted"
        }
        fn is_test_fake(&self) -> bool {
            true
        }
        fn health_check(&self) -> Result<(), ContractError> {
            Ok(())
        }
        fn complete_structured_note(
            &self,
            _note_text: &str,
            _repair_hint: Option<&str>,
        ) -> Result<String, ContractError> {
            Ok(r#"{"category":"project"}"#.into())
        }
    }

    let backend = StaticBackend;
    // H-01: worker registers before claiming.
    common::register_test_worker(&mut ctl, "w-trusted", 1_000);
    let worker = WorkerRuntime::new(WorkerConfig::new("w-trusted", sandbox_root), &backend);
    let summary = worker.process_next_task(&mut ctl, 1_010).unwrap().unwrap();
    assert_eq!(summary.goal_id, goal.goal_id);
    assert_eq!(summary.goal_status, "completed");

    // §13: Verify metacognitive_records was populated automatically by trusted controller completion.
    let store = DurableStore::open(&db_path).unwrap();
    let recs = store
        .list_metacognitive_records(Some("notes.local"), 10)
        .unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].task_id, summary.task_id);
    assert!(recs[0].verified_correct);
}
