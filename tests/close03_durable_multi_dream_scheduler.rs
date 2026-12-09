//! CLOSE-03 Acceptance Suite: Durable Multi-Dream Fair Scheduler & Explicit Error Recording.
//!
//! Covers:
//! 1. Fairness beyond 8 scopes: 10 distinct scopes (`scope-01`..`scope-10`) are all fairly
//!    scheduled in least-recently-dreamed order without starving `scope-09` or `scope-10`.
//! 2. Multi-cycle dispatch: `tick_scheduled_dreams_multi` dispatches distinct System 0 dream
//!    cycles (`consolidation`, `light`, `forgetting_compaction`) and queues eligible `deep` /
//!    `classical_ml_learning` jobs with 0 LLM calls, while strictly respecting `evolution_paused`
//!    and `global_pause`.
//! 3. Durable error recording: `record_scheduled_dream_failure` and the live scheduler error
//!    path persist durable `status = 'failed'` rows in `dream_runs` with non-empty failure
//!    reasons and continue fairly to the next scope instead of silently breaking.

use std::collections::BTreeSet;

use cognitive_os::memory::evolution::{ExperienceEpisodeInput, MicroDreamRequest};
use cognitive_os::memory::DurableStore;
use tempfile::TempDir;

fn open_test_store() -> (TempDir, DurableStore) {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("close03_scheduler.db");
    let store = DurableStore::open(&db_path).expect("open durable store");
    (dir, store)
}

fn seed_episode(
    store: &mut DurableStore,
    key: &str,
    scope: &str,
    outcome_class: &str,
    summary: &str,
    now_ms: i64,
) -> String {
    let (ep, created) = store
        .record_experience_episode(
            &ExperienceEpisodeInput {
                source_event_key: key.to_string(),
                goal_id: None,
                task_id: None,
                scope: scope.to_string(),
                outcome_class: outcome_class.to_string(),
                evidence_sha256: "a".repeat(64),
                summary: summary.to_string(),
            },
            now_ms,
        )
        .expect("record episode");
    assert!(created);
    ep.episode_id
}

#[test]
fn close03_fair_scheduling_beyond_eight_scopes() {
    let (_dir, mut store) = open_test_store();
    let base_ms = 10_000_000i64;

    // Seed 10 distinct scopes (`scope-01`..`scope-10`)
    for idx in 1..=10 {
        let scope = format!("scope-{idx:02}");
        seed_episode(
            &mut store,
            &format!("ep-{scope}-1"),
            &scope,
            "verified_success",
            &format!("Verified episode for {scope}"),
            base_ms,
        );
    }

    // Opt in so scheduled dreams may run
    store
        .set_evolution_pause(false, Some("close03_fairness_opt_in"), base_ms)
        .expect("unpause evolution");

    // Run 10 bounded ticks via backwards-compatible `tick_scheduled_dreams`
    let mut created_ids = Vec::new();
    for tick in 0..10 {
        let ids = store
            .tick_scheduled_dreams(base_ms + (tick + 1) * 1_000)
            .expect("tick_scheduled_dreams");
        assert_eq!(ids.len(), 1, "each tick should schedule 1 fair scope");
        created_ids.extend(ids);
    }

    let scheduled_scopes: BTreeSet<String> = store
        .list_dream_runs(None)
        .expect("list dream runs")
        .into_iter()
        .filter(|r| created_ids.contains(&r.run_id))
        .map(|r| r.scope)
        .collect();

    assert_eq!(
        scheduled_scopes.len(),
        10,
        "all 10 scopes must be scheduled without LIMIT 8 starvation"
    );
    assert!(
        scheduled_scopes.contains("scope-09"),
        "scope-09 must not be starved"
    );
    assert!(
        scheduled_scopes.contains("scope-10"),
        "scope-10 must not be starved"
    );

    // Next hour bucket: `tick_scheduled_dreams_multi` with cap 10 also serves all 10 scopes fairly
    let next_hour_ms = base_ms + 3_600_000;
    let multi = store
        .tick_scheduled_dreams_multi(10, next_hour_ms)
        .expect("multi tick next hour");
    let multi_scopes: BTreeSet<String> = multi.iter().map(|r| r.scope.clone()).collect();
    assert_eq!(multi_scopes.len(), 10);
    assert!(multi_scopes.contains("scope-09"));
    assert!(multi_scopes.contains("scope-10"));
}

