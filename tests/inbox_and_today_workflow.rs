//! §16.1 Offline Inbox & Commitment Capture and §16.2 Today View, DST Skipped/Repeated Local Hours,
//! Quiet Hours, Snoozing, and Two-Day Outage Catch-up Digest acceptance tests.

use cognitive_os::contracts::ops::{
    CaptureInboxRequest, ConfirmCommitmentRequest, RecurringReminderSpec,
};
use cognitive_os::memory::inbox_today::local_wall_to_utc_ms;
use cognitive_os::memory::DurableStore;
use tempfile::TempDir;

/// §16.1 Acceptance Case:
/// With the workstation offline and inference disabled, capture
/// "Follow up about the interview next Friday." Resolve the date in the owner's timezone,
/// confirm it, repeat the confirmation, and restart the controller.
/// Verify one linked commitment with the confirmed date, verify editing preserves the original
/// capture text, and verify completing it removes it from upcoming work while keeping an
/// inspectable outcome.
#[test]
fn offline_inbox_capture_next_friday_idempotent_confirm_restart_and_complete() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("pi-controller.db");

    // Capture on Tuesday 2026-12-08 19:30 America/Chicago (2026-12-09T01:30:00Z)
    let capture_ms = local_wall_to_utc_ms(
        2026,
        12,
        8,
        19,
        30,
        "America/Chicago",
        "shift_forward",
        "first_occurrence",
    )
    .unwrap();

    let commitment_id = {
        let mut store = DurableStore::open(&db_path).unwrap();

        // Also verify URL capture stores only an inert reference without network fetch
        let url_capture = store
            .capture_inbox_item(
                &CaptureInboxRequest {
                    request_id: "inb-url-ref-1".into(),
                    raw_text: "Interesting systems role".into(),
                    source: "career_extension".into(),
                    scope: "career.inbox".into(),
                    url_ref: Some("https://example.invalid/jobs/rust-systems".into()),
                    owner_timezone: "America/Chicago".into(),
                },
                capture_ms,
            )
            .unwrap();
        assert_eq!(
            url_capture.url_ref.as_deref(),
            Some("https://example.invalid/jobs/rust-systems")
        );

        let captured = store
            .capture_inbox_item(
                &CaptureInboxRequest {
                    request_id: "inb-interview-followup-1".into(),
                    raw_text: "Follow up about the interview next Friday.".into(),
                    source: "cli".into(),
                    scope: "career.inbox".into(),
                    url_ref: None,
                    owner_timezone: "America/Chicago".into(),
                },
                capture_ms,
            )
            .unwrap();

        // Tuesday 2026-12-08 -> upcoming Friday is 2026-12-11, flagged ambiguous for confirmation
        assert_eq!(captured.proposed_local_date.as_deref(), Some("2026-12-11"));
        assert!(captured.date_ambiguous);

        let confirm_req = ConfirmCommitmentRequest {
            confirm_request_id: "confirm-interview-1".into(),
            inbox_id: captured.inbox_id.clone(),
            title: "Follow up about the interview".into(),
            due_local_date: Some("2026-12-18".into()),
            due_at_ms: None,
            is_all_day: true,
            timezone: "America/Chicago".into(),
        };

        let first = store
            .confirm_inbox_commitment(&confirm_req, capture_ms + 1_000)
            .unwrap();
        // Repeated confirmation click (both same request_id and different request_id on same inbox)
        let second = store
            .confirm_inbox_commitment(&confirm_req, capture_ms + 1_500)
            .unwrap();
        let mut third_req = confirm_req.clone();
        third_req.confirm_request_id = "confirm-interview-duplicate-click".into();
        let third = store
            .confirm_inbox_commitment(&third_req, capture_ms + 2_000)
            .unwrap();

        assert_eq!(first.commitment_id, second.commitment_id);
        assert_eq!(first.commitment_id, third.commitment_id);
        first.commitment_id
    };

    // Restart controller on the same SQLite database
    let mut restarted = DurableStore::open(&db_path).unwrap();
    let persisted = restarted.get_commitment(&commitment_id).unwrap();
    assert_eq!(persisted.due_local_date.as_deref(), Some("2026-12-18"));
    assert_eq!(
        persisted.origin_raw_text,
        "Follow up about the interview next Friday."
    );

    // Edit title -> preserves original Inbox capture text & provenance
    let edited = restarted
        .edit_commitment(
            &commitment_id,
            "Follow up with hiring manager about systems interview",
            Some("2026-12-18"),
            capture_ms + 5_000,
        )
        .unwrap();
    assert_eq!(
        edited.origin_raw_text,
        "Follow up about the interview next Friday."
    );

    // Visible in upcoming Today view before completion
    let today_before = restarted
        .build_today_view("America/Chicago", capture_ms + 6_000)
        .unwrap();
    assert_eq!(today_before.scheduled_items.len(), 1);

    // Complete commitment -> removed from upcoming Today items, outcome remains inspectable
    let done = restarted
        .complete_commitment(
            &commitment_id,
            "Sent thank-you and architecture follow-up note",
            capture_ms + 10_000,
        )
        .unwrap();
    assert_eq!(done.status, "completed");
    assert_eq!(
        done.outcome_note.as_deref(),
        Some("Sent thank-you and architecture follow-up note")
    );

    let today_after = restarted
        .build_today_view("America/Chicago", capture_ms + 11_000)
        .unwrap();
    assert!(today_after.scheduled_items.is_empty());
}

