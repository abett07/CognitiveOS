//! Durable SQLite persistence for ASDA `CapabilityGapRecord` and `SkillAcquisitionRegistry` (§8).
//!
//! Schema is explicitly versioned and owned by `migrations/0016_asda_durable_state.sql`
//! via `schema_migrations` (`schema_version == 16`).

use cognitive_cognition::skill_acquisition::{
    CapabilityGapKind, CapabilityGapRecord, SkillAcquisitionRegistry,
};
use cognitive_contracts::ContractError;
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use crate::DurableStore;

fn gap_kind_as_str(kind: CapabilityGapKind) -> &'static str {
    match kind {
        CapabilityGapKind::Knowledge => "knowledge",
        CapabilityGapKind::Skill => "skill",
        CapabilityGapKind::Dependency => "dependency",
        CapabilityGapKind::Integration => "integration",
        CapabilityGapKind::Hardware => "hardware",
        CapabilityGapKind::Authorization => "authorization",
    }
}

impl DurableStore {
    /// Loads and validates the persisted `SkillAcquisitionRegistry` checkpoint along with
    /// its monotonic CAS revision from SQLite.
    /// Returns `(0, SkillAcquisitionRegistry::default())` if no row has been persisted yet.
    pub fn load_asda_registry_with_revision(
        &self,
    ) -> Result<(u64, SkillAcquisitionRegistry), ContractError> {
        let row: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT revision, checkpoint_json FROM asda_registry_state WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| {
                ContractError::Storage(format!("load_asda_registry_with_revision: {e}"))
            })?;
        match row {
            Some((rev, json)) => {
                let revision = u64::try_from(rev).map_err(|_| {
                    ContractError::InvalidState("negative asda_registry_state revision".into())
                })?;
                let registry = SkillAcquisitionRegistry::from_checkpoint_json(&json)?;
                Ok((revision, registry))
            }
            None => Ok((0, SkillAcquisitionRegistry::default())),
        }
    }

    /// Loads and validates the persisted `SkillAcquisitionRegistry` checkpoint from SQLite.
    /// Returns `SkillAcquisitionRegistry::default()` if no snapshot has been persisted yet.
    pub fn load_asda_registry(&self) -> Result<SkillAcquisitionRegistry, ContractError> {
        self.load_asda_registry_with_revision().map(|(_, r)| r)
    }

    /// Atomically persists the full `SkillAcquisitionRegistry` JSON checkpoint using
    /// compare-and-swap (CAS) on `revision`. Returns the new revision on success, or
    /// `ContractError::InvalidState("asda_registry_revision_conflict")` on conflict.
    pub fn save_asda_registry_cas(
        &self,
        expected_revision: u64,
        registry: &SkillAcquisitionRegistry,
        now_ms: i64,
    ) -> Result<u64, ContractError> {
        let checkpoint_json = registry.to_checkpoint_json()?;
        let next_revision = expected_revision
            .checked_add(1)
            .ok_or_else(|| ContractError::InvalidState("asda_registry_revision_overflow".into()))?;
        let expected_rev_i64 = i64::try_from(expected_revision)
            .map_err(|_| ContractError::InvalidState("asda_registry_revision_overflow".into()))?;
        let next_rev_i64 = i64::try_from(next_revision)
            .map_err(|_| ContractError::InvalidState("asda_registry_revision_overflow".into()))?;

        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(format!("save_asda_registry_cas begin: {e}")))?;

        if expected_revision == 0 {
            let inserted = tx
                .execute(
                    "INSERT OR IGNORE INTO asda_registry_state (id, revision, checkpoint_json, updated_at_ms)
                     VALUES (1, 1, ?1, ?2)",
                    params![checkpoint_json, now_ms],
                )
                .map_err(|e| {
                    ContractError::Storage(format!("save_asda_registry_cas insert: {e}"))
                })?;
            if inserted == 0 {
                return Err(ContractError::InvalidState(
                    "asda_registry_revision_conflict".into(),
                ));
            }
        } else {
            let updated = tx
                .execute(
                    "UPDATE asda_registry_state
                     SET revision = ?1, checkpoint_json = ?2, updated_at_ms = ?3
                     WHERE id = 1 AND revision = ?4",
                    params![next_rev_i64, checkpoint_json, now_ms, expected_rev_i64],
                )
                .map_err(|e| {
                    ContractError::Storage(format!("save_asda_registry_cas update: {e}"))
                })?;
            if updated == 0 {
                return Err(ContractError::InvalidState(
                    "asda_registry_revision_conflict".into(),
                ));
            }
        }

        tx.commit()
            .map_err(|e| ContractError::Storage(format!("save_asda_registry_cas commit: {e}")))?;
        Ok(next_revision)
    }

    /// Atomically persists the full `SkillAcquisitionRegistry` JSON checkpoint into SQLite
    /// by loading the current revision and executing CAS.
    pub fn save_asda_registry(
        &self,
        registry: &SkillAcquisitionRegistry,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        let (current_revision, _) = self.load_asda_registry_with_revision()?;
        let _ = self.save_asda_registry_cas(current_revision, registry, now_ms)?;
        Ok(())
    }

    /// Persists a `CapabilityGapRecord` durably in SQLite with immutable identity on
    /// `(gap_id, originating_task_id, scope)`.
    ///
    /// Re-recording an existing `gap_id` with a different `originating_task_id` or `scope`
    /// fails closed with `ContractError::PolicyDenied { reason: "asda_gap_identity_immutable" }`.
    pub fn record_capability_gap_durable(
        &self,
        gap: &CapabilityGapRecord,
    ) -> Result<(), ContractError> {
        if gap.gap_id.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "capability gap_id must be non-empty".into(),
            ));
        }
        let record_json = serde_json::to_string(gap)
            .map_err(|e| ContractError::Serialization(format!("serialize capability gap: {e}")))?;
        let gap_kind = gap_kind_as_str(gap.gap_kind);
        let eligible = if gap.eligible_for_research { 1_i64 } else { 0_i64 };

        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate).map_err(
            |e| ContractError::Storage(format!("record_capability_gap_durable begin: {e}")),
        )?;

        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT originating_task_id, scope FROM asda_capability_gaps WHERE gap_id = ?1",
                params![gap.gap_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| {
                ContractError::Storage(format!("record_capability_gap_durable lookup: {e}"))
            })?;

        if let Some((existing_task_id, existing_scope)) = existing {
            if existing_task_id != gap.originating_task_id || existing_scope != gap.scope {
                return Err(ContractError::PolicyDenied {
                    reason: "asda_gap_identity_immutable".into(),
                });
            }
        }

        tx.execute(
            "INSERT INTO asda_capability_gaps (
                 gap_id, originating_task_id, scope, requested_capability,
                 gap_kind, eligible_for_research, record_json, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(gap_id) DO UPDATE SET
                 requested_capability = excluded.requested_capability,
                 gap_kind = excluded.gap_kind,
                 eligible_for_research = excluded.eligible_for_research,
                 record_json = excluded.record_json,
                 created_at_ms = excluded.created_at_ms",
            params![
                gap.gap_id,
                gap.originating_task_id,
                gap.scope,
                gap.requested_capability,
                gap_kind,
                eligible,
                record_json,
                gap.created_at_ms,
            ],
        )
        .map_err(|e| ContractError::Storage(format!("record_capability_gap_durable: {e}")))?;

        tx.commit().map_err(|e| {
            ContractError::Storage(format!("record_capability_gap_durable commit: {e}"))
        })?;
        Ok(())
    }

    /// Lists durably persisted `CapabilityGapRecord` entries, optionally filtered by `scope`.
    pub fn list_capability_gaps_durable(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<CapabilityGapRecord>, ContractError> {
        let raw_rows: Vec<String> = match scope {
            Some(sc) => {
                let mut stmt = self
                    .conn
                    .prepare(
                        "SELECT record_json FROM asda_capability_gaps
                         WHERE scope = ?1
                         ORDER BY created_at_ms ASC, gap_id ASC",
                    )
                    .map_err(|e| {
                        ContractError::Storage(format!("prepare list_capability_gaps_durable: {e}"))
                    })?;
                let iter = stmt
                    .query_map(params![sc], |row| row.get::<_, String>(0))
                    .map_err(|e| {
                        ContractError::Storage(format!("query list_capability_gaps_durable: {e}"))
                    })?;
                iter.collect::<Result<Vec<_>, _>>().map_err(|e| {
                    ContractError::Storage(format!("collect list_capability_gaps_durable: {e}"))
                })?
            }
            None => {
                let mut stmt = self
                    .conn
                    .prepare(
                        "SELECT record_json FROM asda_capability_gaps
                         ORDER BY created_at_ms ASC, gap_id ASC",
                    )
                    .map_err(|e| {
                        ContractError::Storage(format!("prepare list_capability_gaps_durable: {e}"))
                    })?;
                let iter = stmt
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(|e| {
                        ContractError::Storage(format!("query list_capability_gaps_durable: {e}"))
                    })?;
                iter.collect::<Result<Vec<_>, _>>().map_err(|e| {
                    ContractError::Storage(format!("collect list_capability_gaps_durable: {e}"))
                })?
            }
        };

        let mut records = Vec::with_capacity(raw_rows.len());
        for raw in raw_rows {
            let record: CapabilityGapRecord = serde_json::from_str(&raw).map_err(|e| {
                ContractError::Serialization(format!("deserialize capability gap: {e}"))
            })?;
            records.push(record);
        }
        Ok(records)
    }

    /// Returns `true` if a SQLite table with the given name exists in `sqlite_master`.
    pub fn asda_table_exists(&self, table_name: &str) -> Result<bool, ContractError> {
        let exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                params![table_name],
                |row| row.get(0),
            )
            .map_err(|e| ContractError::Storage(format!("asda_table_exists: {e}")))?;
        Ok(exists)
    }

    /// Seeds the legacy v15 lazy-DDL `asda_registry_snapshots` table on a pre-v16 store
    /// to verify v15 -> v16 migration preservation.
    pub fn seed_legacy_v15_asda_snapshot(
        &self,
        checkpoint_json: &str,
        updated_at_ms: i64,
    ) -> Result<(), ContractError> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS asda_registry_snapshots (
                     id INTEGER PRIMARY KEY CHECK (id = 1),
                     checkpoint_json TEXT NOT NULL,
                     updated_at_ms INTEGER NOT NULL
                 );",
            )
            .map_err(|e| ContractError::Storage(format!("seed_legacy_v15_asda_snapshot ddl: {e}")))?;
        self.conn
            .execute(
                "INSERT INTO asda_registry_snapshots (id, checkpoint_json, updated_at_ms)
                 VALUES (1, ?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET
                     checkpoint_json = excluded.checkpoint_json,
                     updated_at_ms = excluded.updated_at_ms",
                params![checkpoint_json, updated_at_ms],
            )
            .map_err(|e| {
                ContractError::Storage(format!("seed_legacy_v15_asda_snapshot insert: {e}"))
            })?;
        Ok(())
    }
}
