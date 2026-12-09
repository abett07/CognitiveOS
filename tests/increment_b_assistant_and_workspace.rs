//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Increment B Complete (T-031, T-032, T-033):
//! - INT-02 + PERS-01 + PERS-02: Incremental connector sync, deduplication across restarts,
//!   email/calendar Inbox item creation, commitment confirmation, and calendar overlap conflicts
//! - PERS-12: Quiet-hours notification deferral and owner acknowledgement
//! - UI-01 + UI-04: Scoped conversation thread preservation across model switches + artifact draft/verified
//! - JOB-01 + JOB-02 + JOB-03: Job discovery/filtering, evidence-linked cover letter drafts,
//!   and answer library blocking silent reuse of sensitive or expired entries

use std::collections::BTreeSet;

use cognitive_career::{
    discover_and_filter_jobs, draft_evidence_linked_cover_letter, CandidateProfile, JobPosting,
};
use cognitive_contracts::ops::ConfirmCommitmentRequest;
use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_memory::sync_assistant::{SyntheticCalendarEvent, SyntheticEmailMessage};
use cognitive_memory::workspace_ui::AnswerLibraryEntry;
use cognitive_memory::DurableStore;

#[test]
fn synthetic_email_and_calendar_sync_deduplicate_detect_conflicts_and_create_commitments() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("sync.db");
    drop(DurableStore::open_up_to_version(&db_path, 8).unwrap());
    let mut store = DurableStore::open(&db_path).unwrap();
    assert!(store.current_schema_version().unwrap() >= 9);

    store
        .install_connector(
            "imap-synth",
            "email",
            "Synthetic Mail",
            &["personal.mail".into()],
            Some("tok-mail"),
            1_000,
        )
        .unwrap();
    store
        .install_connector(
            "caldav-synth",
            "calendar",
            "Synthetic Cal",
            &["personal.cal".into()],
            Some("tok-cal"),
            1_000,
        )
        .unwrap();

    let mail = vec![SyntheticEmailMessage {
        delivery_id: "deliv-100".into(),
        from_addr: "recruiter@example.invalid".into(),
        subject: "Schedule Rust Interview".into(),
        action_summary: "Confirm technical screen next Friday".into(),
        suggested_reply_draft: "Hi, next Friday at 10:00 CT works cleanly.".into(),
    }];

    // Disabled connector must be rejected.
    assert!(matches!(
        store.sync_synthetic_email_batch(
            "imap-synth",
            "personal.mail",
            "cur-1",
            &mail,
            "America/Chicago",
            1_010
        ),
        Err(ContractError::PolicyDenied { .. })
    ));

    // Enable connectors and run first sync.
    store
        .set_connector_enabled("imap-synth", true, 1_015)
        .unwrap();
    store
        .set_connector_enabled("caldav-synth", true, 1_015)
        .unwrap();

    let rep1 = store
        .sync_synthetic_email_batch(
            "imap-synth",
            "personal.mail",
            "cur-mail-1",
            &mail,
            "America/Chicago",
            1_020,
        )
        .unwrap();
    assert_eq!(rep1.processed, 1);
    assert_eq!(rep1.duplicates_skipped, 0);
    assert_eq!(rep1.draft_replies.len(), 1);
    assert_eq!(
        store.get_connector_cursor("imap-synth").unwrap().as_deref(),
        Some("cur-mail-1")
    );

    // Confirm synced Inbox item into a durable Commitment.
    let commitment = store
        .confirm_inbox_commitment(
            &ConfirmCommitmentRequest {
                confirm_request_id: "confirm-mail-100".into(),
                inbox_id: rep1.inbox_ids[0].clone(),
                title: "Technical Screen".into(),
                due_local_date: Some("2026-12-11".into()),
                due_at_ms: None,
                is_all_day: false,
                timezone: "America/Chicago".into(),
            },
            1_030,
        )
        .unwrap();
    assert_eq!(commitment.title, "Technical Screen");

    // Restart and replay duplicate email delivery -> 0 new Inbox items processed!
    drop(store);
    let mut reopened = DurableStore::open(&db_path).unwrap();
    let rep2 = reopened
        .sync_synthetic_email_batch(
            "imap-synth",
            "personal.mail",
            "cur-mail-2",
            &mail,
            "America/Chicago",
            1_040,
        )
        .unwrap();
    assert_eq!(rep2.processed, 0);
    assert_eq!(rep2.duplicates_skipped, 1);
    assert_eq!(reopened.list_inbox_items().unwrap().len(), 1);

    // Calendar sync with overlapping meetings detects conflict.
    let cal_events = vec![
        SyntheticCalendarEvent {
            delivery_id: "cal-deliv-1".into(),
            external_id: "evt-standup".into(),
            title: "Morning Standup".into(),
            start_at_ms: 100_000,
            end_at_ms: 200_000,
            timezone: "America/Chicago".into(),
        },
        SyntheticCalendarEvent {
            delivery_id: "cal-deliv-2".into(),
            external_id: "evt-interview".into(),
            title: "Systems Interview".into(),
            start_at_ms: 150_000,
            end_at_ms: 250_000,
            timezone: "America/Chicago".into(),
        },
    ];
    let cal_rep = reopened
        .sync_synthetic_calendar_batch(
            "caldav-synth",
            "personal.cal",
            "cur-cal-1",
            &cal_events,
            "America/Chicago",
            1_050,
        )
        .unwrap();
    assert_eq!(cal_rep.processed, 2);
    assert_eq!(
        cal_rep.conflicts,
        vec![("evt-standup".to_string(), "evt-interview".to_string())]
    );
}

