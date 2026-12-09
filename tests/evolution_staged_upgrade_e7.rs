//! Phase E7: Protected Staged Self-Upgrade, Encrypted Pre-Upgrade Backup Verification,
//! Power-Loss Recovery, and Schema/Deletion-Watermark Rollback Guards (`EVO-T22`, `T29`, `T30`, `T31`).

use cognitive_engineering::staged_upgrade::{
    recover_interrupted_stage, rollback_to_last_known_good, stage_and_activate_release,
    ActiveReleaseState, StagedPhase, UpgradeCandidateManifest,
};
use cognitive_os::contracts::{sha256_hex, ContractError, SubmitGoalRequest};
use cognitive_os::memory::encrypted_backup::{export_encrypted_backup, restore_encrypted_backup};
use cognitive_os::memory::DurableStore;
use tempfile::TempDir;

const BACKUP_PASSPHRASE: &str = "cogos-e7-staged-upgrade-backup-passphrase-2026!";

fn seed_state(dir: &TempDir) -> (std::path::PathBuf, DurableStore) {
    let db_path = dir.path().join("controller.db");
    let mut store = DurableStore::open(&db_path).expect("open store");
    store
        .submit_goal(
            &SubmitGoalRequest {
                request_id: "req-e7-seed".into(),
                owner: "owner".into(),
                scope: "personal".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/e7.txt".into(),
                input_bytes: b"Seed durable state before staged upgrade".to_vec(),
                priority: 50,
            },
            1_000,
        )
        .expect("seed goal");

    let state_path = dir.path().join("staging/release_state.json");
    let initial = ActiveReleaseState {
        active_release_id: "rel-v1.0".into(),
        active_artifact_path: "/opt/cogos/v1.0/cognitive-controller".into(),
        active_schema_version: 13,
        deletion_watermark_ms: 1_000,
        last_known_good_release_id: None,
        last_known_good_artifact_path: None,
        last_known_good_schema_version: None,
        last_known_good_deletion_watermark_ms: None,
        last_verified_backup_sha256: None,
        staged_phase: StagedPhase::Idle,
        status_note: "baseline".into(),
    };
    initial.save_atomic(&state_path).expect("save initial");
    (state_path, store)
}

#[test]
fn e7_staged_upgrade_blocks_tamper_survives_power_loss_rolls_back_regression_and_blocks_unsafe_downgrade() {
    let dir = TempDir::new().expect("tempdir");
    let (state_path, store) = seed_state(&dir);
    let staging_root = dir.path().join("staging");

    let good_bin = dir.path().join("candidate-v1.1.bin");
    std::fs::write(&good_bin, b"ELF-SYNTHETIC-COGNITIVE-CONTROLLER-V1.1").expect("write bin");
    let good_sha = sha256_hex(b"ELF-SYNTHETIC-COGNITIVE-CONTROLLER-V1.1");

    // 1. EVO-T22: Tampered artifact hash fails closed before staging
    let tampered = UpgradeCandidateManifest {
        release_id: "rel-v1.1-tampered".into(),
        artifact_path: good_bin.clone(),
        expected_sha256: "0000000000000000000000000000000000000000000000000000000000000000".into(),
        approved_digest_sha256: "0000000000000000000000000000000000000000000000000000000000000000"
            .into(),
        target_schema_version: 13,
        approval_expires_at_ms: 9_999_999_999_999,
    };
    let err = stage_and_activate_release(
        &state_path,
        &staging_root,
        &tampered,
        2_000,
        false,
        true,
        |_| Ok("unused".into()),
    )
    .unwrap_err();
    assert!(matches!(err, ContractError::PolicyDenied { .. }));
    assert_eq!(
        ActiveReleaseState::load(&state_path).unwrap().active_release_id,
        "rel-v1.0"
    );

    // Helper closure performing real ChaCha20-Poly1305 encrypted backup + isolated restore check
    let backup_verifier = |backup_path: &std::path::Path| -> Result<String, ContractError> {
        let man = export_encrypted_backup(&store, backup_path, BACKUP_PASSPHRASE)?;
        let verify_dir = TempDir::new().map_err(|e| ContractError::Storage(e.to_string()))?;
        let verify_db = verify_dir.path().join("restored_verify.db");
        let rep = restore_encrypted_backup(backup_path, &verify_db, BACKUP_PASSPHRASE)?;
        assert!(rep.sqlite_integrity_ok);
        Ok(man.ciphertext_sha256)
    };

    // 2. EVO-T29: Simulated power loss after staging -> recover_interrupted_stage enters MaintenanceMode
    let cand_v11 = UpgradeCandidateManifest {
        release_id: "rel-v1.1".into(),
        artifact_path: good_bin.clone(),
        expected_sha256: good_sha.clone(),
        approved_digest_sha256: good_sha.clone(),
        target_schema_version: 13,
        approval_expires_at_ms: 9_999_999_999_999,
    };
    let power_loss = stage_and_activate_release(
        &state_path,
        &staging_root,
        &cand_v11,
        2_500,
        true,
        true,
        backup_verifier,
    )
    .expect("stage with power loss");
    assert_eq!(power_loss.state.staged_phase, StagedPhase::Staged);
    assert_eq!(power_loss.state.active_release_id, "rel-v1.0");

    let recovered = recover_interrupted_stage(&state_path).expect("recover interrupted");
    assert_eq!(recovered.staged_phase, StagedPhase::MaintenanceMode);
    assert_eq!(recovered.active_release_id, "rel-v1.0");

    // 3. EVO-T30: Post-activation health regression -> automatic protected rollback to rel-v1.0
    let regressed = stage_and_activate_release(
        &state_path,
        &staging_root,
        &cand_v11,
        3_000,
        false,
        false, // health probe FAILS
        backup_verifier,
    )
    .expect("stage with health failure");
    assert!(regressed.rolled_back);
    assert_eq!(regressed.state.staged_phase, StagedPhase::RolledBack);
    assert_eq!(regressed.state.active_release_id, "rel-v1.0");

    // 4. Happy-path activation of rel-v1.2 with schema v14
    let cand_v12 = UpgradeCandidateManifest {
        release_id: "rel-v1.2".into(),
        artifact_path: good_bin,
        expected_sha256: good_sha.clone(),
        approved_digest_sha256: good_sha,
        target_schema_version: 14,
        approval_expires_at_ms: 9_999_999_999_999,
    };
    let ok = stage_and_activate_release(
        &state_path,
        &staging_root,
        &cand_v12,
        4_000,
        false,
        true,
        backup_verifier,
    )
    .expect("activate v1.2");
    assert!(!ok.rolled_back);
    assert_eq!(ok.state.staged_phase, StagedPhase::Activated);
    assert_eq!(ok.state.active_release_id, "rel-v1.2");
    assert_eq!(ok.state.active_schema_version, 14);

    // 5. EVO-T31: Unsafe rollback refused when schema advanced (v14 -> v13) OR deletion watermark advanced
    let schema_err =
        rollback_to_last_known_good(&state_path, 14, 1_000, "operator_test").unwrap_err();
    assert!(matches!(schema_err, ContractError::PolicyDenied { .. }));
    assert_eq!(
        ActiveReleaseState::load(&state_path).unwrap().staged_phase,
        StagedPhase::MaintenanceMode
    );

    let wm_err =
        rollback_to_last_known_good(&state_path, 13, 5_000, "operator_test_wm").unwrap_err();
    assert!(matches!(wm_err, ContractError::PolicyDenied { .. }));
}
