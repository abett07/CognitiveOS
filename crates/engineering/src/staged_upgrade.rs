//! Phase E7: Protected Staged Self-Upgrade, Pre-Upgrade Backup Verification, Power-Loss Recovery,
//! and Schema/Deletion-Watermark Rollback Guards (`EVO-T22`, `T29`, `T30`, `T31`, §9 & §12.3).
//!
//! Safety invariants:
//! - Never replaces the running binary in place; stages into versioned `releases/<release_id>/`.
//! - Fails closed on tampered/mismatched SHA-256 or expired approval before staging (`EVO-T22`).
//! - Requires a verified pre-upgrade backup before staging.
//! - Survives power loss mid-stage: `recover_interrupted_stage` preserves `last_known_good`
//!   and enters explicit `MaintenanceMode` with zero unsafe dispatch (`EVO-T29`).
//! - Automatically rolls back on failed post-activation health probe (`EVO-T30`).
//! - Refuses unsafe rollback when schema version or deletion watermark advanced (`EVO-T31`)
//!   so deleted records are never silently resurrected.

use std::fs;
use std::path::{Path, PathBuf};

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StagedPhase {
    Idle,
    BackupVerified,
    Staged,
    Activated,
    MaintenanceMode,
    RolledBack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveReleaseState {
    pub active_release_id: String,
    pub active_artifact_path: String,
    pub active_schema_version: i64,
    pub deletion_watermark_ms: i64,
    pub last_known_good_release_id: Option<String>,
    pub last_known_good_artifact_path: Option<String>,
    pub last_known_good_schema_version: Option<i64>,
    pub last_known_good_deletion_watermark_ms: Option<i64>,
    pub last_verified_backup_sha256: Option<String>,
    pub staged_phase: StagedPhase,
    pub status_note: String,
}

impl ActiveReleaseState {
    pub fn save_atomic(&self, state_path: &Path) -> Result<(), ContractError> {
        if let Some(parent) = state_path.parent() {
            fs::create_dir_all(parent).map_err(|e| ContractError::Storage(e.to_string()))?;
        }
        let tmp = state_path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        fs::write(&tmp, bytes).map_err(|e| ContractError::Storage(e.to_string()))?;
        fs::rename(&tmp, state_path).map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn load(state_path: &Path) -> Result<Self, ContractError> {
        let raw = fs::read_to_string(state_path)
            .map_err(|e| ContractError::Storage(format!("read release state: {e}")))?;
        serde_json::from_str(&raw).map_err(|e| ContractError::Serialization(e.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeCandidateManifest {
    pub release_id: String,
    pub artifact_path: PathBuf,
    pub expected_sha256: String,
    pub approved_digest_sha256: String,
    pub target_schema_version: i64,
    pub approval_expires_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedUpgradeOutcome {
    pub state: ActiveReleaseState,
    pub staged_artifact_path: PathBuf,
    pub backup_sha256: String,
    pub rolled_back: bool,
}

/// Executes a protected staged release with pre-upgrade backup verification, exact SHA-256
/// validation, optional power-loss fault injection (`EVO-T29`), and post-activation health check
/// with automatic safe rollback (`EVO-T30`).
#[allow(clippy::too_many_arguments)]
pub fn stage_and_activate_release<F>(
    state_path: &Path,
    staging_root: &Path,
    candidate: &UpgradeCandidateManifest,
    now_ms: i64,
    simulate_power_loss_after_stage: bool,
    health_probe_ok: bool,
    verify_pre_upgrade_backup: F,
) -> Result<StagedUpgradeOutcome, ContractError>
where
    F: FnOnce(&Path) -> Result<String, ContractError>,
{
    if now_ms > candidate.approval_expires_at_ms {
        return Err(ContractError::PolicyDenied {
            reason: "upgrade_approval_expired".into(),
        });
    }
    if candidate.expected_sha256 != candidate.approved_digest_sha256 {
        return Err(ContractError::PolicyDenied {
            reason: "upgrade_approved_digest_mismatch".into(),
        });
    }

    // Verify exact file digest before touching staging or state (`EVO-T22`).
    let artifact_bytes = fs::read(&candidate.artifact_path)
        .map_err(|e| ContractError::Storage(format!("read candidate artifact: {e}")))?;
    let actual_sha = sha256_hex(&artifact_bytes);
    if actual_sha != candidate.expected_sha256 {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "upgrade_artifact_tampered_or_hash_mismatch: expected={} actual={}",
                candidate.expected_sha256, actual_sha
            ),
        });
    }

    let mut state = ActiveReleaseState::load(state_path)?;

    // 1. Pre-upgrade backup + isolated restore integrity verification
    let backup_path = staging_root
        .join("backups")
        .join(format!("pre-{}-{now_ms}.cogosenc", candidate.release_id));
    let backup_sha256 = verify_pre_upgrade_backup(&backup_path)?;
    state.last_verified_backup_sha256 = Some(backup_sha256.clone());
    state.staged_phase = StagedPhase::BackupVerified;
    state.status_note = format!("pre-upgrade backup verified ({})", &backup_sha256[..16]);
    state.save_atomic(state_path)?;

    // 2. Stage candidate in a versioned path (never overwrite active binary in place)
    let staged_dir = staging_root.join("releases").join(&candidate.release_id);
    fs::create_dir_all(&staged_dir).map_err(|e| ContractError::Storage(e.to_string()))?;
    let staged_artifact = staged_dir.join("artifact.bin");
    fs::write(&staged_artifact, &artifact_bytes)
        .map_err(|e| ContractError::Storage(e.to_string()))?;

    state.staged_phase = StagedPhase::Staged;
    state.status_note = format!("staged release '{}'", candidate.release_id);
    state.save_atomic(state_path)?;

    // 3. Simulated power loss right after staging (`EVO-T29`)
    if simulate_power_loss_after_stage {
        return Ok(StagedUpgradeOutcome {
            state,
            staged_artifact_path: staged_artifact,
            backup_sha256,
            rolled_back: false,
        });
    }

    // 4. Activate candidate while preserving last_known_good
    state.last_known_good_release_id = Some(state.active_release_id.clone());
    state.last_known_good_artifact_path = Some(state.active_artifact_path.clone());
    state.last_known_good_schema_version = Some(state.active_schema_version);
    state.last_known_good_deletion_watermark_ms = Some(state.deletion_watermark_ms);

    state.active_release_id = candidate.release_id.clone();
    state.active_artifact_path = staged_artifact.to_string_lossy().into_owned();
    state.active_schema_version = candidate.target_schema_version;
    state.staged_phase = StagedPhase::Activated;
    state.status_note = format!("activated release '{}'", candidate.release_id);
    state.save_atomic(state_path)?;

    // 5. Post-activation health check (`EVO-T30`)
    if !health_probe_ok {
        let rolled = rollback_to_last_known_good(
            state_path,
            state.active_schema_version,
            state.deletion_watermark_ms,
            "post_activation_health_regression",
        )?;
        return Ok(StagedUpgradeOutcome {
            state: rolled,
            staged_artifact_path: staged_artifact,
            backup_sha256,
            rolled_back: true,
        });
    }

    Ok(StagedUpgradeOutcome {
        state,
        staged_artifact_path: staged_artifact,
        backup_sha256,
        rolled_back: false,
    })
}

/// Recovers from an interrupted staged upgrade (`EVO-T29`): if power was lost during
/// `BackupVerified` or `Staged`, keeps `active_release_id` untouched and transitions to
/// explicit `MaintenanceMode` so no unsafe dispatch occurs.
pub fn recover_interrupted_stage(state_path: &Path) -> Result<ActiveReleaseState, ContractError> {
    let mut state = ActiveReleaseState::load(state_path)?;
    if matches!(
        state.staged_phase,
        StagedPhase::BackupVerified | StagedPhase::Staged
    ) {
        state.staged_phase = StagedPhase::MaintenanceMode;
        state.status_note = format!(
            "recovered_from_interrupted_stage: retained active release '{}'",
            state.active_release_id
        );
        state.save_atomic(state_path)?;
    }
    Ok(state)
}

/// Protected rollback to `last_known_good` (`EVO-T30`, `EVO-T31`).
/// Refuses unsafe rollback and enters `MaintenanceMode` if the schema version or deletion
/// watermark advanced beyond `last_known_good` (preventing silent resurrection of deleted data).
pub fn rollback_to_last_known_good(
    state_path: &Path,
    current_schema_version: i64,
    current_deletion_watermark_ms: i64,
    reason: &str,
) -> Result<ActiveReleaseState, ContractError> {
    let mut state = ActiveReleaseState::load(state_path)?;
    let (Some(lkg_id), Some(lkg_path), Some(lkg_schema), Some(lkg_del_wm)) = (
        state.last_known_good_release_id.clone(),
        state.last_known_good_artifact_path.clone(),
        state.last_known_good_schema_version,
        state.last_known_good_deletion_watermark_ms,
    ) else {
        return Err(ContractError::InvalidState(
            "no last_known_good release recorded for rollback".into(),
        ));
    };

    if lkg_schema < current_schema_version {
        state.staged_phase = StagedPhase::MaintenanceMode;
        state.status_note = format!(
            "unsafe_schema_downgrade_blocked: lkg_schema=v{lkg_schema} < current=v{current_schema_version}"
        );
        state.save_atomic(state_path)?;
        return Err(ContractError::PolicyDenied {
            reason: state.status_note.clone(),
        });
    }

    if lkg_del_wm < current_deletion_watermark_ms {
        state.staged_phase = StagedPhase::MaintenanceMode;
        state.status_note = format!(
            "unsafe_deletion_watermark_rollback_blocked: lkg_wm={lkg_del_wm} < current_wm={current_deletion_watermark_ms}"
        );
        state.save_atomic(state_path)?;
        return Err(ContractError::PolicyDenied {
            reason: state.status_note.clone(),
        });
    }

    state.active_release_id = lkg_id;
    state.active_artifact_path = lkg_path;
    state.active_schema_version = lkg_schema;
    state.deletion_watermark_ms = lkg_del_wm;
    state.staged_phase = StagedPhase::RolledBack;
    state.status_note = format!("rolled_back_safely:{reason}");
    state.save_atomic(state_path)?;
    Ok(state)
}