#[test]
fn notification_center_respects_quiet_hours_and_tracks_acknowledgements() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&temp.path().join("notif.db")).unwrap();

    // During quiet hours (22..7) at hour 23 -> deferred.
    let quiet = store
        .enqueue_notification(
            "notes.local",
            "Background digest",
            "3 notes classified",
            23,
            Some((22, 7)),
            1_000,
        )
        .unwrap();
    assert_eq!(quiet.status, "deferred_quiet_hours");

    // Daytime hour 10 -> delivered immediately, then acknowledged.
    let day = store
        .enqueue_notification(
            "notes.local",
            "Commitment due",
            "Review technical screen",
            10,
            Some((22, 7)),
            2_000,
        )
        .unwrap();
    assert_eq!(day.status, "delivered");
    let acked = store
        .acknowledge_notification(&day.notification_id, 2_010)
        .unwrap();
    assert_eq!(acked.status, "acknowledged");
    assert_eq!(acked.acked_at_ms, Some(2_010));
}

#[test]
fn conversation_threads_and_artifact_workspace_preserve_identity_and_draft_verification() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&temp.path().join("workspace_ui.db")).unwrap();

    // 1. Conversation thread preserves thread_id across model switches, rename, archive, delete.
    store
        .create_thread(
            "thr-1",
            "projects.cog",
            "Architecture Chat",
            "ternary-bonsai-2-4b",
            1_000,
        )
        .unwrap();
    store
        .append_thread_message("thr-1", "owner", "Compare WAL vs NTFS", None, 1_010)
        .unwrap();
    store
        .append_thread_message(
            "thr-1",
            "assistant",
            "Keep WAL strictly on ext4.",
            Some("bonsai-2.5-27b"),
            1_020,
        )
        .unwrap();
    let renamed = store
        .rename_thread("thr-1", "SQLite WAL Storage Chat", 1_030)
        .unwrap();
    assert_eq!(renamed.thread_id, "thr-1");
    assert_eq!(renamed.model_id, "bonsai-2.5-27b");
    assert_eq!(store.get_thread_messages("thr-1").unwrap().len(), 2);

    // Search scoped strictly.
    assert!(store
        .search_threads(&["other.scope"], "SQLite", true)
        .unwrap()
        .is_empty());
    assert_eq!(
        store
            .search_threads(&["projects.cog"], "SQLite", false)
            .unwrap()
            .len(),
        1
    );

    store.archive_thread("thr-1", true, 1_040).unwrap();
    assert!(store
        .search_threads(&["projects.cog"], "SQLite", false)
        .unwrap()
        .is_empty());
    assert_eq!(
        store
            .search_threads(&["projects.cog"], "SQLite", true)
            .unwrap()
            .len(),
        1
    );
    store.delete_thread("thr-1").unwrap();
    assert!(store.get_thread("thr-1").is_err());

    // 2. Artifact workspace tracks draft -> verified -> edit resets to draft v2.
    let art1 = store
        .save_workspace_artifact(
            "art-spec",
            "projects.cog",
            "Design Spec",
            "markdown",
            "# Initial Draft\n",
            2_000,
        )
        .unwrap();
    assert_eq!(art1.status, "draft");
    assert_eq!(art1.version, 1);

    let verified = store
        .verify_workspace_artifact("art-spec", &art1.content_sha256, 2_010)
        .unwrap();
    assert_eq!(verified.status, "verified");

    let edited = store
        .save_workspace_artifact(
            "art-spec",
            "projects.cog",
            "Design Spec",
            "markdown",
            "# Revised Draft\n",
            2_020,
        )
        .unwrap();
    assert_eq!(edited.version, 2);
    assert_eq!(edited.status, "draft");
    assert_eq!(
        edited.content_sha256,
        sha256_hex(b"# Revised Draft\n")
    );
}

