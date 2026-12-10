//! Owner-authorized evidence acquisition for an ordinary suspended capability gap.

use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::{world::storage, DurableStore};

const POLICY_REVISION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchGrant {
    pub url: String,
    pub destination: String,
    pub question: String,
    pub expected_passage: String,
    pub max_requests: u32,
    pub max_response_bytes: usize,
    pub max_elapsed_ms: i64,
    pub token_budget: u32,
    pub retry_limit: u32,
    pub expires_at_ms: i64,
    pub stop_condition: String,
    pub policy_revision: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoundResearch {
    pub gap_id: String,
    pub goal_id: String,
    pub task_id: String,
    pub scope: String,
    pub capability: String,
    pub grant: ResearchGrant,
}

impl BoundResearch {
    pub fn digest(&self) -> Result<String, ContractError> {
        Ok(sha256_hex(&serde_json::to_vec(self).map_err(serialization)?))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchEvidence {
    pub url: String,
    pub revision_sha256: String,
    pub retrieved_at_ms: i64,
    pub byte_len: usize,
    pub supporting_passage: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchRun {
    pub contract: BoundResearch,
    pub digest: String,
    pub attempts: u32,
    pub started_at_ms: Option<i64>,
    pub lease_until_ms: Option<i64>,
    pub last_failure: Option<String>,
    pub evidence: Option<ResearchEvidence>,
}

fn serialization(error: serde_json::Error) -> ContractError {
    ContractError::Serialization(error.to_string())
}

fn denied(reason: &str) -> ContractError {
    ContractError::PolicyDenied { reason: reason.into() }
}

fn verify_live(tx: &Transaction<'_>, gap_id: &str) -> Result<(), ContractError> {
    let paused: bool = tx.query_row(
        "SELECT global_pause FROM system_control WHERE singleton_id=1", [], |row| row.get(0),
    ).map_err(storage)?;
    if paused {
        return Err(ContractError::GlobalPauseActive { reason: "acquisition paused".into() });
    }
    let pending: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM asda_capability_gaps g JOIN tasks t ON t.task_id=g.originating_task_id
         WHERE g.gap_id=?1 AND t.status='blocked' AND t.status_reason='acquisition_pending')",
        [gap_id], |row| row.get(0),
    ).map_err(storage)?;
    if !pending {
        return Err(denied("acquisition is no longer suspended"));
    }
    Ok(())
}

fn load(conn: &rusqlite::Connection, gap_id: &str) -> Result<ResearchRun, ContractError> {
    let json: String = conn.query_row(
        "SELECT payload_json FROM outbox_events WHERE event_id=?1 AND origin_transition='acquisition_research'",
        [format!("research:{gap_id}")], |row| row.get(0),
    ).optional().map_err(storage)?.ok_or_else(|| ContractError::NotFound("research authorization".into()))?;
    let run: ResearchRun = serde_json::from_str(&json).map_err(serialization)?;
    if run.contract.gap_id != gap_id || run.digest != run.contract.digest()?
        || run.contract.grant.policy_revision != POLICY_REVISION
    {
        return Err(denied("research contract digest mismatch"));
    }
    Ok(run)
}

fn save(tx: &Transaction<'_>, run: &ResearchRun, finished: bool, now_ms: i64) -> Result<(), ContractError> {
    tx.execute(
        "UPDATE outbox_events SET payload_json=?2,attempt_count=?3,
          delivery_status=CASE WHEN ?4 THEN 'delivered' ELSE 'pending' END,
          delivered_at_ms=CASE WHEN ?4 THEN ?5 ELSE NULL END
          WHERE event_id=?1",
        params![format!("research:{}",run.contract.gap_id), serde_json::to_string(run).map_err(serialization)?,
            run.attempts, finished, now_ms],
    ).map_err(storage)?;
    Ok(())
}

impl DurableStore {
    pub fn bind_acquisition_research(&self, gap_id: &str, grant: ResearchGrant) -> Result<BoundResearch, ContractError> {
        let (goal_id, task_id, scope, capability) = self.conn.query_row(
            "SELECT t.goal_id,t.task_id,g.scope,g.requested_capability
             FROM asda_capability_gaps g JOIN tasks t ON t.task_id=g.originating_task_id
             WHERE g.gap_id=?1 AND g.eligible_for_research=1 AND t.scope=g.scope",
            [gap_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
        ).optional().map_err(storage)?.ok_or_else(|| ContractError::NotFound("eligible gap".into()))?;
        let authority = grant.url.strip_prefix("https://").and_then(|url| url.split('/').next());
        if grant.url.len() > 2048 || grant.url.contains(['?', '#', '\\'])
            || grant.url.chars().any(|c| c.is_whitespace() || c.is_control())
            || authority != Some(grant.destination.as_str())
            || !grant.destination.contains('.')
            || !grant.destination.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-".contains(&b))
            || !(1..=3).contains(&grant.max_requests) || grant.retry_limit >= grant.max_requests
            || !(1..=262_144).contains(&grant.max_response_bytes)
            || !(1_000..=60_000).contains(&grant.max_elapsed_ms)
            || grant.policy_revision != POLICY_REVISION || grant.token_budget != 0
            || grant.stop_condition != "first_matching_passage"
            || grant.question.trim().is_empty() || grant.question.len() > 1024
            || grant.expected_passage.trim().is_empty() || grant.expected_passage.len() > 512
        {
            return Err(denied("unsupported research source, evidence or budget"));
        }
        Ok(BoundResearch { gap_id: gap_id.into(), goal_id, task_id, scope, capability, grant })
    }

    pub fn authorize_acquisition_research(
        &mut self, bound: BoundResearch, digest: &str, now_ms: i64,
    ) -> Result<ResearchRun, ContractError> {
        // Rebind from trusted database identities even when called outside the CLI.
        let bound = self.bind_acquisition_research(&bound.gap_id, bound.grant)?;
        if bound.digest()? != digest || bound.grant.expires_at_ms <= now_ms {
            return Err(denied("wrong research digest or expired authorization"));
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        verify_live(&tx, &bound.gap_id)?;
        let run = ResearchRun { contract: bound, digest: digest.into(), attempts: 0,
            started_at_ms: None, lease_until_ms: None, last_failure: None, evidence: None };
        let key = format!("research:{}", run.contract.gap_id);
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO outbox_events(event_id,correlation_id,origin_transition,payload_json,delivery_status,created_at_ms)
             VALUES (?1,?1,'acquisition_research',?2,'pending',?3)",
            params![key,serde_json::to_string(&run).map_err(serialization)?,now_ms],
        ).map_err(storage)?;
        if inserted == 0 {
            let current = load(&tx, &run.contract.gap_id)?;
            if current.digest != digest {
                return Err(denied("research authorization is immutable"));
            }
            return Ok(current);
        }
        tx.commit().map_err(storage)?;
        Ok(run)
    }

    pub fn acquisition_research(&self, gap_id: &str) -> Result<ResearchRun, ContractError> {
        load(&self.conn, gap_id)
    }

    pub fn claim_acquisition_research(&mut self, gap_id: &str, now_ms: i64) -> Result<(ResearchRun, u64), ContractError> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        verify_live(&tx, gap_id)?;
        let mut run = load(&tx, gap_id)?;
        let grant = &run.contract.grant;
        if run.evidence.is_some() || run.attempts >= grant.max_requests.min(grant.retry_limit + 1)
            || run.lease_until_ms.is_some_and(|until| now_ms < until)
        {
            return Err(denied("research completed, already claimed or request limit exhausted"));
        }
        let start = *run.started_at_ms.get_or_insert(now_ms);
        let deadline = grant.expires_at_ms.min(start.saturating_add(grant.max_elapsed_ms));
        let seconds = (deadline.saturating_sub(now_ms) / 1000).min(10);
        if seconds < 1 || now_ms < start {
            return Err(denied("research time budget or authorization exhausted"));
        }
        run.lease_until_ms = Some(now_ms + seconds * 1000);
        run.attempts += 1;
        save(&tx, &run, false, now_ms)?;
        tx.commit().map_err(storage)?;
        Ok((run, seconds as u64))
    }

    pub fn finish_acquisition_research(
        &mut self, gap_id: &str, attempt: u32, evidence: Option<ResearchEvidence>, now_ms: i64,
    ) -> Result<ResearchRun, ContractError> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        verify_live(&tx, gap_id)?;
        let mut run = load(&tx, gap_id)?;
        if run.attempts != attempt || run.lease_until_ms.is_none_or(|deadline| now_ms >= deadline)
            || now_ms >= run.contract.grant.expires_at_ms
        {
            return Err(denied("research attempt lost its lease"));
        }
        if let Some(item) = &evidence {
            if item.url != run.contract.grant.url || item.byte_len > run.contract.grant.max_response_bytes
                || item.supporting_passage != run.contract.grant.expected_passage
                || item.retrieved_at_ms != now_ms
                || item.revision_sha256.len() != 64 || !item.revision_sha256.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(denied("research evidence differs from authorized source or requirements"));
            }
        }
        run.lease_until_ms = None;
        run.last_failure = evidence.is_none().then(|| "source unavailable or expected passage absent".into());
        run.evidence = evidence;
        save(&tx, &run, run.evidence.is_some(), now_ms)?;
        tx.commit().map_err(storage)?;
        Ok(run)
    }
}
