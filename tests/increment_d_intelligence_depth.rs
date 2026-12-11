//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Increment D Complete (T-037, T-038, T-039):
//! - COG-03/05/06/07/09/10/15: Goal conflicts, temporal as-of reasoning, belief revision stale flags,
//!   knowledge-gap abstention, quiet-hour/stale/budget suggestion inhibition, immutable decision journal
//! - MEM-01/05/06/10/13: Temporal entity relations, reversible alias merge/undo, memory timeline,
//!   portable export + idempotent reimport, and explained retrieval
//! - RES-01..04 + PERS-11/13 + JOB-07/09/10: Cited research diffs/freshness, project boards,
//!   source-linked period reviews, mock interview prompts, career funnel metrics & offer comparisons

use std::collections::BTreeMap;

use cognitive_career::{
    compare_job_offers, compute_career_funnel, generate_mock_interview_questions,
    ApplicationSnapshotSummary, JobOfferInput,
};
use cognitive_cognition::{detect_goal_conflicts, detect_knowledge_gaps, ScheduledGoalItem};
use cognitive_contracts::ops::{CaptureInboxRequest, ConfirmCommitmentRequest};
use cognitive_contracts::SubmitGoalRequest;
use cognitive_memory::{DurableStore, MemoryEntryInput};

#[test]
fn cognition_conflicts_as_of_belief_revision_gaps_inhibition_and_decision_journal() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("inc_d_cog.db");
    drop(DurableStore::open_up_to_version(&db_path, 10).unwrap());
    let mut store = DurableStore::open(&db_path).unwrap();
    assert!(store.current_schema_version().unwrap() >= 11);

    // 1. COG-03 Goal conflicts & COG-07 Knowledge gaps.
    let conflicts = detect_goal_conflicts(&[
        ScheduledGoalItem {
            goal_id: "g1".into(),
            title: "Exam prep".into(),
            start_ms: 100,
            end_ms: 200,
            priority: 50,
        },
        ScheduledGoalItem {
            goal_id: "g2".into(),
            title: "Ship release".into(),
            start_ms: 150,
            end_ms: 250,
            priority: 50,
        },
    ]);
    assert_eq!(conflicts.len(), 1);
    assert!(conflicts[0].needs_owner_tiebreak);

    let gaps = detect_knowledge_gaps(
        &["budget_usd", "deadline"],
        &BTreeMap::from([("deadline".into(), "2026-12-20".into())]),
    );
    assert!(gaps.abstain);
    assert_eq!(gaps.missing_keys, vec!["budget_usd"]);

    // 2. COG-05 Temporal as-of + COG-06 Belief revision stale marking.
    store
        .record_temporal_fact(
            "fact-role-1",
            "personal.career",
            "owner",
            "title",
            "Staff Engineer",
            5_000,
            1_000,
            Some(10_000),
            "inbox:1",
        )
        .unwrap();
    assert_eq!(
        store
            .query_facts_as_of("personal.career", 5_000)
            .unwrap()
            .len(),
        1
    );
    assert!(store
        .query_facts_as_of("personal.career", 12_000)
        .unwrap()
        .is_empty());

    store
        .record_derived_conclusion(
            "conc-1",
            "personal.career",
            "Target L6 engineering roles",
            "fact-role-1",
            5_100,
        )
        .unwrap();
    assert_eq!(
        store
            .revise_fact_and_mark_stale("fact-role-1", "Principal Engineer", 6_000)
            .unwrap(),
        1
    );
    assert!(store.list_conclusions("personal.career").unwrap()[0].stale);

    // 3. COG-09/10 Suggestion inhibition: stale, quiet hours, daily budget & dedup/dismissal.
    assert_eq!(
        store
            .propose_suggestion_inhibited(
                "sug-stale",
                "notes.local",
                "Old note",
                100_000,
                10_000,
                10,
                Some((22, 7)),
                "2026-12-09",
                1,
                7_000
            )
            .unwrap()
            .status,
        "suppressed_stale"
    );
    assert_eq!(
        store
            .propose_suggestion_inhibited(
                "sug-quiet",
                "notes.local",
                "Prep brief",
                1_000,
                10_000,
                23,
                Some((22, 7)),
                "2026-12-09",
                1,
                7_010
            )
            .unwrap()
            .status,
        "suppressed_quiet"
    );
    assert_eq!(
        store
            .propose_suggestion_inhibited(
                "sug-ok-1",
                "notes.local",
                "Review today inbox",
                1_000,
                10_000,
                10,
                Some((22, 7)),
                "2026-12-09",
                1,
                7_020
            )
            .unwrap()
            .status,
        "shown"
    );
    assert_eq!(
        store
            .propose_suggestion_inhibited(
                "sug-budget-2",
                "notes.local",
                "Second interruption",
                1_000,
                10_000,
                11,
                Some((22, 7)),
                "2026-12-09",
                1,
                7_030
            )
            .unwrap()
            .status,
        "suppressed_budget"
    );
    store.dismiss_suggestion("sug-ok-1").unwrap();
    assert_eq!(
        store
            .propose_suggestion_inhibited(
                "sug-ok-1",
                "notes.local",
                "Review today inbox",
                1_000,
                10_000,
                11,
                Some((22, 7)),
                "2026-12-09",
                5,
                7_040
            )
            .unwrap()
            .status,
        "dismissed"
    );

    // 4. COG-15 Append-only decision journal preserving original choice across revisions.
    store
        .record_decision(
            "dec-1",
            "projects.cog",
            "Keep Bonsai 2.5 27B on 8080",
            &["Switch to #218 build".into()],
            &["bench:ab-218".into()],
            Some("15.97 tok/s vs 4.12"),
            None,
            8_000,
        )
        .unwrap();
    store
        .record_decision(
            "dec-2",
            "projects.cog",
            "Re-evaluate 9B later",
            &["Stop 27B now".into()],
            &["models.lock".into()],
            None,
            Some("dec-1"),
            8_100,
        )
        .unwrap();
    let decisions = store.list_decisions("projects.cog").unwrap();
    assert_eq!(decisions.len(), 2);
    assert_eq!(decisions[1].revision_of_id.as_deref(), Some("dec-1"));
}

