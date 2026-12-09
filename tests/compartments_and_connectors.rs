//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Increment B (T-029): Context Compartments (MEM-08) & Connector Lifecycle Manager (INT-01).

use cognitive_contracts::ContractError;
use cognitive_memory::compartments::CompartmentKind;
use cognitive_memory::{DurableStore, MemoryEntryInput};

fn seed_memory(store: &mut DurableStore, id: &str, scope: &str, text: &str, now_ms: i64) {
    store
        .insert_memory(
            &MemoryEntryInput {
                record_id: id.into(),
                memory_class: "semantic".into(),
                scope: scope.into(),
                sensitivity: "personal".into(),
                source_kind: "owner_confirmed".into(),
                source_ref: format!("manual:{id}"),
                statement: text.into(),
                confidence_bp: 10_000,
                valid_from_ms: 0,
                expires_at_ms: None,
            },
            now_ms,
        )
        .unwrap();
}

#[test]
fn context_compartments_enforce_zero_cross_scope_disclosure_and_explicit_grants() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("compartments.db");
    drop(DurableStore::open_up_to_version(&db_path, 7).unwrap());
    let mut store = DurableStore::open(&db_path).unwrap();
    assert!(store.current_schema_version().unwrap() >= 8);

    store
        .create_compartment("comp-personal", "Personal", CompartmentKind::Personal, "personal.home", 1_000)
        .unwrap();
    store
        .create_compartment("comp-career", "Career", CompartmentKind::Career, "career.private", 1_000)
        .unwrap();
    store
        .create_compartment("comp-project", "Project", CompartmentKind::Project, "projects.cog", 1_000)
        .unwrap();

    seed_memory(&mut store, "m-p", "personal.home", "Doctor appointment checklist", 1_010);
    seed_memory(&mut store, "m-c", "career.private", "Salary negotiation target secret", 1_010);
    seed_memory(&mut store, "m-r", "projects.cog", "Rust SQLite architecture notes", 1_010);

    // Zero cross-scope disclosure by default.
    let project_hits = store
        .search_compartment_memories("comp-project", "Salary", 10, 1_020)
        .unwrap();
    assert!(project_hits.is_empty(), "career record must not leak into project compartment");

    // Grant comp-project explicit read access to comp-career.
    store
        .grant_compartment_read("comp-project", "comp-career", 1_030)
        .unwrap();
    let granted_hits = store
        .search_compartment_memories("comp-project", "Salary", 10, 1_040)
        .unwrap();
    assert_eq!(granted_hits.len(), 1);
    assert_eq!(granted_hits[0].record_id, "m-c");

    // Personal compartment still cannot see career compartment (directional grant).
    assert!(store
        .search_compartment_memories("comp-personal", "Salary", 10, 1_050)
        .unwrap()
        .is_empty());

    // Revoke grant -> immediately re-isolates.
    store
        .revoke_compartment_read("comp-project", "comp-career")
        .unwrap();
    assert!(store
        .search_compartment_memories("comp-project", "Salary", 10, 1_060)
        .unwrap()
        .is_empty());
}

#[test]
fn connector_lifecycle_starts_disabled_tracks_health_and_wipes_token_on_revoke() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = DurableStore::open(&temp.path().join("connectors.db")).unwrap();

    let installed = store
        .install_connector(
            "conn-local-notes",
            "local_fs",
            "Obsidian Vault",
            &["notes.local".into()],
            Some("secret-token-ref-1"),
            2_000,
        )
        .unwrap();
    assert!(!installed.enabled, "newly installed connector must start disabled");
    assert!(!installed.revoked);
    assert!(installed.token_present);

    let enabled = store
        .set_connector_enabled("conn-local-notes", true, 2_010)
        .unwrap();
    assert!(enabled.enabled);

    let healthy = store
        .record_connector_health("conn-local-notes", "ok", 2_020)
        .unwrap();
    assert_eq!(healthy.last_health_status.as_deref(), Some("ok"));

    let revoked = store.revoke_connector("conn-local-notes", 2_030).unwrap();
    assert!(!revoked.enabled);
    assert!(revoked.revoked);
    assert!(!revoked.token_present, "revoke must scrub stored token reference");

    let err = store
        .set_connector_enabled("conn-local-notes", true, 2_040)
        .expect_err("revoked connector must stay disabled");
    assert!(matches!(err, ContractError::PolicyDenied { .. }));
}
