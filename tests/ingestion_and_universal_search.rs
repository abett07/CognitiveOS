//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Increment B (T-030): Incremental Local Folder Ingestion (MEM-12) & Universal Search (UI-03).

use cognitive_contracts::ops::CaptureInboxRequest;
use cognitive_contracts::SubmitGoalRequest;
use cognitive_memory::DurableStore;

#[test]
fn incremental_local_folder_ingestion_tracks_revisions_updates_and_removals() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let docs_dir = temp.path().join("notes");
    std::fs::create_dir_all(&docs_dir).unwrap();
    std::fs::write(docs_dir.join("alpha.md"), "Alpha SQLite architecture baseline").unwrap();
    std::fs::write(docs_dir.join("beta.txt"), "Beta Rust service notes").unwrap();
    std::fs::write(docs_dir.join("ignore.bin"), [0xff, 0x00, 0xfe]).unwrap();

    let mut store = DurableStore::open(&temp.path().join("ingest.db")).unwrap();

    // 1. Initial ingest picks up alpha.md + beta.txt, skips non-md/txt.
    let rep1 = store
        .ingest_local_directory("notes.local", &docs_dir, 1_000)
        .unwrap();
    assert_eq!(rep1.added, 2);
    assert_eq!(rep1.updated, 0);
    assert_eq!(rep1.removed, 0);
    assert_eq!(store.list_ingested_sources("notes.local").unwrap().len(), 2);

    // 2. Re-running with no changes is a deterministic no-op.
    let rep2 = store
        .ingest_local_directory("notes.local", &docs_dir, 1_010)
        .unwrap();
    assert_eq!(rep2.unchanged, 2);
    assert_eq!(rep2.added + rep2.updated + rep2.removed, 0);

    // 3. Edit alpha.md and delete beta.txt -> increments revision on alpha and purges beta from FTS.
    std::fs::write(docs_dir.join("alpha.md"), "Alpha SQLite updated revision").unwrap();
    std::fs::remove_file(docs_dir.join("beta.txt")).unwrap();
    let rep3 = store
        .ingest_local_directory("notes.local", &docs_dir, 1_020)
        .unwrap();
    assert_eq!(rep3.updated, 1);
    assert_eq!(rep3.removed, 1);

    let hits_updated = store
        .search_memory_scoped("updated", &["notes.local"], false, 1_030, 10)
        .unwrap();
    assert_eq!(hits_updated.len(), 1);
    assert!(store
        .search_memory_scoped("Beta", &["notes.local"], false, 1_030, 10)
        .unwrap()
        .is_empty());
}

#[test]
fn universal_search_filters_scopes_before_ranking_across_memories_goals_and_inbox() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let notes_dir = temp.path().join("vault");
    std::fs::create_dir_all(&notes_dir).unwrap();
    std::fs::write(notes_dir.join("notes.md"), "Deployment checklist for milestone").unwrap();
    std::fs::write(notes_dir.join("secret.md"), "Confidential salary milestone").unwrap();

    let mut store = DurableStore::open(&temp.path().join("search.db")).unwrap();
    store
        .ingest_local_directory("projects.local", &notes_dir, 1_000)
        .unwrap();
    store
        .submit_goal(
            &SubmitGoalRequest {
                request_id: "req-search-1".into(),
                owner: "owner".into(),
                scope: "projects.local".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/milestone-plan.txt".into(),
                input_bytes: b"Milestone".to_vec(),
                priority: 50,
            },
            1_001,
        )
        .unwrap();
    store
        .capture_inbox_item(
            &CaptureInboxRequest {
                request_id: "req-inbox-pub".into(),
                scope: "projects.local".into(),
                source: "cli".into(),
                raw_text: "Review milestone tomorrow".into(),
                url_ref: None,
                owner_timezone: "America/Chicago".into(),
            },
            1_002,
        )
        .unwrap();
    store
        .capture_inbox_item(
            &CaptureInboxRequest {
                request_id: "req-inbox-priv".into(),
                scope: "career.private".into(),
                source: "cli".into(),
                raw_text: "Confidential milestone interview".into(),
                url_ref: None,
                owner_timezone: "America/Chicago".into(),
            },
            1_003,
        )
        .unwrap();

    let hits = store
        .universal_search(&["projects.local"], "milestone", 10)
        .unwrap();
    assert!(!hits.is_empty());
    assert!(hits.iter().all(|h| h.scope == "projects.local"));
    assert!(hits.iter().any(|h| h.entity_kind == "memory"));
    assert!(hits.iter().any(|h| h.entity_kind == "goal"));
    assert!(hits.iter().any(|h| h.entity_kind == "inbox"));
    assert!(!hits.iter().any(|h| h.snippet.contains("Confidential milestone interview")));
}

