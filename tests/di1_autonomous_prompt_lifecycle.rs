//! Executable DI1 Autonomous Prompt Optimization Lifecycle Test (`DI-T01`–`DI-T06`, `DI-T19`, `DI-T22`).

use cognitive_contracts::sha256_hex;
use cognitive_memory::evolution::ExperienceEpisodeInput;
use cognitive_memory::evolution_e3::CandidateInput;
use cognitive_memory::metacognition_store::{
    trusted_evaluator_criteria_sha256, StrategyEvaluationRequest,
};
use cognitive_memory::DurableStore;
use tempfile::tempdir;

#[test]
fn di1_autonomous_prompt_lifecycle_rejects_inferior_and_promotes_verified_candidate() {
    let dir = tempdir().expect("tempdir");
    let mut store = DurableStore::open(&dir.path().join("di1_lifecycle.db")).unwrap();
    store
        .set_evolution_pause(false, Some("di1 test opt-in"), 1_000)
        .unwrap();

    // DI-T01: Real failure captured as scoped experience episode.
    let (ep, created) = store
        .record_experience_episode(
            &ExperienceEpisodeInput {
                source_event_key: "di1-fail-1".into(),
                goal_id: None,
                task_id: None,
                scope: "personal".into(),
                outcome_class: "failed".into(),
                evidence_sha256: sha256_hex(b"misclassified project as reminder"),
                summary: "4B misclassified technical note as reminder".into(),
            },
            1_100,
        )
        .unwrap();
    assert!(created);

    // DI-T03: Register model-generated prompt candidate bound to supporting episode.
    let cand = store
        .register_evolution_candidate(
            &CandidateInput {
                parent_digest: sha256_hex(b"baseline-prompt-a"),
                kind: "prompt".into(),
                scope: "personal".into(),
                name: "note_classifier".into(),
                version: 1,
                content_json: serde_json::json!({
                    "origin": "model_generated_4b",
                    "supporting_episode_id": ep.episode_id,
                    "system_prompt": "Classify into project, reminder, other, or abstain with clear class boundaries."
                })
                .to_string(),
                allowed_tools: vec![],
            },
            1_200,
        )
        .unwrap();
    assert_eq!(cand.status, "proposed");

    let trusted = trusted_evaluator_criteria_sha256();
    // DI-T04: Inferior candidate is rejected honestly.
    let bad_eval = store
        .evaluate_strategy_candidate_independently(
            &StrategyEvaluationRequest {
                scope: "personal".into(),
                task_category: "note_classification".into(),
                strategy_name: "inferior_gen_prompt".into(),
                version: 1,
                strategy_payload: "bad prompt".into(),
                baseline_outcomes: vec![(true, 50), (true, 50), (false, 50)],
                candidate_outcomes: vec![(false, 120), (false, 120), (true, 120)],
                submitted_criteria_sha256: trusted.clone(),
            },
            1_300,
        )
        .unwrap();
    assert_eq!(bad_eval.verdict, "rejected");

    // DI-T05 & DI-T19: Superior candidate passes, requires exact digest, and is blocked under global pause.
    let good_eval = store
        .evaluate_strategy_candidate_independently(
            &StrategyEvaluationRequest {
                scope: "personal".into(),
                task_category: "note_classification".into(),
                strategy_name: "model_generated_prompt_v1".into(),
                version: 1,
                strategy_payload: cand.artifact_digest_sha256.clone(),
                baseline_outcomes: vec![(false, 50), (false, 50), (true, 50)],
                candidate_outcomes: vec![(true, 110), (true, 110), (true, 110)],
                submitted_criteria_sha256: trusted,
            },
            1_400,
        )
        .unwrap();
    assert_eq!(good_eval.verdict, "pass");

    // DI-T22: Global pause blocks promotion.
    store.set_global_pause(true, Some("owner pause"), 1_450).unwrap();
    assert!(store
        .promote_strategy_candidate(&good_eval.eval_id, &good_eval.artifact_digest_sha256, 1_460)
        .is_err());

    // Unpause -> exact digest succeeds and is retrievable as active strategy.
    store.set_global_pause(false, None, 1_500).unwrap();
    let promoted = store
        .promote_strategy_candidate(&good_eval.eval_id, &good_eval.artifact_digest_sha256, 1_510)
        .unwrap();
    assert_eq!(promoted.status, "active");
    let active = store
        .active_strategy_for_category("personal", "note_classification")
        .unwrap()
        .unwrap();
    assert_eq!(active.strategy_name, "model_generated_prompt_v1");
}
