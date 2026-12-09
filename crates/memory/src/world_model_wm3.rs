//! WM3 & WM5: Dynamic Temporal World Model, Cognitive Grounding & Bounded Causal Reasoning.
//!
//! Enforces:
//! - Separation of `event_time_ms` and `observed_at_ms` + temporal `as-of` queries (`§6`)
//! - `planned_change` is NEVER returned as active observed reality (`§6`)
//! - Owner-confirmed facts cannot be silently overwritten by contradictory observations (`§6`, `§22`)
//! - Unsupported `observed_fact` with empty `source_ref` downgrades fail-closed to `hypothesis` (`§7`)
//! - Source deletion cascades to invalidate dependent observations AND causal hypotheses (`§6`, `§22`)
//! - Causal claims require temporal ordering (`cause < effect`) + controlled intervention evidence
//!   with zero uncontrolled confounders before advancing from `hypothesis` to `verified` (`§8`, `§22`).

use cognitive_contracts::ContractError;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{world, DurableStore};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldObservationInput {
    pub scope: String,
    pub entity_kind: String,
    pub entity_id: String,
    pub attribute: String,
    pub value_json: String,
    /// One of: `observed_fact`, `inferred_relation`, `planned_change`, `hypothesis`.
    pub evidence_state: String,
    pub source_ref: String,
    pub event_time_ms: i64,
    pub observed_at_ms: i64,
    pub valid_from_ms: i64,
    pub valid_until_ms: Option<i64>,
    pub owner_confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldObservationView {
    pub obs_id: String,
    pub scope: String,
    pub entity_kind: String,
    pub entity_id: String,
    pub attribute: String,
    pub value_json: String,
    pub evidence_state: String,
    pub source_ref: String,
    pub event_time_ms: i64,
    pub observed_at_ms: i64,
    pub valid_from_ms: i64,
    pub valid_until_ms: Option<i64>,
    pub owner_confirmed: bool,
    pub superseded_by_obs_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CausalHypothesisInput {
    pub scope: String,
    pub cause_desc: String,
    pub effect_desc: String,
    pub preconditions: Vec<String>,
    pub uncontrolled_confounders: Vec<String>,
    pub cause_event_ms: i64,
    pub effect_event_ms: i64,
    pub intervention_evidence_ref: Option<String>,
    pub uncertainty: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CausalHypothesisView {
    pub hypothesis_id: String,
    pub scope: String,
    pub cause_desc: String,
    pub effect_desc: String,
    pub preconditions: Vec<String>,
    pub uncontrolled_confounders: Vec<String>,
    pub cause_event_ms: i64,
    pub effect_event_ms: i64,
    pub temporal_order_verified: bool,
    pub intervention_evidence_ref: Option<String>,
    pub relation_strength: String,
    pub status: String,
    pub uncertainty: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldModelDashboardSummary {
    pub total_active_observations: usize,
    pub planned_changes_count: usize,
    pub contradicted_count: usize,
    pub causal_hypotheses_count: usize,
    pub verified_causal_count: usize,
    pub recent_observations: Vec<WorldObservationView>,
    pub causal_hypotheses: Vec<CausalHypothesisView>,
}

impl DurableStore {
    /// Records a grounded temporal world-model observation (`WM3`).
    ///
    /// Safety invariants:
    /// - Empty `source_ref` on an `observed_fact` downgrades fail-closed to `hypothesis`.
    /// - Non-owner observation conflicting with an active `owner_confirmed` fact is stored as
    ///   `contradicted` instead of silently overwriting confirmed truth.
    /// - Valid new `observed_fact` closes (`valid_until_ms = input.valid_from_ms`) the prior
    ///   non-conflicting active observation so historical `as-of` queries remain exact.
    pub fn record_world_observation(
        &mut self,
        input: &WorldObservationInput,
        now_ms: i64,
    ) -> Result<WorldObservationView, ContractError> {
        let mut effective_state = input.evidence_state.clone();
        if effective_state == "observed_fact" && input.source_ref.trim().is_empty() {
            effective_state = "hypothesis".into();
        }

        // Check for existing active observation at `valid_from_ms` on same (scope, entity_id, attribute).
        let prior: Option<(String, String, i64)> = if effective_state == "observed_fact" {
            self.conn
                .query_row(
                    "SELECT obs_id, value_json, owner_confirmed
                     FROM wm_observations
                     WHERE scope = ?1 AND entity_id = ?2 AND attribute = ?3
                       AND evidence_state = 'observed_fact'
                       AND deleted_at_ms IS NULL
                       AND (valid_until_ms IS NULL OR valid_until_ms > ?4)
                     ORDER BY valid_from_ms DESC, observed_at_ms DESC
                     LIMIT 1",
                    params![input.scope, input.entity_id, input.attribute, input.valid_from_ms],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(world::storage)?
        } else {
            None
        };

        let obs_id = self.next_id("wmobs", now_ms, &format!("{}:{}", input.entity_id, input.attribute));

        if let Some((prior_id, prior_val, prior_owner_confirmed)) = prior {
            if prior_owner_confirmed != 0 && !input.owner_confirmed && prior_val != input.value_json {
                // Never silently overwrite owner-confirmed facts; record as contradicted!
                effective_state = "contradicted".into();
            } else if prior_val != input.value_json {
                // Legitimate temporal state transition: close prior observation's validity window.
                self.conn
                    .execute(
                        "UPDATE wm_observations
                         SET valid_until_ms = ?1, superseded_by_obs_id = ?2
                         WHERE obs_id = ?3",
                        params![input.valid_from_ms, obs_id, prior_id],
                    )
                    .map_err(world::storage)?;
            }
        }

        let owner_flag = if input.owner_confirmed && effective_state == "observed_fact" {
            1i64
        } else {
            0i64
        };
        self.conn
            .execute(
                "INSERT INTO wm_observations (
                    obs_id, scope, entity_kind, entity_id, attribute, value_json,
                    evidence_state, source_ref, event_time_ms, observed_at_ms,
                    valid_from_ms, valid_until_ms, owner_confirmed
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    obs_id,
                    input.scope,
                    input.entity_kind,
                    input.entity_id,
                    input.attribute,
                    input.value_json,
                    effective_state,
                    input.source_ref,
                    input.event_time_ms,
                    input.observed_at_ms,
                    input.valid_from_ms,
                    input.valid_until_ms,
                    owner_flag,
                ],
            )
            .map_err(world::storage)?;

        Ok(WorldObservationView {
            obs_id,
            scope: input.scope.clone(),
            entity_kind: input.entity_kind.clone(),
            entity_id: input.entity_id.clone(),
            attribute: input.attribute.clone(),
            value_json: input.value_json.clone(),
            evidence_state: effective_state,
            source_ref: input.source_ref.clone(),
            event_time_ms: input.event_time_ms,
            observed_at_ms: input.observed_at_ms,
            valid_from_ms: input.valid_from_ms,
            valid_until_ms: input.valid_until_ms,
            owner_confirmed: owner_flag != 0,
            superseded_by_obs_id: None,
        })
    }

    /// Temporal as-of query (`§6`): returns the authoritative `observed_fact` valid at
    /// `as_of_event_ms`. Never returns `planned_change`, `contradicted`, `hypothesis`, or deleted rows.
    pub fn query_world_state_as_of(
        &self,
        scope: &str,
        entity_id: &str,
        attribute: &str,
        as_of_event_ms: i64,
    ) -> Result<Option<WorldObservationView>, ContractError> {
        self.conn
            .query_row(
                "SELECT obs_id, scope, entity_kind, entity_id, attribute, value_json,
                        evidence_state, source_ref, event_time_ms, observed_at_ms,
                        valid_from_ms, valid_until_ms, owner_confirmed, superseded_by_obs_id
                 FROM wm_observations
                 WHERE scope = ?1 AND entity_id = ?2 AND attribute = ?3
                   AND evidence_state = 'observed_fact'
                   AND deleted_at_ms IS NULL
                   AND valid_from_ms <= ?4
                   AND (valid_until_ms IS NULL OR valid_until_ms > ?4)
                 ORDER BY valid_from_ms DESC, observed_at_ms DESC
                 LIMIT 1",
                params![scope, entity_id, attribute, as_of_event_ms],
                row_to_wm_obs,
            )
            .optional()
            .map_err(world::storage)
    }

    /// Lists non-deleted world observations, optionally filtered by `scope` and/or `evidence_state`.
    pub fn list_world_observations(
        &self,
        scope: Option<&str>,
        evidence_state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WorldObservationView>, ContractError> {
        let lim = limit.clamp(1, 200) as i64;
        let mut out = Vec::new();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT obs_id, scope, entity_kind, entity_id, attribute, value_json,
                        evidence_state, source_ref, event_time_ms, observed_at_ms,
                        valid_from_ms, valid_until_ms, owner_confirmed, superseded_by_obs_id
                 FROM wm_observations
                 WHERE deleted_at_ms IS NULL
                   AND (?1 IS NULL OR scope = ?1)
                   AND (?2 IS NULL OR evidence_state = ?2)
                 ORDER BY observed_at_ms DESC, obs_id DESC
                 LIMIT ?3",
            )
            .map_err(world::storage)?;
        for r in stmt
            .query_map(params![scope, evidence_state, lim], row_to_wm_obs)
            .map_err(world::storage)?
        {
            out.push(r.map_err(world::storage)?);
        }
        Ok(out)
    }

    /// Source-deletion cascade (`§6`, `§22`): deleting/invalidating a `source_ref` atomically
    /// tombstones all dependent `wm_observations` AND `wm_causal_hypotheses` citing that source.
    pub fn invalidate_world_records_by_source(
        &mut self,
        source_ref: &str,
        now_ms: i64,
    ) -> Result<(usize, usize), ContractError> {
        let obs_deleted = self
            .conn
            .execute(
                "UPDATE wm_observations
                 SET deleted_at_ms = ?1
                 WHERE source_ref = ?2 AND deleted_at_ms IS NULL",
                params![now_ms, source_ref],
            )
            .map_err(world::storage)?;
        let causal_deleted = self
            .conn
            .execute(
                "UPDATE wm_causal_hypotheses
                 SET deleted_at_ms = ?1
                 WHERE intervention_evidence_ref = ?2 AND deleted_at_ms IS NULL",
                params![now_ms, source_ref],
            )
            .map_err(world::storage)?;
        Ok((obs_deleted, causal_deleted))
    }

    /// Bounded causal reasoning (`WM5`, `§8`, `§22`):
    /// - Enforces temporal ordering (`cause_event_ms < effect_event_ms`).
    /// - Without controlled intervention evidence (or with uncontrolled confounders), keeps the
    ///   claim strictly as `status = 'hypothesis'` (`correlation_only` or `temporal_association`).
    /// - Advances to `status = 'verified'` (`intervention_supported`) ONLY when temporal order
    ///   holds, controlled `intervention_evidence_ref` is non-empty, and `uncontrolled_confounders`
    ///   is empty.
    pub fn record_causal_hypothesis(
        &mut self,
        input: &CausalHypothesisInput,
        now_ms: i64,
    ) -> Result<CausalHypothesisView, ContractError> {
        let temporal_ok = input.cause_event_ms < input.effect_event_ms;
        let has_intervention = input
            .intervention_evidence_ref
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let no_confounders = input.uncontrolled_confounders.is_empty();

        let (relation_strength, status) = if temporal_ok && has_intervention && no_confounders {
            ("intervention_supported".to_string(), "verified".to_string())
        } else if temporal_ok {
            ("temporal_association".to_string(), "hypothesis".to_string())
        } else {
            ("correlation_only".to_string(), "hypothesis".to_string())
        };

        let hypothesis_id = self.next_id("wmcau", now_ms, &input.cause_desc);
        let pre_json = serde_json::to_string(&input.preconditions)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let conf_json = serde_json::to_string(&input.uncontrolled_confounders)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;

        self.conn
            .execute(
                "INSERT INTO wm_causal_hypotheses (
                    hypothesis_id, scope, cause_desc, effect_desc,
                    preconditions_json, confounders_json,
                    cause_event_ms, effect_event_ms, temporal_order_verified,
                    intervention_evidence_ref, relation_strength, status,
                    uncertainty, created_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    hypothesis_id,
                    input.scope,
                    input.cause_desc,
                    input.effect_desc,
                    pre_json,
                    conf_json,
                    input.cause_event_ms,
                    input.effect_event_ms,
                    if temporal_ok { 1i64 } else { 0i64 },
                    input.intervention_evidence_ref,
                    relation_strength,
                    status,
                    input.uncertainty,
                    now_ms,
                ],
            )
            .map_err(world::storage)?;

        Ok(CausalHypothesisView {
            hypothesis_id,
            scope: input.scope.clone(),
            cause_desc: input.cause_desc.clone(),
            effect_desc: input.effect_desc.clone(),
            preconditions: input.preconditions.clone(),
            uncontrolled_confounders: input.uncontrolled_confounders.clone(),
            cause_event_ms: input.cause_event_ms,
            effect_event_ms: input.effect_event_ms,
            temporal_order_verified: temporal_ok,
            intervention_evidence_ref: input.intervention_evidence_ref.clone(),
            relation_strength,
            status,
            uncertainty: input.uncertainty.clone(),
            created_at_ms: now_ms,
        })
    }

    pub fn list_causal_hypotheses(
        &self,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<CausalHypothesisView>, ContractError> {
        let lim = limit.clamp(1, 100) as i64;
        let mut out = Vec::new();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT hypothesis_id, scope, cause_desc, effect_desc,
                        preconditions_json, confounders_json,
                        cause_event_ms, effect_event_ms, temporal_order_verified,
                        intervention_evidence_ref, relation_strength, status,
                        uncertainty, created_at_ms
                 FROM wm_causal_hypotheses
                 WHERE deleted_at_ms IS NULL
                   AND (?1 IS NULL OR scope = ?1)
                 ORDER BY created_at_ms DESC, hypothesis_id DESC
                 LIMIT ?2",
            )
            .map_err(world::storage)?;
        for r in stmt
            .query_map(params![scope, lim], row_to_causal)
            .map_err(world::storage)?
        {
            out.push(r.map_err(world::storage)?);
        }
        Ok(out)
    }

    pub fn world_model_dashboard_summary(&self) -> Result<WorldModelDashboardSummary, ContractError> {
        let obs = self.list_world_observations(None, None, 50)?;
        let causal = self.list_causal_hypotheses(None, 50)?;
        let total_active_observations = obs
            .iter()
            .filter(|o| o.evidence_state == "observed_fact" && o.valid_until_ms.is_none())
            .count();
        let planned_changes_count = obs
            .iter()
            .filter(|o| o.evidence_state == "planned_change")
            .count();
        let contradicted_count = obs
            .iter()
            .filter(|o| o.evidence_state == "contradicted")
            .count();
        let verified_causal_count = causal.iter().filter(|c| c.status == "verified").count();
        Ok(WorldModelDashboardSummary {
            total_active_observations,
            planned_changes_count,
            contradicted_count,
            causal_hypotheses_count: causal.len(),
            verified_causal_count,
            recent_observations: obs.into_iter().take(20).collect(),
            causal_hypotheses: causal.into_iter().take(20).collect(),
        })
    }

    /// `DI2` Concept Persistence: persists a `DiscoveredConcept` in SQLite `wm_observations`
    /// (`entity_kind = 'concept'`, strictly `evidence_state = 'hypothesis'` until independently
    /// validated) bound to its supporting `source_ref` so source deletion cascades cleanly.
    pub fn persist_discovered_concept(
        &mut self,
        scope: &str,
        concept_id: &str,
        concept_json: &str,
        supporting_source_ref: &str,
        now_ms: i64,
    ) -> Result<WorldObservationView, ContractError> {
        self.record_world_observation(
            &WorldObservationInput {
                scope: scope.to_string(),
                entity_kind: "concept".into(),
                entity_id: concept_id.to_string(),
                attribute: "concept_v1".into(),
                value_json: concept_json.to_string(),
                evidence_state: "hypothesis".into(),
                source_ref: supporting_source_ref.to_string(),
                event_time_ms: now_ms,
                observed_at_ms: now_ms,
                valid_from_ms: now_ms,
                valid_until_ms: None,
                owner_confirmed: false,
            },
            now_ms,
        )
    }

    /// Promotes a persisted concept from `'hypothesis'` to `'observed_fact'` ONLY after
    /// independent evaluation passed (`DI2`, `CI-T03`).
    pub fn promote_validated_concept(
        &mut self,
        obs_id: &str,
        independent_eval_passed: bool,
    ) -> Result<bool, ContractError> {
        if !independent_eval_passed {
            return Err(ContractError::PolicyDenied {
                reason: "concept_promotion_requires_independent_eval_pass".into(),
            });
        }
        let updated = self
            .conn
            .execute(
                "UPDATE wm_observations
                 SET evidence_state = 'observed_fact', owner_confirmed = 1
                 WHERE obs_id = ?1 AND entity_kind = 'concept' AND deleted_at_ms IS NULL",
                params![obs_id],
            )
            .map_err(world::storage)?;
        Ok(updated > 0)
    }
}

fn row_to_wm_obs(r: &rusqlite::Row<'_>) -> rusqlite::Result<WorldObservationView> {
    Ok(WorldObservationView {
        obs_id: r.get(0)?,
        scope: r.get(1)?,
        entity_kind: r.get(2)?,
        entity_id: r.get(3)?,
        attribute: r.get(4)?,
        value_json: r.get(5)?,
        evidence_state: r.get(6)?,
        source_ref: r.get(7)?,
        event_time_ms: r.get(8)?,
        observed_at_ms: r.get(9)?,
        valid_from_ms: r.get(10)?,
        valid_until_ms: r.get(11)?,
        owner_confirmed: r.get::<_, i64>(12)? != 0,
        superseded_by_obs_id: r.get(13)?,
    })
}

fn row_to_causal(r: &rusqlite::Row<'_>) -> rusqlite::Result<CausalHypothesisView> {
    let pre_raw: String = r.get(4)?;
    let conf_raw: String = r.get(5)?;
    Ok(CausalHypothesisView {
        hypothesis_id: r.get(0)?,
        scope: r.get(1)?,
        cause_desc: r.get(2)?,
        effect_desc: r.get(3)?,
        preconditions: serde_json::from_str(&pre_raw).unwrap_or_default(),
        uncontrolled_confounders: serde_json::from_str(&conf_raw).unwrap_or_default(),
        cause_event_ms: r.get(6)?,
        effect_event_ms: r.get(7)?,
        temporal_order_verified: r.get::<_, i64>(8)? != 0,
        intervention_evidence_ref: r.get(9)?,
        relation_strength: r.get(10)?,
        status: r.get(11)?,
        uncertainty: r.get(12)?,
        created_at_ms: r.get(13)?,
    })
}