#[test]
fn career_discovery_cover_letter_and_answer_library_enforce_evidence_and_sensitivity_gates() {
    let job_gh =
        JobPosting::parse_json(include_str!("../fixtures/ats/greenhouse_systems_rust.json"))
            .unwrap();
    let mut non_matching =
        JobPosting::parse_json(include_str!("../fixtures/ats/ashby_security_sandbox.json"))
            .unwrap();
    non_matching.title = "Frontend UI Engineer".into();
    non_matching.required_skills = vec!["TypeScript".into(), "CSS".into()];
    non_matching.description = "Build web forms and design tokens.".into();
    let profile: CandidateProfile = serde_json::from_str(include_str!(
        "../fixtures/ats/candidate_profile.synthetic.json"
    ))
    .unwrap();

    // 1. Discovery deduplicates duplicates and filters by required keywords.
    let mut seen = BTreeSet::new();
    let found = discover_and_filter_jobs(
        &[job_gh.clone(), job_gh.clone(), non_matching],
        &["Rust"],
        &mut seen,
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].ats_job_id, job_gh.ats_job_id);

    // 2. Cover letter draft cites verified experience and stays status='draft'.
    let draft = draft_evidence_linked_cover_letter(&job_gh, &profile);
    assert_eq!(draft.status, "draft");
    assert!(!draft.evidence_refs.is_empty());
    assert!(draft.body.contains("Hiring Team"));

    // 3. Answer library allows verified non-sensitive reuse, blocks sensitive & expired entries.
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&temp.path().join("answers.db")).unwrap();

    store
        .save_answer_library_entry(&AnswerLibraryEntry {
            answer_key: "github_handle".into(),
            scope: "career.private".into(),
            answer_text: "https://github.com/example-owner".into(),
            provenance_ref: "profile:github".into(),
            is_sensitive: false,
            expires_at_ms: Some(100_000),
            confirmed_at_ms: 1_000,
        })
        .unwrap();
    store
        .save_answer_library_entry(&AnswerLibraryEntry {
            answer_key: "visa_sponsorship".into(),
            scope: "career.private".into(),
            answer_text: "Authorized".into(),
            provenance_ref: "profile:auth".into(),
            is_sensitive: true,
            expires_at_ms: None,
            confirmed_at_ms: 1_000,
        })
        .unwrap();

    assert_eq!(
        store
            .lookup_reusable_answer("github_handle", 50_000)
            .unwrap()
            .answer_text,
        "https://github.com/example-owner"
    );
    assert!(matches!(
        store.lookup_reusable_answer("github_handle", 100_000),
        Err(ContractError::PolicyDenied { .. })
    ));
    assert!(matches!(
        store.lookup_reusable_answer("visa_sponsorship", 50_000),
        Err(ContractError::PolicyDenied { .. })
    ));
}