/// §16.2 Acceptance Case:
/// Advance a controlled clock through:
/// 1. A skipped local hour (US spring-forward Sunday 2026-03-08 02:30 America/Chicago),
/// 2. A repeated local hour (US fall-back Sunday 2026-11-01 01:30 America/Chicago),
/// 3. Quiet hours deferral (work stays visible on Today view while notification defers),
/// 4. Snoozing one occurrence (leaves original scheduled due date and next recurrence intact),
/// 5. A two-day controller outage -> single catch-up digest on reconnect and zero duplicates after restart.
#[test]
fn recurring_reminders_dst_transitions_snooze_quiet_hours_and_outage_digest() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("reminders.db");
    let mut store = DurableStore::open(&db_path).unwrap();

    // 1. Skipped spring-forward hour: 2026-03-08 02:30 America/Chicago
    store
        .create_recurring_reminder(
            &RecurringReminderSpec {
                reminder_id: "rem-spring".into(),
                title: "Spring DST check".into(),
                scope: "reminders.personal".into(),
                timezone: "America/Chicago".into(),
                local_hour: 2,
                local_minute: 30,
                skipped_hour_policy: "shift_forward".into(),
                repeated_hour_policy: "first_occurrence".into(),
                catchup_policy: "single_digest".into(),
                quiet_start_hour: None,
                quiet_end_hour: None,
            },
            1_000,
        )
        .unwrap();

    let spring_start = local_wall_to_utc_ms(
        2026,
        3,
        8,
        1,
        0,
        "America/Chicago",
        "shift_forward",
        "first_occurrence",
    )
    .unwrap();
    let spring_after = local_wall_to_utc_ms(
        2026,
        3,
        8,
        3,
        15,
        "America/Chicago",
        "shift_forward",
        "first_occurrence",
    )
    .unwrap();

    let spring_tick = store.evaluate_reminders(spring_start, spring_after).unwrap();
    assert_eq!(
        spring_tick.delivered_occurrences,
        vec!["rem-spring:2026-03-08"]
    );
    // Re-evaluating across the same window produces zero duplicates
    let spring_replay = store.evaluate_reminders(spring_start, spring_after).unwrap();
    assert!(spring_replay.delivered_occurrences.is_empty());

    // 2. Repeated fall-back hour: 2026-11-01 01:30 America/Chicago (occurs at 06:30Z CDT and 07:30Z CST)
    store
        .create_recurring_reminder(
            &RecurringReminderSpec {
                reminder_id: "rem-fall".into(),
                title: "Fall DST check".into(),
                scope: "reminders.personal".into(),
                timezone: "America/Chicago".into(),
                local_hour: 1,
                local_minute: 30,
                skipped_hour_policy: "shift_forward".into(),
                repeated_hour_policy: "first_occurrence".into(),
                catchup_policy: "single_digest".into(),
                quiet_start_hour: None,
                quiet_end_hour: None,
            },
            1_000,
        )
        .unwrap();

    let fall_window_start =
        local_wall_to_utc_ms(2026, 11, 1, 0, 30, "America/Chicago", "shift_forward", "first_occurrence")
            .unwrap();
    let after_first_0130 = fall_window_start + 75 * 60_000; // 01:45 CDT (first pass)
    let after_second_0130 = fall_window_start + 135 * 60_000; // 01:45 CST (second pass)

    let fall_pass_1 = store
        .evaluate_reminders(fall_window_start, after_first_0130)
        .unwrap();
    assert_eq!(
        fall_pass_1.delivered_occurrences,
        vec!["rem-fall:2026-11-01"]
    );
    let fall_pass_2 = store
        .evaluate_reminders(fall_window_start, after_second_0130)
        .unwrap();
    assert!(
        fall_pass_2.delivered_occurrences.is_empty(),
        "second pass through repeated 01:30 hour must not re-fire"
    );

    // 3. Isolated DB for Snooze + Quiet-Hours Deferral + Two-Day Outage Catch-up Digest + Restart
    let outage_db = tmp.path().join("outage-reminders.db");
    let mut ostore = DurableStore::open(&outage_db).unwrap();
    ostore
        .create_recurring_reminder(
            &RecurringReminderSpec {
                reminder_id: "rem-daily-brief".into(),
                title: "Morning review".into(),
                scope: "reminders.personal".into(),
                timezone: "America/Chicago".into(),
                local_hour: 9,
                local_minute: 0,
                skipped_hour_policy: "shift_forward".into(),
                repeated_hour_policy: "first_occurrence".into(),
                catchup_policy: "single_digest".into(),
                quiet_start_hour: Some(22),
                quiet_end_hour: Some(7),
            },
            1_000,
        )
        .unwrap();

    // Deliver Dec 10 09:00, then snooze it into quiet hours (23:00) to verify quiet-hours deferral
    // while keeping due work visible on Today view, then fire after quiet hours!
    let dec10_0800 = local_wall_to_utc_ms(
        2026,
        12,
        10,
        8,
        0,
        "America/Chicago",
        "shift_forward",
        "first_occurrence",
    )
    .unwrap();
    let dec10_0905 = local_wall_to_utc_ms(
        2026,
        12,
        10,
        9,
        5,
        "America/Chicago",
        "shift_forward",
        "first_occurrence",
    )
    .unwrap();
    let tick_dec10 = ostore.evaluate_reminders(dec10_0800, dec10_0905).unwrap();
    assert_eq!(
        tick_dec10.delivered_occurrences,
        vec!["rem-daily-brief:2026-12-10"]
    );

    let before_snooze = ostore
        .get_reminder_occurrence("rem-daily-brief:2026-12-10")
        .unwrap();
    let dec10_2300_quiet = local_wall_to_utc_ms(
        2026,
        12,
        10,
        23,
        0,
        "America/Chicago",
        "shift_forward",
        "first_occurrence",
    )
    .unwrap();
    let snoozed = ostore
        .snooze_reminder_occurrence("rem-daily-brief:2026-12-10", dec10_2300_quiet)
        .unwrap();
    assert_eq!(snoozed.scheduled_due_ms, before_snooze.scheduled_due_ms);

    // At 23:10 (inside 22:00..07:00 quiet hours): notification defers, Today view still shows item!
    let quiet_tick = ostore
        .evaluate_reminders(dec10_0905, dec10_2300_quiet + 10 * 60_000)
        .unwrap();
    assert!(quiet_tick.delivered_occurrences.is_empty());
    assert_eq!(
        quiet_tick.quiet_deferred_occurrences,
        vec!["rem-daily-brief:2026-12-10"]
    );
    let today_during_quiet = ostore
        .build_today_view("America/Chicago", dec10_2300_quiet + 10 * 60_000)
        .unwrap();
    assert!(today_during_quiet
        .scheduled_items
        .iter()
        .any(|i| i.item_id == "rem-daily-brief:2026-12-10"));

    // Simulate 2-day controller outage across Dec 11 and Dec 12, reconnecting Dec 13 10:00
    let dec11_0000 = local_wall_to_utc_ms(
        2026,
        12,
        11,
        0,
        0,
        "America/Chicago",
        "shift_forward",
        "first_occurrence",
    )
    .unwrap();
    let dec13_1000 = local_wall_to_utc_ms(
        2026,
        12,
        13,
        10,
        0,
        "America/Chicago",
        "shift_forward",
        "first_occurrence",
    )
    .unwrap();
    let outage_tick = ostore.evaluate_reminders(dec11_0000, dec13_1000).unwrap();

    // Deferred Dec 10 + missed Dec 11 & Dec 12 (>12h overdue) rolled into 1 single catch-up digest;
    // Dec 13 09:00 (1h ago) delivered normally!
    let digest = outage_tick.catchup_digest.expect("single catch-up digest");
    assert_eq!(
        digest.occurrence_keys,
        vec![
            "rem-daily-brief:2026-12-10",
            "rem-daily-brief:2026-12-11",
            "rem-daily-brief:2026-12-12"
        ]
    );
    assert_eq!(
        outage_tick.delivered_occurrences,
        vec!["rem-daily-brief:2026-12-13"]
    );

    // Restart controller and re-run tick -> zero duplicate deliveries or digests
    drop(ostore);
    let mut restarted = DurableStore::open(&outage_db).unwrap();
    let post_restart_tick = restarted
        .evaluate_reminders(dec11_0000, dec13_1000 + 60_000)
        .unwrap();
    assert!(post_restart_tick.delivered_occurrences.is_empty());
    assert!(post_restart_tick.catchup_digest.is_none());
}

