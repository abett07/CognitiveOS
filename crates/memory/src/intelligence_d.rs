//! Increment D Cognition & Memory Depth:
//! Temporal Facts & Belief Revision (`COG-05/06`), Suggestion Inhibition (`COG-09/10`),
//! Decision Journal (`COG-15`), Temporal Entity Graph & Alias Resolution (`MEM-01/05`),
//! Memory Timeline (`MEM-06`), Portable Knowledge Export/Import (`MEM-10`),
//! and Explained Retrieval (`MEM-13`).

use cognitive_contracts::ContractError;
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::{DurableStore, MemoryEntryInput};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemporalFactView {
    pub fact_id: String,
    pub scope: String,
    pub subject: String,
    pub predicate: String,
    pub value: String,
    pub observed_at_ms: i64,
    pub valid_from_ms: i64,
    pub valid_until_ms: Option<i64>,
    pub source_ref: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivedConclusionView {
    pub conclusion_id: String,
    pub scope: String,
    pub statement: String,
    pub source_fact_id: String,
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProactiveSuggestionView {
    pub suggestion_id: String,
    pub dedup_key: String,
    pub scope: String,
    pub text: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionJournalEntry {
    pub decision_id: String,
    pub scope: String,
    pub choice: String,
    pub alternatives: Vec<String>,
    pub evidence_refs: Vec<String>,
    pub outcome_note: Option<String>,
    pub revision_of_id: Option<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityRelationView {
    pub rel_id: String,
    pub scope: String,
    pub from_entity: String,
    pub relation: String,
    pub to_entity: String,
    pub valid_from_ms: i64,
    pub valid_until_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryTimelineEntry {
    pub record_id: String,
    pub scope: String,
    pub source_kind: String,
    pub source_ref: String,
    pub statement: String,
    pub valid_from_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExplainedMemoryHit {
    pub record_id: String,
    pub statement: String,
    pub source_kind: String,
    pub source_ref: String,
    pub explanation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PortableBundle {
    format_version: u32,
    records: Vec<MemoryEntryInput>,
}

fn in_quiet_hours(hour: u8, start: u8, end: u8) -> bool {
    if start < end {
        (start..end).contains(&hour)
    } else if start > end {
        hour >= start || hour < end
    } else {
        false
    }
}

impl DurableStore {
    #[allow(clippy::too_many_arguments)]
    pub fn record_temporal_fact(
        &mut self,
        fact_id: &str,
        scope: &str,
        subject: &str,
        predicate: &str,
        value: &str,
        observed_at_ms: i64,
        valid_from_ms: i64,
        valid_until_ms: Option<i64>,
        source_ref: &str,
    ) -> Result<(), ContractError> {
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO temporal_facts (
                    fact_id, scope, subject, predicate, value,
                    observed_at_ms, valid_from_ms, valid_until_ms, source_ref
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    fact_id,
                    scope,
                    subject,
                    predicate,
                    value,
                    observed_at_ms,
                    valid_from_ms,
                    valid_until_ms,
                    source_ref
                ],
            )
            .map_err(storage)?;
        Ok(())
    }

    /// Queries facts valid at `as_of_ms`, separating validity interval from observation time (`COG-05`).
    pub fn query_facts_as_of(
        &self,
        scope: &str,
        as_of_ms: i64,
    ) -> Result<Vec<TemporalFactView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT fact_id, scope, subject, predicate, value,
                        observed_at_ms, valid_from_ms, valid_until_ms, source_ref
                 FROM temporal_facts
                 WHERE scope = ?1
                   AND valid_from_ms <= ?2
                   AND (valid_until_ms IS NULL OR valid_until_ms > ?2)
                 ORDER BY valid_from_ms ASC, fact_id ASC",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map(params![scope, as_of_ms], |r| {
                Ok(TemporalFactView {
                    fact_id: r.get(0)?,
                    scope: r.get(1)?,
                    subject: r.get(2)?,
                    predicate: r.get(3)?,
                    value: r.get(4)?,
                    observed_at_ms: r.get(5)?,
                    valid_from_ms: r.get(6)?,
                    valid_until_ms: r.get(7)?,
                    source_ref: r.get(8)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    pub fn record_derived_conclusion(
        &mut self,
        conclusion_id: &str,
        scope: &str,
        statement: &str,
        source_fact_id: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO derived_conclusions (conclusion_id, scope, statement, source_fact_id, stale, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, 0, ?5)",
                params![conclusion_id, scope, statement, source_fact_id, now_ms],
            )
            .map_err(storage)?;
        Ok(())
    }

    /// Revises a source fact and marks dependent conclusions stale (`COG-06`).
    pub fn revise_fact_and_mark_stale(
        &mut self,
        fact_id: &str,
        new_value: &str,
        now_ms: i64,
    ) -> Result<usize, ContractError> {
        self.ensure_storage_writable()?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let changed = tx
            .execute(
                "UPDATE temporal_facts SET value = ?1, observed_at_ms = ?2 WHERE fact_id = ?3",
                params![new_value, now_ms, fact_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("temporal fact {fact_id}")));
        }
        let stale_count = tx
            .execute(
                "UPDATE derived_conclusions SET stale = 1, updated_at_ms = ?1 WHERE source_fact_id = ?2",
                params![now_ms, fact_id],
            )
            .map_err(storage)?;
        tx.commit().map_err(storage)?;
        Ok(stale_count)
    }

    pub fn list_conclusions(&self, scope: &str) -> Result<Vec<DerivedConclusionView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT conclusion_id, scope, statement, source_fact_id, stale <> 0
                 FROM derived_conclusions WHERE scope = ?1 ORDER BY conclusion_id ASC",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map([scope], |r| {
                Ok(DerivedConclusionView {
                    conclusion_id: r.get(0)?,
                    scope: r.get(1)?,
                    statement: r.get(2)?,
                    source_fact_id: r.get(3)?,
                    stale: r.get(4)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    /// Anticipatory assistance with cognitive inhibition (`COG-09/10`): deduplicates suggestions,
    /// suppresses stale evidence, honors quiet hours, respects dismissals, and caps daily interruptions.
    #[allow(clippy::too_many_arguments)]
    pub fn propose_suggestion_inhibited(
        &mut self,
        dedup_key: &str,
        scope: &str,
        text: &str,
        evidence_age_ms: i64,
        max_evidence_age_ms: i64,
        local_hour: u8,
        quiet_hours: Option<(u8, u8)>,
        day_bucket: &str,
        daily_budget: usize,
        now_ms: i64,
    ) -> Result<ProactiveSuggestionView, ContractError> {
        self.ensure_storage_writable()?;
        if let Some(existing) = self
            .conn
            .query_row(
                "SELECT suggestion_id, dedup_key, scope, text, status FROM proactive_suggestions WHERE dedup_key = ?1",
                [dedup_key],
                |r| {
                    Ok(ProactiveSuggestionView {
                        suggestion_id: r.get(0)?,
                        dedup_key: r.get(1)?,
                        scope: r.get(2)?,
                        text: r.get(3)?,
                        status: r.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(storage)?
        {
            return Ok(existing);
        }

        let shown_today: i64 = self
            .conn
            .query_row(
                "SELECT count(*) FROM proactive_suggestions WHERE day_bucket = ?1 AND status = 'shown'",
                [day_bucket],
                |r| r.get(0),
            )
            .map_err(storage)?;

        let status = if evidence_age_ms > max_evidence_age_ms {
            "suppressed_stale"
        } else if quiet_hours.is_some_and(|(s, e)| in_quiet_hours(local_hour, s, e)) {
            "suppressed_quiet"
        } else if shown_today as usize >= daily_budget {
            "suppressed_budget"
        } else {
            "shown"
        };

        let sid = self.next_id("sug", now_ms, dedup_key);
        self.conn
            .execute(
                "INSERT INTO proactive_suggestions (
                    suggestion_id, dedup_key, scope, text, evidence_age_ms, status, day_bucket, created_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    sid,
                    dedup_key,
                    scope,
                    text,
                    evidence_age_ms,
                    status,
                    day_bucket,
                    now_ms
                ],
            )
            .map_err(storage)?;
        Ok(ProactiveSuggestionView {
            suggestion_id: sid,
            dedup_key: dedup_key.into(),
            scope: scope.into(),
            text: text.into(),
            status: status.into(),
        })
    }

    pub fn dismiss_suggestion(&mut self, dedup_key: &str) -> Result<(), ContractError> {
        let changed = self
            .conn
            .execute(
                "UPDATE proactive_suggestions SET status = 'dismissed' WHERE dedup_key = ?1",
                [dedup_key],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("suggestion {dedup_key}")));
        }
        Ok(())
    }

    /// Saves an append-only decision journal entry or revision (`COG-15`) without mutating prior choices.
    #[allow(clippy::too_many_arguments)]
    pub fn record_decision(
        &mut self,
        decision_id: &str,
        scope: &str,
        choice: &str,
        alternatives: &[String],
        evidence_refs: &[String],
        outcome_note: Option<&str>,
        revision_of_id: Option<&str>,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.ensure_storage_writable()?;
        let alt_json = serde_json::to_string(alternatives)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let ev_json = serde_json::to_string(evidence_refs)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO decision_journal (
                    decision_id, scope, choice, alternatives_json, evidence_refs_json,
                    outcome_note, revision_of_id, created_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    decision_id,
                    scope,
                    choice,
                    alt_json,
                    ev_json,
                    outcome_note,
                    revision_of_id,
                    now_ms
                ],
            )
            .map_err(storage)?;
        Ok(())
    }

    pub fn list_decisions(&self, scope: &str) -> Result<Vec<DecisionJournalEntry>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT decision_id, scope, choice, alternatives_json, evidence_refs_json,
                        outcome_note, revision_of_id, created_at_ms
                 FROM decision_journal WHERE scope = ?1 ORDER BY created_at_ms ASC, decision_id ASC",
            )
            .map_err(storage)?;
        let raw_rows = stmt
            .query_map([scope], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, i64>(7)?,
                ))
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        raw_rows
            .into_iter()
            .map(|(did, sc, ch, aj, ej, on, rev, cm)| {
                Ok(DecisionJournalEntry {
                    decision_id: did,
                    scope: sc,
                    choice: ch,
                    alternatives: serde_json::from_str(&aj)
                        .map_err(|e| ContractError::Serialization(e.to_string()))?,
                    evidence_refs: serde_json::from_str(&ej)
                        .map_err(|e| ContractError::Serialization(e.to_string()))?,
                    outcome_note: on,
                    revision_of_id: rev,
                    created_at_ms: cm,
                })
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_entity_relation(
        &mut self,
        rel_id: &str,
        scope: &str,
        from_entity: &str,
        relation: &str,
        to_entity: &str,
        valid_from_ms: i64,
        valid_until_ms: Option<i64>,
    ) -> Result<(), ContractError> {
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO entity_relations (rel_id, scope, from_entity, relation, to_entity, valid_from_ms, valid_until_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![rel_id, scope, from_entity, relation, to_entity, valid_from_ms, valid_until_ms],
            )
            .map_err(storage)?;
        Ok(())
    }

    /// Resolves time-bounded entity graph edges strictly inside `allowed_scopes` (`MEM-01`).
    pub fn query_entity_relations_as_of(
        &self,
        allowed_scopes: &[&str],
        entity: &str,
        as_of_ms: i64,
    ) -> Result<Vec<EntityRelationView>, ContractError> {
        if allowed_scopes.is_empty() {
            return Ok(Vec::new());
        }
        let resolved = self.resolve_entity_alias(entity)?;
        let placeholders = (1..=allowed_scopes.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let ent_idx = allowed_scopes.len() + 1;
        let asof_idx = allowed_scopes.len() + 2;
        let mut bind: Vec<rusqlite::types::Value> = allowed_scopes
            .iter()
            .map(|s| rusqlite::types::Value::Text((*s).to_string()))
            .collect();
        bind.push(rusqlite::types::Value::Text(resolved));
        bind.push(rusqlite::types::Value::Integer(as_of_ms));

        let sql = format!(
            "SELECT rel_id, scope, from_entity, relation, to_entity, valid_from_ms, valid_until_ms
             FROM entity_relations
             WHERE scope IN ({placeholders})
               AND (from_entity = ?{ent_idx} OR to_entity = ?{ent_idx})
               AND valid_from_ms <= ?{asof_idx}
               AND (valid_until_ms IS NULL OR valid_until_ms > ?{asof_idx})
             ORDER BY valid_from_ms ASC, rel_id ASC"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(storage)?;
        let out = stmt
            .query_map(rusqlite::params_from_iter(bind), |r| {
                Ok(EntityRelationView {
                    rel_id: r.get(0)?,
                    scope: r.get(1)?,
                    from_entity: r.get(2)?,
                    relation: r.get(3)?,
                    to_entity: r.get(4)?,
                    valid_from_ms: r.get(5)?,
                    valid_until_ms: r.get(6)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    /// Merges an entity alias onto `canonical_entity` with reversible undo (`MEM-05`).
    pub fn merge_entity_alias(
        &mut self,
        merge_id: &str,
        canonical_entity: &str,
        alias_entity: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO entity_merges (merge_id, canonical_entity, alias_entity, active, updated_at_ms)
                 VALUES (?1, ?2, ?3, 1, ?4)
                 ON CONFLICT(alias_entity) DO UPDATE SET
                     merge_id = excluded.merge_id,
                     canonical_entity = excluded.canonical_entity,
                     active = 1,
                     updated_at_ms = excluded.updated_at_ms",
                params![merge_id, canonical_entity, alias_entity, now_ms],
            )
            .map_err(storage)?;
        Ok(())
    }

    pub fn undo_entity_merge(&mut self, merge_id: &str, now_ms: i64) -> Result<(), ContractError> {
        let changed = self
            .conn
            .execute(
                "UPDATE entity_merges SET active = 0, updated_at_ms = ?1 WHERE merge_id = ?2",
                params![now_ms, merge_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("entity merge {merge_id}")));
        }
        Ok(())
    }

    pub fn resolve_entity_alias(&self, entity: &str) -> Result<String, ContractError> {
        let mapped: Option<String> = self
            .conn
            .query_row(
                "SELECT canonical_entity FROM entity_merges WHERE alias_entity = ?1 AND active = 1",
                [entity],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?;
        Ok(mapped.unwrap_or_else(|| entity.to_string()))
    }

    pub fn memory_timeline(
        &self,
        allowed_scopes: &[&str],
        from_ms: i64,
        to_ms: i64,
        limit: usize,
    ) -> Result<Vec<MemoryTimelineEntry>, ContractError> {
        if allowed_scopes.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let placeholders = (1..=allowed_scopes.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let f_idx = allowed_scopes.len() + 1;
        let t_idx = allowed_scopes.len() + 2;
        let l_idx = allowed_scopes.len() + 3;
        let mut bind: Vec<rusqlite::types::Value> = allowed_scopes
            .iter()
            .map(|s| rusqlite::types::Value::Text((*s).to_string()))
            .collect();
        bind.push(rusqlite::types::Value::Integer(from_ms));
        bind.push(rusqlite::types::Value::Integer(to_ms));
        bind.push(rusqlite::types::Value::Integer(limit as i64));

        let sql = format!(
            "SELECT record_id, scope, source_kind, source_ref, statement, valid_from_ms
             FROM memory_records
             WHERE scope IN ({placeholders})
               AND superseded_by_id IS NULL
               AND record_id NOT IN (SELECT record_id FROM deletion_tombstones)
               AND valid_from_ms BETWEEN ?{f_idx} AND ?{t_idx}
             ORDER BY valid_from_ms ASC, record_id ASC
             LIMIT ?{l_idx}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(storage)?;
        let out = stmt
            .query_map(rusqlite::params_from_iter(bind), |r| {
                Ok(MemoryTimelineEntry {
                    record_id: r.get(0)?,
                    scope: r.get(1)?,
                    source_kind: r.get(2)?,
                    source_ref: r.get(3)?,
                    statement: r.get(4)?,
                    valid_from_ms: r.get(5)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    /// Exports active non-deleted records within `allowed_scopes` to portable JSON (`MEM-10`).
    pub fn export_portable_knowledge_json(
        &self,
        allowed_scopes: &[&str],
    ) -> Result<String, ContractError> {
        if allowed_scopes.is_empty() {
            return serde_json::to_string_pretty(&PortableBundle {
                format_version: 1,
                records: Vec::new(),
            })
            .map_err(|e| ContractError::Serialization(e.to_string()));
        }
        let placeholders = (1..=allowed_scopes.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let bind: Vec<rusqlite::types::Value> = allowed_scopes
            .iter()
            .map(|s| rusqlite::types::Value::Text((*s).to_string()))
            .collect();
        let sql = format!(
            "SELECT record_id, memory_class, scope, sensitivity, source_kind, source_ref,
                    statement, confidence_bp, valid_from_ms, expires_at_ms
             FROM memory_records
             WHERE scope IN ({placeholders})
               AND superseded_by_id IS NULL
               AND record_id NOT IN (SELECT record_id FROM deletion_tombstones)
             ORDER BY record_id ASC"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(storage)?;
        let records = stmt
            .query_map(rusqlite::params_from_iter(bind), |r| {
                Ok(MemoryEntryInput {
                    record_id: r.get(0)?,
                    memory_class: r.get(1)?,
                    scope: r.get(2)?,
                    sensitivity: r.get(3)?,
                    source_kind: r.get(4)?,
                    source_ref: r.get(5)?,
                    statement: r.get(6)?,
                    confidence_bp: r.get(7)?,
                    valid_from_ms: r.get(8)?,
                    expires_at_ms: r.get(9)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        serde_json::to_string_pretty(&PortableBundle {
            format_version: 1,
            records,
        })
        .map_err(|e| ContractError::Serialization(e.to_string()))
    }

    /// Reimports portable JSON idempotently without duplicating existing or tombstoned IDs (`MEM-10`).
    pub fn import_portable_knowledge_json(
        &mut self,
        raw_json: &str,
        now_ms: i64,
    ) -> Result<(usize, usize), ContractError> {
        self.ensure_storage_writable()?;
        let bundle: PortableBundle = serde_json::from_str(raw_json)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let mut imported = 0usize;
        let mut skipped = 0usize;
        for rec in &bundle.records {
            let exists_or_tombstoned: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM memory_records WHERE record_id = ?1)
                         OR EXISTS(SELECT 1 FROM deletion_tombstones WHERE record_id = ?1)",
                    [&rec.record_id],
                    |r| r.get(0),
                )
                .map_err(storage)?;
            if exists_or_tombstoned {
                skipped += 1;
                continue;
            }
            self.insert_memory(rec, now_ms)?;
            imported += 1;
        }
        Ok((imported, skipped))
    }

    /// Scoped retrieval with explicit source & relevance explanation (`MEM-13`).
    pub fn search_memory_with_explanation(
        &self,
        fts_query: &str,
        allowed_scopes: &[&str],
        now_ms: i64,
        limit: usize,
    ) -> Result<Vec<ExplainedMemoryHit>, ContractError> {
        let hits = self.search_memory_scoped(fts_query, allowed_scopes, false, now_ms, limit)?;
        Ok(hits
            .into_iter()
            .map(|h| {
                let explanation = format!(
                    "Matched FTS5 query '{}' from {} source '{}' ({})",
                    fts_query, h.source_kind, h.source_ref, h.sensitivity
                );
                ExplainedMemoryHit {
                    record_id: h.record_id,
                    statement: h.statement,
                    source_kind: h.source_kind,
                    source_ref: h.source_ref,
                    explanation,
                }
            })
            .collect())
    }
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}
