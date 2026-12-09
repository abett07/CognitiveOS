//! Durable SQLite persistence for ASDA `CapabilityGapRecord` and `SkillAcquisitionRegistry` (§8).
//!
//! Uses `CREATE TABLE IF NOT EXISTS` so the existing SQLite `schema_version` (`15`) and
//! live Pi `v13 -> v15` migration path remain untouched.

use cognitive_cognition::skill_acquisition::{
    CapabilityGapKind, CapabilityGapRecord, SkillAcquisitionRegistry,
};
use cognitive_contracts::ContractError;
use rusqlite::{params, OptionalExtension};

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
    /// Ensures the ASDA persistence tables exist without modifying `schema_migrations`.
    pub fn ensure_asda_tables(&self) -> Result<(), ContractError> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS asda_registry_snapshots (
                     id INTEGER PRIMARY KEY CHECK (id = 1),
                     checkpoint_json TEXT NOT NULL,
                     updated_at_ms INTEGER NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS asda_capability_gaps (
                     gap_id TEXT PRIMARY KEY,
                     originating_task_id TEXT NOT NULL,
                     scope TEXT NOT NULL,
                     requested_capability TEXT NOT NULL,
                     gap_kind TEXT NOT NULL,
                     eligible_for_research INTEGER NOT NULL,
                     record_json TEXT NOT NULL,
                     created_at_ms INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_asda_capability_gaps_scope_created
                     ON asda_capability_gaps (scope, created_at_ms);",
            )
            .map_err(|e| ContractError::Storage(format!("ensure_asda_tables: {e}")))
    }

    /// Atomically persists the full `SkillAcquisitionRegistry` JSON checkpoint into SQLite.
    pub fn save_asda_registry(
        &self,
        registry: &SkillAcquisitionRegistry,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.ensure_asda_tables()?;
        let checkpoint_json = registry.to_checkpoint_json()?;
        self.conn
            .execute(
                "INSERT INTO asda_registry_snapshots (id, checkpoint_json, updated_at_ms)
                 VALUES (1, ?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET
                     checkpoint_json = excluded.checkpoint_json,
                     updated_at_ms = excluded.updated_at_ms",
                params![checkpoint_json, now_ms],
            )
            .map_err(|e| ContractError::Storage(format!("save_asda_registry: {e}")))?;
        Ok(())
    }

    /// Loads and validates the persisted `SkillAcquisitionRegistry` checkpoint from SQLite.
    /// Returns `SkillAcquisitionRegistry::default()` if no snapshot has been persisted yet.
    pub fn load_asda_registry(&self) -> Result<SkillAcquisitionRegistry, ContractError> {
        self.ensure_asda_tables()?;
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT checkpoint_json FROM asda_registry_snapshots WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| ContractError::Storage(format!("load_asda_registry: {e}")))?;
        match raw {
            Some(json) => SkillAcquisitionRegistry::from_checkpoint_json(&json),
            None => Ok(SkillAcquisitionRegistry::default()),
        }
    }

    /// Persists a `CapabilityGapRecord` durably in SQLite (idempotent by `gap_id`).
    pub fn record_capability_gap_durable(
        &self,
        gap: &CapabilityGapRecord,
    ) -> Result<(), ContractError> {
        if gap.gap_id.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "capability gap_id must be non-empty".into(),
            ));
        }
        self.ensure_asda_tables()?;
        let record_json = serde_json::to_string(gap)
            .map_err(|e| ContractError::Serialization(format!("serialize capability gap: {e}")))?;
        let gap_kind = gap_kind_as_str(gap.gap_kind);
        let eligible = if gap.eligible_for_research { 1_i64 } else { 0_i64 };

        self.conn
            .execute(
                "INSERT INTO asda_capability_gaps (
                     gap_id, originating_task_id, scope, requested_capability,
                     gap_kind, eligible_for_research, record_json, created_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(gap_id) DO UPDATE SET
                     originating_task_id = excluded.originating_task_id,
                     scope = excluded.scope,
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
        Ok(())
    }

    /// Lists durably persisted `CapabilityGapRecord` entries, optionally filtered by `scope`.
    pub fn list_capability_gaps_durable(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<CapabilityGapRecord>, ContractError> {
        self.ensure_asda_tables()?;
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
}
