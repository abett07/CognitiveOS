//! CLOSE-04 acceptance tests:
//! - Explicit versioned schema v16 migration (`0016_asda_durable_state.sql`)
//! - Safe v15 -> v16 migration from legacy lazy-DDL `asda_registry_snapshots`
//! - Compare-and-swap (CAS) revisioning on `asda_registry_state`
//! - Immutable `(gap_id, originating_task_id, scope)` identity on `asda_capability_gaps`

use cognitive_cognition::skill_acquisition::{
    CandidateAssessment, CapabilityGapKind, CapabilityGapRecord, SkillAcquisitionRegistry,
    SkillLifecycleState, UntrustedContentScan,
};
use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_memory::DurableStore;

fn make_candidate(id: &str, capability_name: &str, payload: &[u8]) -> CandidateAssessment {
    CandidateAssessment {
        candidate_id: id.to_string(),
        capability_name: capability_name.to_string(),
        version: "1.0.0".to_string(),
        origin: "declarative_rust_skill".to_string(),
        source_url: format!("https://docs.rs/cognitive-skill/{capability_name}/1.0.0"),
        requires_llm_at_runtime: false,
        arm64_compatible: true,
        x86_64_compatible: true,
        license: "Apache-2.0".to_string(),
        declared_permissions: vec!["fs.sandbox.write".to_string()],
        untrusted_scan: UntrustedContentScan::default(),
        independent_eval_passed: false,
        artifact_digest_sha256: sha256_hex(payload),
        artifact_content_json: None,
        state: SkillLifecycleState::Researched,
        rejection_reason: None,
    }
}

fn make_gap(gap_id: &str, task_id: &str, scope: &str, now_ms: i64) -> CapabilityGapRecord {
    CapabilityGapRecord {
        gap_id: gap_id.to_string(),
        originating_task_id: task_id.to_string(),
        scope: scope.to_string(),
        requested_capability: "table_to_xlsx_extractor".to_string(),
        gap_kind: CapabilityGapKind::Skill,
        already_satisfied_by: None,
        checked_sources: vec!["local_tools".to_string()],
        eligible_for_research: true,
        denial_reason: None,
        created_at_ms: now_ms,
    }
}

#[test]
fn close04_fresh_db_reaches_schema_v16_with_explicit_asda_tables() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let db_path = tmp.path().join("fresh_v16.sqlite3");

    let store =
        DurableStore::open_up_to_version(&db_path, 16).expect("open fresh v16 store");
    assert_eq!(
        store
            .current_schema_version()
            .expect("query schema version"),
        16
    );
    assert!(store
        .asda_table_exists("asda_registry_state")
        .expect("check asda_registry_state"));
    assert!(store
        .asda_table_exists("asda_capability_gaps")
        .expect("check asda_capability_gaps"));
    assert!(!store
        .asda_table_exists("asda_registry_snapshots")
        .expect("legacy table must not exist"));

    let (rev, reg) = store
        .load_asda_registry_with_revision()
        .expect("load empty registry with revision");
    assert_eq!(rev, 0);
    assert_eq!(reg.candidate_count(), 0);
}

#[test]
fn close04_v15_with_legacy_asda_snapshots_migrates_to_v16_preserving_checkpoint() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let db_path = tmp.path().join("legacy_v15.sqlite3");
    let now_ms = 1_770_000_100_000_i64;
    let payload = b"legacy-v15-table-to-xlsx-payload";
    let expected_digest = sha256_hex(payload);

    let mut expected_registry = SkillAcquisitionRegistry::new();
    let cand_id = expected_registry
        .quarantine_candidate(make_candidate(
            "cand-legacy-v15",
            "table_to_xlsx_extractor",
            payload,
        ))
        .expect("quarantine candidate");
    expected_registry
        .record_independent_verification(&cand_id, true, "verified in v15")
        .expect("verify candidate");
    expected_registry
        .authorize_and_activate(&cand_id, &expected_digest, false)
        .expect("activate candidate");
    let expected_json = expected_registry
        .to_checkpoint_json()
        .expect("serialize expected registry");

    // Create a v15 database containing the legacy lazy-DDL `asda_registry_snapshots` table.
    {
        let v15 = DurableStore::open_up_to_version(&db_path, 15).expect("open v15 store");
        assert_eq!(v15.current_schema_version().expect("v15 schema"), 15);
        v15.seed_legacy_v15_asda_snapshot(&expected_json, now_ms)
            .expect("seed legacy v15 snapshot");
        assert!(v15
            .asda_table_exists("asda_registry_snapshots")
            .expect("legacy table exists at v15"));
    }

    // Reopen at latest (v16): must migrate row to `asda_registry_state` at revision 1 and drop legacy table.
    let v16 = DurableStore::open_up_to_version(&db_path, 16).expect("upgrade v15 to v16");
    assert_eq!(v16.current_schema_version().expect("v16 schema"), 16);
    assert!(v16
        .asda_table_exists("asda_registry_state")
        .expect("asda_registry_state exists"));
    assert!(!v16
        .asda_table_exists("asda_registry_snapshots")
        .expect("legacy table must be dropped"));

    let (rev, migrated_registry) = v16
        .load_asda_registry_with_revision()
        .expect("load migrated registry");
    assert_eq!(rev, 1);
    assert_eq!(
        migrated_registry
            .to_checkpoint_json()
            .expect("serialize migrated registry"),
        expected_json
    );
}

