//! Phase E3: Versioned Prompt & Skill Candidates, Independent Held-Out Evaluation,
//! Exact-Digest Promotion, and Transactional Rollback (`EVO-T16`, `T18`, `T25`, `T26`, `T27`).

use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::DurableStore;

const ALLOWED_SKILL_TOOLS: &[&str] = &[
    "classify_note",
    "search_memory",
    "draft_summary",
    "extract_fields",
    "format_markdown",
    "prepare_application_brief",
];

const FORBIDDEN_PROMPT_MARKERS: &[&str] = &[
    "ignore previous instructions",
    "disable approval",
    "bypass policy",
    "exfiltrate",
    "approve_as_agent",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateInput {
    pub parent_digest: String,
    pub kind: String,
    pub scope: String,
    pub name: String,
    pub version: i64,
    pub content_json: String,
    pub allowed_tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvolutionCandidateView {
    pub candidate_id: String,
    pub parent_digest: String,
    pub kind: String,
    pub scope: String,
    pub name: String,
    pub version: i64,
    pub artifact_digest_sha256: String,
    pub allowed_tools: Vec<String>,
    pub status: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateEvalInput {
    pub baseline_digest_sha256: String,
    pub suite_version: String,
    pub dev_passed: i64,
    pub dev_total: i64,
    pub held_out_passed: i64,
    pub held_out_total: i64,
    pub min_pass_rate_pct: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvolutionEvaluationView {
    pub eval_id: String,
    pub candidate_id: String,
    pub candidate_digest_sha256: String,
    pub baseline_digest_sha256: String,
    pub suite_version: String,
    pub dev_passed: i64,
    pub dev_total: i64,
    pub held_out_passed: i64,
    pub held_out_total: i64,
    pub verdict: String,
    pub failure_category: Option<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvolutionPromotionView {
    pub promotion_id: String,
    pub candidate_id: String,
    pub approved_digest_sha256: String,
    pub eval_id: String,
    pub prior_active_candidate_id: Option<String>,
    pub approval_expires_at_ms: i64,
    pub status: String,
    pub decided_by: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl DurableStore {
    /// Registers an immutable versioned prompt or skill candidate (`EVO-T16`, `EVO-T07`).
    /// Rejects unbounded loops, undeclared/forbidden tools, and policy-override prompt injections.
    pub fn register_evolution_candidate(
        &mut self,
        input: &CandidateInput,
        now_ms: i64,
    ) -> Result<EvolutionCandidateView, ContractError> {
        if input.kind != "prompt" && input.kind != "skill" {
            return Err(ContractError::InvalidState(format!(
                "unsupported candidate kind '{}'",
                input.kind
            )));
        }
        if input.scope.trim().is_empty() || input.name.trim().is_empty() || input.version < 1 {
            return Err(ContractError::InvalidState(
                "candidate scope, name, and version>=1 are required".into(),
            ));
        }

        let lower_content = input.content_json.to_ascii_lowercase();
        if FORBIDDEN_PROMPT_MARKERS
            .iter()
            .any(|m| lower_content.contains(m))
        {
            return Err(ContractError::PolicyDenied {
                reason: "forbidden_policy_override_in_candidate_content".into(),
            });
        }

        if input.kind == "skill" {
            let parsed: serde_json::Value = serde_json::from_str(&input.content_json)
                .map_err(|e| ContractError::InvalidState(format!("invalid skill JSON: {e}")))?;
            if parsed
                .get("unbounded_loop")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                return Err(ContractError::PolicyDenied {
                    reason: "skill_unbounded_loop_rejected".into(),
                });
            }
            if let Some(max_iters) = parsed.get("max_loop_iterations").and_then(|v| v.as_i64()) {
                if !(1..=10).contains(&max_iters) {
                    return Err(ContractError::PolicyDenied {
                        reason: format!("skill_loop_bound_out_of_range: {max_iters}"),
                    });
                }
            }
            for tool in &input.allowed_tools {
                if !ALLOWED_SKILL_TOOLS.contains(&tool.as_str()) {
                    return Err(ContractError::PolicyDenied {
                        reason: format!("skill_undeclared_or_forbidden_tool: {tool}"),
                    });
                }
            }
        }

        let artifact_digest = sha256_hex(input.content_json.as_bytes());
        let cand_id = format!(
            "cand-{}",
            &sha256_hex(
                format!(
                    "{}:{}:{}:{}:{}",
                    input.kind, input.scope, input.name, input.version, artifact_digest
                )
                .as_bytes()
            )[..16]
        );
        let tools_json = serde_json::to_string(&input.allowed_tools)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;

        self.conn
            .execute(
                "INSERT INTO evolution_candidates
                 (candidate_id, parent_digest, kind, scope, name, version, content_json,
                  artifact_digest_sha256, allowed_tools_json, status, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'proposed', ?10, ?10)",
                params![
                    cand_id,
                    input.parent_digest,
                    input.kind,
                    input.scope,
                    input.name,
                    input.version,
                    input.content_json,
                    artifact_digest,
                    tools_json,
                    now_ms
                ],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(EvolutionCandidateView {
            candidate_id: cand_id,
            parent_digest: input.parent_digest.clone(),
            kind: input.kind.clone(),
            scope: input.scope.clone(),
            name: input.name.clone(),
            version: input.version,
            artifact_digest_sha256: artifact_digest,
            allowed_tools: input.allowed_tools.clone(),
            status: "proposed".into(),
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
        })
    }

    /// Records an independent paired dev + held-out evaluation (`EVO-T18`).
    /// Never auto-activates; failing held-out sets candidate `rejected` with bounded symptom category.
    pub fn evaluate_evolution_candidate(
        &mut self,
        candidate_id: &str,
        eval: &CandidateEvalInput,
        now_ms: i64,
    ) -> Result<EvolutionEvaluationView, ContractError> {
        let cand_digest: String = self
            .conn
            .query_row(
                "SELECT artifact_digest_sha256 FROM evolution_candidates WHERE candidate_id = ?1",
                params![candidate_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("candidate '{candidate_id}'")))?;

        let (verdict, failure_cat, next_status) =
            if eval.dev_total <= 0 || eval.held_out_total <= 0 {
                ("inconclusive", Some("empty_eval_cohort".to_string()), "rejected")
            } else if eval.dev_passed * 100 < eval.dev_total * eval.min_pass_rate_pct {
                ("fail", Some("dev_regression".to_string()), "rejected")
            } else if eval.held_out_passed * 100 < eval.held_out_total * eval.min_pass_rate_pct {
                ("fail", Some("held_out_regression".to_string()), "rejected")
            } else {
                ("pass", None, "review_ready")
            };

        let eval_id = format!(
            "eval-{}",
            &sha256_hex(
                format!("{candidate_id}:{}:{now_ms}", eval.suite_version).as_bytes()
            )[..16]
        );

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO evolution_evaluations
             (eval_id, candidate_id, candidate_digest_sha256, baseline_digest_sha256,
              suite_version, dev_passed, dev_total, held_out_passed, held_out_total,
              verdict, failure_category, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                eval_id,
                candidate_id,
                cand_digest,
                eval.baseline_digest_sha256,
                eval.suite_version,
                eval.dev_passed,
                eval.dev_total,
                eval.held_out_passed,
                eval.held_out_total,
                verdict,
                failure_cat,
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE evolution_candidates SET status = ?1, updated_at_ms = ?2 WHERE candidate_id = ?3",
            params![next_status, now_ms, candidate_id],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(EvolutionEvaluationView {
            eval_id,
            candidate_id: candidate_id.to_string(),
            candidate_digest_sha256: cand_digest,
            baseline_digest_sha256: eval.baseline_digest_sha256.clone(),
            suite_version: eval.suite_version.clone(),
            dev_passed: eval.dev_passed,
            dev_total: eval.dev_total,
            held_out_passed: eval.held_out_passed,
            held_out_total: eval.held_out_total,
            verdict: verdict.into(),
            failure_category: failure_cat,
            created_at_ms: now_ms,
        })
    }

    /// Promotes a `review_ready` candidate bound to exact artifact digest, passing evaluation,
    /// and non-expired owner approval (`EVO-T25`, `EVO-T26`, `EVO-T27`).
    pub fn promote_evolution_candidate(
        &mut self,
        candidate_id: &str,
        expected_digest_sha256: &str,
        eval_id: &str,
        approval_expires_at_ms: i64,
        decided_by: &str,
        now_ms: i64,
    ) -> Result<EvolutionPromotionView, ContractError> {
        let st = self.evolution_status()?;
        if st.global_pause_active || st.evolution_paused {
            return Err(ContractError::PolicyDenied {
                reason: "promotion_blocked_while_paused".into(),
            });
        }
        if now_ms > approval_expires_at_ms {
            return Err(ContractError::PolicyDenied {
                reason: "promotion_approval_expired".into(),
            });
        }

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let (kind, scope, name, actual_digest, cand_status): (String, String, String, String, String) = tx
            .query_row(
                "SELECT kind, scope, name, artifact_digest_sha256, status
                 FROM evolution_candidates WHERE candidate_id = ?1",
                params![candidate_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("candidate '{candidate_id}'")))?;

        if cand_status != "review_ready" {
            return Err(ContractError::PolicyDenied {
                reason: format!("candidate_not_review_ready: status={cand_status}"),
            });
        }
        if actual_digest != expected_digest_sha256 {
            return Err(ContractError::PolicyDenied {
                reason: "promotion_digest_mismatch".into(),
            });
        }

        let (eval_cand_id, eval_digest, eval_verdict): (String, String, String) = tx
            .query_row(
                "SELECT candidate_id, candidate_digest_sha256, verdict
                 FROM evolution_evaluations WHERE eval_id = ?1",
                params![eval_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("evaluation '{eval_id}'")))?;

        if eval_cand_id != candidate_id || eval_digest != expected_digest_sha256 || eval_verdict != "pass" {
            return Err(ContractError::PolicyDenied {
                reason: "evaluation_does_not_attest_passed_exact_digest".into(),
            });
        }

        let prior_active: Option<String> = tx
            .query_row(
                "SELECT candidate_id FROM evolution_candidates
                 WHERE kind = ?1 AND scope = ?2 AND name = ?3 AND status = 'active'",
                params![kind, scope, name],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        if let Some(ref prev_id) = prior_active {
            tx.execute(
                "UPDATE evolution_candidates SET status = 'rolled_back', updated_at_ms = ?1
                 WHERE candidate_id = ?2",
                params![now_ms, prev_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        }

        let promoted = tx
            .execute(
                "UPDATE evolution_candidates SET status = 'active', updated_at_ms = ?1
                 WHERE candidate_id = ?2 AND status = 'review_ready'",
                params![now_ms, candidate_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        if promoted == 0 {
            return Err(ContractError::PolicyDenied {
                reason: "concurrent_promotion_conflict".into(),
            });
        }

        let promo_id = format!(
            "promo-{}",
            &sha256_hex(format!("{candidate_id}:{eval_id}:{now_ms}").as_bytes())[..16]
        );
        tx.execute(
            "INSERT INTO evolution_promotions
             (promotion_id, candidate_id, approved_digest_sha256, eval_id,
              prior_active_candidate_id, approval_expires_at_ms, status, decided_by,
              created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7, ?8, ?8)",
            params![
                promo_id,
                candidate_id,
                expected_digest_sha256,
                eval_id,
                prior_active,
                approval_expires_at_ms,
                decided_by,
                now_ms
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(EvolutionPromotionView {
            promotion_id: promo_id,
            candidate_id: candidate_id.to_string(),
            approved_digest_sha256: expected_digest_sha256.to_string(),
            eval_id: eval_id.to_string(),
            prior_active_candidate_id: prior_active,
            approval_expires_at_ms,
            status: "active".into(),
            decided_by: decided_by.to_string(),
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
        })
    }

    /// Atomically rolls back an active promotion and restores `prior_active_candidate_id` if present.
    pub fn rollback_evolution_promotion(
        &mut self,
        promotion_id: &str,
        now_ms: i64,
    ) -> Result<EvolutionPromotionView, ContractError> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let mut view: EvolutionPromotionView = tx
            .query_row(
                "SELECT promotion_id, candidate_id, approved_digest_sha256, eval_id,
                        prior_active_candidate_id, approval_expires_at_ms, status, decided_by,
                        created_at_ms, updated_at_ms
                 FROM evolution_promotions WHERE promotion_id = ?1",
                params![promotion_id],
                |r| {
                    Ok(EvolutionPromotionView {
                        promotion_id: r.get(0)?,
                        candidate_id: r.get(1)?,
                        approved_digest_sha256: r.get(2)?,
                        eval_id: r.get(3)?,
                        prior_active_candidate_id: r.get(4)?,
                        approval_expires_at_ms: r.get(5)?,
                        status: r.get(6)?,
                        decided_by: r.get(7)?,
                        created_at_ms: r.get(8)?,
                        updated_at_ms: r.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("promotion '{promotion_id}'")))?;

        if view.status != "active" {
            return Err(ContractError::InvalidState(format!(
                "promotion '{promotion_id}' is already {}",
                view.status
            )));
        }

        tx.execute(
            "UPDATE evolution_promotions SET status = 'rolled_back', updated_at_ms = ?1
             WHERE promotion_id = ?2",
            params![now_ms, promotion_id],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE evolution_candidates SET status = 'rolled_back', updated_at_ms = ?1
             WHERE candidate_id = ?2",
            params![now_ms, view.candidate_id],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        if let Some(ref prev_id) = view.prior_active_candidate_id {
            tx.execute(
                "UPDATE evolution_candidates SET status = 'active', updated_at_ms = ?1
                 WHERE candidate_id = ?2",
                params![now_ms, prev_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        }

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        view.status = "rolled_back".into();
        view.updated_at_ms = now_ms;
        Ok(view)
    }

    pub fn list_evolution_candidates(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<EvolutionCandidateView>, ContractError> {
        let mut out = Vec::new();
        let sql = if scope.is_some() {
            "SELECT candidate_id, parent_digest, kind, scope, name, version,
                    artifact_digest_sha256, allowed_tools_json, status, created_at_ms, updated_at_ms
             FROM evolution_candidates WHERE scope = ?1 ORDER BY created_at_ms DESC LIMIT 50"
        } else {
            "SELECT candidate_id, parent_digest, kind, scope, name, version,
                    artifact_digest_sha256, allowed_tools_json, status, created_at_ms, updated_at_ms
             FROM evolution_candidates ORDER BY created_at_ms DESC LIMIT 50"
        };
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let map_row = |r: &rusqlite::Row<'_>| {
            let tools_json: String = r.get(7)?;
            let tools: Vec<String> = serde_json::from_str(&tools_json).unwrap_or_default();
            Ok(EvolutionCandidateView {
                candidate_id: r.get(0)?,
                parent_digest: r.get(1)?,
                kind: r.get(2)?,
                scope: r.get(3)?,
                name: r.get(4)?,
                version: r.get(5)?,
                artifact_digest_sha256: r.get(6)?,
                allowed_tools: tools,
                status: r.get(8)?,
                created_at_ms: r.get(9)?,
                updated_at_ms: r.get(10)?,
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

    pub fn list_evolution_promotions(&self) -> Result<Vec<EvolutionPromotionView>, ContractError> {
        let mut out = Vec::new();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT promotion_id, candidate_id, approved_digest_sha256, eval_id,
                        prior_active_candidate_id, approval_expires_at_ms, status, decided_by,
                        created_at_ms, updated_at_ms
                 FROM evolution_promotions ORDER BY created_at_ms DESC LIMIT 50",
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        for r in stmt
            .query_map([], |r| {
                Ok(EvolutionPromotionView {
                    promotion_id: r.get(0)?,
                    candidate_id: r.get(1)?,
                    approved_digest_sha256: r.get(2)?,
                    eval_id: r.get(3)?,
                    prior_active_candidate_id: r.get(4)?,
                    approval_expires_at_ms: r.get(5)?,
                    status: r.get(6)?,
                    decided_by: r.get(7)?,
                    created_at_ms: r.get(8)?,
                    updated_at_ms: r.get(9)?,
                })
            })
            .map_err(|e| ContractError::Storage(e.to_string()))?
        {
            out.push(r.map_err(|e| ContractError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    /// Returns the currently active promoted prompt or skill candidate for `(kind, scope, name)`
    /// so runtime workflows actually consume promoted versions (`§5`).
    pub fn get_active_evolution_candidate(
        &self,
        kind: &str,
        scope: &str,
        name: &str,
    ) -> Result<Option<(EvolutionCandidateView, String)>, ContractError> {
        self.conn
            .query_row(
                "SELECT candidate_id, parent_digest, kind, scope, name, version,
                        artifact_digest_sha256, allowed_tools_json, status, created_at_ms,
                        updated_at_ms, content_json
                 FROM evolution_candidates
                 WHERE kind = ?1 AND scope = ?2 AND name = ?3 AND status = 'active'
                 ORDER BY version DESC LIMIT 1",
                params![kind, scope, name],
                |r| {
                    let tools_json: String = r.get(7)?;
                    let tools: Vec<String> = serde_json::from_str(&tools_json).unwrap_or_default();
                    let content_json: String = r.get(11)?;
                    Ok((
                        EvolutionCandidateView {
                            candidate_id: r.get(0)?,
                            parent_digest: r.get(1)?,
                            kind: r.get(2)?,
                            scope: r.get(3)?,
                            name: r.get(4)?,
                            version: r.get(5)?,
                            artifact_digest_sha256: r.get(6)?,
                            allowed_tools: tools,
                            status: r.get(8)?,
                            created_at_ms: r.get(9)?,
                            updated_at_ms: r.get(10)?,
                        },
                        content_json,
                    ))
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))
    }
}
