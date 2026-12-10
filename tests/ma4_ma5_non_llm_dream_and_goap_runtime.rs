//! Executable MA4 + MA5 Integration Test Suite:
//! - MA4 Non-LLM Dream Learning Loop (`DurableStore::run_classical_ml_learning_dream`):
//!   trains `NaiveBayesTextClassifier` from verified non-deleted `experience_episodes` with
//!   `0` LLM tokens, independently evaluates on held-out data, promotes into
//!   `WorkerRuntime::with_classical_classifier` with `NoLlmInferenceBackend`, and rejects
//!   insufficient samples or low accuracy.
//! - MA5 Symbolic Deduction + GOAP/A* Runtime Wiring (`WorkerRuntime::execute_goap_symbolic_plan`):
//!   derives prerequisite symbolic fact `has_verified_backup`, plans & independently validates a
//!   multi-step GOAP plan with `0` LLM calls and `0` LLM tokens, and fails closed when
//!   permissions are missing.

mod common;
use std::collections::BTreeSet;

use cognitive_cognition::symbolic_planner::{
    GoapPlanRequest, SymbolicFact, SymbolicKnowledgeBase, SymbolicRule, TypedAction,
};
use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_controller::ControllerService;
use cognitive_inference::NoLlmInferenceBackend;
use cognitive_memory::evolution::ExperienceEpisodeInput;
use cognitive_memory::{ClassicalLearningDreamConfig, DurableStore};
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};
use tempfile::tempdir;

