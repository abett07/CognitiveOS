//! DOT-QA-011: Obsidian export/import canonical comparison (`MA-06`).
//! Unchanged exports yield zero proposals; one owner edit yields exactly one; repeat
//! imports are idempotent; concurrent SQLite + Obsidian edits conflict explicitly;
//! deleted records cannot be resurrected; generated metadata changes are not owner
//! corrections; cross-scope imports are rejected.

use std::collections::{BTreeMap, BTreeSet};

use cognitive_tools::obsidian_bridge::{
    export_records_to_obsidian_vault, scan_obsidian_import_proposals,
    scan_obsidian_import_proposals_with_baseline, ObsidianExportRecord, ObsidianImportBaseline,
};
use tempfile::tempdir;

fn record(id: &str, scope: &str, revision: u64, body: &str) -> ObsidianExportRecord {
    ObsidianExportRecord {
        record_id: id.into(),
        knowledge_type: "concept".into(),
        folder: "07-Concepts".into(),
        title: format!("Note {id}"),
        scope: scope.into(),
        revision,
        created_at_ms: 1_000,
        verified_at_ms: Some(1_050),
        evidence_state: "observed_fact".into(),
        validation_status: "verified".into(),
        origin: "sqlite.test".into(),
        source_refs: vec!["ep-1".into()],
        related_ids: Vec::new(),
        body_markdown: body.into(),
        deleted: false,
    }
}

fn scopes() -> BTreeSet<String> {
    ["personal"].into_iter().map(String::from).collect()
}

#[test]
fn unchanged_export_zero_proposals_one_edit_exactly_one_repeat_idempotent() {
    let dir = tempdir().unwrap();
    let vault = dir.path().join("vault");
    let rec1 = record("note-001", "personal", 1, "Alpha body.");
    let rec2 = record("note-002", "personal", 1, "Beta body.");
    let r1 = export_records_to_obsidian_vault(&vault, &scopes(), &[rec1.clone(), rec2.clone()])
        .unwrap();
    assert_eq!(r1.exported_count, 2);

    // Fresh export + immediate reimport: zero proposals.
    assert!(scan_obsidian_import_proposals(&vault, "07-Concepts")
        .unwrap()
        .is_empty());

    // One ordinary edit: exactly one proposal, matching record/scope/expected revision.
    let path1 = vault.join("07-Concepts/note-001.md");
    let md1 = std::fs::read_to_string(&path1).unwrap();
    std::fs::write(&path1, format!("{md1}\n<!-- Owner edit -->\n")).unwrap();
    let props = scan_obsidian_import_proposals(&vault, "07-Concepts").unwrap();
    assert_eq!(props.len(), 1);
    assert_eq!(props[0].record_id.as_deref(), Some("note-001"));
    assert_eq!(props[0].scope.as_deref(), Some("personal"));
    assert_eq!(props[0].expected_revision, Some(1));
    assert!(props[0].requires_owner_review);
    assert!(!props[0].conflict_with_sqlite);

    // Repeat import is idempotent and still review-only.
    let props2 = scan_obsidian_import_proposals(&vault, "07-Concepts").unwrap();
    assert_eq!(props2.len(), 1);
    assert_eq!(props2[0].record_id, props[0].record_id);

    // Generated metadata change only (re-export with bumped revision, same body) on the
    // untouched note produces no proposal.
    let mut rec2b = rec2.clone();
    rec2b.revision = 2;
    let r2 = export_records_to_obsidian_vault(&vault, &scopes(), &[rec2b]).unwrap();
    assert_eq!(r2.exported_count, 1);
    let props3 = scan_obsidian_import_proposals(&vault, "07-Concepts").unwrap();
    assert_eq!(props3.len(), 1);
    assert_eq!(props3[0].record_id.as_deref(), Some("note-001"));
}

#[test]
fn baseline_scan_flags_conflict_rejects_deleted_and_cross_scope() {
    let dir = tempdir().unwrap();
    let vault = dir.path().join("vault");
    let rec1 = record("note-001", "personal", 1, "Alpha body.");
    let rec2 = record("note-002", "personal", 1, "Beta body.");
    export_records_to_obsidian_vault(&vault, &scopes(), &[rec1.clone(), rec2.clone()]).unwrap();

    // Owner edits both notes.
    for id in ["note-001", "note-002"] {
        let path = vault.join(format!("07-Concepts/{id}.md"));
        let md = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{md}\nOwner edit.\n")).unwrap();
    }

    // Baseline: note-001 advanced to revision 2 in SQLite (concurrent edit);
    // note-002 absent (deleted in SQLite); note-001 scope is personal.
    let mut base = BTreeMap::new();
    base.insert(
        "note-001".to_string(),
        ObsidianImportBaseline {
            record_id: "note-001".into(),
            scope: "personal".into(),
            revision: 2,
        },
    );
    let report =
        scan_obsidian_import_proposals_with_baseline(&vault, "07-Concepts", Some(&base), None)
            .unwrap();
    assert_eq!(report.proposals.len(), 1);
    assert_eq!(report.proposals[0].record_id.as_deref(), Some("note-001"));
    assert!(report.proposals[0].conflict_with_sqlite);
    assert_eq!(report.rejected.len(), 1);
    assert_eq!(report.rejected[0].record_id.as_deref(), Some("note-002"));
    assert!(report.rejected[0].reason.contains("record_not_in_sqlite"));

    // Cross-scope: same file, but SQLite says the record lives in another scope.
    let mut base2 = BTreeMap::new();
    base2.insert(
        "note-001".to_string(),
        ObsidianImportBaseline {
            record_id: "note-001".into(),
            scope: "work".into(),
            revision: 1,
        },
    );
    base2.insert(
        "note-002".to_string(),
        ObsidianImportBaseline {
            record_id: "note-002".into(),
            scope: "personal".into(),
            revision: 1,
        },
    );
    let report2 =
        scan_obsidian_import_proposals_with_baseline(&vault, "07-Concepts", Some(&base2), None)
            .unwrap();
    assert_eq!(report2.proposals.len(), 1);
    assert_eq!(report2.proposals[0].record_id.as_deref(), Some("note-002"));
    assert_eq!(report2.rejected.len(), 1);
    assert_eq!(report2.rejected[0].record_id.as_deref(), Some("note-001"));
    assert!(report2.rejected[0].reason.contains("cross_scope"));
}
