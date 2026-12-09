//! [Fixture: Synthetic] Phase 6 evaluation of visible source IDs and supported answers.
use cognitive_memory::{DurableStore, MemoryEntryInput, world::FactInput};

fn fact(statement: &str, source: &str) -> FactInput {
    FactInput {
        subject: "Example project".into(),
        relation: "owner".into(),
        scope: "project.test".into(),
        statement: statement.into(),
        source_ref: source.into(),
        expires_at_ms: None,
    }
}

#[test]
fn consolidated_answers_preserve_sources_abstain_and_follow_corrections_and_deletions() {
    let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db = root.path().join("controller.db");
    let backup = root.path().join("older.db");
    let mut store = DurableStore::open(&db).unwrap();
    let lookup = |s: &DurableStore, time| s.world_answer("project.test", "Example project", "owner", time).unwrap();
    let a = store.record_owner_fact(&fact("Alex", "owner:note"), None, 10).unwrap();
    let mut dated = fact("Alex", "owner:calendar");
    dated.expires_at_ms = Some(20);
    store.record_owner_fact(&dated, None, 11).unwrap();
    assert_eq!(store.consolidate_world(12).unwrap(), 1);
    assert_eq!(store.consolidate_world(13).unwrap(), 0);
    let agreement = lookup(&store, 12);
    assert_eq!(agreement.answer.as_deref(), Some("Alex"));
    assert_eq!(agreement.claims["Alex"].len(), 2);
    assert_eq!(lookup(&store, 20).claims["Alex"].len(), 1);
    assert!(lookup(&store, 9).claims.is_empty());
    let b = store.record_owner_fact(&fact("Sam", "owner:email"), None, 21).unwrap();
    assert!(lookup(&store, 22).answer.is_none());
    assert_eq!(lookup(&store, 22).claims.len(), 2);
    let wrong = FactInput { scope: "unrelated".into(), ..fact("Casey", "wrong") };
    assert!(store.record_owner_fact(&wrong, Some(&b), 22).is_err());
    assert!(store.world_answer("unrelated", "Example project", "owner", 22).unwrap().claims.is_empty());
    let c = store.record_owner_fact(&fact("Alex", "owner:correction"), Some(&b), 23).unwrap();
    assert!(store.record_owner_fact(&fact("Casey", "stale"), Some(&b), 24).is_err());
    assert_eq!(lookup(&store, 24).claims["Alex"].len(), 2);
    assert_eq!(store.consolidate_world(24).unwrap(), 1);
    store.backup_to_file(&backup).unwrap();
    store.forget_owner_fact(&a, 25).unwrap();
    store.forget_owner_fact(&c, 26).unwrap();
    drop(store);
    let store = DurableStore::open(&db).unwrap();
    assert!(lookup(&store, 27).claims.is_empty(), "deleted correction cannot revive its predecessor");
    let mut restored = DurableStore::open(&backup).unwrap();
    restored.apply_retained_tombstones(&store.export_tombstones().unwrap(), 28).unwrap();
    assert!(lookup(&restored, 29).claims.is_empty());
    assert!(restored.search_memory_scoped("Alex OR Sam", &["project.test"], false, 29, 10).unwrap().is_empty());
}

#[test]
fn top_result_is_selected_from_authorized_current_sources() {
    let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&root.path().join("memory.db")).unwrap();
    for i in 0..16 {
        let (scope, sensitivity) = match i % 3 {
            0 => ("project.test", "restricted"),
            1 => ("project.test", "private_career"),
            _ => ("elsewhere", "personal"),
        };
        store.insert_memory(&MemoryEntryInput {
            record_id: format!("hidden-{i}"), scope: scope.into(), sensitivity: sensitivity.into(),
            memory_class: "semantic".into(), source_kind: "owner_confirmed".into(),
            source_ref: "fixture".into(), statement: "compass compass compass".into(),
            confidence_bp: 10000, valid_from_ms: 0, expires_at_ms: None,
        }, 1).unwrap();
    }
    let id = store.record_owner_fact(&fact("A compass is stored in the blue cabinet", "fixture:inventory"), None, 2).unwrap();
    let hits = store.search_memory_scoped("compass", &["project.test"], false, 3, 1).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].record_id, id);
    assert_eq!(hits[0].source_ref, "fixture:inventory");
    assert!(store.search_memory_scoped("compass", &[], true, 3, 1).unwrap().is_empty());
    assert!(store.search_memory_scoped("compass", &["project.test"], true, 3, 0).unwrap().is_empty());
    assert!(store.search_memory_scoped("compass", &["project.test"], true, 3, 32).unwrap()
        .iter().all(|hit| hit.sensitivity != "restricted"));
}

#[test]
fn derived_search_results_inherit_source_visibility_and_correction() {
    let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&root.path().join("world.db")).unwrap();
    let source = FactInput { scope: "career.private".into(), ..fact("Internal", "owner") };
    let id = store.record_owner_fact(&source, None, 1).unwrap();
    let mut parent = id.clone();
    for child in ["summary", "shorter"] {
        store.insert_memory(&MemoryEntryInput {
            record_id: child.into(), scope: "project.test".into(), sensitivity: "personal".into(),
            memory_class: "semantic".into(), source_kind: "model_inferred".into(),
            source_ref: parent.clone(), statement: "Condensed excerpt".into(), confidence_bp: 5000,
            valid_from_ms: 2, expires_at_ms: None,
        }, 2).unwrap();
        store.link_derivation(&parent, "memory_record", child, 2).unwrap();
        parent = child.into();
    }
    let scopes = ["career.private","project.test"];
    assert!(store.search_memory_scoped("excerpt", &scopes, false, 3, 10).unwrap().is_empty());
    assert!(store.search_memory_scoped("excerpt", &["project.test"], true, 3, 10).unwrap().is_empty());
    assert_eq!(store.search_memory_scoped("excerpt", &scopes, true, 3, 10).unwrap().len(), 2);
    store.record_owner_fact(&FactInput { statement: "Changed".into(), ..source }, Some(&id), 4).unwrap();
    assert!(store.search_memory_scoped("excerpt", &scopes, true, 4, 10).unwrap().is_empty());
}

#[test]
fn failed_derivative_cleanup_is_retryable_and_replay_protects_existing_files() {
    let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&dir.path().join("live.db")).unwrap();
    let id = store.record_owner_fact(&fact("Alex", "note"), None, 1).unwrap();
    let path = dir.path().join("derivative");
    std::fs::create_dir(&path).unwrap();
    store.link_derivation(&id, "artifact_file", path.to_str().unwrap(), 2).unwrap();
    let backup = dir.path().join("older.db");
    store.backup_to_file(&backup).unwrap();
    assert!(store.forget_owner_fact(&id, 3).is_err());
    assert!(store.export_tombstones().unwrap().is_empty());
    std::fs::remove_dir(&path).unwrap();
    store.forget_owner_fact(&id, 4).unwrap();
    std::fs::write(&path, "newer file").unwrap();
    let tombstones = store.export_tombstones().unwrap();
    let mut older = DurableStore::open(&backup).unwrap();
    assert!(older.apply_retained_tombstones(&tombstones, 5).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "newer file");
    std::fs::rename(&path, dir.path().join("preserved")).unwrap();
    older.apply_retained_tombstones(&tombstones, 6).unwrap();
    assert!(older.world_answer("project.test", "Example project", "owner", 7).unwrap().claims.is_empty());
}
