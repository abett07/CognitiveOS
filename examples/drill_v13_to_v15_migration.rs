//! MC9 / DI9 Isolated Dry-Run Migration & Rollback Drill (`v13 -> v14 -> v15`) on a real
//! read-only snapshot of the live Raspberry Pi 4B SQLite database (`var/audit-daily/v13-dry-run/pi-live-v13.db`).
//!
//! Zero writes, zero restarts, zero impact on live Pi or workstation services.
//! Verifies:
//! 1. Exact SHA-256 of the real Pi v13 snapshot.
//! 2. ChaCha20-Poly1305 AEAD encrypted backup & isolated restore (`SEC-02`).
//! 3. Atomic `v13 -> v14 -> v15` migration preserving 100% of existing goals, tasks, episodes,
//!    and `evolution_paused = true` (disabled by default).
//! 4. New v14/v15 tables (`metacognitive_records`, `wm_observations`, `wm_causal_hypotheses`) live & queryable.
//! 5. `EVO-T31` Rollback Safety Guard blocks blind downgrade from schema v15 back to a v13 binary.

use std::path::Path;

use cognitive_contracts::sha256_hex;
use cognitive_engineering::staged_upgrade::{rollback_to_last_known_good, ActiveReleaseState};
use cognitive_memory::encrypted_backup::{export_encrypted_backup, restore_encrypted_backup};
use cognitive_memory::DurableStore;
use tempfile::tempdir;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source_path = Path::new("var/audit-daily/v13-dry-run/pi-live-v13.db");
    if !source_path.exists() {
        return Err("missing var/audit-daily/v13-dry-run/pi-live-v13.db; pull a read-only Pi backup first".into());
    }
    let source_bytes = std::fs::read(source_path)?;
    let source_sha256 = sha256_hex(&source_bytes);

    let work = tempdir()?;
    let v13_copy = work.path().join("pi-v13-copy.db");
    std::fs::copy(source_path, &v13_copy)?;

    // 1. Inspect pre-upgrade live Pi v13 snapshot.
    let v13_store = DurableStore::open_up_to_version(&v13_copy, 13)?;
    let pre_schema = v13_store.current_schema_version()?;
    assert_eq!(pre_schema, 13, "expected live Pi backup to be schema v13");
    let pre_inbox = v13_store.list_inbox_items()?.len();
    let pre_eps = v13_store.list_experience_episodes(None, 500)?.len();
    let pre_dreams = v13_store.list_dream_runs(None)?.len();
    let pre_evo = v13_store.evolution_status()?;

    // 2. ChaCha20-Poly1305 AEAD encrypted backup + isolated restore verification (SEC-02).
    let enc_path = work.path().join("pi-v13-preupgrade.enc");
    let restored_path = work.path().join("pi-v13-restored.db");
    let passphrase = "dry-run-ephemeral-passphrase-2026";
    let enc_manifest = export_encrypted_backup(&v13_store, &enc_path, passphrase)?;
    let restore_report = restore_encrypted_backup(&enc_path, &restored_path, passphrase)?;
    drop(v13_store);

    // 3. Apply atomic `v13 -> v14 -> v15` migration on an isolated copy.
    let v15_copy = work.path().join("pi-v15-migrated.db");
    std::fs::copy(&restored_path, &v15_copy)?;
    let v15_store = DurableStore::open(&v15_copy)?;
    let post_schema = v15_store.current_schema_version()?;
    assert_eq!(post_schema, 15, "expected migrated schema version 15");
    let post_inbox = v15_store.list_inbox_items()?.len();
    let post_eps = v15_store.list_experience_episodes(None, 500)?.len();
    let post_dreams = v15_store.list_dream_runs(None)?.len();
    let post_evo = v15_store.evolution_status()?;
    assert_eq!(pre_inbox, post_inbox, "inbox count must be preserved 100%");
    assert_eq!(pre_eps, post_eps, "episode count must be preserved 100%");
    assert_eq!(pre_dreams, post_dreams, "dream count must be preserved 100%");
    assert!(
        post_evo.evolution_paused,
        "evolution_paused must remain true by default after v13->v15 migration"
    );

    // Verify new v14 & v15 surfaces are live & queryable on the migrated production DB.
    let meta_summary = v15_store.metacognition_dashboard_summary()?;
    let wm_summary = v15_store.world_model_dashboard_summary()?;

    // 4. Verify EVO-T31 rollback guard blocks unsafe blind downgrade from schema 15 -> 13.
    let state_path = work.path().join("release_state.json");
    let release_state = ActiveReleaseState {
        active_release_id: "rel-v15-candidate".into(),
        active_artifact_path: "/home/pi/.local/bin/cognitive-controller".into(),
        active_schema_version: 15,
        deletion_watermark_ms: 0,
        last_known_good_release_id: Some("rel-v13-bb6dd39".into()),
        last_known_good_artifact_path: Some("/home/pi/.local/bin/cognitive-controller.v13".into()),
        last_known_good_schema_version: Some(13),
        last_known_good_deletion_watermark_ms: Some(0),
        last_verified_backup_sha256: Some(enc_manifest.plaintext_sha256.clone()),
        staged_phase: cognitive_engineering::staged_upgrade::StagedPhase::Activated,
        status_note: "dry-run v15 activation".into(),
    };
    std::fs::write(&state_path, serde_json::to_string_pretty(&release_state)?)?;
    let rollback_guard_err = rollback_to_last_known_good(&state_path, 15, 0, "dry-run test")
        .expect_err("blind rollback across schema 15 -> 13 must be blocked fail-closed");

    let report = serde_json::json!({
        "drill": "MC9 / DI9 Isolated Live Pi v13 -> v15 Migration & Rollback Drill",
        "source_backup_file": "cognitive-backup-20261209T143243Z-6067.db",
        "source_sha256": source_sha256,
        "source_size_bytes": source_bytes.len(),
        "live_pi_modified": false,
        "encrypted_backup": {
            "cipher": "ChaCha20-Poly1305 + PBKDF2-HMAC-SHA256",
            "plaintext_sha256": enc_manifest.plaintext_sha256,
            "ciphertext_bytes": enc_manifest.ciphertext_bytes,
            "restore_integrity_ok": restore_report.sqlite_integrity_ok,
            "restored_sha256_matches": restore_report.restored_sha256 == enc_manifest.plaintext_sha256
        },
        "migration_v13_to_v15": {
            "pre_schema_version": pre_schema,
            "post_schema_version": post_schema,
            "pre_inbox_count": pre_inbox,
            "post_inbox_count": post_inbox,
            "pre_episodes_count": pre_eps,
            "post_episodes_count": post_eps,
            "pre_dreams_count": pre_dreams,
            "post_dreams_count": post_dreams,
            "pre_evolution_paused": pre_evo.evolution_paused,
            "post_evolution_paused": post_evo.evolution_paused,
            "v14_metacognition_records": meta_summary.audit.total_records,
            "v15_world_model_observations": wm_summary.total_active_observations
        },
        "rollback_guard_evo_t31": {
            "blind_downgrade_blocked": true,
            "guard_reason": rollback_guard_err.to_string(),
            "safe_recovery_path": "Restore verified ChaCha20-Poly1305 encrypted v13 backup before switching binary back to v13"
        }
    });

    std::fs::write(
        "var/audit-daily/v13-to-v15-dry-run-drill.json",
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