#[test]
fn ma4_non_llm_dream_trains_promotes_and_runs_zero_llm_worker() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("ma4_dream.db");
    let sandbox_root = dir.path().join("sandbox");
    let notes_dir = dir.path().join("notes");
    std::fs::create_dir_all(&notes_dir).unwrap();

    let mut store = DurableStore::open(&db_path).unwrap();

    // Seed 9 verified_success episodes in scope "notes.local" across 3 classes.
    let verified_seed = [
        ("project", "refactor rust sqlite wal checkpoint scheduler"),
        ("project", "benchmark vulkan memory usage on rtx 4050"),
        ("project", "write unit tests for backup verification"),
        ("reminder", "buy milk eggs and spinach before 7pm"),
        ("reminder", "pay electricity and water utility bills friday"),
        ("reminder", "call dentist office to confirm appointment"),
        ("other", "quiet rainy afternoon watching sparrows outside"),
        ("other", "finished reading a biography of ada lovelace"),
        ("other", "warm sourdough bread fresh out of the oven"),
    ];

    for (idx, (label, text)) in verified_seed.iter().enumerate() {
        let summary = serde_json::json!({
            "input_summary": text,
            "output_summary": label,
        })
        .to_string();
        store
            .record_experience_episode(
                &ExperienceEpisodeInput {
                    source_event_key: format!("ev-verified-{idx}"),
                    goal_id: None,
                    task_id: None,
                    scope: "notes.local".into(),
                    outcome_class: "verified_success".into(),
                    evidence_sha256: sha256_hex(summary.as_bytes()),
                    summary,
                },
                1_000 + idx as i64,
            )
            .unwrap();
    }

    // Seed decoys that MUST be ignored: failed episode, deleted episode, and other scope.
    store
        .record_experience_episode(
            &ExperienceEpisodeInput {
                source_event_key: "ev-failed".into(),
                goal_id: None,
                task_id: None,
                scope: "notes.local".into(),
                outcome_class: "failed".into(),
                evidence_sha256: sha256_hex(b"failed"),
                summary: "reminder: refactor rust sqlite wal checkpoint".into(),
            },
            1_100,
        )
        .unwrap();
    let (to_delete, _) = store
        .record_experience_episode(
            &ExperienceEpisodeInput {
                source_event_key: "ev-deleted".into(),
                goal_id: None,
                task_id: None,
                scope: "notes.local".into(),
                outcome_class: "verified_success".into(),
                evidence_sha256: sha256_hex(b"deleted"),
                summary: "other: refactor rust sqlite wal checkpoint".into(),
            },
            1_101,
        )
        .unwrap();
    store
        .delete_experience_episode(&to_delete.episode_id, 1_102)
        .unwrap();
    store
        .record_experience_episode(
            &ExperienceEpisodeInput {
                source_event_key: "ev-other-scope".into(),
                goal_id: None,
                task_id: None,
                scope: "work.isolated".into(),
                outcome_class: "verified_success".into(),
                evidence_sha256: sha256_hex(b"other-scope"),
                summary: "other: refactor rust sqlite wal checkpoint".into(),
            },
            1_103,
        )
        .unwrap();

    let held_out_eval = vec![
        (
            "refactor rust sqlite backup tests".to_string(),
            "project".to_string(),
        ),
        (
            "buy milk eggs and pay utility bills".to_string(),
            "reminder".to_string(),
        ),
        (
            "quiet rainy afternoon reading a biography".to_string(),
            "other".to_string(),
        ),
    ];

    let cfg = ClassicalLearningDreamConfig {
        scope: "notes.local".into(),
        model_name: "dream_nb_v1".into(),
        min_training_samples: 6,
        min_eval_accuracy: 0.80,
        confidence_threshold: 0.50,
    };

    let outcome = store
        .run_classical_ml_learning_dream(&cfg, &held_out_eval, 2_000)
        .unwrap();
    assert_eq!(outcome.llm_tokens_used, 0);
    assert_eq!(outcome.trained_samples, 9);
    assert_eq!(outcome.eval_samples, 3);
    assert!(outcome.eval_accuracy >= cfg.min_eval_accuracy);
    assert!(outcome.promoted);
    assert!(outcome.rejected_reason.is_none());
    let clf = outcome
        .classifier
        .clone()
        .expect("promoted dream must return classifier");
    assert_eq!(
        outcome.classifier_digest_sha256.as_deref(),
        Some(clf.model_digest_sha256.as_str())
    );

    // Rejection gate 1: insufficient verified episodes.
    let high_min_cfg = ClassicalLearningDreamConfig {
        min_training_samples: 20,
        ..cfg.clone()
    };
    let rejected_samples = store
        .run_classical_ml_learning_dream(&high_min_cfg, &held_out_eval, 2_100)
        .unwrap();
    assert!(!rejected_samples.promoted);
    assert_eq!(
        rejected_samples.rejected_reason.as_deref(),
        Some("insufficient_verified_episodes")
    );
    assert!(rejected_samples.classifier.is_none());
    assert_eq!(rejected_samples.llm_tokens_used, 0);

    // Rejection gate 2: held-out accuracy below threshold.
    let wrong_eval = vec![
        (
            "refactor rust sqlite backup tests".to_string(),
            "reminder".to_string(),
        ),
        (
            "buy milk eggs and pay utility bills".to_string(),
            "other".to_string(),
        ),
        (
            "quiet rainy afternoon reading a biography".to_string(),
            "project".to_string(),
        ),
    ];
    let rejected_acc = store
        .run_classical_ml_learning_dream(&cfg, &wrong_eval, 2_200)
        .unwrap();
    assert!(!rejected_acc.promoted);
    assert_eq!(
        rejected_acc.rejected_reason.as_deref(),
        Some("below_accuracy_threshold")
    );
    assert!(rejected_acc.eval_accuracy < cfg.min_eval_accuracy);
    assert!(rejected_acc.classifier.is_none());
    assert_eq!(rejected_acc.llm_tokens_used, 0);

    drop(store);

    // Attach promoted classifier to WorkerRuntime with NoLlmInferenceBackend (0 LLM calls).
    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), false),
    )
    .unwrap();
    let no_llm = NoLlmInferenceBackend;
    // H-01: No-LLM worker registers before claiming.
    common::register_test_no_llm_worker(&mut ctl, "w-ma4", 3_000);
    let worker = WorkerRuntime::new(WorkerConfig::new("w-ma4", sandbox_root), &no_llm)
        .with_classical_classifier(Some(clf));

    let note_path = notes_dir.join("new_project_note.txt");
    std::fs::write(
        &note_path,
        "refactor rust sqlite wal checkpoint backup verification",
    )
    .unwrap();
    ctl.submit_note_goal("req-ma4-1", "owner", "notes.local", &note_path, 3_000)
        .unwrap();

    let summary = worker
        .process_next_task(&mut ctl, 3_010)
        .unwrap()
        .expect("task should complete via promoted classical classifier");
    assert_eq!(summary.goal_status, "completed");
    assert_eq!(summary.category.as_deref(), Some("project"));
    assert!(
        summary
            .backend_id
            .as_deref()
            .unwrap_or("")
            .starts_with("classical_nb:dream_nb_v1:v1:"),
        "expected classical_nb backend trace, got {:?}",
        summary.backend_id
    );
}

