//! ASDA11 — Acquisition Restart-Recovery, Mid-Acquisition Global Pause,
//! Suspension/Revocation/Rollback, and Zero-Network / Zero-LLM Offline Durability (§25).

use cognitive_cognition::skill_acquisition::{
    detect_capability_gap, CandidateAssessment, CapabilityInventory, SkillAcquisitionRegistry,
    SkillLifecycleState, UntrustedContentScan,
};
use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_inference::{InferenceBackend, NoLlmInferenceBackend};
use cognitive_tools::asda_vertical_slice::{
    build_valid_xlsx_from_rows, extract_pipe_or_csv_table, verify_xlsx_with_def004,
};

fn make_clean_candidate(
    id: &str,
    capability: &str,
    version: &str,
    payload: &[u8],
) -> CandidateAssessment {
    CandidateAssessment {
        candidate_id: id.to_string(),
        capability_name: capability.to_string(),
        version: version.to_string(),
        origin: "declarative_rust_skill".to_string(),
        source_url: "https://docs.rs/cognitive-skill/latest".to_string(),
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
fn asda11_restart_recovery_mid_acquisition_preserves_state_and_digest() {
    let mut reg = SkillAcquisitionRegistry::new();
    let cand = make_clean_candidate(
        "cand-xlsx-recover-v1",
        "table_to_xlsx_extractor",
        "1.0.0",
        b"deterministic-xlsx-skill-v1",
    );
    let expected_digest = cand.artifact_digest_sha256.clone();

    // 1. Quarantine candidate, then simulate crash/restart before verification.
    reg.quarantine_candidate(cand).expect("quarantine candidate");
    assert_eq!(reg.candidate_count(), 1);
    assert_eq!(
        reg.get_candidate("cand-xlsx-recover-v1").unwrap().state,
        SkillLifecycleState::Quarantined
    );

    let checkpoint_after_quarantine = reg
        .to_checkpoint_json()
        .expect("serialize checkpoint after quarantine");

    // 2. Simulate process restart from JSON checkpoint.
    let mut restored = SkillAcquisitionRegistry::from_checkpoint_json(&checkpoint_after_quarantine)
        .expect("restore registry after quarantine");
    assert_eq!(restored.candidate_count(), 1);
    let restored_cand = restored
        .get_candidate("cand-xlsx-recover-v1")
        .expect("quarantined candidate preserved across restart");
    assert_eq!(restored_cand.state, SkillLifecycleState::Quarantined);
    assert_eq!(restored_cand.artifact_digest_sha256, expected_digest);
    assert!(restored.active_skill("table_to_xlsx_extractor").is_none());

    // 3. Complete independent verification, checkpoint again before activation, and restart again.
    restored
        .record_independent_verification(
            "cand-xlsx-recover-v1",
            true,
            "held-out DEF-004 fixture passed",
        )
        .expect("independent verification");
    let checkpoint_after_verify = restored
        .to_checkpoint_json()
        .expect("serialize checkpoint after verification");

    let mut restored_verified =
        SkillAcquisitionRegistry::from_checkpoint_json(&checkpoint_after_verify)
            .expect("restore registry after verification");
    assert_eq!(restored_verified.candidate_count(), 1);
    assert_eq!(
        restored_verified
            .get_candidate("cand-xlsx-recover-v1")
            .unwrap()
            .state,
        SkillLifecycleState::Verified
    );

    // 4. Activate with exact digest and confirm exact digest + zero duplicate candidates.
    let activated_id = restored_verified
        .authorize_and_activate("cand-xlsx-recover-v1", &expected_digest, false)
        .expect("activate after restart recovery");
    assert_eq!(activated_id, "cand-xlsx-recover-v1");
    assert_eq!(restored_verified.candidate_count(), 1);

    let active = restored_verified
        .active_skill("table_to_xlsx_extractor")
        .expect("active skill present");
    assert_eq!(active.candidate_id, "cand-xlsx-recover-v1");
    assert_eq!(active.artifact_digest_sha256, expected_digest);
    assert_eq!(active.state, SkillLifecycleState::Active);

    // 5. Malformed checkpoint fails closed.
    assert!(matches!(
        SkillAcquisitionRegistry::from_checkpoint_json("{not-valid-json"),
        Err(ContractError::Serialization(_))
    ));
}

#[test]
fn asda11_mid_acquisition_global_pause_fails_closed_then_resumes() {
    let mut reg = SkillAcquisitionRegistry::new();

    // Activate v1 first so we also prove active registry remains untouched on paused v2 activation.
    let v1 = make_clean_candidate("cand-v1", "ics_parser", "1.0.0", b"ics-parser-v1");
    let v1_digest = v1.artifact_digest_sha256.clone();
    reg.quarantine_candidate(v1).unwrap();
    reg.record_independent_verification("cand-v1", true, "v1 passed")
        .unwrap();
    reg.authorize_and_activate("cand-v1", &v1_digest, false)
        .unwrap();

    // Prepare verified v2 candidate.
    let v2 = make_clean_candidate("cand-v2", "ics_parser", "2.0.0", b"ics-parser-v2");
    let v2_digest = v2.artifact_digest_sha256.clone();
    reg.quarantine_candidate(v2).unwrap();
    reg.record_independent_verification("cand-v2", true, "v2 passed")
        .unwrap();

    // Global pause active -> authorize_and_activate fails closed and leaves active registry unchanged.
    let paused_err = reg
        .authorize_and_activate("cand-v2", &v2_digest, true)
        .expect_err("global pause must block activation");
    assert!(
        matches!(paused_err, ContractError::GlobalPauseActive { .. }),
        "expected GlobalPauseActive, got {paused_err:?}"
    );
    assert_eq!(
        reg.active_skill("ics_parser").unwrap().candidate_id,
        "cand-v1",
        "active skill must remain unchanged while paused"
    );
    assert_eq!(
        reg.get_candidate("cand-v2").unwrap().state,
        SkillLifecycleState::Verified
    );

    // Once unpaused, activation succeeds.
    let activated = reg
        .authorize_and_activate("cand-v2", &v2_digest, false)
        .expect("activation succeeds once global pause is lifted");
    assert_eq!(activated, "cand-v2");
    assert_eq!(
        reg.active_skill("ics_parser").unwrap().candidate_id,
        "cand-v2"
    );
}

#[test]
fn asda11_suspension_rollback_and_revocation_security_lifecycle() {
    let mut reg = SkillAcquisitionRegistry::new();

    // 1. Activate v1, then upgrade to v2.
    let v1 = make_clean_candidate("cand-sec-v1", "csv_normalizer", "1.0.0", b"csv-norm-v1");
    let v1_digest = v1.artifact_digest_sha256.clone();
    reg.quarantine_candidate(v1).unwrap();
    reg.record_independent_verification("cand-sec-v1", true, "v1 verified")
        .unwrap();
    reg.authorize_and_activate("cand-sec-v1", &v1_digest, false)
        .unwrap();

    let v2 = make_clean_candidate("cand-sec-v2", "csv_normalizer", "2.0.0", b"csv-norm-v2");
    let v2_digest = v2.artifact_digest_sha256.clone();
    reg.quarantine_candidate(v2).unwrap();
    reg.record_independent_verification("cand-sec-v2", true, "v2 verified")
        .unwrap();
    reg.authorize_and_activate("cand-sec-v2", &v2_digest, false)
        .unwrap();
    assert_eq!(
        reg.active_skill("csv_normalizer").unwrap().candidate_id,
        "cand-sec-v2"
    );

    // 2. Suspend v2 -> transitions to Suspended, removes active skill, records reason.
    let suspended_id = reg
        .suspend_skill("csv_normalizer", "operator_maintenance_window")
        .expect("suspend active v2");
    assert_eq!(suspended_id, "cand-sec-v2");
    assert!(reg.active_skill("csv_normalizer").is_none());
    let v2_after_suspend = reg.get_candidate("cand-sec-v2").unwrap();
    assert_eq!(v2_after_suspend.state, SkillLifecycleState::Suspended);
    assert_eq!(
        v2_after_suspend.rejection_reason.as_deref(),
        Some("operator_maintenance_window")
    );

    // 3. Roll back to v1 while v2 is suspended.
    let rolled_back_to = reg
        .rollback_skill("csv_normalizer")
        .expect("rollback restores v1");
    assert_eq!(rolled_back_to, "cand-sec-v1");
    assert_eq!(
        reg.active_skill("csv_normalizer").unwrap().candidate_id,
        "cand-sec-v1"
    );
    assert_eq!(
        reg.get_candidate("cand-sec-v1").unwrap().state,
        SkillLifecycleState::Active
    );

    // 4. Revoke v1 for security -> transitions to Revoked, clears active + rollback pointer.
    let revoked_id = reg
        .revoke_skill("csv_normalizer", "cve_security_advisory")
        .expect("revoke active v1");
    assert_eq!(revoked_id, "cand-sec-v1");
    assert!(reg.active_skill("csv_normalizer").is_none());
    let v1_after_revoke = reg.get_candidate("cand-sec-v1").unwrap();
    assert_eq!(v1_after_revoke.state, SkillLifecycleState::Revoked);
    assert!(!v1_after_revoke.independent_eval_passed);
    assert_eq!(
        v1_after_revoke.rejection_reason.as_deref(),
        Some("cve_security_advisory")
    );

    // Rollback pointer was cleared on revocation.
    assert!(matches!(
        reg.rollback_skill("csv_normalizer"),
        Err(ContractError::NotFound(_))
    ));

    // 5. Revoked skill CANNOT be re-activated or directly re-verified without fresh acquisition.
    assert!(matches!(
        reg.authorize_and_activate("cand-sec-v1", &v1_digest, false),
        Err(ContractError::PolicyDenied { .. })
    ));
    assert!(matches!(
        reg.record_independent_verification("cand-sec-v1", true, "bypass attempt"),
        Err(ContractError::PolicyDenied { .. })
    ));

    // Fresh patched candidate v3 going through full quarantine -> verify -> activate succeeds.
    let v3 = make_clean_candidate("cand-sec-v3", "csv_normalizer", "3.0.0", b"csv-norm-v3-patched");
    let v3_digest = v3.artifact_digest_sha256.clone();
    reg.quarantine_candidate(v3).unwrap();
    reg.record_independent_verification("cand-sec-v3", true, "patched v3 verified")
        .unwrap();
    reg.authorize_and_activate("cand-sec-v3", &v3_digest, false)
        .unwrap();
    assert_eq!(
        reg.active_skill("csv_normalizer").unwrap().candidate_id,
        "cand-sec-v3"
    );
}

#[test]
fn asda11_zero_network_zero_llm_offline_durability_after_checkpoint_restore() {
    // 1. Acquire and activate a deterministic, LLM-independent skill, then persist checkpoint.
    let mut reg = SkillAcquisitionRegistry::new();
    let cand = make_clean_candidate(
        "cand-offline-xlsx-v1",
        "table_to_xlsx_extractor",
        "1.0.0",
        b"offline-xlsx-skill-v1",
    );
    let digest = cand.artifact_digest_sha256.clone();
    reg.quarantine_candidate(cand).unwrap();
    reg.record_independent_verification("cand-offline-xlsx-v1", true, "offline suite passed")
        .unwrap();
    reg.authorize_and_activate("cand-offline-xlsx-v1", &digest, false)
        .unwrap();

    let checkpoint = reg.to_checkpoint_json().expect("persist active checkpoint");

    // 2. Simulate offline restart with NoLlmInferenceBackend and zero network access.
    let no_llm = NoLlmInferenceBackend;
    assert!(matches!(
        no_llm.complete_structured_note("offline-check", None),
        Err(ContractError::PolicyDenied { .. })
    ));

    let restored = SkillAcquisitionRegistry::from_checkpoint_json(&checkpoint)
        .expect("restore active registry offline");
    let active = restored
        .active_skill("table_to_xlsx_extractor")
        .expect("active skill durable across restart");
    assert!(!active.requires_llm_at_runtime);
    assert_eq!(active.artifact_digest_sha256, digest);

    // 3. Restored active skill satisfies detect_capability_gap without triggering research.
    let mut inventory = CapabilityInventory::default();
    inventory
        .active_skills
        .insert(active.capability_name.clone());
    inventory
        .granted_permissions
        .insert("fs.sandbox.write".to_string());

    let gap = detect_capability_gap(
        "task-offline-001",
        "ops.local",
        "table_to_xlsx_extractor",
        Some("fs.sandbox.write"),
        &inventory,
        false,
        1_796_910_000_000,
    );
    assert_eq!(
        gap.already_satisfied_by.as_deref(),
        Some("active_skills:table_to_xlsx_extractor")
    );
    assert!(
        !gap.eligible_for_research,
        "restored active skill must satisfy gap without triggering research"
    );

    // 4. Execute deterministically offline with zero network and zero LLM calls.
    let offline_table = "Node,Status,Errors\npi-controller,healthy,0\npi-worker,healthy,0\n";
    let rows = extract_pipe_or_csv_table(offline_table).expect("deterministic csv extraction");
    let xlsx_bytes = build_valid_xlsx_from_rows("OfflineReport", "task:task-offline-001", &rows)
        .expect("deterministic xlsx build");
    let verified = verify_xlsx_with_def004(
        &xlsx_bytes,
        &["task:task-offline-001", "pi-controller", "pi-worker", "healthy"],
    )
    .expect("independent offline xlsx verification");
    assert!(verified.recovered_cell_count >= 9);
}
