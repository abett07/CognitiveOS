//! [Fixture: Synthetic] Durable scheduling through the existing note worker and verifier.
use cognitive_cognition::{StandingSchedule, UtcQuietHours};
use cognitive_contracts::{sha256_hex, SubmitGoalRequest, TaskStatus};
use cognitive_memory::DurableStore;
use cognitive_os::cli::{execute_operator_command, CliCommand};

#[test]
fn standing_note_waits_for_quiet_hours_and_pause_then_recovers_without_duplicates() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = temp.path().join("standing.db");
    let artifacts = temp.path().join("artifacts");
    drop(DurableStore::open_up_to_version(&path, 2).unwrap());
    let mut store = DurableStore::open(&path).unwrap();
    assert!(store.current_schema_version().unwrap() >= 3);

    let note = include_bytes!("../fixtures/project-note.txt");
    let schedule = StandingSchedule {
        first_due_ms: 60_000,
        interval_minutes: 1,
        expires_ms: 900_000,
        max_runs: 2,
        quiet_utc: Some(UtcQuietHours { start_minute: 1439, end_minute: 4 }),
    };
    let id = store.register_standing_note(&schedule, note).unwrap().id;
    assert_eq!(store.register_standing_note(&schedule, note).unwrap().id, id);
    assert!(store.tick_standing_notes(59_999).unwrap().is_empty());
    assert!(store.tick_standing_notes(180_000).unwrap().is_empty());
    store.set_global_pause(true, Some("test"), 181_000).unwrap();
    assert!(store.tick_standing_notes(240_000).unwrap().is_empty());
    assert_eq!(store.standing_note_status(&id).unwrap().runs, 0);
    store.set_global_pause(false, None, 241_000).unwrap();
    let queued = store.tick_standing_notes(241_000).unwrap();
    assert_eq!(queued.len(), 1);
    let summary = store.get_goal_summary(&queued[0]).unwrap();
    assert_eq!(summary.task_status, TaskStatus::Queued);
    assert_eq!(summary.input_sha256, sha256_hex(note));
    assert_eq!(store.standing_note_status(&id).unwrap().last_due_ms, Some(240_000));
    // A caller cannot pre-empt the scheduler by submitting a reserved request ID.
    assert!(store.submit_goal(&SubmitGoalRequest {
        request_id: format!("standing-note:{id}:480000"),
        owner: "owner".into(),
        scope: "notes.local".into(),
        goal_kind: "classify_note".into(),
        input_ref: "untrusted".into(),
        input_bytes: b"wrong".to_vec(),
        priority: 50,
    }, 242_000).is_err());
    drop(store);

    let mut store = DurableStore::open(&path).unwrap();
    assert!(store.tick_standing_notes(245_000).unwrap().is_empty());
    assert!(store.tick_standing_notes(420_000).unwrap().is_empty());
    let run_worker = |time| execute_operator_command(
        &path, &artifacts, true,
        CliCommand::RunWorkerOnce {
            worker_id: "standing-test".into(),
            use_labeled_test_fake: true,
            inference_endpoint: "http://127.0.0.1:8081/v1/chat/completions".into(),
            model_id: "test".into(),
        }, time,
    ).unwrap().unwrap();
    let completed = run_worker(421_000);
    assert_eq!(completed.goal_id, queued[0]);
    assert_eq!(completed.task_status, TaskStatus::Completed);
    assert_eq!(completed.category.as_deref(), Some("project"));
    assert!(completed.result_digest_sha256.is_some());

    let next = store.tick_standing_notes(480_001).unwrap();
    assert_eq!(next.len(), 1);
    assert_ne!(next, queued);
    let status = store.standing_note_status(&id).unwrap();
    assert_eq!(status.runs, 2);
    assert_eq!(status.last_due_ms, Some(480_000));
    assert_eq!(run_worker(480_002).goal_id, next[0]);
    assert!(store.tick_standing_notes(600_000).unwrap().is_empty());
}

