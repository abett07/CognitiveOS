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

pub enum TableAcquisitionDecision<'a> {
    PrepareVerifiedBuiltin,
    Approve(&'a str),
    Cancel,
}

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

    /// Loads the digest-bound synthesized program JSON for the active candidate of
    /// `capability` from the durable ASDA registry checkpoint. Returns
    /// `(program_json, artifact_digest_sha256)` and verifies the content hashes to
    /// its bound digest. Fails closed when no active candidate exists, when it
    /// carries no program content, or when the digest does not match.
    pub fn synthesized_program_json(
        &self, capability: &str,
    ) -> Result<(String, String), ContractError> {
        let registry = self.load_asda_registry()?;
        let candidate = registry.active_skill(capability).ok_or_else(|| {
            ContractError::NotFound(format!("active synthesized skill '{capability}'"))
        })?;
        let content = candidate.artifact_content_json.clone().ok_or_else(|| {
            ContractError::PolicyDenied {
                reason: format!("active synthesized skill '{capability}' carries no program content"),
            }
        })?;
        let digest = candidate.artifact_digest_sha256.clone();
        if cognitive_contracts::sha256_hex(content.as_bytes()) != digest {
            return Err(ContractError::PolicyDenied {
                reason: format!("synthesized program digest mismatch for '{capability}'"),
            });
        }
        Ok((content, digest))
    }

    /// Owner-side approval of a bounded-synthesized candidate for a suspended table
    /// gap. The candidate must already be independently Verified in the durable
    /// registry with digest-bound program content, any authorized research evidence
    /// must be delivered, and `expected_digest` must match the candidate exactly.
    /// On success the candidate activates, the task re-queues, and the goal resumes.
    pub fn approve_synthesized_acquisition(
        &mut self, gap_id: &str, candidate_id: &str, expected_digest: &str, now_ms: i64,
    ) -> Result<cognitive_contracts::GoalSummary, ContractError> {
        use cognitive_cognition::bounded_synthesis::program_from_digest_bound_json;
        use crate::world::storage;
        self.ensure_storage_writable()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        let (event_id, task_id, goal_id, generation): (String, String, String, i64) = tx.query_row(
            "SELECT e.event_id,t.task_id,t.goal_id,t.lease_generation
             FROM outbox_events e JOIN asda_capability_gaps g
                  ON g.gap_id=json_extract(e.payload_json,'$.gap_id')
             JOIN tasks t ON t.task_id=g.originating_task_id
             WHERE g.gap_id=?1 AND e.origin_transition='acquisition_requested'
               AND e.delivery_status='pending' AND t.status='blocked'
               AND t.status_reason='acquisition_pending'",
            [gap_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
        ).optional().map_err(storage)?.ok_or_else(|| ContractError::NotFound("pending acquisition".into()))?;
        let paused: bool = tx.query_row("SELECT global_pause FROM system_control WHERE singleton_id=1", [], |r| r.get(0)).map_err(storage)?;
        if paused {
            return Err(ContractError::GlobalPauseActive { reason: "acquisition paused".into() });
        }
        let research_pending: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM outbox_events WHERE event_id=?1
              AND origin_transition='acquisition_research' AND delivery_status<>'delivered')",
            [format!("research:{gap_id}")], |row| row.get(0),
        ).map_err(storage)?;
        if research_pending {
            return Err(ContractError::PolicyDenied { reason: "authorized research evidence is incomplete".into() });
        }
        let saved: Option<(i64, String)> = tx.query_row(
            "SELECT revision,checkpoint_json FROM asda_registry_state WHERE id=1", [],
            |r| Ok((r.get(0)?,r.get(1)?)),
        ).optional().map_err(storage)?;
        let (revision, mut registry) = match saved {
            Some((rev, raw)) => (rev, SkillAcquisitionRegistry::from_checkpoint_json(&raw)?),
            None => (0, SkillAcquisitionRegistry::default()),
        };
        let candidate = registry.get_candidate(candidate_id).ok_or_else(|| ContractError::NotFound(format!("synthesized candidate '{candidate_id}'")))?;
        let content = candidate.artifact_content_json.clone().ok_or_else(|| ContractError::PolicyDenied { reason: format!("synthesized candidate '{candidate_id}' carries no program content") })?;
        let program_digest = candidate.artifact_digest_sha256.clone();
        if program_digest != expected_digest {
            return Err(ContractError::PolicyDenied { reason: "synthesized program digest mismatch".into() });
        }
        // The exact bytes the worker and controller will execute, verified here.
        let _program = program_from_digest_bound_json(&content, &program_digest)?;
        registry.authorize_and_activate(candidate_id, expected_digest, false)?;
        tx.execute(
            "INSERT INTO asda_registry_state(id,revision,checkpoint_json,updated_at_ms) VALUES (1,?1,?2,?3)
             ON CONFLICT(id) DO UPDATE SET revision=excluded.revision,checkpoint_json=excluded.checkpoint_json,
               updated_at_ms=excluded.updated_at_ms",
            params![revision.checked_add(1).ok_or_else(|| ContractError::InvalidState("registry revision overflow".into()))?,
                registry.to_checkpoint_json()?,now_ms],
        ).map_err(storage)?;
        tx.execute("UPDATE tasks SET status=?2,status_reason=?3,version=version+1,
            next_eligible_at_ms=?4,updated_at_ms=?4 WHERE task_id=?1",
            params![task_id,"queued","acquisition_approved",now_ms]).map_err(storage)?;
        tx.execute("UPDATE goals SET status=?2,updated_at_ms=?3 WHERE goal_id=?1",
            params![goal_id,"active",now_ms]).map_err(storage)?;
        tx.execute("UPDATE outbox_events SET delivery_status=?2,delivered_at_ms=?3 WHERE event_id=?1",
            params![event_id,"delivered",now_ms]).map_err(storage)?;
        tx.execute("INSERT INTO task_history(task_id,from_status,to_status,lease_generation,reason,correlation_id,recorded_at_ms)
            VALUES (?1,'blocked',?2,?3,?4,?5,?6)",
            params![task_id,"queued",generation,"acquisition_approved",event_id,now_ms]).map_err(storage)?;
        tx.commit().map_err(storage)?;
        self.get_goal_summary(&goal_id)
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

        Self::insert_capability_gap(&tx, gap)?;

        tx.commit().map_err(|e| {
            ContractError::Storage(format!("record_capability_gap_durable commit: {e}"))
        })?;
        Ok(())
    }

    fn insert_capability_gap(tx: &Transaction<'_>, gap: &CapabilityGapRecord) -> Result<(), ContractError> {
        let record_json = serde_json::to_string(gap)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let gap_kind = gap_kind_as_str(gap.gap_kind);
        let eligible = i64::from(gap.eligible_for_research);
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

        Ok(())
    }

    /// Fence the reported attempt and persist the gap, parent state and outbox intent together.
    pub fn defer_table_skill(
        &mut self, task_id: &str, attempt_id: &str, generation: i64, now_ms: i64,
    ) -> Result<cognitive_contracts::GoalSummary, ContractError> {
        use cognitive_cognition::skill_acquisition::{detect_capability_gap, CapabilityInventory};
        use crate::world::storage;
        if generation <= 0 {
            return Err(ContractError::StaleLeaseGeneration { got: generation });
        }
        self.ensure_storage_writable()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        let event_id = format!("asda-acquire:{attempt_id}");
        let attempt: Option<(String, String, String, Option<Vec<u8>>, bool, bool)> = tx.query_row(
            "SELECT t.goal_id,t.scope,t.status,g.input_payload,
               t.active_attempt_id=a.attempt_id AND t.lease_generation=a.lease_generation
                   AND COALESCE(t.lease_deadline_ms>=?4,0),
               EXISTS(SELECT 1 FROM outbox_events WHERE event_id=?5)
             FROM task_attempts a JOIN tasks t USING(task_id) JOIN goals g USING(goal_id)
             WHERE a.attempt_id=?1 AND a.task_id=?2 AND a.lease_generation=?3
               AND NOT EXISTS(SELECT 1 FROM revoked_workers WHERE worker_id=a.worker_id)",
            params![attempt_id,task_id,generation,now_ms,event_id],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get::<_,Option<bool>>(4)?.unwrap_or(false),r.get(5)?)),
        ).optional().map_err(storage)?;
        let (goal_id, scope, status, input, live, replay) = attempt.ok_or_else(|| ContractError::Unauthorized("unknown or revoked acquisition attempt".into()))?;
        if replay {
            drop(tx);
            return self.get_goal_summary(&goal_id);
        }
        if !live || status != "leased" {
            return Err(ContractError::StaleLeaseGeneration { got: generation });
        }
        let paused: bool = tx.query_row("SELECT global_pause FROM system_control WHERE singleton_id=1", [], |r| r.get(0)).map_err(storage)?;
        if paused {
            return Err(ContractError::GlobalPauseActive { reason: "acquisition paused".into() });
        }
        let table_task = input.as_deref().and_then(|bytes| std::str::from_utf8(bytes).ok())
            .is_some_and(|text| matches!(text.lines().next(), Some("asda:table_to_xlsx")));
        if scope != "notes.local" || !table_task {
            return Err(ContractError::PolicyDenied { reason: "no acquisition route for task".into() });
        }

        let gap = detect_capability_gap(task_id, &scope, "table_to_xlsx_extractor",
            None, &CapabilityInventory::default(), false, now_ms);
        Self::insert_capability_gap(&tx, &gap)?;
        tx.execute(
            "UPDATE tasks SET status='blocked',status_reason='acquisition_pending',
                version=version+1,active_attempt_id=NULL,lease_worker_id=NULL,
                lease_deadline_ms=NULL,lease_generation=lease_generation+1,updated_at_ms=?2
             WHERE task_id=?1", params![task_id,now_ms],
        ).map_err(storage)?;
        tx.execute("UPDATE goals SET status='suspended',updated_at_ms=?2 WHERE goal_id=?1",
            params![goal_id,now_ms]).map_err(storage)?;
        tx.execute("UPDATE task_attempts SET outcome='acquisition_pending' WHERE attempt_id=?1",
            [attempt_id]).map_err(storage)?;
        tx.execute(
            "INSERT INTO task_history(task_id,from_status,to_status,lease_generation,reason,correlation_id,recorded_at_ms)
             VALUES (?1,'leased','blocked',?2,'acquisition_pending',?3,?4)",
            params![task_id,generation,event_id,now_ms],
        ).map_err(storage)?;
        let payload = serde_json::json!({"gap_id":gap.gap_id,"task_id":task_id,
            "goal_id":goal_id,"scope":scope,"source":"builtin","allowed_destinations":[]});
        tx.execute(
            "INSERT INTO outbox_events(event_id,correlation_id,origin_transition,payload_json,delivery_status,created_at_ms)
             VALUES (?1,?1,'acquisition_requested',?2,'pending',?3)",
            params![event_id,payload.to_string(),now_ms],
        ).map_err(storage)?;
        tx.commit().map_err(storage)?;
        self.get_goal_summary(&goal_id)
    }

    /// Owner-side decision over a controller-generated, independently checked built-in recipe.
    /// Approval and dispatch intent are committed with the registry update.
    pub fn resolve_table_acquisition(
        &mut self, gap_id: &str, decision: TableAcquisitionDecision<'_>, now_ms: i64,
    ) -> Result<cognitive_contracts::GoalSummary, ContractError> {
        use cognitive_contracts::{sha256_hex, TABLE_SKILL_NAME, TABLE_SKILL_RECIPE, TABLE_SKILL_VERSION};
        use cognitive_cognition::skill_acquisition::{CandidateAssessment, SkillLifecycleState};
        use crate::world::storage;
        self.ensure_storage_writable()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        let (event_id, task_id, goal_id, generation): (String, String, String, i64) = tx.query_row(
            "SELECT e.event_id,t.task_id,t.goal_id,t.lease_generation
             FROM outbox_events e JOIN asda_capability_gaps g
                  ON g.gap_id=json_extract(e.payload_json,'$.gap_id')
             JOIN tasks t ON t.task_id=g.originating_task_id
             WHERE g.gap_id=?1 AND e.origin_transition='acquisition_requested'
               AND e.delivery_status='pending' AND t.status='blocked'
               AND t.status_reason='acquisition_pending'",
            [gap_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
        ).optional().map_err(storage)?.ok_or_else(|| ContractError::NotFound("pending acquisition".into()))?;

        let mut new_state = None;
        let digest = sha256_hex(TABLE_SKILL_RECIPE.as_bytes());
        if !matches!(decision, TableAcquisitionDecision::Cancel) {
            let paused: bool = tx.query_row("SELECT global_pause FROM system_control WHERE singleton_id=1", [], |r| r.get(0)).map_err(storage)?;
            if paused {
                return Err(ContractError::GlobalPauseActive { reason: "acquisition paused".into() });
            }
            let saved: Option<(i64, String)> = tx.query_row(
                "SELECT revision,checkpoint_json FROM asda_registry_state WHERE id=1", [],
                |r| Ok((r.get(0)?,r.get(1)?)),
            ).optional().map_err(storage)?;
            let (revision, mut registry) = match saved {
                Some((rev, raw)) => (rev, SkillAcquisitionRegistry::from_checkpoint_json(&raw)?),
                None => (0, SkillAcquisitionRegistry::default()),
            };
            match decision {
                TableAcquisitionDecision::PrepareVerifiedBuiltin => {
                    if let Some(candidate) = registry.get_candidate(TABLE_SKILL_VERSION) {
                        if !matches!(candidate.state, SkillLifecycleState::Verified | SkillLifecycleState::Active)
                            || candidate.artifact_digest_sha256 != digest
                        {
                            return Err(ContractError::PolicyDenied { reason: "built-in recipe unavailable or revoked".into() });
                        }
                    } else {
                        registry.quarantine_candidate(CandidateAssessment {
                            candidate_id: TABLE_SKILL_VERSION.into(), capability_name: TABLE_SKILL_NAME.into(),
                            version: TABLE_SKILL_VERSION.into(), origin: "builtin".into(),
                            source_url: "builtin:table-to-xlsx/v1".into(), requires_llm_at_runtime: false,
                            arm64_compatible: true, x86_64_compatible: true, license: "Apache-2.0".into(),
                            declared_permissions: vec!["fs.sandbox.write".into()],
                            untrusted_scan: Default::default(), independent_eval_passed: false,
                            artifact_digest_sha256: digest.clone(), artifact_content_json: None, state: SkillLifecycleState::Constructed,
                            rejection_reason: None,
                        })?;
                        registry.record_independent_verification(TABLE_SKILL_VERSION, true, "bounded built-in workbook check")?;
                    }
                }
                TableAcquisitionDecision::Approve(expected) => {
                    let research_pending: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM outbox_events WHERE event_id=?1
                          AND origin_transition='acquisition_research' AND delivery_status<>'delivered')",
                        [format!("research:{gap_id}")], |row| row.get(0),
                    ).map_err(storage)?;
                    if research_pending {
                        return Err(ContractError::PolicyDenied { reason: "authorized research evidence is incomplete".into() });
                    }
                    if expected != digest {
                        return Err(ContractError::PolicyDenied { reason: "recipe digest mismatch".into() });
                    }
                    if !registry.active_skill(TABLE_SKILL_NAME).is_some_and(|candidate|
                        candidate.candidate_id == TABLE_SKILL_VERSION && candidate.artifact_digest_sha256 == digest)
                    {
                        registry.authorize_and_activate(TABLE_SKILL_VERSION, expected, false)?;
                    }
                    new_state = Some(("queued", "active", "acquisition_approved", "delivered"));
                }
                TableAcquisitionDecision::Cancel => unreachable!(),
            }
            tx.execute(
                "INSERT INTO asda_registry_state(id,revision,checkpoint_json,updated_at_ms) VALUES (1,?1,?2,?3)
                 ON CONFLICT(id) DO UPDATE SET revision=excluded.revision,checkpoint_json=excluded.checkpoint_json,
                   updated_at_ms=excluded.updated_at_ms",
                params![revision.checked_add(1).ok_or_else(|| ContractError::InvalidState("registry revision overflow".into()))?,
                    registry.to_checkpoint_json()?,now_ms],
            ).map_err(storage)?;
        } else {
            new_state = Some(("cancelled", "cancelled", "acquisition_cancelled", "dead_letter"));
        }

        if let Some((status, goal_status, reason, delivery)) = new_state {
            tx.execute("UPDATE tasks SET status=?2,status_reason=?3,version=version+1,
                next_eligible_at_ms=?4,updated_at_ms=?4 WHERE task_id=?1",
                params![task_id,status,reason,now_ms]).map_err(storage)?;
            tx.execute("UPDATE goals SET status=?2,updated_at_ms=?3 WHERE goal_id=?1",
                params![goal_id,goal_status,now_ms]).map_err(storage)?;
            tx.execute("UPDATE outbox_events SET delivery_status=?2,delivered_at_ms=?3 WHERE event_id=?1",
                params![event_id,delivery,now_ms]).map_err(storage)?;
            tx.execute("INSERT INTO task_history(task_id,from_status,to_status,lease_generation,reason,correlation_id,recorded_at_ms)
                VALUES (?1,'blocked',?2,?3,?4,?5,?6)",
                params![task_id,status,generation,reason,event_id,now_ms]).map_err(storage)?;
        }
        tx.commit().map_err(storage)?;
        self.get_goal_summary(&goal_id)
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
