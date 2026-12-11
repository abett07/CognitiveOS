//! Batch B2 Acceptance Suite: Production Dream Engine Consumer for Queued `classical_ml_learning` Jobs.
//!
//! Covers:
//! 1. End-to-end queued -> pause-gated -> atomically claimed -> trained (0 LLM tokens) ->
//!    registered in `evolution_candidates` -> marked `completed` -> no duplicate claim ->
//!    attached to `WorkerRuntime::with_classical_classifier` with `NoLlmInferenceBackend`.
//! 2. Durable failure recording: rejected classical ML dream marks `dream_runs` as `failed`
//!    with durable failure summary and registers no candidate.

mod common;
use cognitive_contracts::sha256_hex;
use cognitive_controller::ControllerService;
use cognitive_inference::NoLlmInferenceBackend;
use cognitive_memory::evolution::ExperienceEpisodeInput;
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};
use tempfile::tempdir;

fn seed_verified_labeled_episodes(store: &mut DurableStore, scope: &str, base_ms: i64) {
    let verified_seed = [
        (
            "project",
            "refactor rust sqlite wal checkpoint scheduler engine",
        ),
        (
            "project",
            "benchmark rust sqlite vulkan memory profiler pipeline",
        ),
        (
            "project",
            "write rust unit tests for sqlite backup verification",
        ),
        (
            "project",
            "optimize rust sqlite query index transaction throughput",
        ),
        (
            "reminder",
            "buy milk eggs spinach bread grocery store tonight",
        ),
        (
            "reminder",
            "pay electricity water utility bills before friday",
        ),
        (
            "reminder",
            "call dentist clinic office to confirm appointment",
        ),
        (
            "reminder",
            "pick up pharmacy prescription and grocery milk eggs",
        ),
        (
            "other",
            "quiet rainy afternoon watching sparrows outside window",
        ),
        (
            "other",
            "finished reading historical biography of ada lovelace",
        ),
        (
            "other",
            "warm sourdough bread baking aroma afternoon kitchen",
        ),
        (
            "other",
            "peaceful evening walk observing autumn clouds sunset",
        ),
    ];

    for (idx, (label, text)) in verified_seed.iter().enumerate() {
        let summary = serde_json::json!({
            "input_summary": text,
            "output_summary": label,
        })
        .to_string();
        let (_ep, created) = store
            .record_experience_episode(
                &ExperienceEpisodeInput {
                    source_event_key: format!("b2-ep-{scope}-{idx}"),
                    goal_id: None,
                    task_id: None,
                    scope: scope.to_string(),
                    outcome_class: "verified_success".to_string(),
                    evidence_sha256: sha256_hex(summary.as_bytes()),
                    summary,
                },
                base_ms + idx as i64 * 100,
            )
            .expect("record verified episode");
        assert!(created);
    }
}

fn independent_held_out_eval() -> Vec<(String, String)> {
    vec![
        (
            "refactor rust sqlite backup verification scheduler".to_string(),
            "project".to_string(),
        ),
        (
            "buy milk eggs grocery and pay utility bills".to_string(),
            "reminder".to_string(),
        ),
        (
            "quiet rainy afternoon reading biography watching sparrows".to_string(),
            "other".to_string(),
        ),
    ]
}