#[test]
fn ma5_goap_symbolic_plan_derives_prerequisite_and_fails_closed_unauthorized() {
    let dir = tempdir().unwrap();
    let sandbox_root = dir.path().join("sandbox");
    let no_llm = NoLlmInferenceBackend;
    let worker = WorkerRuntime::new(WorkerConfig::new("w-ma5", sandbox_root), &no_llm);

    // Build symbolic KB that derives prerequisite `has_verified_backup(primary_db)`.
    let mut kb = SymbolicKnowledgeBase::new();
    kb.add_fact(SymbolicFact {
        predicate: "backup_created".into(),
        args: vec!["primary_db".into()],
        provenance: "sensor:backup_job".into(),
        scope: "ops.local".into(),
    });
    kb.add_fact(SymbolicFact {
        predicate: "checksum_verified".into(),
        args: vec!["primary_db".into()],
        provenance: "sensor:sha256_audit".into(),
        scope: "ops.local".into(),
    });
    kb.add_rule(SymbolicRule {
        rule_id: "r_verified_backup".into(),
        premises: vec![
            ("backup_created".into(), vec!["?db".into()]),
            ("checksum_verified".into(), vec!["?db".into()]),
        ],
        conclusion: ("has_verified_backup".into(), vec!["?db".into()]),
        scope: "ops.local".into(),
        modifies_policy: false,
    })
    .unwrap();

    let actions = vec![
        TypedAction {
            action_id: "stage_migration".into(),
            preconditions: BTreeSet::from(["has_verified_backup(primary_db)".into()]),
            effects_add: BTreeSet::from(["migration_staged".into()]),
            effects_del: BTreeSet::new(),
            required_permission: "ops.stage".into(),
            cost: 2,
            estimated_wall_ms: 120,
            reversible: true,
        },
        TypedAction {
            action_id: "apply_migration".into(),
            preconditions: BTreeSet::from(["migration_staged".into()]),
            effects_add: BTreeSet::from(["migration_applied".into()]),
            effects_del: BTreeSet::new(),
            required_permission: "ops.migrate".into(),
            cost: 3,
            estimated_wall_ms: 250,
            reversible: false,
        },
    ];

    let authorized_req = GoapPlanRequest {
        initial_state: BTreeSet::new(),
        goal_state: BTreeSet::from(["migration_applied".into()]),
        granted_permissions: BTreeSet::from(["ops.stage".into(), "ops.migrate".into()]),
        max_steps: 4,
        max_cost: 10,
        max_expansions: 64,
    };

    let outcome = worker
        .execute_goap_symbolic_plan(&kb, &actions, &authorized_req, 16, 128)
        .unwrap();
    assert_eq!(outcome.derived_facts_count, 1);
    assert_eq!(
        outcome.plan.steps,
        vec!["stage_migration".to_string(), "apply_migration".to_string()]
    );
    assert_eq!(outcome.plan.total_cost, 5);
    assert!(outcome.plan.final_state.contains("migration_applied"));
    assert_eq!(outcome.llm_calls, 0);
    assert_eq!(outcome.llm_tokens_used, 0);
    assert!(outcome.backend_id.starts_with("goap_plan:"));
    assert_eq!(
        outcome.backend_id,
        format!("goap_plan:{}", &outcome.plan.plan_digest_sha256[..12])
    );

    // Unauthorized request (missing "ops.migrate") MUST fail closed with PolicyDenied.
    let unauthorized_req = GoapPlanRequest {
        granted_permissions: BTreeSet::from(["ops.stage".into()]),
        ..authorized_req
    };
    let err = worker
        .execute_goap_symbolic_plan(&kb, &actions, &unauthorized_req, 16, 128)
        .expect_err("missing permission must fail closed");
    assert!(
        matches!(err, ContractError::PolicyDenied { .. }),
        "expected PolicyDenied, got {err:?}"
    );
}
