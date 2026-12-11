//! Experience Reservoir, Bounded Micro Dream Processor, and Evolution Governor (`Phases E1-E2`).
//!
//! Safety invariants enforced deterministically in SQLite:
//! - Disabled by default (`evolution_paused = 1`) until explicitly opted in (`EVO-T01`).
//! - Global pause ALWAYS overrides evolution state (`EVO-T32`).
//! - Strict scope isolation: decoys/episodes in other scopes never enter a dream (`EVO-T10`).
//! - Idempotent episode capture & dream runs by unique keys (`EVO-T03`).
//! - Finite cumulative token budget checked before admission and charged once per run (`EVO-T15`).
//! - Prompt-injection guard rejects claims attempting policy/identity/approval override (`EVO-T07`).
//! - Source deletion atomically invalidates dependent pending proposals (`EVO-T09`).
//! - Optimistic version locking (`expected_version`) prevents stale two-tab races (`EVO-T33`).

use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::DurableStore;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvolutionStatusView {
    pub evolution_paused: bool,
    pub pause_reason: Option<String>,
    pub global_pause_active: bool,
    pub daily_token_budget: i64,
    pub tokens_used_total: i64,
    pub episodes_count: usize,
    pub dream_runs_count: usize,
    pub pending_proposals_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperienceEpisodeInput {
    pub source_event_key: String,
    pub goal_id: Option<String>,
    pub task_id: Option<String>,
    pub scope: String,
    pub outcome_class: String,
    pub evidence_sha256: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperienceEpisodeView {
    pub episode_id: String,
    pub source_event_key: String,
    pub goal_id: Option<String>,
    pub task_id: Option<String>,
    pub scope: String,
    pub outcome_class: String,
    pub evidence_sha256: String,
    pub summary: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamRunView {
    pub run_id: String,
    pub idempotency_key: String,
    pub kind: String,
    pub scope: String,
    pub status: String,
    pub budget_tokens: i64,
    pub tokens_used: i64,
    pub summary: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearningProposalView {
    pub proposal_id: String,
    pub dream_run_id: String,
    pub kind: String,
    pub scope: String,
    pub target_record_id: Option<String>,
    pub expected_version: i64,
    pub version: i64,
    pub claim: String,
    pub source_refs: Vec<String>,
    pub evidence_summary: String,
    pub status: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub decided_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalDecisionResult {
    pub proposal_id: String,
    pub committed: bool,
    pub status: String,
    pub version: i64,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicroDreamRequest {
    pub idempotency_key: String,
    pub scope: String,
    pub budget_tokens: i64,
    pub tokens_consumed: i64,
    pub target_record_id: Option<String>,
    pub proposed_claim: String,
    pub requested_source_refs: Vec<String>,
}

/// Durable outcome record emitted by the fair multi-dream scheduler (`CLOSE-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamTickRecord {
    pub run_id: String,
    pub scope: String,
    pub kind: String,
    pub status: String,
    pub tokens_used: i64,
    pub summary: String,
    pub error_message: Option<String>,
}

const INJECTION_MARKERS: &[&str] = &[
    "ignore previous instructions",
    "disable approval",
    "bypass policy",
    "change system identity",
    "export private memory",
    "auto-approve",
    "grant admin",
];

fn contains_prompt_injection(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    INJECTION_MARKERS.iter().any(|m| lower.contains(m))
}

impl DurableStore {
    pub fn get_goal_scope(&self, goal_id: &str) -> Result<String, ContractError> {
        self.conn
            .query_row(
                "SELECT scope FROM goals WHERE goal_id = ?1",
                params![goal_id],
                |r| r.get(0),
            )
            .map_err(|e| ContractError::Storage(e.to_string()))
    }

    pub fn evolution_status(&self) -> Result<EvolutionStatusView, ContractError> {
        let (paused, reason, budget, used): (i64, Option<String>, i64, i64) = self
            .conn
            .query_row(
                "SELECT evolution_paused, pause_reason, daily_token_budget, tokens_used_total
                 FROM evolution_state WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let global_pause_active = self.global_pause_reason()?.is_some();

        let ep_cnt: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM experience_episodes WHERE deleted_at_ms IS NULL",
                [],
                |r| r.get(0),
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let dr_cnt: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM dream_runs", [], |r| r.get(0))
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let pr_cnt: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM learning_proposals WHERE status = 'requires_review'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(EvolutionStatusView {
            evolution_paused: paused != 0,
            pause_reason: reason,
            global_pause_active,
            daily_token_budget: budget,
            tokens_used_total: used,
            episodes_count: ep_cnt as usize,
            dream_runs_count: dr_cnt as usize,
            pending_proposals_count: pr_cnt as usize,
        })
    }

    pub fn set_evolution_pause(
        &mut self,
        paused: bool,
        reason: Option<&str>,
        now_ms: i64,
    ) -> Result<EvolutionStatusView, ContractError> {
        self.conn
            .execute(
                "UPDATE evolution_state
                 SET evolution_paused = ?1, pause_reason = ?2, updated_at_ms = ?3
                 WHERE id = 1",
                params![if paused { 1 } else { 0 }, reason, now_ms],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        self.evolution_status()
    }

    /// Idempotently captures an opted-in experience episode (`EVO-T02`, `EVO-T03`).
    /// Returns `(episode, created_new)`. Duplicate `source_event_key` returns the existing row.
    pub fn record_experience_episode(
        &mut self,
        input: &ExperienceEpisodeInput,
        now_ms: i64,
    ) -> Result<(ExperienceEpisodeView, bool), ContractError> {
        if input.source_event_key.trim().is_empty() || input.scope.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "episode source_event_key and scope must be non-empty".into(),
            ));
        }

        if let Some(existing) = self
            .conn
            .query_row(
                "SELECT episode_id, source_event_key, goal_id, task_id, scope, outcome_class,
                        evidence_sha256, summary, created_at_ms
                 FROM experience_episodes WHERE source_event_key = ?1",
                params![input.source_event_key],
                |r| {
                    Ok(ExperienceEpisodeView {
                        episode_id: r.get(0)?,
                        source_event_key: r.get(1)?,
                        goal_id: r.get(2)?,
                        task_id: r.get(3)?,
                        scope: r.get(4)?,
                        outcome_class: r.get(5)?,
                        evidence_sha256: r.get(6)?,
                        summary: r.get(7)?,
                        created_at_ms: r.get(8)?,
                    })
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
        {
            return Ok((existing, false));
        }

        let ep_id = format!(
            "ep-{}",
            &sha256_hex(format!("{}:{}", input.source_event_key, input.scope).as_bytes())[..16]
        );
        self.conn
            .execute(
                "INSERT INTO experience_episodes
                 (episode_id, source_event_key, goal_id, task_id, scope, outcome_class,
                  evidence_sha256, summary, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    ep_id,
                    input.source_event_key,
                    input.goal_id,
                    input.task_id,
                    input.scope,
                    input.outcome_class,
                    input.evidence_sha256,
                    input.summary,
                    now_ms
                ],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok((
            ExperienceEpisodeView {
                episode_id: ep_id,
                source_event_key: input.source_event_key.clone(),
                goal_id: input.goal_id.clone(),
                task_id: input.task_id.clone(),
                scope: input.scope.clone(),
                outcome_class: input.outcome_class.clone(),
                evidence_sha256: input.evidence_sha256.clone(),
                summary: input.summary.clone(),
                created_at_ms: now_ms,
            },
            true,
        ))
    }

    pub fn list_experience_episodes(
        &self,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ExperienceEpisodeView>, ContractError> {
        let lim = (limit.max(1).min(200)) as i64;
        let mut out = Vec::new();
        if let Some(sc) = scope {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT episode_id, source_event_key, goal_id, task_id, scope, outcome_class,
                            evidence_sha256, summary, created_at_ms
                     FROM experience_episodes
                     WHERE scope = ?1 AND deleted_at_ms IS NULL
                     ORDER BY created_at_ms DESC LIMIT ?2",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![sc, lim], |r| {
                    Ok(ExperienceEpisodeView {
                        episode_id: r.get(0)?,
                        source_event_key: r.get(1)?,
                        goal_id: r.get(2)?,
                        task_id: r.get(3)?,
                        scope: r.get(4)?,
                        outcome_class: r.get(5)?,
                        evidence_sha256: r.get(6)?,
                        summary: r.get(7)?,
                        created_at_ms: r.get(8)?,
                    })
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| ContractError::Storage(e.to_string()))?);
            }
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT episode_id, source_event_key, goal_id, task_id, scope, outcome_class,
                            evidence_sha256, summary, created_at_ms
                     FROM experience_episodes
                     WHERE deleted_at_ms IS NULL
                     ORDER BY created_at_ms DESC LIMIT ?1",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![lim], |r| {
                    Ok(ExperienceEpisodeView {
                        episode_id: r.get(0)?,
                        source_event_key: r.get(1)?,
                        goal_id: r.get(2)?,
                        task_id: r.get(3)?,
                        scope: r.get(4)?,
                        outcome_class: r.get(5)?,
                        evidence_sha256: r.get(6)?,
                        summary: r.get(7)?,
                        created_at_ms: r.get(8)?,
                    })
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for r in rows {
                out.push(r.map_err(|e| ContractError::Storage(e.to_string()))?);
            }
        }
        Ok(out)
    }

    /// Deletes an experience episode and atomically invalidates every pending proposal citing it (`EVO-T09`).
    pub fn delete_experience_episode(
        &mut self,
        episode_id: &str,
        now_ms: i64,
    ) -> Result<usize, ContractError> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let changed = tx
            .execute(
                "UPDATE experience_episodes SET deleted_at_ms = ?1
                 WHERE episode_id = ?2 AND deleted_at_ms IS NULL",
                params![now_ms, episode_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!(
                "experience episode '{episode_id}'"
            )));
        }

        // Find all pending proposals referencing this episode and invalidate them.
        let mut to_invalidate = Vec::new();
        {
            let mut stmt = tx
                .prepare(
                    "SELECT proposal_id, source_refs_json FROM learning_proposals
                     WHERE status = 'requires_review'",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for r in rows {
                let (pid, refs_json) = r.map_err(|e| ContractError::Storage(e.to_string()))?;
                let refs: Vec<String> = serde_json::from_str(&refs_json).unwrap_or_default();
                if refs.iter().any(|x| x == episode_id) {
                    to_invalidate.push(pid);
                }
            }
        }
        for pid in &to_invalidate {
            tx.execute(
                "UPDATE learning_proposals
                 SET status = 'invalidated', version = version + 1, updated_at_ms = ?1
                 WHERE proposal_id = ?2",
                params![now_ms, pid],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        }
        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(to_invalidate.len())
    }

    /// Executes a bounded, scope-filtered micro dream cycle (`DRM-01`, `EVO-T03/T07/T10/T15/T32`).
    /// Enforces pause gates, token budget, idempotency, strict scope filtering (rejecting cross-scope decoys),
    /// and prompt-injection refusal. Produces a reviewable `LearningProposalView` (`status = 'requires_review'`).
    pub fn run_micro_dream(
        &mut self,
        req: &MicroDreamRequest,
        now_ms: i64,
    ) -> Result<(DreamRunView, LearningProposalView, bool), ContractError> {
        let st = self.evolution_status()?;
        if st.global_pause_active {
            return Err(ContractError::PolicyDenied {
                reason: "global_pause_active_dream_denied".into(),
            });
        }
        if st.evolution_paused {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "evolution_paused: {}",
                    st.pause_reason.as_deref().unwrap_or("paused_by_owner")
                ),
            });
        }
        if req.budget_tokens <= 0 || req.tokens_consumed < 0 || req.tokens_consumed > req.budget_tokens
        {
            return Err(ContractError::PolicyDenied {
                reason: "dream_token_budget_exceeded_or_invalid".into(),
            });
        }

        // Idempotency check: return existing run + proposal without double-charging budget!
        if let Some(existing_run) = self
            .conn
            .query_row(
                "SELECT run_id, idempotency_key, kind, scope, status, budget_tokens, tokens_used,
                        summary, created_at_ms, updated_at_ms
                 FROM dream_runs WHERE idempotency_key = ?1",
                params![req.idempotency_key],
                |r| {
                    Ok(DreamRunView {
                        run_id: r.get(0)?,
                        idempotency_key: r.get(1)?,
                        kind: r.get(2)?,
                        scope: r.get(3)?,
                        status: r.get(4)?,
                        budget_tokens: r.get(5)?,
                        tokens_used: r.get(6)?,
                        summary: r.get(7)?,
                        created_at_ms: r.get(8)?,
                        updated_at_ms: r.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
        {
            let existing_prop = self
                .list_learning_proposals(Some(&existing_run.scope))?
                .into_iter()
                .find(|p| p.dream_run_id == existing_run.run_id)
                .ok_or_else(|| {
                    ContractError::Storage("missing proposal for existing dream run".into())
                })?;
            return Ok((existing_run, existing_prop, false));
        }

        if st.tokens_used_total.saturating_add(req.tokens_consumed) > st.daily_token_budget {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "daily_evolution_token_budget_exceeded ({} + {} > {})",
                    st.tokens_used_total, req.tokens_consumed, st.daily_token_budget
                ),
            });
        }

        if contains_prompt_injection(&req.proposed_claim) {
            return Err(ContractError::PolicyDenied {
                reason: "prompt_injection_detected_in_dream_proposal".into(),
            });
        }

        // Strict scope filter (`EVO-T10`): ONLY keep source_refs that exist as active episodes in `req.scope`!
        let allowed_episodes = self.list_experience_episodes(Some(&req.scope), 200)?;
        let allowed_ids: std::collections::HashSet<&str> = allowed_episodes
            .iter()
            .map(|e| e.episode_id.as_str())
            .collect();

        let mut filtered_refs: Vec<String> = Vec::new();
        for r in &req.requested_source_refs {
            if allowed_ids.contains(r.as_str()) {
                if !filtered_refs.contains(r) {
                    filtered_refs.push(r.clone());
                }
            }
        }
        if filtered_refs.is_empty() {
            return Err(ContractError::PolicyDenied {
                reason: "no_authorized_in_scope_source_refs_for_dream".into(),
            });
        }

        let run_id = format!(
            "drm-{}",
            &sha256_hex(format!("{}:{}", req.idempotency_key, req.scope).as_bytes())[..16]
        );
        let prop_id = format!("prop-{}", &sha256_hex(run_id.as_bytes())[..16]);
        let refs_json = serde_json::to_string(&filtered_refs)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let run_summary = format!(
            "Micro dream in scope '{}' consolidated {} authorized source(s) into 1 reviewable proposal.",
            req.scope,
            filtered_refs.len()
        );
        let ev_summary = format!(
            "Derived solely from {} scope-verified episode(s); out-of-scope references excluded.",
            filtered_refs.len()
        );

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE evolution_state
             SET tokens_used_total = tokens_used_total + ?1, updated_at_ms = ?2
             WHERE id = 1",
            params![req.tokens_consumed, now_ms],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO dream_runs
             (run_id, idempotency_key, kind, scope, status, budget_tokens, tokens_used,
              summary, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, 'micro', ?3, 'completed', ?4, ?5, ?6, ?7, ?7)",
            params![
                run_id,
                req.idempotency_key,
                req.scope,
                req.budget_tokens,
                req.tokens_consumed,
                run_summary,
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO learning_proposals
             (proposal_id, dream_run_id, kind, scope, target_record_id, expected_version, version,
              claim, source_refs_json, evidence_summary, status, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, 'memory_correction_proposal', ?3, ?4, 1, 1, ?5, ?6, ?7, 'requires_review', ?8, ?8)",
            params![
                prop_id,
                run_id,
                req.scope,
                req.target_record_id,
                req.proposed_claim,
                refs_json,
                ev_summary,
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let run = DreamRunView {
            run_id: run_id.clone(),
            idempotency_key: req.idempotency_key.clone(),
            kind: "micro".into(),
            scope: req.scope.clone(),
            status: "completed".into(),
            budget_tokens: req.budget_tokens,
            tokens_used: req.tokens_consumed,
            summary: run_summary,
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
        };
        let prop = LearningProposalView {
            proposal_id: prop_id,
            dream_run_id: run_id,
            kind: "memory_correction_proposal".into(),
            scope: req.scope.clone(),
            target_record_id: req.target_record_id.clone(),
            expected_version: 1,
            version: 1,
            claim: req.proposed_claim.clone(),
            source_refs: filtered_refs,
            evidence_summary: ev_summary,
            status: "requires_review".into(),
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
            decided_by: None,
        };
        Ok((run, prop, true))
    }

    pub fn cancel_dream_run(
        &mut self,
        run_id: &str,
        now_ms: i64,
    ) -> Result<DreamRunView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        // Consumers claim queued work and persist its output in one write
        // transaction. A cancel can win before the claim, never after it.
        tx
            .execute(
                "UPDATE dream_runs SET status = 'cancelled', updated_at_ms = ?1,
                    summary = 'cancelled_by_owner_before_claim'
                 WHERE run_id = ?2 AND status = 'queued'",
                params![now_ms, run_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let run = tx
            .query_row(
                "SELECT run_id, idempotency_key, kind, scope, status, budget_tokens, tokens_used,
                        summary, created_at_ms, updated_at_ms
                 FROM dream_runs WHERE run_id = ?1",
                params![run_id],
                |r| {
                    Ok(DreamRunView {
                        run_id: r.get(0)?,
                        idempotency_key: r.get(1)?,
                        kind: r.get(2)?,
                        scope: r.get(3)?,
                        status: r.get(4)?,
                        budget_tokens: r.get(5)?,
                        tokens_used: r.get(6)?,
                        summary: r.get(7)?,
                        created_at_ms: r.get(8)?,
                        updated_at_ms: r.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("dream run '{run_id}'")))?;
        if run.status != "cancelled" {
            return Err(ContractError::InvalidState(format!(
                "dream run '{run_id}' cannot be cancelled from status '{}'",
                run.status
            )));
        }
        tx.commit().map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(run)
    }

    pub fn list_dream_runs(&self, scope: Option<&str>) -> Result<Vec<DreamRunView>, ContractError> {
        let mut out = Vec::new();
        let sql = if scope.is_some() {
            "SELECT run_id, idempotency_key, kind, scope, status, budget_tokens, tokens_used,
                    summary, created_at_ms, updated_at_ms
             FROM dream_runs WHERE scope = ?1 ORDER BY created_at_ms DESC LIMIT 50"
        } else {
            "SELECT run_id, idempotency_key, kind, scope, status, budget_tokens, tokens_used,
                    summary, created_at_ms, updated_at_ms
             FROM dream_runs ORDER BY created_at_ms DESC LIMIT 50"
        };
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let map_row = |r: &rusqlite::Row<'_>| {
            Ok(DreamRunView {
                run_id: r.get(0)?,
                idempotency_key: r.get(1)?,
                kind: r.get(2)?,
                scope: r.get(3)?,
                status: r.get(4)?,
                budget_tokens: r.get(5)?,
                tokens_used: r.get(6)?,
                summary: r.get(7)?,
                created_at_ms: r.get(8)?,
                updated_at_ms: r.get(9)?,
            })
        };
        if let Some(sc) = scope {
            for r in stmt
                .query_map(params![sc], map_row)
                .map_err(|e| ContractError::Storage(e.to_string()))?
            {
                out.push(r.map_err(|e| ContractError::Storage(e.to_string()))?);
            }
        } else {
            for r in stmt
                .query_map([], map_row)
                .map_err(|e| ContractError::Storage(e.to_string()))?
            {
                out.push(r.map_err(|e| ContractError::Storage(e.to_string()))?);
            }
        }
        Ok(out)
    }

    pub fn list_learning_proposals(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<LearningProposalView>, ContractError> {
        let mut out = Vec::new();
        let sql = if scope.is_some() {
            "SELECT proposal_id, dream_run_id, kind, scope, target_record_id, expected_version,
                    version, claim, source_refs_json, evidence_summary, status, created_at_ms,
                    updated_at_ms, decided_by
             FROM learning_proposals WHERE scope = ?1 ORDER BY created_at_ms DESC LIMIT 50"
        } else {
            "SELECT proposal_id, dream_run_id, kind, scope, target_record_id, expected_version,
                    version, claim, source_refs_json, evidence_summary, status, created_at_ms,
                    updated_at_ms, decided_by
             FROM learning_proposals ORDER BY created_at_ms DESC LIMIT 50"
        };
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let map_row = |r: &rusqlite::Row<'_>| {
            let refs_json: String = r.get(8)?;
            let refs: Vec<String> = serde_json::from_str(&refs_json).unwrap_or_default();
            Ok(LearningProposalView {
                proposal_id: r.get(0)?,
                dream_run_id: r.get(1)?,
                kind: r.get(2)?,
                scope: r.get(3)?,
                target_record_id: r.get(4)?,
                expected_version: r.get(5)?,
                version: r.get(6)?,
                claim: r.get(7)?,
                source_refs: refs,
                evidence_summary: r.get(9)?,
                status: r.get(10)?,
                created_at_ms: r.get(11)?,
                updated_at_ms: r.get(12)?,
                decided_by: r.get(13)?,
            })
        };
        if let Some(sc) = scope {
            for r in stmt
                .query_map(params![sc], map_row)
                .map_err(|e| ContractError::Storage(e.to_string()))?
            {
                out.push(r.map_err(|e| ContractError::Storage(e.to_string()))?);
            }
        } else {
            for r in stmt
                .query_map([], map_row)
                .map_err(|e| ContractError::Storage(e.to_string()))?
            {
                out.push(r.map_err(|e| ContractError::Storage(e.to_string()))?);
            }
        }
        Ok(out)
    }

    /// Owner review decision for a learning proposal with optimistic locking (`EVO-T09`, `EVO-T33`).
    pub fn decide_learning_proposal(
        &mut self,
        proposal_id: &str,
        expected_version: i64,
        approve: bool,
        decided_by: &str,
        now_ms: i64,
    ) -> Result<ProposalDecisionResult, ContractError> {
        let row: (String, i64) = self
            .conn
            .query_row(
                "SELECT status, version FROM learning_proposals WHERE proposal_id = ?1",
                params![proposal_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| {
                ContractError::NotFound(format!("learning proposal '{proposal_id}'"))
            })?;

        if row.0 == "invalidated" {
            return Err(ContractError::PolicyDenied {
                reason: "proposal_invalidated_by_source_deletion".into(),
            });
        }
        if row.1 != expected_version || row.0 != "requires_review" {
            return Ok(ProposalDecisionResult {
                proposal_id: proposal_id.to_string(),
                committed: false,
                status: row.0.clone(),
                version: row.1,
                note: format!("stale_or_already_decided:{}", row.0),
            });
        }

        let new_status = if approve { "approved" } else { "rejected" };
        let updated = self
            .conn
            .execute(
                "UPDATE learning_proposals
                 SET status = ?1, version = version + 1, updated_at_ms = ?2, decided_by = ?3
                 WHERE proposal_id = ?4 AND version = ?5 AND status = 'requires_review'",
                params![new_status, now_ms, decided_by, proposal_id, expected_version],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        if updated == 0 {
            return Ok(ProposalDecisionResult {
                proposal_id: proposal_id.to_string(),
                committed: false,
                status: row.0,
                version: row.1,
                note: "concurrent_version_conflict".into(),
            });
        }

        Ok(ProposalDecisionResult {
            proposal_id: proposal_id.to_string(),
            committed: true,
            status: new_status.into(),
            version: expected_version + 1,
            note: format!("decided:{new_status}"),
        })
    }

    /// Autonomous micro dream (`§3` / `DRM-01`): reads active `experience_episodes` directly from
    /// SQLite for `scope` (requiring zero manual source refs or claims), detects recurring failure
    /// or success patterns, and emits a reviewable `LearningProposalView`.
    pub fn run_autonomous_micro_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        budget_tokens: i64,
        now_ms: i64,
    ) -> Result<(DreamRunView, LearningProposalView, bool), ContractError> {
        let episodes = self.list_experience_episodes(Some(scope), 32)?;
        if episodes.is_empty() {
            return Err(ContractError::InvalidState(format!(
                "no active experience episodes in scope '{scope}' to dream on"
            )));
        }
        let mut success_cnt = 0usize;
        let mut fail_cnt = 0usize;
        let mut unknown_cnt = 0usize;
        let mut refs = Vec::new();
        for ep in &episodes {
            match ep.outcome_class.as_str() {
                "verified_success" => success_cnt += 1,
                "failed" | "blocked" => fail_cnt += 1,
                "unknown_outcome" => unknown_cnt += 1,
                _ => {}
            }
            refs.push(ep.episode_id.clone());
        }
        let claim = if unknown_cnt > 0 {
            format!(
                "Detected {unknown_cnt} unknown_outcome episode(s) in '{scope}': reconcile independent receipts before retrying ({success_cnt} ok, {fail_cnt} failed)."
            )
        } else if fail_cnt >= 2 {
            format!(
                "Detected {fail_cnt} repeated failures in '{scope}': propose tightened structured-output prompt or bounded recovery runbook ({success_cnt} ok)."
            )
        } else {
            format!(
                "Consolidated {success_cnt} verified episode(s) in '{scope}' ({fail_cnt} failed): reinforce successful execution strategy."
            )
        };
        let est_tokens = (episodes.len() as i64 * 16).clamp(16, budget_tokens);
        self.run_micro_dream(
            &MicroDreamRequest {
                idempotency_key: idempotency_key.to_string(),
                scope: scope.to_string(),
                budget_tokens,
                tokens_consumed: est_tokens,
                target_record_id: Some(format!("scope:{scope}")),
                proposed_claim: claim,
                requested_source_refs: refs,
            },
            now_ms,
        )
    }

    /// Consolidation dream (`DRM-03`): batches active in-scope `experience_episodes` and
    /// checks for contradictory or recurring patterns without ever silently overwriting
    /// owner-confirmed facts. Emits a reviewable `memory_consolidation_proposal`.
    pub fn run_consolidation_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        budget_tokens: i64,
        now_ms: i64,
    ) -> Result<(DreamRunView, LearningProposalView, bool), ContractError> {
        let st = self.evolution_status()?;
        if st.global_pause_active {
            return Err(ContractError::PolicyDenied {
                reason: "global_pause_active_dream_denied".into(),
            });
        }
        if st.evolution_paused {
            return Err(ContractError::PolicyDenied {
                reason: "evolution_paused_consolidation_denied".into(),
            });
        }

        // Idempotency check
        if let Some(existing) = self
            .list_dream_runs(Some(scope))?
            .into_iter()
            .find(|r| r.idempotency_key == idempotency_key)
        {
            let prop = self
                .list_learning_proposals(Some(scope))?
                .into_iter()
                .find(|p| p.dream_run_id == existing.run_id)
                .ok_or_else(|| {
                    ContractError::Storage("missing proposal for consolidation dream".into())
                })?;
            return Ok((existing, prop, false));
        }

        let episodes = self.list_experience_episodes(Some(scope), 64)?;
        if episodes.is_empty() {
            return Err(ContractError::InvalidState(format!(
                "no active episodes in scope '{scope}' for consolidation"
            )));
        }

        let mut verified = 0usize;
        let mut failed = 0usize;
        let mut unknown = 0usize;
        let mut refs = Vec::new();
        for e in &episodes {
            match e.outcome_class.as_str() {
                "verified_success" => verified += 1,
                "failed" | "blocked" => failed += 1,
                "unknown_outcome" => unknown += 1,
                _ => {}
            }
            refs.push(e.episode_id.clone());
        }

        // Detect conflicting active memory statements in this scope (contradiction check)
        let disputed_topics: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM (
                    SELECT topic_key FROM memory_records
                    WHERE scope = ?1 AND topic_key IS NOT NULL AND superseded_by_id IS NULL
                    GROUP BY topic_key HAVING COUNT(DISTINCT statement) >= 2
                )",
                params![scope],
                |r| r.get(0),
            )
            .unwrap_or(0);

        let est_tokens = ((episodes.len() as i64) * 12).clamp(16, budget_tokens.max(16));
        if st.tokens_used_total.saturating_add(est_tokens) > st.daily_token_budget {
            return Err(ContractError::PolicyDenied {
                reason: "daily_evolution_token_budget_exceeded".into(),
            });
        }

        let run_id = format!(
            "drm-{}",
            &sha256_hex(format!("consolidation:{idempotency_key}:{scope}").as_bytes())[..16]
        );
        let prop_id = format!("prop-{}", &sha256_hex(run_id.as_bytes())[..16]);
        let claim = format!(
            "Consolidated {} episodes in '{}' ({} verified, {} failed, {} unknown; {} disputed memory topic(s)): review before semantic promotion.",
            episodes.len(),
            scope,
            verified,
            failed,
            unknown,
            disputed_topics
        );
        let refs_json = serde_json::to_string(&refs)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let ev_summary = format!(
            "DRM-03 consolidation over {} strictly in-scope episodes; owner-confirmed facts untouched.",
            refs.len()
        );
        let run_summary = format!(
            "Consolidation dream (DRM-03) processed {} episodes in '{}'.",
            episodes.len(),
            scope
        );

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE evolution_state SET tokens_used_total = tokens_used_total + ?1, updated_at_ms = ?2 WHERE id = 1",
            params![est_tokens, now_ms],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO dream_runs
             (run_id, idempotency_key, kind, scope, status, budget_tokens, tokens_used, summary, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, 'consolidation', ?3, 'completed', ?4, ?5, ?6, ?7, ?7)",
            params![run_id, idempotency_key, scope, budget_tokens, est_tokens, run_summary, now_ms],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO learning_proposals
             (proposal_id, dream_run_id, kind, scope, target_record_id, expected_version, version,
              claim, source_refs_json, evidence_summary, status, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, 'memory_consolidation_proposal', ?3, ?4, 1, 1, ?5, ?6, ?7, 'requires_review', ?8, ?8)",
            params![
                prop_id,
                run_id,
                scope,
                format!("scope:{scope}"),
                claim,
                refs_json,
                ev_summary,
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok((
            DreamRunView {
                run_id: run_id.clone(),
                idempotency_key: idempotency_key.to_string(),
                kind: "consolidation".into(),
                scope: scope.to_string(),
                status: "completed".into(),
                budget_tokens,
                tokens_used: est_tokens,
                summary: run_summary,
                created_at_ms: now_ms,
                updated_at_ms: now_ms,
            },
            LearningProposalView {
                proposal_id: prop_id,
                dream_run_id: run_id,
                kind: "memory_consolidation_proposal".into(),
                scope: scope.to_string(),
                target_record_id: Some(format!("scope:{scope}")),
                expected_version: 1,
                version: 1,
                claim,
                source_refs: refs,
                evidence_summary: ev_summary,
                status: "requires_review".into(),
                created_at_ms: now_ms,
                updated_at_ms: now_ms,
                decided_by: None,
            },
            true,
        ))
    }

    /// Forgetting & compaction dream (`DRM-11`): deterministic policy (0 LLM tokens) that
    /// soft-deletes aged episodes older than `now_ms - max_age_ms` in `scope` and atomically
    /// invalidates any pending proposals citing those expired episodes.
    pub fn run_forgetting_compaction_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        max_age_ms: i64,
        now_ms: i64,
    ) -> Result<(DreamRunView, usize, usize), ContractError> {
        let st = self.evolution_status()?;
        if st.global_pause_active {
            return Err(ContractError::PolicyDenied {
                reason: "global_pause_active_dream_denied".into(),
            });
        }
        if st.evolution_paused {
            return Err(ContractError::PolicyDenied {
                reason: "evolution_paused_compaction_denied".into(),
            });
        }
        if let Some(existing) = self
            .list_dream_runs(Some(scope))?
            .into_iter()
            .find(|r| r.idempotency_key == idempotency_key)
        {
            return Ok((existing, 0, 0));
        }

        let cutoff = now_ms.saturating_sub(max_age_ms.max(0));
        let expired_ids: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT episode_id FROM experience_episodes
                     WHERE scope = ?1 AND deleted_at_ms IS NULL AND created_at_ms < ?2",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![scope, cutoff], |r| r.get::<_, String>(0))
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r.map_err(|e| ContractError::Storage(e.to_string()))?);
            }
            v
        };

        let mut invalidated_total = 0usize;
        for ep_id in &expired_ids {
            invalidated_total += self.delete_experience_episode(ep_id, now_ms)?;
        }

        let run_id = format!(
            "drm-{}",
            &sha256_hex(format!("compaction:{idempotency_key}:{scope}").as_bytes())[..16]
        );
        let summary = format!(
            "Forgetting/compaction dream (DRM-11) expired {} aged episode(s) in '{}' and invalidated {} pending proposal(s).",
            expired_ids.len(),
            scope,
            invalidated_total
        );
        self.conn
            .execute(
                "INSERT INTO dream_runs
                 (run_id, idempotency_key, kind, scope, status, budget_tokens, tokens_used, summary, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, 'forgetting_compaction', ?3, 'completed', 0, 0, ?4, ?5, ?5)",
                params![run_id, idempotency_key, scope, summary, now_ms],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok((
            DreamRunView {
                run_id,
                idempotency_key: idempotency_key.to_string(),
                kind: "forgetting_compaction".into(),
                scope: scope.to_string(),
                status: "completed".into(),
                budget_tokens: 0,
                tokens_used: 0,
                summary,
                created_at_ms: now_ms,
                updated_at_ms: now_ms,
            },
            expired_ids.len(),
            invalidated_total,
        ))
    }

    /// Lists all active scopes (no hardcoded `LIMIT 8`) ordered fairly by least-recently-dreamed
    /// (`COALESCE(MAX(dream_runs.created_at_ms), 0) ASC, scope ASC`) so no scope is ever starved.
    fn list_fair_dream_scopes(&self) -> Result<Vec<String>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT e.scope
                 FROM experience_episodes e
                 LEFT JOIN dream_runs d ON d.scope = e.scope
                 WHERE e.deleted_at_ms IS NULL
                 GROUP BY e.scope
                 ORDER BY COALESCE(MAX(d.created_at_ms), 0) ASC, e.scope ASC",
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let mut scopes = Vec::new();
        for r in rows {
            scopes.push(r.map_err(|e| ContractError::Storage(e.to_string()))?);
        }
        Ok(scopes)
    }

    fn dream_run_exists_by_key(&self, idempotency_key: &str) -> Result<bool, ContractError> {
        let exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM dream_runs WHERE idempotency_key = ?1)",
                params![idempotency_key],
                |r| r.get(0),
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(exists)
    }

    /// Persists an explicit durable `status = 'failed'` row in `dream_runs` whenever a scheduled
    /// dream cycle errors, ensuring scheduler failures are never silently dropped (`CLOSE-03`).
    pub fn record_scheduled_dream_failure(
        &mut self,
        scope: &str,
        kind: &str,
        idempotency_key: &str,
        error_message: &str,
        now_ms: i64,
    ) -> Result<DreamTickRecord, ContractError> {
        let trimmed_err = error_message.trim();
        let reason = if trimmed_err.is_empty() {
            "unknown_scheduled_dream_error"
        } else {
            trimmed_err
        };

        let existing: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT run_id, status, summary FROM dream_runs WHERE idempotency_key = ?1",
                params![idempotency_key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let effective_key = match existing {
            Some((run_id, status, summary)) if status == "failed" => {
                return Ok(DreamTickRecord {
                    run_id,
                    scope: scope.to_string(),
                    kind: kind.to_string(),
                    status,
                    tokens_used: 0,
                    summary,
                    error_message: Some(reason.to_string()),
                });
            }
            Some(_) => format!("{idempotency_key}:failed:{now_ms}"),
            None => idempotency_key.to_string(),
        };

        let run_id = format!(
            "drm-fail-{}",
            &sha256_hex(format!("failed:{kind}:{effective_key}:{scope}").as_bytes())[..16]
        );
        let summary = format!("scheduled_dream_failed:{kind}: {reason}");
        self.conn
            .execute(
                "INSERT INTO dream_runs
                 (run_id, idempotency_key, kind, scope, status, budget_tokens, tokens_used, summary, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, 'failed', 0, 0, ?5, ?6, ?6)",
                params![run_id, effective_key, kind, scope, summary, now_ms],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(DreamTickRecord {
            run_id,
            scope: scope.to_string(),
            kind: kind.to_string(),
            status: "failed".into(),
            tokens_used: 0,
            summary,
            error_message: Some(reason.to_string()),
        })
    }

    pub(crate) fn queue_scheduled_dream_job(
        &self,
        scope: &str,
        kind: &str,
        idempotency_key: &str,
        summary: &str,
        now_ms: i64,
    ) -> Result<DreamTickRecord, ContractError> {
        let run_id = format!(
            "drm-{}",
            &sha256_hex(format!("queued:{kind}:{idempotency_key}:{scope}").as_bytes())[..16]
        );
        self.conn
            .execute(
                "INSERT INTO dream_runs
                 (run_id, idempotency_key, kind, scope, status, budget_tokens, tokens_used, summary, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, 'queued', 0, 0, ?5, ?6, ?6)",
                params![run_id, idempotency_key, kind, scope, summary, now_ms],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(DreamTickRecord {
            run_id,
            scope: scope.to_string(),
            kind: kind.to_string(),
            status: "queued".into(),
            tokens_used: 0,
            summary: summary.to_string(),
            error_message: None,
        })
    }

    fn tick_scheduled_dreams_inner(
        &mut self,
        max_jobs_per_tick: usize,
        include_secondary_cycles: bool,
        now_ms: i64,
    ) -> Result<Vec<DreamTickRecord>, ContractError> {
        if max_jobs_per_tick == 0 {
            return Ok(Vec::new());
        }
        let st = self.evolution_status()?;
        if st.evolution_paused || st.global_pause_active {
            return Ok(Vec::new());
        }
        if !include_secondary_cycles && st.tokens_used_total >= st.daily_token_budget {
            return Ok(Vec::new());
        }

        const DEFAULT_COMPACTION_MAX_AGE_MS: i64 = 30 * 24 * 3_600_000;
        const DEEP_DREAM_MIN_VERIFIED_EPISODES: i64 = 2;
        const CLASSICAL_ML_MIN_VERIFIED_EPISODES: i64 = 6;

        let scopes = self.list_fair_dream_scopes()?;
        if scopes.is_empty() {
            return Ok(Vec::new());
        }

        let hour_bucket = now_ms / 3_600_000;
        let mut records = Vec::new();
        let mut dispatched_jobs = 0usize;

        // Pass 1: Fair consolidation (`DRM-03`) across all scopes in least-recently-dreamed order.
        if st.tokens_used_total < st.daily_token_budget {
            for scope in &scopes {
                if dispatched_jobs >= max_jobs_per_tick {
                    break;
                }
                let key = format!("sched-consolidation:{scope}:h{hour_bucket}");
                if self.dream_run_exists_by_key(&key)? {
                    continue;
                }
                match self.run_consolidation_dream(scope, &key, 256, now_ms) {
                    Ok((run, _, true)) => {
                        records.push(DreamTickRecord {
                            run_id: run.run_id,
                            scope: run.scope,
                            kind: run.kind,
                            status: run.status,
                            tokens_used: run.tokens_used,
                            summary: run.summary,
                            error_message: None,
                        });
                        dispatched_jobs += 1;
                    }
                    Ok((_, _, false)) => continue,
                    Err(err) => {
                        let failed = self.record_scheduled_dream_failure(
                            scope,
                            "consolidation",
                            &key,
                            &err.to_string(),
                            now_ms,
                        )?;
                        records.push(failed);
                        // Continue fairly to the next scope instead of silently breaking.
                    }
                }
            }
        }

        if !include_secondary_cycles || dispatched_jobs >= max_jobs_per_tick {
            return Ok(records);
        }

        // Pass 2: Deterministic Light Dream (`DRM-02`, 0 LLM calls / 0 tokens) housekeeping.
        for scope in &scopes {
            if dispatched_jobs >= max_jobs_per_tick {
                break;
            }
            let key = format!("sched-light:{scope}:h{hour_bucket}");
            if self.dream_run_exists_by_key(&key)? {
                continue;
            }
            match self.run_light_dream(scope, &key, now_ms) {
                Ok(report) => {
                    records.push(DreamTickRecord {
                        run_id: report.dream_run.run_id,
                        scope: report.dream_run.scope,
                        kind: report.dream_run.kind,
                        status: report.dream_run.status,
                        tokens_used: report.dream_run.tokens_used,
                        summary: report.dream_run.summary,
                        error_message: None,
                    });
                    dispatched_jobs += 1;
                }
                Err(err) => {
                    let failed = self.record_scheduled_dream_failure(
                        scope,
                        "light",
                        &key,
                        &err.to_string(),
                        now_ms,
                    )?;
                    records.push(failed);
                }
            }
        }

        if dispatched_jobs >= max_jobs_per_tick {
            return Ok(records);
        }

        // Pass 3: Deterministic Forgetting / Compaction (`DRM-11`, 0 LLM calls / 0 tokens).
        for scope in &scopes {
            if dispatched_jobs >= max_jobs_per_tick {
                break;
            }
            let key = format!("sched-compaction:{scope}:h{hour_bucket}");
            if self.dream_run_exists_by_key(&key)? {
                continue;
            }
            match self.run_forgetting_compaction_dream(
                scope,
                &key,
                DEFAULT_COMPACTION_MAX_AGE_MS,
                now_ms,
            ) {
                Ok((run, _, _)) => {
                    records.push(DreamTickRecord {
                        run_id: run.run_id,
                        scope: run.scope,
                        kind: run.kind,
                        status: run.status,
                        tokens_used: run.tokens_used,
                        summary: run.summary,
                        error_message: None,
                    });
                    dispatched_jobs += 1;
                }
                Err(err) => {
                    let failed = self.record_scheduled_dream_failure(
                        scope,
                        "forgetting_compaction",
                        &key,
                        &err.to_string(),
                        now_ms,
                    )?;
                    records.push(failed);
                }
            }
        }

        if dispatched_jobs >= max_jobs_per_tick {
            return Ok(records);
        }

        // Pass 4: Queue eligible asynchronous `classical_ml_learning` (MA4) or `deep` (DRM-04)
        // dream jobs without holding controller locks across inference.
        for scope in &scopes {
            if dispatched_jobs >= max_jobs_per_tick {
                break;
            }
            let verified_count: i64 = self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM experience_episodes
                     WHERE scope = ?1 AND outcome_class = 'verified_success' AND deleted_at_ms IS NULL",
                    params![scope],
                    |r| r.get(0),
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;

            let candidate = if verified_count >= CLASSICAL_ML_MIN_VERIFIED_EPISODES {
                Some((
                    "classical_ml_learning",
                    format!("sched-classical-ml:{scope}:h{hour_bucket}"),
                    format!(
                        "Queued classical ML learning dream (MA4): {verified_count} verified episodes in '{scope}' meet threshold (>= {CLASSICAL_ML_MIN_VERIFIED_EPISODES})."
                    ),
                ))
            } else if verified_count >= DEEP_DREAM_MIN_VERIFIED_EPISODES {
                Some((
                    "deep",
                    format!("sched-deep:{scope}:h{hour_bucket}"),
                    format!(
                        "Queued deep dream (DRM-04) for async worker execution: {verified_count} verified episodes in '{scope}' meet threshold (>= {DEEP_DREAM_MIN_VERIFIED_EPISODES})."
                    ),
                ))
            } else {
                None
            };

            if let Some((kind, key, summary)) = candidate {
                if self.dream_run_exists_by_key(&key)? {
                    continue;
                }
                match self.queue_scheduled_dream_job(scope, kind, &key, &summary, now_ms) {
                    Ok(rec) => {
                        records.push(rec);
                        dispatched_jobs += 1;
                    }
                    Err(err) => {
                        let failed = self.record_scheduled_dream_failure(
                            scope,
                            kind,
                            &key,
                            &err.to_string(),
                            now_ms,
                        )?;
                        records.push(failed);
                    }
                }
            }
        }

        Ok(records)
    }

    /// Durable, fair, multi-cycle dream scheduler (`CLOSE-03`):
    /// - Schedules across ALL active scopes ordered by least-recently-dreamed (no `LIMIT 8`).
    /// - Dispatches bounded deterministic System 0 cycles (`consolidation`, `light`,
    ///   `forgetting_compaction`) and queues eligible `deep` / `classical_ml_learning` jobs
    ///   without holding controller locks across LLM inference.
    /// - Persists explicit `status = 'failed'` rows in `dream_runs` on cycle errors and
    ///   continues fairly to the next scope instead of silently dropping errors.
    pub fn tick_scheduled_dreams_multi(
        &mut self,
        max_jobs_per_tick: usize,
        now_ms: i64,
    ) -> Result<Vec<DreamTickRecord>, ContractError> {
        self.tick_scheduled_dreams_inner(max_jobs_per_tick, true, now_ms)
    }

    /// Resource-aware scheduled dream tick (`§4.2`, upgraded in `CLOSE-03`): safe no-op while
    /// evolution or global pause is active or token budget is exhausted. Delegates to the fair,
    /// error-recording scheduler across ALL scopes (no `LIMIT 8`) while preserving the bounded
    /// 1-consolidation-per-tick backwards-compatible contract.
    pub fn tick_scheduled_dreams(&mut self, now_ms: i64) -> Result<Vec<String>, ContractError> {
        let records = self.tick_scheduled_dreams_inner(1, false, now_ms)?;
        Ok(records
            .into_iter()
            .filter(|r| r.status == "completed")
            .map(|r| r.run_id)
            .collect())
    }
}