#[test]
fn memory_temporal_graph_entity_merge_undo_timeline_portable_export_and_explanation() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db1 = temp.path().join("mem_d1.db");
    let db2 = temp.path().join("mem_d2.db");

    let mut store = DurableStore::open(&db1).unwrap();
    store
        .insert_memory(
            &MemoryEntryInput {
                record_id: "mem-d-1".into(),
                memory_class: "semantic".into(),
                scope: "projects.cog".into(),
                sensitivity: "personal".into(),
                source_kind: "owner_confirmed".into(),
                source_ref: "doc:arch".into(),
                statement: "Raspberry Pi owns authoritative SQLite WAL controller".into(),
                confidence_bp: 10_000,
                valid_from_ms: 1_000,
                expires_at_ms: None,
            },
            1_000,
        )
        .unwrap();

    // Entity graph + alias merge/undo.
    store
        .add_entity_relation(
            "rel-1",
            "projects.cog",
            "Pi4B",
            "hosts",
            "cognitive-controller",
            1_000,
            None,
        )
        .unwrap();
    store
        .merge_entity_alias("merge-pi", "Pi4B", "raspberrypi-node", 1_010)
        .unwrap();
    assert_eq!(
        store
            .query_entity_relations_as_of(&["projects.cog"], "raspberrypi-node", 2_000)
            .unwrap()
            .len(),
        1
    );
    store.undo_entity_merge("merge-pi", 1_020).unwrap();
    assert!(store
        .query_entity_relations_as_of(&["projects.cog"], "raspberrypi-node", 2_000)
        .unwrap()
        .is_empty());

    // Timeline & explained retrieval.
    assert_eq!(
        store
            .memory_timeline(&["projects.cog"], 0, 5_000, 10)
            .unwrap()
            .len(),
        1
    );
    let explained = store
        .search_memory_with_explanation("authoritative", &["projects.cog"], 2_000, 10)
        .unwrap();
    assert_eq!(explained.len(), 1);
    assert!(explained[0].explanation.contains("doc:arch"));

    // Portable export & idempotent reimport without duplicate IDs.
    let bundle = store.export_portable_knowledge_json(&["projects.cog"]).unwrap();
    let (imp1, skip1) = store.import_portable_knowledge_json(&bundle, 3_000).unwrap();
    assert_eq!((imp1, skip1), (0, 1));

    let mut store2 = DurableStore::open(&db2).unwrap();
    let (imp2, skip2) = store2.import_portable_knowledge_json(&bundle, 3_000).unwrap();
    assert_eq!((imp2, skip2), (1, 0));
    let (imp3, skip3) = store2.import_portable_knowledge_json(&bundle, 3_001).unwrap();
    assert_eq!((imp3, skip3), (0, 1));
}