#[test]
fn international_due_dates_match_independent_zoneinfo_oracle_after_restart() {
    let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db = root.path().join("international.db");
    let now = 1_797_000_000_000;
    let fixtures = [
        ("Pacific/Auckland", 1_835_380_800_000, 1_846_011_600_000),
        ("Pacific/Kiritimati", 1_835_377_200_000, 1_846_004_400_000),
        ("Europe/Berlin", 1_835_424_000_000, 1_846_047_600_000),
        ("Asia/Kolkata", 1_835_407_800_000, 1_846_035_000_000),
        ("Australia/Lord_Howe", 1_835_388_000_000, 1_846_017_000_000),
    ];
    let mut ids = Vec::new();
    {
        let mut store = DurableStore::open(&db).unwrap();
        for (i, (tz, feb, jul)) in fixtures.iter().enumerate() {
            let inbox = store.capture_inbox_item(&CaptureInboxRequest {
                request_id: format!("tz-inbox-{i}"), raw_text: "Synthetic follow-up".into(),
                source: "synthetic".into(), scope: "career.inbox".into(), url_ref: None,
                owner_timezone: (*tz).into(),
            }, now).unwrap();
            let req = ConfirmCommitmentRequest {
                confirm_request_id: format!("tz-confirm-{i}"), inbox_id: inbox.inbox_id,
                title: "Synthetic follow-up".into(), due_local_date: Some("2028-02-29".into()),
                due_at_ms: None, is_all_day: true, timezone: (*tz).into(),
            };
            let record = store.confirm_inbox_commitment(&req, now).unwrap();
            assert_eq!(record.due_at_ms, Some(*feb), "{tz}");
            assert_eq!(store.confirm_inbox_commitment(&req, now).unwrap().commitment_id, record.commitment_id);
            let updated = store.reschedule_commitment(&record.commitment_id, Some("2028-07-01"), None, now).unwrap();
            assert_eq!(updated.due_at_ms, Some(*jul), "{tz}");
            ids.push((record.commitment_id, *jul));
        }
        let bad = store.capture_inbox_item(&CaptureInboxRequest {
            request_id: "bad-tz".into(), raw_text: "Synthetic invalid timezone".into(),
            source: "synthetic".into(), scope: "career.inbox".into(), url_ref: None,
            owner_timezone: "Invalid/Zone".into(),
        }, now);
        assert!(bad.is_err());
    }
    let store = DurableStore::open(&db).unwrap();
    for (id, instant) in ids {
        let record = store.get_commitment(&id).unwrap();
        assert_eq!(record.due_at_ms, Some(instant));
        assert_eq!(record.due_local_date.as_deref(), Some("2028-07-01"));
    }
}