#[test]
fn universal_search_finds_artifacts_and_thread_titles_in_exact_scope_only() {
    // DOT-QA-009: artifacts (title + content) and thread titles are discoverable in
    // universal search within their exact authorized scopes, and excluded elsewhere.
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("search-009.db");
    let mut store = DurableStore::open(&db_path).unwrap();
    store
        .save_workspace_artifact(
            "art-009",
            "personal",
            "QuartzMarigoldCD8 notes",
            "markdown",
            "Body mentions QuartzMarigoldCD8 twice",
            1_000,
        )
        .unwrap();
    store
        .save_workspace_artifact(
            "art-other",
            "work",
            "QuartzMarigoldCD8 work copy",
            "markdown",
            "QuartzMarigoldCD8",
            1_001,
        )
        .unwrap();
    store
        .create_thread(
            "thr-009",
            "personal",
            "QuartzMarigoldCD8 planning thread",
            "bonsai-2.5-27b",
            1_002,
        )
        .unwrap();
    store
        .create_thread(
            "thr-other",
            "work",
            "QuartzMarigoldCD8 work thread",
            "bonsai-2.5-27b",
            1_003,
        )
        .unwrap();

    // Personal scope finds the personal artifact + thread, with exact scope attached.
    let hits = store
        .universal_search(&["personal"], "QuartzMarigoldCD8", 10)
        .unwrap();
    assert!(hits.iter().any(|h| h.entity_kind == "artifact"
        && h.entity_id == "art-009"
        && h.scope == "personal"
        && h.snippet.contains("QuartzMarigoldCD8")));
    assert!(hits.iter().any(|h| h.entity_kind == "thread"
        && h.entity_id == "thr-009"
        && h.scope == "personal"));
    assert!(!hits
        .iter()
        .any(|h| h.entity_id == "art-other" || h.entity_id == "thr-other"));

    // Unrelated scopes exclude both.
    assert!(store
        .universal_search(&["career"], "QuartzMarigoldCD8", 10)
        .unwrap()
        .is_empty());

    // Correction: re-saving the artifact without the marker removes it from search.
    store
        .save_workspace_artifact("art-009", "personal", "Renamed notes", "markdown", "No marker here", 1_010)
        .unwrap();
    let hits = store
        .universal_search(&["personal"], "QuartzMarigoldCD8", 10)
        .unwrap();
    assert!(!hits.iter().any(|h| h.entity_id == "art-009"));
    assert!(hits.iter().any(|h| h.entity_id == "thr-009"));

    // Deletion: deleting the thread removes it from search.
    store.delete_thread("thr-009").unwrap();
    assert!(store
        .universal_search(&["personal"], "QuartzMarigoldCD8", 10)
        .unwrap()
        .is_empty());

    // Restart: reopening the store keeps the work-scope records searchable.
    drop(store);
    let store = DurableStore::open(&db_path).unwrap();
    let hits = store
        .universal_search(&["work"], "QuartzMarigoldCD8", 10)
        .unwrap();
    assert!(hits.iter().any(|h| h.entity_id == "art-other"));
    assert!(hits.iter().any(|h| h.entity_id == "thr-other"));
}