#[test]
fn close03_multi_cycle_dispatch_zero_llm_and_pause_gates() {
    let (_dir, mut store) = open_test_store();
    let now_ms = 20_000_000i64;

    // Seed 6 verified episodes in `ml-scope` (meets classical_ml_learning >= 6 threshold)
    // and 2 verified episodes in `deep-scope` (meets deep >= 2 threshold).
    for i in 1..=6 {
        seed_episode(
            &mut store,
            &format!("ml-ep-{i}"),
            "ml-scope",
            "verified_success",
            &format!("project: deterministic task summary {i}"),
            now_ms - 10_000 + (i as i64 * 100),
        );
    }
    for i in 1..=2 {
        seed_episode(
            &mut store,
            &format!("deep-ep-{i}"),
            "deep-scope",
            "verified_success",
            &format!("deep scope verified pattern {i}"),
            now_ms - 5_000 + (i as i64 * 100),
        );
    }

    // 1. Default `evolution_paused = true` MUST run 0 jobs
    let paused_records = store
        .tick_scheduled_dreams_multi(8, now_ms)
        .expect("paused multi tick");
    assert!(
        paused_records.is_empty(),
        "evolution_paused = true must dispatch 0 jobs"
    );

    // 2. Unpause evolution, but activate `global_pause` -> MUST still run 0 jobs
    store
        .set_evolution_pause(false, Some("opt_in"), now_ms)
        .expect("unpause evolution");
    store
        .set_global_pause(true, Some("owner_global_stop"), now_ms)
        .expect("enable global pause");
    let global_paused_records = store
        .tick_scheduled_dreams_multi(8, now_ms)
        .expect("global paused multi tick");
    assert!(
        global_paused_records.is_empty(),
        "global_pause = true must override evolution opt-in and dispatch 0 jobs"
    );

    // 3. Clear global pause -> multi-cycle dispatch runs distinct deterministic dream types
    //    across both scopes with 0 LLM calls.
    store
        .set_global_pause(false, None, now_ms)
        .expect("disable global pause");
    let dispatched = store
        .tick_scheduled_dreams_multi(8, now_ms)
        .expect("multi cycle dispatch");
    assert_eq!(dispatched.len(), 8);

    let kinds: BTreeSet<String> = dispatched.iter().map(|r| r.kind.clone()).collect();
    assert!(
        kinds.contains("consolidation"),
        "expected consolidation cycle in {kinds:?}"
    );
    assert!(
        kinds.contains("light"),
        "expected light housekeeping cycle in {kinds:?}"
    );
    assert!(
        kinds.contains("forgetting_compaction"),
        "expected forgetting_compaction cycle in {kinds:?}"
    );
    assert!(
        kinds.contains("classical_ml_learning"),
        "expected queued classical_ml_learning job for ml-scope in {kinds:?}"
    );
    assert!(
        kinds.contains("deep"),
        "expected queued deep job for deep-scope in {kinds:?}"
    );

    // Deterministic housekeeping / compaction / queued cycles consume 0 tokens
    for rec in &dispatched {
        if matches!(
            rec.kind.as_str(),
            "light" | "forgetting_compaction" | "classical_ml_learning" | "deep"
        ) {
            assert_eq!(
                rec.tokens_used, 0,
                "deterministic/queued cycle '{}' must consume 0 tokens",
                rec.kind
            );
        }
    }

    // Re-pausing evolution immediately returns to 0 jobs in a fresh hour bucket
    store
        .set_evolution_pause(true, Some("owner_paused_again"), now_ms + 3_600_000)
        .expect("re-pause evolution");
    let after_repause = store
        .tick_scheduled_dreams_multi(8, now_ms + 3_600_000)
        .expect("repaused tick");
    assert!(after_repause.is_empty());
}

