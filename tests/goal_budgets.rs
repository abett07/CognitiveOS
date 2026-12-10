//! [Fixture: Synthetic] Phase 9 per-goal step, token, and wall-clock budget enforcement (T-018).

mod common;
use cognitive_cognition::{GoalBudget, StandingSchedule};
use cognitive_contracts::{ContractError, TaskStatus};
use cognitive_controller::ControllerService;
use cognitive_inference::LabeledFixtureClassifierBackend;
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};

#[test]
fn goal_budget_validation_happy_path_and_restart_persistence() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("budgets.db");
    let sandbox = temp.path().join("artifacts");

    // Verify clean v5 -> v6 migration.
    drop(DurableStore::open_up_to_version(&db_path, 5).unwrap());
    let mut controller =
        ControllerService::open(&db_path, PolicyConfig::strict_local_slice(sandbox.clone(), true))
            .unwrap();
    assert!(controller.store().current_schema_version().unwrap() >= 6);

    // H-01: worker registers before claiming.
    common::register_test_worker(&mut controller, "budget-worker", 1_000);

    // Closed schema rejects unknown fields and out-of-range limits.
    assert!(serde_json::from_str::<GoalBudget>(
        r#"{"max_steps":2,"max_tokens":128,"max_wall_ms":5000,"extra":1}"#
    )
    .is_err());
    assert!(GoalBudget {
        max_steps: 0,
        max_tokens: 128,
        max_wall_ms: 5_000,
    }
    .validate()
    .is_err());
    assert!(GoalBudget {
        max_steps: 2,
        max_tokens: 8,
        max_wall_ms: 5_000,
    }
    .validate()
    .is_err());

    let note_path = temp.path().join("project.txt");
    std::fs::write(&note_path, b"Project milestone: ship SQLite WAL budgets.").unwrap();

    let queued = controller
        .submit_note_goal("req-budget-ok", "owner", "notes.local", &note_path, 1_000)
        .unwrap();
    controller
        .store_mut()
        .set_goal_budget(&queued.goal_id, &GoalBudget::default_note_budget(), 1_001)
        .unwrap();

    let backend = LabeledFixtureClassifierBackend::new_deterministic();
    let worker = WorkerRuntime::new(WorkerConfig::new("budget-worker", sandbox.clone()), &backend);
    let completed = worker
        .process_next_task(&mut controller, 1_010)
        .unwrap()
        .unwrap();
    assert_eq!(completed.task_status, TaskStatus::Completed);
    assert_eq!(completed.category.as_deref(), Some("project"));
    drop(controller);

    // Reopen and verify recorded budget usage persisted durably.
    let reopened = DurableStore::open(&db_path).unwrap();
    let usage = reopened
        .goal_budget_usage(&queued.goal_id)
        .unwrap()
        .expect("budget row persisted");
    assert_eq!(usage.steps_used, 1);
    assert!(usage.prompt_tokens_used > 0);
    assert!(usage.completion_tokens_used > 0);
    assert!(!usage.is_exhausted());
}

