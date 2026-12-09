//! Indexed subject/relation claims. Consolidation retains each source and abstains on disagreement.
use std::collections::BTreeMap;
use cognitive_contracts::ContractError;
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::{DurableStore, MemoryEntryInput};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactInput {
    pub subject: String,
    pub relation: String,
    pub statement: String,
    pub source_ref: String,
    pub scope: String,
    pub expires_at_ms: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Evidence {
    pub record_id: String,
    pub source_ref: String,
    pub source_kind: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WorldAnswer {
    pub answer: Option<String>,
    pub claims: BTreeMap<String, Vec<Evidence>>,
    pub truncated: bool,
}

pub(crate) fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}

impl DurableStore {
    /// The local owner supplies each assertion. Correction keeps its subject, relation and scope.
    pub fn record_owner_fact(&mut self, fact: &FactInput, replaces: Option<&str>, now: i64)
        -> Result<String, ContractError>
    {
        for (value, max) in [(&fact.subject, 128), (&fact.relation, 128), (&fact.scope, 128),
            (&fact.statement, 4096), (&fact.source_ref, 512)] {
            if value.trim().is_empty() || value.len() > max {
                return Err(ContractError::InvalidState("empty or oversized fact field".into()));
            }
        }
        if fact.expires_at_ms.is_some_and(|expiry| expiry <= now) {
            return Err(ContractError::InvalidState("fact already expired".into()));
        }
        self.ensure_storage_writable()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        let pause: bool = tx.query_row("SELECT global_pause FROM system_control WHERE singleton_id=1",
            [], |r| r.get(0)).map_err(storage)?;
        if pause { return Err(ContractError::GlobalPauseActive { reason: "owner pause".into() }); }
        let id: String = tx.query_row("SELECT 'fact-' || lower(hex(randomblob(16)))", [], |r| r.get(0)).map_err(storage)?;
        let sensitivity = if fact.scope == "career.private" { "private_career" } else { "personal" };
        Self::insert_memory_rows(&tx, &MemoryEntryInput {
            record_id: id.clone(), memory_class: "semantic".into(), scope: fact.scope.clone(),
            sensitivity: sensitivity.into(), source_kind: "owner_confirmed".into(), source_ref: fact.source_ref.clone(),
            statement: fact.statement.clone(), confidence_bp: 10000, valid_from_ms: now,
            expires_at_ms: fact.expires_at_ms,
        }, now)?;
        tx.execute("INSERT INTO world_fact_sources VALUES (?1,?2,?3)",
            params![id, fact.subject, fact.relation]).map_err(storage)?;
        if let Some(old) = replaces {
            let n = tx.execute("UPDATE memory_records SET superseded_by_id=?1
                WHERE record_id=?2 AND scope=?3 AND superseded_by_id IS NULL AND record_id IN
                (SELECT record_id FROM world_fact_sources WHERE subject=?4 AND relation=?5)",
                params![id,old,fact.scope,fact.subject,fact.relation]).map_err(storage)?;
            if n != 1 { return Err(ContractError::InvalidState("source changed or belongs to another fact".into())); }
        }
        tx.commit().map_err(storage)?;
        Ok(id)
    }

    pub fn world_answer(&self, scope: &str, subject: &str, relation: &str, now: i64)
        -> Result<WorldAnswer, ContractError>
    {
        let cached: Option<String> = self.conn.query_row(
            "SELECT answer_json FROM world_context WHERE scope=?1 AND subject=?2 AND relation=?3
             AND built_at<=?4 AND (valid_until IS NULL OR valid_until>?4)",
            params![scope,subject,relation,now], |r| r.get(0),
        ).optional().map_err(storage)?;
        if let Some(raw) = cached {
            return serde_json::from_str(&raw).map_err(|e| ContractError::Serialization(e.to_string()));
        }
        Self::resolve_world_fact(&self.conn, scope, subject, relation, now)
    }

    fn resolve_world_fact(conn: &rusqlite::Connection, scope: &str, subject: &str, relation: &str, now: i64)
        -> Result<WorldAnswer, ContractError>
    {
        let mut stmt = conn.prepare("SELECT m.statement,m.record_id,m.source_ref,m.source_kind
            FROM world_fact_sources w JOIN memory_records m USING(record_id)
            WHERE w.subject=?1 AND w.relation=?2 AND m.scope=?3 AND m.superseded_by_id IS NULL
              AND m.valid_from_ms<=?4 AND (m.expires_at_ms IS NULL OR m.expires_at_ms>?4)
            ORDER BY m.statement,m.record_id LIMIT 65").map_err(storage)?;
        let mut rows = stmt.query(params![subject,relation,scope,now]).map_err(storage)?;
        let mut claims = BTreeMap::<String,Vec<Evidence>>::new();
        let mut truncated = false;
        for index in 0..65 {
            let Some(row) = rows.next().map_err(storage)? else { break };
            if index == 64 { truncated = true; break; }
            claims.entry(row.get(0).map_err(storage)?).or_default().push(Evidence {
                record_id: row.get(1).map_err(storage)?, source_ref: row.get(2).map_err(storage)?,
                source_kind: row.get(3).map_err(storage)?,
            });
        }
        let answer = if !truncated && claims.len() == 1 { claims.keys().next().cloned() } else { None };
        Ok(WorldAnswer { answer, claims, truncated })
    }

    /// Consolidate one idle batch. Mutations invalidate contexts inside the writer transaction.
    pub fn consolidate_world(&mut self, now: i64) -> Result<usize, ContractError> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        let busy: bool = tx.query_row(
            "SELECT (SELECT global_pause FROM system_control WHERE singleton_id=1) OR EXISTS
             (SELECT 1 FROM tasks WHERE status IN ('queued','leased','planning','executing','verifying','retry_wait'))",
            [], |row| row.get(0),
        ).map_err(storage)?;
        if busy { return Ok(0); }
        let topics: Vec<(String,String,String)> = {
            let mut stmt = tx.prepare(
                "SELECT DISTINCT m.scope,w.subject,w.relation FROM world_fact_sources w
                 JOIN memory_records m USING(record_id)
                 LEFT JOIN world_context c ON (c.scope,c.subject,c.relation)=(m.scope,w.subject,w.relation)
                 WHERE m.sensitivity IN ('personal','public') AND
                 (c.built_at IS NULL OR c.valid_until<=?1) LIMIT 16",
            ).map_err(storage)?;
            let rows = stmt.query_map([now], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(storage)?;
            rows.collect::<Result<_,_>>().map_err(storage)?
        };
        for (scope,subject,relation) in &topics {
            let answer = Self::resolve_world_fact(&tx, scope, subject, relation, now)?;
            let boundary: Option<i64> = tx.query_row(
                "WITH sources AS (SELECT valid_from_ms,expires_at_ms FROM world_fact_sources
                 JOIN memory_records USING(record_id) WHERE scope=?1 AND subject=?2 AND relation=?3
                 AND superseded_by_id IS NULL)
                 SELECT MIN(t) FROM (SELECT valid_from_ms AS t FROM sources
                 UNION ALL SELECT expires_at_ms FROM sources) WHERE t>?4",
                params![scope,subject,relation,now], |r| r.get(0),
            ).map_err(storage)?;
            let json = serde_json::to_string(&answer).map_err(|e| ContractError::Serialization(e.to_string()))?;
            tx.execute("INSERT OR REPLACE INTO world_context VALUES (?1,?2,?3,?4,?5,?6)",
                params![scope,subject,relation,now,boundary,json]).map_err(storage)?;
        }
        tx.commit().map_err(storage)?;
        Ok(topics.len())
    }

    pub fn forget_owner_fact(&mut self, id: &str, now: i64) -> Result<Vec<String>, ContractError> {
        self.conn.query_row("SELECT 1 FROM world_fact_sources WHERE record_id=?1", [id], |_| Ok(()))
            .optional().map_err(storage)?.ok_or_else(|| ContractError::NotFound("owner fact".into()))?;
        self.delete_memory_cascade(id, "owner_forgot_fact", now)
    }
}