#[test]
fn batch_b2_queued_classical_dream_end_to_end_and_zero_llm_worker() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("batch_b2_e2e.db");
    let sandbox_root = dir.path().join("sandbox");
    let notes_dir = dir.path().join("notes");
    std::fs::create_dir_all(&notes_dir).expect("create notes dir");

    let mut store = DurableStore::open(&db_path).expect("open store");
    let base_ms = 50_000_000i64;
    let scope = "notes.local";

    // 1. Seed 12 verified labeled experience_episodes in SQLite.
    seed_verified_labeled_episodes(&mut store, scope, base_ms);

    // 2. Opt in and run `tick_scheduled_dreams_multi` so the scheduler queues a real
    //    `classical_ml_learning` job in `dream_runs`.
    store
        .set_evolution_pause(false, Some("b2_schedule_opt_in"), base_ms + 2_000)
        .expect("unpause evolution");
    let scheduled = store
        .tick_scheduled_dreams_multi(8, base_ms + 3_000)
        .expect("tick_scheduled_dreams_multi");
    let queued_job = scheduled
        .iter()
        .find(|r| r.kind == "classical_ml_learning" && r.status == "queued" && r.scope == scope)
        .expect("scheduler must queue a classical_ml_learning job");
    let queued_run_id = queued_job.run_id.clone();

    let held_out = independent_held_out_eval();

    // 3. Verify `consume_next_queued_classical_dream` returns Ok(None) while `evolution_paused = true`.
    store
        .set_evolution_pause(true, Some("b2_pause_gate"), base_ms + 4_000)
        .expect("pause evolution");
    let while_paused = store
        .consume_next_queued_classical_dream(&held_out, 0.80, base_ms + 4_100)
        .expect("consume while evolution paused");
    assert!(
        while_paused.is_none(),
        "consumer must return Ok(None) while evolution_paused = true"
    );

    // Verify the job was NOT claimed while paused.
    let still_queued = store
        .list_dream_runs(Some(scope))
        .expect("list dream runs")
        .into_iter()
        .find(|r| r.run_id == queued_run_id)
        .expect("queued dream run must still exist");
    assert_eq!(still_queued.status, "queued");

    // 4. Unpause evolution, verify global_pause also blocks claiming, then clear global_pause.
    store
        .set_evolution_pause(false, Some("b2_unpause_consumer"), base_ms + 5_000)
        .expect("unpause evolution");
    store
        .set_global_pause(true, Some("b2_global_pause_gate"), base_ms + 5_050)
        .expect("enable global pause");
    let while_global_paused = store
        .consume_next_queued_classical_dream(&held_out, 0.80, base_ms + 5_100)
        .expect("consume while global paused");
    assert!(
        while_global_paused.is_none(),
        "consumer must return Ok(None) while global_pause_active = true"
    );
    store
        .set_global_pause(false, None, base_ms + 5_150)
        .expect("clear global pause");

    // 5. Consume the queued classical_ml_learning job.
    let consumed = store
        .consume_next_queued_classical_dream(&held_out, 0.80, base_ms + 6_000)
        .expect("consume queued classical dream")
        .expect("must claim and execute queued classical_ml_learning job");

    assert_eq!(consumed.run_id, queued_run_id);
    assert_eq!(consumed.scope, scope);
    assert_eq!(consumed.dream_status, "completed");
    assert_eq!(consumed.llm_tokens_used, 0);
    assert_eq!(consumed.trained_samples, 12);
    assert_eq!(consumed.eval_samples, held_out.len());
    assert!(
        consumed.eval_accuracy >= 0.80,
        "expected eval_accuracy >= 0.80, got {}",
        consumed.eval_accuracy
    );
    assert!(consumed.error_message.is_none());

    let cand_id = consumed
        .registered_candidate_id
        .clone()
        .expect("promoted classical dream must register an evolution candidate");
    let digest = consumed
        .classifier_digest_sha256
        .clone()
        .expect("promoted classical dream must emit classifier digest");
    let clf = consumed
        .classifier
        .clone()
        .expect("promoted classical dream must return trained classifier");
    assert_eq!(digest, clf.model_digest_sha256);

    // Verify durable registration in `evolution_candidates`.
    let candidates = store
        .list_evolution_candidates(Some(scope))
        .expect("list evolution candidates");
    let registered = candidates
        .iter()
        .find(|c| c.candidate_id == cand_id)
        .expect("registered candidate must be persisted in evolution_candidates");
    assert_eq!(registered.kind, "skill");
    assert_eq!(registered.scope, scope);
    assert_eq!(registered.artifact_digest_sha256, digest);

    // Verify `dream_runs` row is durably marked `completed`.
    let completed_run = store
        .list_dream_runs(Some(scope))
        .expect("list dream runs after consume")
        .into_iter()
        .find(|r| r.run_id == queued_run_id)
        .expect("consumed dream run must exist");
    assert_eq!(completed_run.status, "completed");
    assert_eq!(completed_run.tokens_used, 0);
    assert!(
        completed_run.summary.starts_with("classical_ml_completed:"),
        "unexpected completed summary: {}",
        completed_run.summary
    );
    assert!(completed_run.summary.contains(&digest));

    // Verify second call returns Ok(None) — no duplicate claim!
    let second_consume = store
        .consume_next_queued_classical_dream(&held_out, 0.80, base_ms + 7_000)
        .expect("second consume call");
    assert!(
        second_consume.is_none(),
        "second consume call must return Ok(None) with no duplicate claim"
    );

    drop(store);

    // 6. Attach returned classifier to WorkerRuntime with NoLlmInferenceBackend (0 LLM calls)
    //    and complete a real note task!
    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox_root.clone(), false),
    )
    .expect("open controller");
    let no_llm = NoLlmInferenceBackend;
    // H-01: No-LLM worker registers before claiming.
    common::register_test_no_llm_worker(&mut ctl, "w-b2", base_ms);
    let worker = WorkerRuntime::new(WorkerConfig::new("w-b2", sandbox_root), &no_llm)
        .with_classical_classifier(Some(clf));

    let note_path = notes_dir.join("sqlite_refactor_note.txt");
    std::fs::write(
        &note_path,
        "refactor rust sqlite wal checkpoint backup verification scheduler",
    )
    .expect("write note");
    ctl.submit_note_goal("req-b2-1", "owner", scope, &note_path, base_ms + 8_000)
        .expect("submit note goal");

    let summary = worker
        .process_next_task(&mut ctl, base_ms + 8_100)
        .expect("process task")
        .expect("task should complete via dream-trained classical classifier");
    assert_eq!(summary.goal_status, "completed");
    assert_eq!(summary.category.as_deref(), Some("project"));
    assert!(
        summary
            .backend_id
            .as_deref()
            .unwrap_or("")
            .starts_with("classical_nb:"),
        "expected classical_nb backend trace, got {:?}",
        summary.backend_id
    );
}