#[test]
fn step_and_token_budget_exhaustion_blocks_task_and_withholds_artifact_write() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("budgets-exhausted.db");
    let sandbox = temp.path().join("artifacts");

    let mut controller =
        ControllerService::open(&db_path, PolicyConfig::strict_local_slice(sandbox.clone(), true))
            .unwrap();

    // H-01: workers register before claiming.
    common::register_test_worker(&mut controller, "step-cap-worker", 2_000);
    common::register_test_worker(&mut controller, "token-cap-worker", 2_000);

    // Case A: Step budget = 1, but inference requires 2 steps (malformed first response + 1 repair).
    let short_note = temp.path().join("short.txt");
    std::fs::write(&short_note, b"Project task").unwrap();
    let step_goal = controller
        .submit_note_goal("req-step-cap", "owner", "notes.local", &short_note, 2_000)
        .unwrap();
    controller
        .store_mut()
        .set_goal_budget(
            &step_goal.goal_id,
            &GoalBudget {
                max_steps: 1,
                max_tokens: 1_024,
                max_wall_ms: 60_000,
            },
            2_001,
        )
        .unwrap();

    let repair_backend = LabeledFixtureClassifierBackend::with_scripted_responses([
        r#"{"category":"invalid_enum"}"#,
        r#"{"category":"project"}"#,
    ]);
    let worker = WorkerRuntime::new(
        WorkerConfig::new("step-cap-worker", sandbox.clone()),
        &repair_backend,
    );
    let err = worker
        .process_next_task(&mut controller, 2_010)
        .expect_err("2 inference attempts must exceed max_steps=1");
    assert!(matches!(err, ContractError::PolicyDenied { .. }), "got {err:?}");

    let status = controller.query_goal(&step_goal.goal_id).unwrap();
    assert_eq!(status.task_status, TaskStatus::Blocked);
    assert_eq!(status.goal_status, "suspended");
    assert!(status.result_artifact_ref.is_none());
    assert!(
        status
            .status_reason
            .as_deref()
            .unwrap_or_default()
            .contains("steps 2/1"),
        "unexpected reason: {:?}",
        status.status_reason
    );
    // Sandbox must have zero artifacts written.
    assert_eq!(std::fs::read_dir(&sandbox).unwrap().count(), 0);

    // Case B: Token budget = 16, long note exceeds token limit on first attempt.
    let long_note = temp.path().join("long.txt");
    std::fs::write(&long_note, "Project milestone details ".repeat(20)).unwrap();
    let token_goal = controller
        .submit_note_goal("req-token-cap", "owner", "notes.local", &long_note, 3_000)
        .unwrap();
    controller
        .store_mut()
        .set_goal_budget(
            &token_goal.goal_id,
            &GoalBudget {
                max_steps: 4,
                max_tokens: 16,
                max_wall_ms: 60_000,
            },
            3_001,
        )
        .unwrap();

    let ok_backend = LabeledFixtureClassifierBackend::new_deterministic();
    let worker2 = WorkerRuntime::new(
        WorkerConfig::new("token-cap-worker", sandbox.clone()),
        &ok_backend,
    );
    let err2 = worker2
        .process_next_task(&mut controller, 3_010)
        .expect_err("long note must exceed max_tokens=16");
    assert!(matches!(err2, ContractError::PolicyDenied { .. }), "got {err2:?}");

    let token_status = controller.query_goal(&token_goal.goal_id).unwrap();
    assert_eq!(token_status.task_status, TaskStatus::Blocked);
    assert!(
        token_status
            .status_reason
            .as_deref()
            .unwrap_or_default()
            .contains("tokens"),
        "unexpected reason: {:?}",
        token_status.status_reason
    );
    assert_eq!(std::fs::read_dir(&sandbox).unwrap().count(), 0);
}

#[test]
fn standing_goal_budget_propagates_atomically_to_dispatched_goals() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("standing-budget.db");
    let sandbox = temp.path().join("artifacts");

    let mut controller =
        ControllerService::open(&db_path, PolicyConfig::strict_local_slice(sandbox.clone(), true))
            .unwrap();
    let schedule = StandingSchedule {
        first_due_ms: 60_000,
        interval_minutes: 5,
        expires_ms: 600_000,
        max_runs: 2,
        quiet_utc: None,
    };
    let note = b"Project status: verify standing goal budget inheritance across ticks.";
    let standing = controller
        .store_mut()
        .register_standing_note(&schedule, note)
        .unwrap();
    let budget = GoalBudget {
        max_steps: 2,
        max_tokens: 512,
        max_wall_ms: 30_000,
    };
    controller
        .store_mut()
        .set_standing_goal_budget(&standing.id, &budget)
        .unwrap();

    let dispatched = controller.store_mut().tick_standing_notes(60_000).unwrap();
    assert_eq!(dispatched.len(), 1);
    let goal_id = &dispatched[0];

    let inherited = controller
        .store()
        .goal_budget_usage(goal_id)
        .unwrap()
        .expect("standing goal budget inherited");
    assert_eq!(inherited.budget, budget);
    assert_eq!(inherited.steps_used, 0);

    let backend = LabeledFixtureClassifierBackend::new_deterministic();
    // H-01: worker registers before claiming.
    common::register_test_worker(&mut controller, "standing-worker", 60_000);
    let worker = WorkerRuntime::new(WorkerConfig::new("standing-worker", sandbox), &backend);
    let summary = worker
        .process_next_task(&mut controller, 60_010)
        .unwrap()
        .unwrap();
    assert_eq!(summary.goal_id, *goal_id);
    assert_eq!(summary.task_status, TaskStatus::Completed);

    let after = controller
        .store()
        .goal_budget_usage(goal_id)
        .unwrap()
        .unwrap();
    assert_eq!(after.steps_used, 1);
    assert!(!after.is_exhausted());
}