#[test]
fn international_wall_clock_gap_fold_and_invalid_zone() {
    let resolve = |y,m,d,h,min,tz,skip,fold| local_wall_to_utc_ms(y,m,d,h,min,tz,skip,fold);
    assert_eq!(resolve(2026,3,29,2,30,"Europe/Berlin","skip","first_occurrence"), None);
    let shifted = resolve(2026,3,29,2,30,"Europe/Berlin","shift_forward","first_occurrence");
    assert_eq!(shifted, resolve(2026,3,29,3,0,"Europe/Berlin","skip","first_occurrence"));
    assert!(shifted.is_some());
    let early = resolve(2026,10,25,2,30,"Europe/Berlin","skip","first_occurrence").unwrap();
    let late = resolve(2026,10,25,2,30,"Europe/Berlin","skip","second_occurrence").unwrap();
    assert_eq!(late-early, 3_600_000);
    let early = resolve(2026,4,5,1,45,"Australia/Lord_Howe","skip","first_occurrence").unwrap();
    let late = resolve(2026,4,5,1,45,"Australia/Lord_Howe","skip","second_occurrence").unwrap();
    assert_eq!(late-early, 1_800_000);
    assert_eq!(resolve(2028,2,29,9,0,"Invalid/Zone","skip","first_occurrence"), None);
}
