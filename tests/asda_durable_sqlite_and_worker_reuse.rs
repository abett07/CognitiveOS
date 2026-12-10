//! Durable SQLite ASDA persistence (§8) and `WorkerRuntime` automatic acquired-skill reuse (§9).

use std::collections::BTreeSet;

use cognitive_cognition::skill_acquisition::{
    detect_capability_gap, CandidateAssessment, CapabilityGapKind, CapabilityInventory,
    SkillAcquisitionRegistry, SkillLifecycleState, UntrustedContentScan,
};
use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_inference::{InferenceBackend, NoLlmInferenceBackend};
use cognitive_memory::DurableStore;
use cognitive_tools::asda_vertical_slice::verify_xlsx_with_def004;
use cognitive_worker::{WorkerConfig, WorkerRuntime};

fn make_table_to_xlsx_candidate(payload: &[u8]) -> CandidateAssessment {
    CandidateAssessment {
        candidate_id: "cand-table-to-xlsx-v1".to_string(),
        capability_name: "table_to_xlsx_extractor".to_string(),
        version: "1.0.0".to_string(),
        origin: "declarative_rust_skill".to_string(),
        source_url: "https://docs.rs/cognitive-skill/table_to_xlsx/1.0.0".to_string(),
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

#[test]
fn asda_sqlite_persistence_restart_and_worker_offline_skill_reuse() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let db_path = tmp.path().join("asda_durable.sqlite3");
    let sandbox_root = tmp.path().join("worker_sandbox");

    let now_ms = 1_770_000_000_000_i64;
    let payload = b"deterministic-table-to-xlsx-skill-v1.0.0";
    let expected_digest = sha256_hex(payload);

    // Phase 1: Open real SQLite store, record capability gap, quarantine/verify/activate skill,
    // persist registry checkpoint, and drop DurableStore to simulate a full controller restart.
    let recorded_gap = {
        let store = DurableStore::open(&db_path).expect("open sqlite store");

        // Fresh DB returns an empty default registry without failing.
        let empty_reg = store.load_asda_registry().expect("load empty registry");
        assert_eq!(empty_reg.candidate_count(), 0);

        let mut inventory = CapabilityInventory::default();
        inventory
            .granted_permissions
            .insert("fs.sandbox.write".to_string());

        let gap = detect_capability_gap(
            "task-gap-001",
            "research-scope",
            "table_to_xlsx_extractor",
            Some("fs.sandbox.write"),
            &inventory,
            false,
            now_ms,
        );
        assert_eq!(gap.gap_kind, CapabilityGapKind::Skill);
        assert!(gap.eligible_for_research);

        store
            .record_capability_gap_durable(&gap)
            .expect("persist capability gap");

        let mut registry = SkillAcquisitionRegistry::new();
        let cand = make_table_to_xlsx_candidate(payload);
        let cand_id = registry
            .quarantine_candidate(cand)
            .expect("quarantine candidate");
        registry
            .record_independent_verification(
                &cand_id,
                true,
                "DEF-004 held-out XLSX verification passed",
            )
            .expect("verify candidate");
        registry
            .authorize_and_activate(&cand_id, &expected_digest, false)
            .expect("activate candidate");

        store
            .save_asda_registry(&registry, now_ms + 500)
            .expect("save asda registry checkpoint to sqlite");

        drop(store);
        gap
    };

    // Phase 2: Re-open brand-new DurableStore on the same SQLite file (simulated restart).
    let reopened = DurableStore::open(&db_path).expect("reopen sqlite store after restart");
    let loaded_registry = reopened
        .load_asda_registry()
        .expect("load persisted asda registry after restart");

    let gaps_in_scope = reopened
        .list_capability_gaps_durable(Some("research-scope"))
        .expect("list scoped capability gaps after restart");
    assert_eq!(gaps_in_scope, vec![recorded_gap.clone()]);

    let all_gaps = reopened
        .list_capability_gaps_durable(None)
        .expect("list all capability gaps after restart");
    assert_eq!(all_gaps, vec![recorded_gap]);

    let empty_other_scope = reopened
        .list_capability_gaps_durable(Some("unrelated-scope"))
        .expect("list unrelated scope gaps");
    assert!(empty_other_scope.is_empty());

    // Phase 3: Attach loaded registry to WorkerRuntime with NoLlmInferenceBackend and execute
    // on an unseen report -> real verified .xlsx bytes, 0 LLM calls, 0 LLM tokens.
    let no_llm = NoLlmInferenceBackend;
    assert!(matches!(
        no_llm.complete_structured_note("should never be called", None),
        Err(ContractError::PolicyDenied { .. })
    ));

    let worker = WorkerRuntime::new(WorkerConfig::new("worker-asda-1", sandbox_root.clone()), &no_llm)
        .with_asda_registry(loaded_registry.clone());

    let mut granted = BTreeSet::new();
    granted.insert("fs.sandbox.write".to_string());

    let unseen_report = "\
| Service | LatencyMs | Status |
| --- | --- | --- |
| controller | 4.2 | healthy |
| worker | 1.8 | healthy |
";

    let outcome = worker
        .execute_acquired_offline_skill(
            "table_to_xlsx_extractor",
            "task-unseen-report-002",
            unseen_report,
            &granted,
        )
        .expect("execute acquired offline skill without LLM");

    assert_eq!(outcome.capability_name, "table_to_xlsx_extractor");
    assert_eq!(outcome.version, "1.0.0");
    assert_eq!(outcome.skill_digest_sha256, expected_digest);
    assert!(
        outcome
            .backend_id
            .starts_with("asda_skill:table_to_xlsx_extractor:1.0.0:"),
        "unexpected backend_id: {}",
        outcome.backend_id
    );
    assert_eq!(outcome.llm_calls, 0);
    assert_eq!(outcome.llm_tokens_used, 0);
    assert!(outcome.verified_cells >= 9);
    assert!(outcome.output_bytes.starts_with(b"PK\x03\x04"));

    // Independently confirm the returned bytes parse cleanly via DEF-004 and hold the unseen data.
    let independent_check = verify_xlsx_with_def004(
        &outcome.output_bytes,
        &[
            "task:task-unseen-report-002",
            "Service",
            "controller",
            "4.2",
            "worker",
            "1.8",
        ],
    )
    .expect("independent DEF-004 verification on worker output");
    assert_eq!(independent_check.recovered_cell_count, outcome.verified_cells);

    // Phase 4: Missing required permission MUST fail closed with PolicyDenied.
    let empty_permissions = BTreeSet::new();
    let missing_perm_err = worker
        .execute_acquired_offline_skill(
            "table_to_xlsx_extractor",
            "task-denied-perm-003",
            unseen_report,
            &empty_permissions,
        )
        .expect_err("missing permission must fail closed");
    assert!(
        matches!(missing_perm_err, ContractError::PolicyDenied { .. }),
        "expected PolicyDenied for missing permission, got: {missing_perm_err:?}"
    );

    // Phase 5: Revoke skill, persist to SQLite, drop & reopen DB, and verify execution is blocked.
    let mut revoked_registry = loaded_registry;
    revoked_registry
        .revoke_skill("table_to_xlsx_extractor", "owner_security_revocation")
        .expect("revoke active skill");
    reopened
        .save_asda_registry(&revoked_registry, now_ms + 1_000)
        .expect("persist revoked registry to sqlite");
    drop(reopened);

    let after_revoke_store = DurableStore::open(&db_path).expect("reopen sqlite after revocation");
    let post_revoke_registry = after_revoke_store
        .load_asda_registry()
        .expect("load revoked registry after restart");
    assert!(post_revoke_registry
        .active_skill("table_to_xlsx_extractor")
        .is_none());

    let post_revoke_worker =
        WorkerRuntime::new(WorkerConfig::new("worker-asda-2", sandbox_root), &no_llm)
            .with_asda_registry(post_revoke_registry);

    let revoked_err = post_revoke_worker
        .execute_acquired_offline_skill(
            "table_to_xlsx_extractor",
            "task-after-revoke-004",
            unseen_report,
            &granted,
        )
        .expect_err("revoked skill must fail closed after sqlite reload");
    assert!(
        matches!(revoked_err, ContractError::PolicyDenied { .. }),
        "expected PolicyDenied for revoked skill, got: {revoked_err:?}"
    );
}