#[test]
fn batch_b2_durable_failure_recording_on_impossible_accuracy_gate() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("batch_b2_fail.db");
    let mut store = DurableStore::open(&db_path).expect("open store");
    let base_ms = 60_000_000i64;
    let scope = "notes.fail";

    seed_verified_labeled_episodes(&mut store, scope, base_ms);

    store
        .set_evolution_pause(false, Some("b2_fail_opt_in"), base_ms + 2_000)
        .expect("unpause evolution");
    let scheduled = store
        .tick_scheduled_dreams_multi(8, base_ms + 3_000)
        .expect("tick_scheduled_dreams_multi");
    let queued_job = scheduled
        .iter()
        .find(|r| r.kind == "classical_ml_learning" && r.status == "queued" && r.scope == scope)
        .expect("scheduler must queue a classical_ml_learning job");
    let queued_run_id = queued_job.run_id.clone();

    let held_out = independent_held_out_eval();

    // Consume with an impossibly high `min_eval_accuracy = 1.01` -> must fail durably.
    let consumed = store
        .consume_next_queued_classical_dream(&held_out, 1.01, base_ms + 4_000)
        .expect("consume with impossible accuracy threshold")
        .expect("must claim and evaluate queued job");

    assert_eq!(consumed.run_id, queued_run_id);
    assert_eq!(consumed.scope, scope);
    assert_eq!(consumed.dream_status, "failed");
    assert_eq!(consumed.llm_tokens_used, 0);
    assert!(consumed.registered_candidate_id.is_none());
    assert!(consumed.classifier.is_none());
    assert_eq!(
        consumed.error_message.as_deref(),
        Some("below_accuracy_threshold")
    );

    // Verify no candidate was registered in `evolution_candidates`.
    let candidates = store
        .list_evolution_candidates(Some(scope))
        .expect("list evolution candidates");
    assert!(
        candidates.is_empty(),
        "failed classical dream must not register any candidate"
    );

    // Verify `dream_runs` row is durably marked `failed` with failure evidence.
    let failed_run = store
        .list_dream_runs(Some(scope))
        .expect("list dream runs")
        .into_iter()
        .find(|r| r.run_id == queued_run_id)
        .expect("failed dream run must exist");
    assert_eq!(failed_run.status, "failed");
    assert_eq!(failed_run.tokens_used, 0);
    assert!(
        failed_run
            .summary
            .starts_with("classical_ml_rejected:below_accuracy_threshold"),
        "unexpected failed summary: {}",
        failed_run.summary
    );

    // Second call returns Ok(None) — failed job is not re-claimed.
    let second = store
        .consume_next_queued_classical_dream(&held_out, 0.50, base_ms + 5_000)
        .expect("second consume after failure");
    assert!(second.is_none());
}

