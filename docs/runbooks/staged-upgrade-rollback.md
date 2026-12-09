# CognitiveOS v3 — Staged Self-Upgrade & Rollback Runbook (`docs/runbooks/staged-upgrade-rollback.md`)

Operational contract for Phase E7 (`crates/engineering/src/staged_upgrade.rs`, §12.3).

## Pre-Upgrade Checklist
1. Verify `just test-all` and `just verify-release` pass on the candidate commit.
2. Confirm exact SHA-256 of the staged binary matches the owner-approved digest (`EVO-T22`).
3. Verify an encrypted pre-upgrade SQLite backup (`export_encrypted_backup` + isolated `restore_encrypted_backup` with `PRAGMA integrity_check == ok`) succeeds before staging.
4. Stage the new binary into a versioned directory (`releases/<release_id>/artifact.bin`); never overwrite the running binary in place.

## Power-Loss & Interruption Recovery (`EVO-T29`)
- If power is lost during `BackupVerified` or `Staged`, run `recover_interrupted_stage(state_path)`.
- The active release (`last_known_good`) remains untouched and the release state transitions to `MaintenanceMode` so no unsafe work is dispatched until the owner inspects and resumes.

## Automatic & Manual Rollback (`EVO-T30`, `EVO-T31`)
- If the post-activation health probe fails, `stage_and_activate_release` automatically invokes `rollback_to_last_known_good`.
- **Hard Guard (`EVO-T31`):** Rollback is **refused** (`PolicyDenied` -> `MaintenanceMode`) if:
  - `last_known_good_schema_version < current_schema_version` (irreversible migration), OR
  - `last_known_good_deletion_watermark_ms < current_deletion_watermark_ms` (restoring an older snapshot could silently resurrect deleted owner data).
- In `MaintenanceMode`, perform an isolated restore into a separate directory, replay retained deletion tombstones, and reconcile any unknown external outcomes before resuming live dispatch.