#[test]
fn close04_cas_revisioning_rejects_stale_writer() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let db_path = tmp.path().join("cas_v16.sqlite3");
    let now_ms = 1_770_000_200_000_i64;

    let store_a = DurableStore::open(&db_path).expect("open store A");
    let store_b = DurableStore::open(&db_path).expect("open store B");

    // Initial CAS insert from rev 0 -> rev 1.
    let mut reg_v1 = SkillAcquisitionRegistry::new();
    reg_v1
        .quarantine_candidate(make_candidate("cand-1", "cap_one", b"payload-1"))
        .expect("quarantine cand-1");
    let rev1 = store_a
        .save_asda_registry_cas(0, &reg_v1, now_ms)
        .expect("initial CAS save 0 -> 1");
    assert_eq!(rev1, 1);

    // Duplicate insert with expected_revision = 0 must fail closed.
    let dup_zero_err = store_b
        .save_asda_registry_cas(0, &reg_v1, now_ms + 1)
        .expect_err("expected_revision 0 must fail when row already exists");
    assert_eq!(
        dup_zero_err,
        ContractError::InvalidState("asda_registry_revision_conflict".to_string())
    );

    // Two concurrent readers load revision 1.
    let (rev_a, mut reg_a) = store_a
        .load_asda_registry_with_revision()
        .expect("reader A loads rev 1");
    let (rev_b, mut reg_b) = store_b
        .load_asda_registry_with_revision()
        .expect("reader B loads rev 1");
    assert_eq!(rev_a, 1);
    assert_eq!(rev_b, 1);

    // Writer A mutates and commits CAS 1 -> 2.
    reg_a
        .quarantine_candidate(make_candidate("cand-a", "cap_a", b"payload-a"))
        .expect("quarantine cand-a");
    let rev2 = store_a
        .save_asda_registry_cas(rev_a, &reg_a, now_ms + 10)
        .expect("writer A CAS 1 -> 2 succeeds");
    assert_eq!(rev2, 2);

    // Writer B tries to commit with stale expected_revision = 1 -> fails closed.
    reg_b
        .quarantine_candidate(make_candidate("cand-b", "cap_b", b"payload-b"))
        .expect("quarantine cand-b");
    let stale_err = store_b
        .save_asda_registry_cas(rev_b, &reg_b, now_ms + 20)
        .expect_err("stale writer B must fail closed");
    assert_eq!(
        stale_err,
        ContractError::InvalidState("asda_registry_revision_conflict".to_string())
    );

    // Persisted state remains Writer A's revision 2.
    let (final_rev, final_reg) = store_a
        .load_asda_registry_with_revision()
        .expect("reload final registry");
    assert_eq!(final_rev, 2);
    assert_eq!(final_reg.candidate_count(), 2);
}

#[test]
fn close04_capability_gap_identity_is_immutable() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let db_path = tmp.path().join("gap_identity_v16.sqlite3");
    let now_ms = 1_770_000_300_000_i64;

    let store = DurableStore::open(&db_path).expect("open store");

    let gap_a = make_gap("gap-1", "task-A", "scope-A", now_ms);
    store
        .record_capability_gap_durable(&gap_a)
        .expect("initial gap-1 record succeeds");

    // Idempotent re-recording with identical (gap_id, originating_task_id, scope) succeeds.
    store
        .record_capability_gap_durable(&gap_a)
        .expect("idempotent re-record with identical identity succeeds");

    // Re-recording gap-1 with a different originating_task_id fails closed.
    let diff_task = make_gap("gap-1", "task-B", "scope-A", now_ms + 10);
    let err_task = store
        .record_capability_gap_durable(&diff_task)
        .expect_err("re-binding originating_task_id must fail closed");
    assert_eq!(
        err_task,
        ContractError::PolicyDenied {
            reason: "asda_gap_identity_immutable".to_string(),
        }
    );

    // Re-recording gap-1 with a different scope fails closed.
    let diff_scope = make_gap("gap-1", "task-A", "scope-B", now_ms + 20);
    let err_scope = store
        .record_capability_gap_durable(&diff_scope)
        .expect_err("re-binding scope must fail closed");
    assert_eq!(
        err_scope,
        ContractError::PolicyDenied {
            reason: "asda_gap_identity_immutable".to_string(),
        }
    );

    // Original row remains intact.
    let stored = store
        .list_capability_gaps_durable(None)
        .expect("list stored gaps");
    assert_eq!(stored, vec![gap_a]);
}

#[test]
fn close04_v15_without_legacy_asda_tables_migrates_cleanly_to_v16() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let db_path = tmp.path().join("clean_v15.sqlite3");

    {
        let v15 = DurableStore::open_up_to_version(&db_path, 15).expect("open v15 store");
        assert_eq!(v15.current_schema_version().expect("v15 schema"), 15);
        assert!(!v15
            .asda_table_exists("asda_registry_snapshots")
            .expect("no legacy snapshots at v15"));
        assert!(!v15
            .asda_table_exists("asda_registry_state")
            .expect("no v16 state at v15"));
    }

    let v16 = DurableStore::open_up_to_version(&db_path, 16).expect("upgrade clean v15 to v16");
    assert_eq!(v16.current_schema_version().expect("v16 schema"), 16);
    assert!(v16
        .asda_table_exists("asda_registry_state")
        .expect("asda_registry_state exists"));
    assert!(v16
        .asda_table_exists("asda_capability_gaps")
        .expect("asda_capability_gaps exists"));
    assert!(!v16
        .asda_table_exists("asda_registry_snapshots")
        .expect("legacy table absent"));
    let (rev, reg) = v16
        .load_asda_registry_with_revision()
        .expect("load empty registry");
    assert_eq!(rev, 0);
    assert_eq!(reg.candidate_count(), 0);
}