#[test]
fn stopped_and_expired_schedules_remain_inactive() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&temp.path().join("standing.db")).unwrap();
    let schedule = StandingSchedule {
        first_due_ms: 0, interval_minutes: 1, expires_ms: 60_000, max_runs: 1, quiet_utc: None,
    };
    let stopped = store.register_standing_note(&schedule, b"Project plan").unwrap();
    store.stop_standing_note(&stopped.id).unwrap();
    assert!(store.register_standing_note(&schedule, b"Project plan").unwrap().stopped);
    assert!(store.tick_standing_notes(1).unwrap().is_empty());

    let expired = store.register_standing_note(&schedule, b"Project report").unwrap();
    assert!(store.tick_standing_notes(60_000).unwrap().is_empty());
    assert_eq!(store.standing_note_status(&expired.id).unwrap().runs, 0);

    let invalid = StandingSchedule { interval_minutes: 0, ..schedule };
    assert!(store.register_standing_note(&invalid, b"Project report").is_err());
}

#[test]
fn owner_review_events_coalesce_survive_restart_and_respect_dispatch_limits() {
    use cognitive_cognition::StandingNoteEvent;
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let path = temp.path().join("events.db");
    let schedule = StandingSchedule {
        first_due_ms: 0, interval_minutes: 1, expires_ms: 200_000, max_runs: 2, quiet_utc: None,
    };
    let mut store = DurableStore::open(&path).unwrap();
    let note = include_bytes!("../fixtures/project-note.txt");
    let id = store.register_note_trigger(&schedule, note, true).unwrap().id;
    assert!(store.tick_standing_notes(1).unwrap().is_empty());
    let event = |key: usize, observed_ms| StandingNoteEvent::ReviewRequested {
        standing_id: id.clone(), correlation_id: "batch".into(),
        event_id: format!("e-{key}"), observed_ms,
    };
    assert!(store.observe_standing_note(&event(0, 1), 1).unwrap());
    drop(store);
    let mut store = DurableStore::open(&path).unwrap();
    assert!(!store.observe_standing_note(&event(0, 1), 10).unwrap());
    assert!(store.observe_standing_note(&event(0, 2), 10).is_err());
    for n in 1..=7 {
        let time = n as i64 * 4000;
        assert!(store.observe_standing_note(&event(n, time), time).unwrap());
        assert!(store.tick_standing_notes(time).unwrap().is_empty());
    }
    store.set_global_pause(true, Some("fixture"), 29_000).unwrap();
    assert!(store.observe_standing_note(&event(8, 29_001), 29_001).is_err());
    assert!(store.tick_standing_notes(30_001).unwrap().is_empty());
    store.set_global_pause(false, None, 30_002).unwrap();
    let goals = store.tick_standing_notes(30_002).unwrap();
    assert_eq!(goals.len(), 1);
    assert!(!store.standing_note_status(&id).unwrap().review_pending);
    assert!(store.observe_standing_note(&event(8, 29_001), 31_000).unwrap());
    let result = execute_operator_command(&path, &temp.path().join("artifacts"), true,
        CliCommand::RunWorkerOnce {
            worker_id: "event-test".into(), use_labeled_test_fake: true,
            inference_endpoint: "http://127.0.0.1:8081/v1/chat/completions".into(),
            model_id: "test".into(),
        }, 32_000).unwrap().unwrap();
    assert_eq!(result.goal_id, goals[0]);
    assert_eq!(result.category.as_deref(), Some("project"));
    assert!(store.tick_standing_notes(90_001).unwrap().is_empty());
    assert_eq!(store.tick_standing_notes(90_002).unwrap().len(), 1);
    assert!(store.observe_standing_note(&event(9, 91_000), 91_000).is_err());
    assert!(!store.observe_standing_note(&event(8, 29_001), 100_000).unwrap());
}