#[test]
fn queued_dream_cancellation_serializes_with_consumer() {
    use std::sync::{Arc, Barrier};

    let dir = tempdir().expect("run with TMPDIR on local ext4");
    let db = dir.path().join("dream-race.db");
    let mut store = DurableStore::open(&db).unwrap();
    let scope = "notes.local";
    let now = 50_000_000;
    seed_verified_labeled_episodes(&mut store, scope, now);
    store.set_evolution_pause(false, Some("fixture"), now + 2_000).unwrap();
    let run_id = store
        .tick_scheduled_dreams_multi(8, now + 3_000)
        .unwrap()
        .into_iter()
        .find(|run| run.kind == "classical_ml_learning" && run.status == "queued")
        .unwrap()
        .run_id;
    drop(store);

    let barrier = Arc::new(Barrier::new(2));
    let mut consumer = DurableStore::open(&db).unwrap();
    let ready = barrier.clone();
    let worker = std::thread::spawn(move || {
        ready.wait();
        consumer.consume_next_queued_classical_dream(&independent_held_out_eval(), 0.80, now + 4_000)
    });
    let mut canceller = DurableStore::open(&db).unwrap();
    barrier.wait();
    let cancel = canceller.cancel_dream_run(&run_id, now + 4_001);
    let consumed = worker.join().unwrap().unwrap();
    drop(canceller);

    let mut reopened = DurableStore::open(&db).unwrap();
    let run = reopened.list_dream_runs(Some(scope)).unwrap().into_iter()
        .find(|run| run.run_id == run_id).unwrap();
    let candidates = reopened.list_evolution_candidates(Some(scope)).unwrap();
    match consumed {
        Some(result) => {
            assert!(matches!(cancel, Err(cognitive_contracts::ContractError::InvalidState(_))));
            assert_eq!(result.run_id, run_id);
            assert_eq!(run.status, "completed");
            assert_eq!(run.updated_at_ms, now + 4_000);
            assert_eq!(candidates.len(), 1);
        }
        None => {
            assert_eq!(cancel.unwrap(), run);
            assert_eq!(run.status, "cancelled");
            assert_eq!(run.summary, "cancelled_by_owner_before_claim");
            assert_eq!(reopened.cancel_dream_run(&run_id, now + 5_000).unwrap(), run);
            assert!(candidates.is_empty());
        }
    }
    assert!(reopened.list_learning_proposals(Some(scope)).unwrap().iter()
        .all(|proposal| proposal.dream_run_id != run_id));
    assert!(reopened.consume_next_queued_classical_dream(&independent_held_out_eval(), 0.80, now + 6_000)
        .unwrap().is_none());

    // Force the cancellation-first order too, regardless of the race winner.
    let next_hour = now + 3_600_000;
    let next = reopened.tick_scheduled_dreams_multi(8, next_hour).unwrap()
        .into_iter().find(|run| run.kind == "classical_ml_learning" && run.status == "queued")
        .unwrap();
    let cancelled = reopened.cancel_dream_run(&next.run_id, next_hour + 1).unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(cancelled.summary, "cancelled_by_owner_before_claim");
    drop(reopened);
    let mut reopened = DurableStore::open(&db).unwrap();
    assert_eq!(reopened.cancel_dream_run(&next.run_id, next_hour + 2).unwrap(), cancelled);
    assert!(reopened.consume_next_queued_classical_dream(&independent_held_out_eval(), 0.80, next_hour + 3)
        .unwrap().is_none());
    assert_eq!(reopened.list_evolution_candidates(Some(scope)).unwrap().len(), candidates.len());
}