#[test]
fn research_citations_change_diffs_project_boards_reviews_and_career_analytics() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&temp.path().join("res_proj.db")).unwrap();

    // 1. RES-01..04: Source ingest, change detection, stale flag, cited vs unsupported report.
    let r1 = store
        .ingest_research_source(
            "research.rust",
            "https://example.invalid/wal",
            1_000,
            "SQLite WAL requires POSIX locks on ext4.",
            10_000,
        )
        .unwrap();
    assert!(r1.changed && r1.revision == 1 && !r1.stale_warning);
    let r2 = store
        .ingest_research_source(
            "research.rust",
            "https://example.invalid/wal",
            1_000,
            "SQLite WAL requires POSIX locks on ext4.",
            10_500,
        )
        .unwrap();
    assert!(!r2.changed && r2.revision == 1);
    let r3 = store
        .ingest_research_source(
            "research.rust",
            "https://example.invalid/wal",
            1_000,
            "Updated: also avoid NTFS for SQLite WAL.",
            3_000_000_000,
        )
        .unwrap();
    assert!(r3.changed && r3.revision == 2 && r3.stale_warning);

    let report = store
        .build_cited_research_report(
            "research.rust",
            "SQLite Filesystems",
            &[
                ("Avoid NTFS for WAL".into(), Some(r3.source_id.clone())),
                ("Unverified claim".into(), None),
            ],
        )
        .unwrap();
    assert_eq!(report.cited_claims.len(), 1);
    assert_eq!(report.unsupported_claims, vec!["Unverified claim"]);

    // 2. PERS-13 & PERS-11: Project board + period review.
    let g = store
        .submit_goal(
            &SubmitGoalRequest {
                request_id: "req-proj-goal".into(),
                owner: "owner".into(),
                scope: "projects.cog".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/project-note.txt".into(),
                input_bytes: b"Project milestone".to_vec(),
                priority: 50,
            },
            1_000,
        )
        .unwrap();
    let inbox = store
        .capture_inbox_item(
            &CaptureInboxRequest {
                request_id: "req-rev-inbox".into(),
                scope: "projects.cog".into(),
                source: "cli".into(),
                raw_text: "Publish report".into(),
                url_ref: None,
                owner_timezone: "America/Chicago".into(),
            },
            1_010,
        )
        .unwrap();
    store
        .confirm_inbox_commitment(
            &ConfirmCommitmentRequest {
                confirm_request_id: "conf-rev".into(),
                inbox_id: inbox.inbox_id,
                title: "Publish report".into(),
                due_local_date: Some("1970-01-02".into()),
                due_at_ms: None,
                is_all_day: true,
                timezone: "America/Chicago".into(),
            },
            1_020,
        )
        .unwrap();

    store
        .create_project("proj-cog", "projects.cog", "CognitiveOS v3", 1_030)
        .unwrap();
    store
        .add_project_item("pi-1", "proj-cog", "Finish Increment D", "todo", Some(&g.goal_id), 1_040)
        .unwrap();
    store.move_project_item_lane("pi-1", "done", 1_050).unwrap();
    assert_eq!(store.get_project_board("proj-cog").unwrap().items[0].lane, "done");

    let review = store.generate_period_review("projects.cog", "weekly", "Etc/UTC", 2_000).unwrap();
    assert_eq!(review.open_goal_ids, vec![g.goal_id]);
    assert_eq!(review.open_commitment_ids.len(), 1);

    // 3. JOB-07/09/10: Interview questions, funnel analytics, offer comparison.
    let snaps = vec![
        ApplicationSnapshotSummary {
            snapshot_id: "s1".into(),
            ats_platform: "greenhouse".into(),
            ats_job_id: "1".into(),
            company: "Helios".into(),
            title: "Rust Systems".into(),
            resume_sha256: "abcdef0123456789".into(),
            submission_state: "interview".into(),
        },
        ApplicationSnapshotSummary {
            snapshot_id: "s2".into(),
            ats_platform: "lever".into(),
            ats_job_id: "2".into(),
            company: "Astra".into(),
            title: "Platform Rust".into(),
            resume_sha256: "1234567890abcdef".into(),
            submission_state: "submitted".into(),
        },
    ];
    assert_eq!(generate_mock_interview_questions(&snaps[0]).len(), 3);
    let funnel = compute_career_funnel(&snaps);
    assert_eq!(funnel.submitted_count, 2);
    assert_eq!(funnel.response_count, 1);
    assert_eq!(funnel.response_rate_bp, 5_000);

    let offers = compare_job_offers(&[
        JobOfferInput {
            offer_id: "o1".into(),
            company: "Helios".into(),
            base_salary_usd: 180_000,
            equity_annual_usd: Some(40_000),
            remote_policy: Some("hybrid".into()),
        },
        JobOfferInput {
            offer_id: "o2".into(),
            company: "Astra".into(),
            base_salary_usd: 195_000,
            equity_annual_usd: None,
            remote_policy: None,
        },
    ]);
    assert_eq!(offers[0].offer_id, "o1");
    assert_eq!(offers[1].missing_terms, vec!["equity_annual_usd", "remote_policy"]);
}
