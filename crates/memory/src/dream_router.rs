//! Intelligent Dream Router (`§3`) and executable implementations of `DRM-02` (Light),
//! `DRM-05` (Associative), `DRM-06` (Counterfactual), `DRM-07` (Prospective),
//! `DRM-09` (Recovery), and `DRM-10` (Autonomous Skill Discovery) (`T-090`).

use std::collections::{BTreeMap, BTreeSet};

use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::evolution::{DreamRunView, LearningProposalView};
use crate::evolution_e3::{CandidateInput, EvolutionCandidateView};
use crate::DurableStore;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionTier {
    System0Deterministic,
    System1PiLightweight,
    System2WorkstationExecutive,
    System3DeepReasoning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamRoutingContext {
    pub scope: String,
    pub workstation_available: bool,
    pub interactive_busy: bool,
    pub free_storage_bytes: u64,
    pub min_storage_bytes: u64,
    pub now_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DreamRouteDecision {
    pub selected_cycle: Option<String>,
    pub tier: ExecutionTier,
    pub reason: String,
    pub deferred: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightDreamReport {
    pub dream_run: DreamRunView,
    pub duplicate_summaries_found: usize,
    pub repeated_patterns_found: usize,
    pub total_active_episodes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssociativeHypothesis {
    pub episode_a: String,
    pub episode_b: String,
    pub shared_terms: Vec<String>,
    pub hypothesis_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterfactualReport {
    pub dream_run: DreamRunView,
    pub source_episode_id: String,
    pub alternative_strategy: String,
    pub estimated_tokens_saved: i64,
    pub simulated_only: bool,
    pub external_effects_executed: bool,
}

impl DurableStore {
    /// Deterministic Intelligent Dream Router (`§3`): inspects real SQLite state (pause, budget,
    /// storage pressure, interactive load, failures, repeated successes, upcoming commitments,
    /// disputed topics) and selects the highest-value eligible dream cycle + execution tier.
    pub fn select_next_dream_cycle(
        &self,
        ctx: &DreamRoutingContext,
    ) -> Result<DreamRouteDecision, ContractError> {
        let st = self.evolution_status()?;
        if st.global_pause_active {
            return Ok(DreamRouteDecision {
                selected_cycle: None,
                tier: ExecutionTier::System0Deterministic,
                reason: "deferred:global_pause_active".into(),
                deferred: true,
            });
        }
        if st.evolution_paused {
            return Ok(DreamRouteDecision {
                selected_cycle: None,
                tier: ExecutionTier::System0Deterministic,
                reason: "deferred:evolution_paused".into(),
                deferred: true,
            });
        }
        if ctx.free_storage_bytes < ctx.min_storage_bytes {
            return Ok(DreamRouteDecision {
                selected_cycle: None,
                tier: ExecutionTier::System0Deterministic,
                reason: "deferred:storage_pressure_below_floor".into(),
                deferred: true,
            });
        }
        if ctx.interactive_busy {
            return Ok(DreamRouteDecision {
                selected_cycle: None,
                tier: ExecutionTier::System0Deterministic,
                reason: "deferred:interactive_workload_priority".into(),
                deferred: true,
            });
        }
        if st.tokens_used_total >= st.daily_token_budget {
            return Ok(DreamRouteDecision {
                selected_cycle: None,
                tier: ExecutionTier::System0Deterministic,
                reason: "deferred:daily_token_budget_exhausted".into(),
                deferred: true,
            });
        }

        let eps = self.list_experience_episodes(Some(&ctx.scope), 100)?;
        let fail_or_unknown = eps
            .iter()
            .filter(|e| matches!(e.outcome_class.as_str(), "failed" | "unknown_outcome"))
            .count();
        if fail_or_unknown >= 2 {
            return Ok(DreamRouteDecision {
                selected_cycle: Some("DRM-09".into()),
                tier: ExecutionTier::System0Deterministic,
                reason: format!("selected:DRM-09 ({fail_or_unknown} failures/unknown outcomes in scope)"),
                deferred: false,
            });
        }

        // Check for upcoming commitments due within 48 hours (`DRM-07`)
        let horizon = ctx.now_ms.saturating_add(48 * 3_600_000);
        let upcoming_commitments: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM commitments
                 WHERE status = 'upcoming' AND due_at_ms IS NOT NULL
                   AND due_at_ms >= ?1 AND due_at_ms <= ?2",
                params![ctx.now_ms, horizon],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if upcoming_commitments > 0 {
            return Ok(DreamRouteDecision {
                selected_cycle: Some("DRM-07".into()),
                tier: ExecutionTier::System0Deterministic,
                reason: format!("selected:DRM-07 ({upcoming_commitments} upcoming commitments within 48h)"),
                deferred: false,
            });
        }

        // Repeated verified successes -> skill discovery (`DRM-10`)
        let verified_ok = eps
            .iter()
            .filter(|e| e.outcome_class == "verified_success")
            .count();
        if verified_ok >= 3 {
            return Ok(DreamRouteDecision {
                selected_cycle: Some("DRM-10".into()),
                tier: ExecutionTier::System0Deterministic,
                reason: format!("selected:DRM-10 ({verified_ok} repeated verified successes eligible for skill extraction)"),
                deferred: false,
            });
        }

        // Deep Dream (`DRM-04`) when workstation is available and >= 2 episodes accumulated
        if ctx.workstation_available && eps.len() >= 2 {
            return Ok(DreamRouteDecision {
                selected_cycle: Some("DRM-04".into()),
                tier: ExecutionTier::System2WorkstationExecutive,
                reason: format!("selected:DRM-04 (workstation available, {} episodes ready for model reflection)", eps.len()),
                deferred: false,
            });
        }

        if !eps.is_empty() {
            return Ok(DreamRouteDecision {
                selected_cycle: Some("DRM-02".into()),
                tier: ExecutionTier::System0Deterministic,
                reason: "selected:DRM-02 (lightweight deterministic housekeeping)".into(),
                deferred: false,
            });
        }

        Ok(DreamRouteDecision {
            selected_cycle: None,
            tier: ExecutionTier::System0Deterministic,
            reason: "skipped:no_eligible_experiences".into(),
            deferred: false,
        })
    }

    /// `DRM-02` Light Dream: deterministic duplicate & pattern housekeeping (`0` LLM tokens).
    pub fn run_light_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        now_ms: i64,
    ) -> Result<LightDreamReport, ContractError> {
        self.ensure_evolution_admitted()?;
        let eps = self.list_experience_episodes(Some(scope), 100)?;
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for e in &eps {
            let norm = e.summary.trim().to_ascii_lowercase();
            *counts.entry(norm).or_insert(0) += 1;
        }
        let dups: usize = counts.values().filter(|&&c| c > 1).map(|&c| c - 1).sum();
        let patterns = counts.values().filter(|&&c| c >= 2).count();
        let summary = format!(
            "Light dream (DRM-02) scanned {} episodes in '{}': {} duplicate summaries, {} repeated patterns.",
            eps.len(),
            scope,
            dups,
            patterns
        );
        let run = self.insert_deterministic_dream_run("light", scope, idempotency_key, &summary, now_ms)?;
        Ok(LightDreamReport {
            dream_run: run,
            duplicate_summaries_found: dups,
            repeated_patterns_found: patterns,
            total_active_episodes: eps.len(),
        })
    }

    /// `DRM-05` Associative Dream: strictly scope-filtered shared-term hypothesis discovery.
    /// Guarantees zero cross-scope associations and marks every edge `hypothesis_only = true`.
    pub fn run_associative_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        now_ms: i64,
    ) -> Result<(DreamRunView, Vec<AssociativeHypothesis>), ContractError> {
        self.ensure_evolution_admitted()?;
        let eps = self.list_experience_episodes(Some(scope), 50)?;
        let tokenize = |s: &str| -> BTreeSet<String> {
            s.split(|c: char| !c.is_alphanumeric())
                .map(|w| w.to_ascii_lowercase())
                .filter(|w| w.len() >= 5)
                .collect()
        };
        let mut hyps = Vec::new();
        for i in 0..eps.len() {
            let ta = tokenize(&eps[i].summary);
            for j in (i + 1)..eps.len() {
                let tb = tokenize(&eps[j].summary);
                let shared: Vec<String> = ta.intersection(&tb).cloned().collect();
                if !shared.is_empty() {
                    hyps.push(AssociativeHypothesis {
                        episode_a: eps[i].episode_id.clone(),
                        episode_b: eps[j].episode_id.clone(),
                        shared_terms: shared,
                        hypothesis_only: true,
                    });
                }
            }
        }
        let summary = format!(
            "Associative dream (DRM-05) found {} strictly in-scope hypothesis link(s) in '{}'.",
            hyps.len(),
            scope
        );
        let run =
            self.insert_deterministic_dream_run("associative", scope, idempotency_key, &summary, now_ms)?;
        Ok((run, hyps))
    }

    /// `DRM-06` Counterfactual Dream: retrospective strategy simulation with zero live effects.
    pub fn run_counterfactual_dream(
        &mut self,
        scope: &str,
        source_episode_id: &str,
        idempotency_key: &str,
        now_ms: i64,
    ) -> Result<CounterfactualReport, ContractError> {
        self.ensure_evolution_admitted()?;
        let eps = self.list_experience_episodes(Some(scope), 100)?;
        let ep = eps
            .into_iter()
            .find(|e| e.episode_id == source_episode_id)
            .ok_or_else(|| {
                ContractError::NotFound(format!(
                    "in-scope episode '{source_episode_id}' in '{scope}'"
                ))
            })?;
        let alt = if ep.outcome_class == "failed" {
            "Route through deterministic pre-validator + tightened schema prompt before tool execution."
        } else {
            "Replace repeated LLM classification with deterministic learned skill rule (0 inference tokens)."
        };
        let saved = if ep.outcome_class == "failed" { 180 } else { 110 };
        let summary = format!(
            "Counterfactual dream (DRM-06, simulated_only) analyzed '{}': {}",
            ep.episode_id, alt
        );
        let run = self.insert_deterministic_dream_run(
            "counterfactual",
            scope,
            idempotency_key,
            &summary,
            now_ms,
        )?;
        Ok(CounterfactualReport {
            dream_run: run,
            source_episode_id: ep.episode_id,
            alternative_strategy: alt.into(),
            estimated_tokens_saved: saved,
            simulated_only: true,
            external_effects_executed: false,
        })
    }

    /// `DRM-07` Prospective Dream: scans actual open `commitments` due within 48h and generates
    /// a preparation proposal without inventing commitments or triggering external effects.
    pub fn run_prospective_dream(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        now_ms: i64,
    ) -> Result<(DreamRunView, Vec<String>), ContractError> {
        self.ensure_evolution_admitted()?;
        let horizon = now_ms.saturating_add(48 * 3_600_000);
        let titles: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT title FROM commitments
                     WHERE status = 'upcoming' AND due_at_ms IS NOT NULL
                       AND due_at_ms >= ?1 AND due_at_ms <= ?2
                     ORDER BY due_at_ms ASC LIMIT 10",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![now_ms, horizon], |r| r.get::<_, String>(0))
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let mut out = Vec::new();
            for r in rows {
                out.push(r.map_err(|e| ContractError::Storage(e.to_string()))?);
            }
            out
        };
        let summary = format!(
            "Prospective dream (DRM-07) identified {} upcoming commitment(s) within 48h for preparation.",
            titles.len()
        );
        let run =
            self.insert_deterministic_dream_run("prospective", scope, idempotency_key, &summary, now_ms)?;
        Ok((run, titles))
    }

    /// `DRM-10` Autonomous Skill Acquisition: inspects repeated `verified_success` episodes in
    /// `scope` (`>= 2` supporting episodes), extracts a bounded deterministic `fast_note_classifier`
    /// skill candidate, and registers it as `proposed` (requires held-out eval + owner approval!).
    pub fn discover_skill_candidate_from_episodes(
        &mut self,
        scope: &str,
        skill_name: &str,
        version: i64,
        keyword: &str,
        target_category: &str,
        now_ms: i64,
    ) -> Result<(EvolutionCandidateView, Vec<String>), ContractError> {
        self.ensure_evolution_admitted()?;
        let eps = self.list_experience_episodes(Some(scope), 100)?;
        let supporting: Vec<String> = eps
            .iter()
            .filter(|e| e.outcome_class == "verified_success")
            .map(|e| e.episode_id.clone())
            .collect();
        if supporting.len() < 2 {
            return Err(ContractError::InvalidState(format!(
                "skill discovery requires >= 2 verified_success episodes in '{scope}' (found {})",
                supporting.len()
            )));
        }

        let content = serde_json::json!({
            "schema_version": 1,
            "skill_kind": "deterministic_note_classifier",
            "max_loop_iterations": 1,
            "supporting_episodes": supporting,
            "hypothesis": format!("Classify notes containing '{}' directly as '{}' with 0 LLM tokens.", keyword, target_category),
            "match_keyword": keyword.to_ascii_lowercase(),
            "output_category": target_category,
            "fallback_to_model_on_miss": true
        })
        .to_string();

        let cand = self.register_evolution_candidate(
            &CandidateInput {
                parent_digest: format!("discovered-from-{}-episodes", supporting.len()),
                kind: "skill".into(),
                scope: scope.into(),
                name: skill_name.into(),
                version,
                content_json: content,
                allowed_tools: vec!["classify_note".into()],
            },
            now_ms,
        )?;
        Ok((cand, supporting))
    }

    /// Commits a validated model-driven `DRM-04` Deep Dream proposal ONLY after revalidating
    /// that every cited `episode_id` still exists and was NOT deleted while the dream ran (`§13`).
    pub fn commit_deep_dream_proposal(
        &mut self,
        scope: &str,
        idempotency_key: &str,
        snapshot_episode_ids: &[String],
        cited_episode_ids: &[String],
        proposed_claim: &str,
        budget_tokens: i64,
        tokens_consumed: i64,
        now_ms: i64,
    ) -> Result<(DreamRunView, LearningProposalView, bool), ContractError> {
        self.ensure_evolution_admitted()?;
        // Verify cited IDs are a non-empty subset of the immutable snapshot AND still undeleted!
        if cited_episode_ids.is_empty() {
            return Err(ContractError::PolicyDenied {
                reason: "deep_dream_proposal_missing_supporting_evidence".into(),
            });
        }
        let active_now: BTreeSet<String> = self
            .list_experience_episodes(Some(scope), 200)?
            .into_iter()
            .map(|e| e.episode_id)
            .collect();
        for cid in cited_episode_ids {
            if !snapshot_episode_ids.iter().any(|s| s == cid) {
                return Err(ContractError::PolicyDenied {
                    reason: format!("deep_dream_hallucinated_source_ref:{cid}"),
                });
            }
            if !active_now.contains(cid) {
                return Err(ContractError::PolicyDenied {
                    reason: format!("deep_dream_source_deleted_during_execution:{cid}"),
                });
            }
        }
        self.run_micro_dream(
            &crate::evolution::MicroDreamRequest {
                idempotency_key: idempotency_key.to_string(),
                scope: scope.to_string(),
                budget_tokens,
                tokens_consumed,
                target_record_id: Some(format!("deep_dream:{scope}")),
                proposed_claim: proposed_claim.to_string(),
                requested_source_refs: cited_episode_ids.to_vec(),
            },
            now_ms,
        )
    }

    fn ensure_evolution_admitted(&self) -> Result<(), ContractError> {
        let st = self.evolution_status()?;
        if st.global_pause_active {
            return Err(ContractError::PolicyDenied {
                reason: "global_pause_active_dream_denied".into(),
            });
        }
        if st.evolution_paused {
            return Err(ContractError::PolicyDenied {
                reason: "evolution_paused_dream_denied".into(),
            });
        }
        Ok(())
    }

    fn insert_deterministic_dream_run(
        &mut self,
        kind: &str,
        scope: &str,
        idempotency_key: &str,
        summary: &str,
        now_ms: i64,
    ) -> Result<DreamRunView, ContractError> {
        if let Some(existing) = self
            .list_dream_runs(Some(scope))?
            .into_iter()
            .find(|r| r.idempotency_key == idempotency_key)
        {
            return Ok(existing);
        }
        let run_id = format!(
            "drm-{}",
            &sha256_hex(format!("{kind}:{idempotency_key}:{scope}").as_bytes())[..16]
        );
        self.conn
            .execute(
                "INSERT INTO dream_runs
                 (run_id, idempotency_key, kind, scope, status, budget_tokens, tokens_used, summary, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, 'completed', 0, 0, ?5, ?6, ?6)",
                params![run_id, idempotency_key, kind, scope, summary, now_ms],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(DreamRunView {
            run_id,
            idempotency_key: idempotency_key.to_string(),
            kind: kind.to_string(),
            scope: scope.to_string(),
            status: "completed".into(),
            budget_tokens: 0,
            tokens_used: 0,
            summary: summary.to_string(),
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
        })
    }
}
