use std::path::Path;

use cognitive_contracts::{SubmitGoalRequest, TaskStatus};
use cognitive_memory::{world::FactInput, DurableStore};
use rusqlite::{Connection, OpenFlags};

fn fact(scope: &str, value: &str) -> FactInput {
    FactInput {
        subject: "Synthetic project".into(),
        relation: "owner".into(),
        statement: value.into(),
        source_ref: "synthetic:owner".into(),
        scope: scope.into(),
        expires_at_ms: None,
    }
}

fn check_sqlite(path: &Path, schema: i64) {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let integrity: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(integrity, "ok");
    let faults: i64 = db
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(faults, 0);
    let versions: (i64, i64) = db
        .query_row("SELECT max(version), count(*) FROM schema_migrations", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(versions, (schema, schema));
}

#[test]
fn bundled_sqlite_matches_reviewed_amalgamation() {
    let db = Connection::open_in_memory().unwrap();
    let (version, source_id): (String, String) = db
        .query_row("SELECT sqlite_version(), sqlite_source_id()", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(version, "3.54.1");
    assert_eq!(
        source_id,
        "2026-10-16 14:45:20 555e07ef33f69a0957d24d8e555b702464a131d6f1607f4c3c1e4551e8e6ca76"
    );
}

#[test]
fn populated_v13_backup_upgrades_and_rollback_replays_retained_deletions() {
    let root = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    let source = root.path().join("source.db");
    let backup = root.path().join("backup.db");
    let candidate = root.path().join("candidate.db");
    let rollback = root.path().join("rollback.db");
    let answer = |store: &DurableStore, scope| {
        store.world_answer(scope, "Synthetic project", "owner", 30).unwrap().answer
    };
    let mut v13 = DurableStore::open_up_to_version(&source, 13).unwrap();
    let original_id = v13.record_owner_fact(&fact("project.test", "Original"), None, 10).unwrap();
    v13.record_owner_fact(&fact("separate.test", "Independent"), None, 11).unwrap();
    v13.create_project("project-a", "project.test", "Synthetic Pelican", 12).unwrap();
    let queued = v13
        .submit_goal(
            &SubmitGoalRequest {
                request_id: "migration-queued-task".into(),
                owner: "fixture-owner".into(),
                scope: "notes.local".into(),
                goal_kind: "classify_note".into(),
                input_ref: "synthetic:queued-note".into(),
                input_bytes: b"Queued across migration".to_vec(),
                priority: 50,
            },
            13,
        )
        .unwrap();
    assert_eq!(queued.task_status, TaskStatus::Queued);
    let seed = Connection::open(&source).unwrap();
    let journal_mode: String = seed
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal_mode, "wal");
    seed.execute(
        "INSERT INTO workspace_artifacts(artifact_id,scope,title,format,content,content_sha256,status,updated_at_ms)
         VALUES ('xlsx-task-synthetic','project.test','Migration Workbook','xlsx','sealedhexneedle','synthetic','verified',13)",
        [],
    ).unwrap();
    drop(seed);
    assert!(root.path().join("source.db-wal").metadata().unwrap().len() > 0);
    v13.backup_to_file(&backup).unwrap();
    drop(v13);
    check_sqlite(&backup, 13);
    std::fs::copy(&backup, &candidate).unwrap();
    std::fs::copy(&backup, &rollback).unwrap();

    let mut v16 = DurableStore::open_up_to_version(&candidate, 16).unwrap();
    assert_eq!(v16.current_schema_version().unwrap(), 16);
    assert_eq!(answer(&v16, "project.test").as_deref(), Some("Original"));
    assert_eq!(answer(&v16, "separate.test").as_deref(), Some("Independent"));
    assert_eq!(v16.load_asda_registry_with_revision().unwrap().0, 0);
    v16.record_owner_fact(&fact("postmigration.test", "New"), None, 20).unwrap();
    assert_eq!(v16.forget_owner_fact(&original_id, 21).unwrap(), [original_id]);
    let tombstones = v16.export_tombstones().unwrap();
    drop(v16);
    check_sqlite(&candidate, 16);
    let latest = DurableStore::open(&candidate).unwrap();
    assert_eq!(latest.get_goal_summary(&queued.goal_id).unwrap(), queued);
    let db = Connection::open_with_flags(&candidate, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let deletion_watermark: i64 = db
        .query_row("SELECT max(deleted_at_ms) FROM deletion_tombstones", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(deletion_watermark, 21);
    drop(db);
    assert_eq!(answer(&latest, "project.test"), None);
    assert_eq!(answer(&latest, "postmigration.test").as_deref(), Some("New"));
    assert!(latest.universal_search(&["project.test"], "Pelican", 10).unwrap()
        .iter().any(|item| item.entity_kind == "project" && item.entity_id == "project-a"));
    assert!(latest.universal_search(&["separate.test"], "Pelican", 10).unwrap().is_empty());
    let workbook = latest.universal_search(&["project.test"], "Migration Workbook", 10).unwrap();
    assert_eq!(workbook[0].snippet, "Migration Workbook");
    assert!(latest.universal_search(&["project.test"], "sealedhexneedle", 10).unwrap().is_empty());
    assert!(latest.universal_search(&["project.test"], "Original", 10).unwrap().is_empty());
    drop(latest);
    check_sqlite(&candidate, 20);

    let mut restored = DurableStore::open_up_to_version(&rollback, 13).unwrap();
    assert_eq!(answer(&restored, "project.test").as_deref(), Some("Original"));
    restored.apply_retained_tombstones(&tombstones, 22).unwrap();
    assert_eq!(restored.get_goal_summary(&queued.goal_id).unwrap(), queued);
    assert_eq!(answer(&restored, "project.test"), None);
    assert_eq!(answer(&restored, "separate.test").as_deref(), Some("Independent"));
    assert_eq!(answer(&restored, "postmigration.test"), None);
    drop(restored);
    check_sqlite(&rollback, 13);
    check_sqlite(&backup, 13);
}