#[test]
fn close03_durable_error_recording_and_fair_continuation() {
    let (_dir, mut store) = open_test_store();
    let now_ms = 30_000_000i64;

    // 1. Direct `record_scheduled_dream_failure` persists a durable `failed` row in `dream_runs`
    let direct_fail = store
        .record_scheduled_dream_failure(
            "scope-direct",
            "consolidation",
            "sched-consolidation:scope-direct:h8",
            "simulated_storage_timeout",
            now_ms,
        )
        .expect("record direct scheduled dream failure");
    assert_eq!(direct_fail.status, "failed");
    assert_eq!(
        direct_fail.error_message.as_deref(),
        Some("simulated_storage_timeout")
    );
    assert!(direct_fail.summary.contains("simulated_storage_timeout"));

    let persisted_direct = store
        .list_dream_runs(Some("scope-direct"))
        .expect("list scope-direct runs");
    assert_eq!(persisted_direct.len(), 1);
    assert_eq!(persisted_direct[0].status, "failed");
    assert!(
        !persisted_direct[0].summary.trim().is_empty()
            && persisted_direct[0]
                .summary
                .contains("simulated_storage_timeout")
    );

    // 2. Live scheduler error path:
    //    Consume 4070 / 4096 daily tokens via a micro dream in `scope-budget-setup`, leaving 26 tokens.
    //    Seed `scope-a` with 5 episodes (needs 5 * 12 = 60 tokens -> fails with budget exceeded)
    //    and `scope-b` with 1 episode (needs 16 tokens -> succeeds!).
    store
        .set_evolution_pause(false, Some("opt_in_error_test"), now_ms)
        .expect("unpause evolution");

    let setup_ep = seed_episode(
        &mut store,
        "budget-setup-ep",
        "scope-budget-setup",
        "verified_success",
        "Budget setup episode",
        now_ms,
    );
    store
        .run_micro_dream(
            &MicroDreamRequest {
                idempotency_key: "setup-burn-budget".into(),
                scope: "scope-budget-setup".into(),
                budget_tokens: 4096,
                tokens_consumed: 4070,
                target_record_id: Some("scope:scope-budget-setup".into()),
                proposed_claim: "Consume most of daily budget for test".into(),
                requested_source_refs: vec![setup_ep],
            },
            now_ms,
        )
        .expect("burn budget");

    for i in 1..=5 {
        seed_episode(
            &mut store,
            &format!("scope-a-ep-{i}"),
            "scope-a",
            "verified_success",
            &format!("scope-a episode {i}"),
            now_ms,
        );
    }
    seed_episode(
        &mut store,
        "scope-b-ep-1",
        "scope-b",
        "verified_success",
        "scope-b episode 1",
        now_ms,
    );

    // `scope-a` and `scope-b` have never dreamed (`MAX = 0`), while `scope-budget-setup` dreamed at `now_ms`.
    // So `scope-a` runs first, fails with `daily_evolution_token_budget_exceeded`, persists a durable
    // `status = 'failed'` row, and the scheduler continues fairly to `scope-b` which succeeds!
    let tick_records = store
        .tick_scheduled_dreams_multi(1, now_ms)
        .expect("tick with partial failure");

    let failed_a = tick_records
        .iter()
        .find(|r| r.scope == "scope-a" && r.status == "failed")
        .expect("scope-a failure must be recorded instead of silently dropped");
    assert!(
        failed_a
            .error_message
            .as_deref()
            .unwrap_or("")
            .contains("daily_evolution_token_budget_exceeded"),
        "expected budget error reason, got: {:?}",
        failed_a.error_message
    );

    let completed_b = tick_records
        .iter()
        .find(|r| r.scope == "scope-b" && r.status == "completed")
        .expect("scheduler must continue fairly to scope-b after scope-a fails");
    assert_eq!(completed_b.kind, "consolidation");

    // Verify durable persistence in SQLite `dream_runs`
    let scope_a_runs = store
        .list_dream_runs(Some("scope-a"))
        .expect("list scope-a runs");
    assert!(
        scope_a_runs.iter().any(|r| {
            r.status == "failed"
                && !r.summary.trim().is_empty()
                && r.summary.contains("daily_evolution_token_budget_exceeded")
        }),
        "durable failed row missing from dream_runs for scope-a: {scope_a_runs:?}"
    );
}
