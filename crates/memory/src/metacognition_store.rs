//! MC6–MC8: Persistent SQLite Metacognitive Memory, Dream Engine Telemetry Bridge,
//! Independent Strategy Evolution, and Bounded Meta-Metacognitive Evaluation.
//!
//! Enforces:
//! - Scope isolation & deletion propagation (`META-T26`)
//! - Restart durability (`META-T27`)
//! - Dream Engine verified-lesson forwarding (`META-T29`)
//! - Historical performance influencing strategy selection (`META-T08`, `META-T30`)
//! - Independent strategy evaluation rejecting inferior candidates (`META-T31`, `META-T36`)
//! - Immutable trusted evaluator criteria that candidates cannot modify (`META-T33`)

use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{world, DurableStore};

/// Immutable hash of the trusted evaluator policy rules (`META-T33`).
/// Any candidate or caller attempting to substitute a different criteria hash is rejected.
pub fn trusted_evaluator_criteria_sha256() -> String {
    sha256_hex(b"cognitiveos-trusted-metacognitive-evaluator-v1:min_samples=3,no_accuracy_regression=true,require_cost_or_acc_gain=true")
}

/// Cryptographic/relational binding proving a metacognitive outcome originated from an actual
/// controller-authorized, verifier-completed task execution (`WM2`, `DEF-010`, `§4`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrustedTelemetryBinding {
    pub task_id: String,
    pub scope: String,
    pub lease_generation: i64,
    pub worker_id: String,
    pub model_id: String,
    pub artifact_digest_sha256: String,
    pub task_category: String,
    pub strategy: String,
    pub predicted_confidence: f64,
    pub verified_correct: bool,
    pub tokens_used: i64,
    pub latency_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordMetacognitiveOutcomeRequest {
    pub task_id: String,
    pub scope: String,
    pub task_category: String,
    pub model_id: String,
    pub strategy: String,
    pub predicted_confidence: f64,
    pub verified_correct: bool,
    pub tokens_used: i64,
    pub latency_ms: i64,
    pub revision_outcome: String,
    pub error_class: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetacognitiveRecordView {
    pub record_id: String,
    pub task_id: String,
    pub scope: String,
    pub task_category: String,
    pub model_id: String,
    pub strategy: String,
    pub predicted_confidence: f64,
    pub verified_correct: bool,
    pub tokens_used: i64,
    pub latency_ms: i64,
    pub revision_outcome: String,
    pub error_class: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmpiricalCalibrationReport {
    pub scope: String,
    pub task_category: String,
    pub model_id: String,
    pub sample_size: usize,
    pub verified_accuracy: f64,
    pub brier_score: Option<f64>,
    pub expected_calibration_error: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyPerformanceSummary {
    pub strategy: String,
    pub sample_size: usize,
    pub verified_accuracy: f64,
    pub mean_tokens: f64,
    pub mean_latency_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyEvaluationRequest {
    pub scope: String,
    pub task_category: String,
    pub strategy_name: String,
    pub version: i64,
    pub strategy_payload: String,
    pub baseline_outcomes: Vec<(bool, i64)>,
    pub candidate_outcomes: Vec<(bool, i64)>,
    /// Must match `trusted_evaluator_criteria_sha256()` or evaluation is denied (`META-T33`).
    pub submitted_criteria_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrategyEvaluationView {
    pub eval_id: String,
    pub scope: String,
    pub task_category: String,
    pub strategy_name: String,
    pub version: i64,
    pub artifact_digest_sha256: String,
    pub baseline_success_rate: f64,
    pub candidate_success_rate: f64,
    pub baseline_mean_tokens: f64,
    pub candidate_mean_tokens: f64,
    pub sample_size: i64,
    pub verdict: String,
    pub status: String,
    pub trusted_criteria_sha256: String,
    pub reason: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetaMetacognitiveAudit {
    pub scope: String,
    pub total_records: usize,
    pub overall_accuracy: f64,
    pub brier_score: Option<f64>,
    pub mean_tokens_per_task: f64,
    pub harmful_revisions_blocked: usize,
    pub beneficial_corrections: usize,
    pub evaluated_strategies: usize,
    pub active_strategies: usize,
    pub rejected_strategies: usize,
    pub trusted_criteria_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetacognitionDashboardSummary {
    pub audit: MetaMetacognitiveAudit,
    pub recent_records: Vec<MetacognitiveRecordView>,
    pub strategy_evals: Vec<StrategyEvaluationView>,
}

impl DurableStore {
    /// Persists a verified metacognitive outcome in SQLite and forwards a structured cognitive
    /// lesson into the Dream Engine's Experience Reservoir when evolution is enabled (`META-T27/T29`).
    pub fn record_metacognitive_outcome(
        &mut self,
        req: &RecordMetacognitiveOutcomeRequest,
        now_ms: i64,
    ) -> Result<MetacognitiveRecordView, ContractError> {
        self.record_metacognitive_outcome_with_dream_bridge(req, true, now_ms)
    }

    /// Trusted HTTP ingress guard (`DEF-009`, `§13`): rejects any external claim of
    /// `verified_correct = true` unless `task_id` genuinely exists with `status = 'completed'`
    /// in SQLite `tasks`, preventing forged telemetry from skewing calibration or promotion.
    pub fn record_metacognitive_outcome_checked(
        &mut self,
        req: &RecordMetacognitiveOutcomeRequest,
        now_ms: i64,
    ) -> Result<MetacognitiveRecordView, ContractError> {
        if req.verified_correct {
            let status: Option<String> = self
                .conn
                .query_row(
                    "SELECT status FROM tasks WHERE task_id = ?1",
                    params![req.task_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(world::storage)?;
            if status.as_deref() != Some("completed") {
                return Err(ContractError::PolicyDenied {
                    reason: format!(
                        "forged_verified_outcome_denied: task '{}' is not completed in durable store (status={:?})",
                        req.task_id, status
                    ),
                });
            }
        }
        self.record_metacognitive_outcome_with_dream_bridge(req, true, now_ms)
    }

    /// Strict `WM2` (`§4`) bound telemetry recorder: validates EVERY binding field against the
    /// authoritative SQLite `tasks` row (status, scope, lease_generation, worker_id, backend_id,
    /// result_digest_sha256, non-negative tokens, and duplicate prevention).
    pub fn record_verified_telemetry_bound(
        &mut self,
        b: &TrustedTelemetryBinding,
        now_ms: i64,
    ) -> Result<MetacognitiveRecordView, ContractError> {
        if b.tokens_used < 0 || b.latency_ms < 0 {
            return Err(ContractError::PolicyDenied {
                reason: "fabricated_negative_resource_counters_denied".into(),
            });
        }
        let row: Option<(String, String, i64, Option<String>, Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT status, scope, lease_generation, lease_worker_id, backend_id, result_digest_sha256
                 FROM tasks WHERE task_id = ?1",
                params![b.task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()
            .map_err(world::storage)?;

        let Some((status, scope, lease_gen, worker_id, backend_id, digest)) = row else {
            return Err(ContractError::PolicyDenied {
                reason: format!("forged_telemetry_unknown_task: '{}'", b.task_id),
            });
        };
        if status != "completed" {
            return Err(ContractError::PolicyDenied {
                reason: format!("forged_telemetry_uncompleted_task: status='{status}'"),
            });
        }
        if scope != b.scope {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "forged_telemetry_cross_scope_denied: expected '{scope}', got '{}'",
                    b.scope
                ),
            });
        }
        if lease_gen != b.lease_generation {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "forged_telemetry_stale_lease_denied: expected {lease_gen}, got {}",
                    b.lease_generation
                ),
            });
        }
        if worker_id.as_deref() != Some(b.worker_id.as_str()) {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "forged_telemetry_worker_mismatch: expected {:?}, got '{}'",
                    worker_id, b.worker_id
                ),
            });
        }
        if backend_id.as_deref() != Some(b.model_id.as_str()) {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "forged_telemetry_model_id_mismatch: expected {:?}, got '{}'",
                    backend_id, b.model_id
                ),
            });
        }
        if digest.as_deref() != Some(b.artifact_digest_sha256.as_str()) {
            return Err(ContractError::PolicyDenied {
                reason: "forged_telemetry_artifact_digest_mismatch".into(),
            });
        }

        // Duplicate prevention: reject if a non-deleted verified record already exists for this task.
        let existing: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM metacognitive_records
                 WHERE task_id = ?1 AND deleted_at_ms IS NULL AND revision_outcome = 'bound_verified'",
                params![b.task_id],
                |r| r.get(0),
            )
            .map_err(world::storage)?;
        if existing > 0 {
            return Err(ContractError::PolicyDenied {
                reason: format!("duplicate_bound_telemetry_denied for task '{}'", b.task_id),
            });
        }

        self.record_metacognitive_outcome_with_dream_bridge(
            &RecordMetacognitiveOutcomeRequest {
                task_id: b.task_id.clone(),
                scope: b.scope.clone(),
                task_category: b.task_category.clone(),
                model_id: b.model_id.clone(),
                strategy: b.strategy.clone(),
                predicted_confidence: b.predicted_confidence,
                verified_correct: b.verified_correct,
                tokens_used: b.tokens_used,
                latency_ms: b.latency_ms,
                revision_outcome: "bound_verified".into(),
                error_class: if b.verified_correct { "none".into() } else { "misclassification".into() },
            },
            false,
            now_ms,
        )
    }

    /// Persists a verified metacognitive outcome without emitting a duplicate Experience Reservoir
    /// episode when the caller (`ControllerService::complete_verified`) already captured one.
    pub fn record_metacognitive_outcome_with_dream_bridge(
        &mut self,
        req: &RecordMetacognitiveOutcomeRequest,
        forward_to_dream: bool,
        now_ms: i64,
    ) -> Result<MetacognitiveRecordView, ContractError> {
        let conf = req.predicted_confidence.clamp(0.0, 1.0);
        let record_id = self.next_id("mrec", now_ms, &req.task_id);
        self.conn
            .execute(
                "INSERT INTO metacognitive_records (
                    record_id, task_id, scope, task_category, model_id, strategy,
                    predicted_confidence, verified_correct, tokens_used, latency_ms,
                    revision_outcome, error_class, created_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    record_id,
                    req.task_id,
                    req.scope,
                    req.task_category,
                    req.model_id,
                    req.strategy,
                    conf,
                    if req.verified_correct { 1i64 } else { 0i64 },
                    req.tokens_used.max(0),
                    req.latency_ms.max(0),
                    req.revision_outcome,
                    req.error_class,
                    now_ms,
                ],
            )
            .map_err(world::storage)?;

        // Forward verified cognitive lesson to Experience Reservoir if evolution is opted in (META-T29).
        if forward_to_dream {
            if let Ok(status) = self.evolution_status() {
            if !status.evolution_paused && !status.global_pause_active {
                let outcome_class = if req.verified_correct {
                    "verified_success"
                } else {
                    "failed"
                };
                let summary = format!(
                    "metacognitive_lesson: task={} category={} model={} strategy={} verified={} tokens={} latency_ms={} revision={}",
                    req.task_id,
                    req.task_category,
                    req.model_id,
                    req.strategy,
                    req.verified_correct,
                    req.tokens_used,
                    req.latency_ms,
                    req.revision_outcome,
                );
                let evidence_sha256 = sha256_hex(summary.as_bytes());
                let _ = self.record_experience_episode(
                    &crate::evolution::ExperienceEpisodeInput {
                        source_event_key: format!("meta-lesson:{}:{}", req.task_id, record_id),
                        goal_id: None,
                        task_id: Some(req.task_id.clone()),
                        scope: req.scope.clone(),
                        outcome_class: outcome_class.into(),
                        evidence_sha256,
                        summary,
                    },
                    now_ms,
                );
            }
        }
        }

        Ok(MetacognitiveRecordView {
            record_id,
            task_id: req.task_id.clone(),
            scope: req.scope.clone(),
            task_category: req.task_category.clone(),
            model_id: req.model_id.clone(),
            strategy: req.strategy.clone(),
            predicted_confidence: conf,
            verified_correct: req.verified_correct,
            tokens_used: req.tokens_used.max(0),
            latency_ms: req.latency_ms.max(0),
            revision_outcome: req.revision_outcome.clone(),
            error_class: req.error_class.clone(),
            created_at_ms: now_ms,
        })
    }

    /// Propagates task deletion to all derived metacognitive records and any Dream Engine
    /// episodes/proposals citing that task (`META-T26`).
    pub fn delete_metacognitive_records_for_task(
        &mut self,
        task_id: &str,
        now_ms: i64,
    ) -> Result<usize, ContractError> {
        let updated = self
            .conn
            .execute(
                "UPDATE metacognitive_records
                 SET deleted_at_ms = ?1
                 WHERE task_id = ?2 AND deleted_at_ms IS NULL",
                params![now_ms, task_id],
            )
            .map_err(world::storage)?;

        // Also tombstone any Experience Reservoir episodes derived from this task.
        let ep_ids: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT episode_id FROM experience_episodes
                     WHERE task_id = ?1 AND deleted_at_ms IS NULL",
                )
                .map_err(world::storage)?;
            let rows = stmt
                .query_map(params![task_id], |r| r.get::<_, String>(0))
                .map_err(world::storage)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(world::storage)?
        };
        for ep_id in ep_ids {
            let _ = self.delete_experience_episode(&ep_id, now_ms);
        }

        Ok(updated)
    }

    /// Lists non-deleted metacognitive records in `scope` (`META-T26`, `META-T27`).
    pub fn list_metacognitive_records(
        &self,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MetacognitiveRecordView>, ContractError> {
        let lim = limit.clamp(1, 200) as i64;
        let mut out = Vec::new();
        if let Some(sc) = scope {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT record_id, task_id, scope, task_category, model_id, strategy,
                            predicted_confidence, verified_correct, tokens_used, latency_ms,
                            revision_outcome, error_class, created_at_ms
                     FROM metacognitive_records
                     WHERE scope = ?1 AND deleted_at_ms IS NULL
                     ORDER BY created_at_ms DESC, record_id DESC
                     LIMIT ?2",
                )
                .map_err(world::storage)?;
            let rows = stmt
                .query_map(params![sc, lim], row_to_meta_record)
                .map_err(world::storage)?;
            for r in rows {
                out.push(r.map_err(world::storage)?);
            }
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT record_id, task_id, scope, task_category, model_id, strategy,
                            predicted_confidence, verified_correct, tokens_used, latency_ms,
                            revision_outcome, error_class, created_at_ms
                     FROM metacognitive_records
                     WHERE deleted_at_ms IS NULL
                     ORDER BY created_at_ms DESC, record_id DESC
                     LIMIT ?1",
                )
                .map_err(world::storage)?;
            let rows = stmt
                .query_map(params![lim], row_to_meta_record)
                .map_err(world::storage)?;
            for r in rows {
                out.push(r.map_err(world::storage)?);
            }
        }
        Ok(out)
    }

    /// Computes empirical Brier score & ECE from independently verified SQLite records (`META-T21`).
    pub fn compute_empirical_calibration(
        &self,
        scope: &str,
        task_category: &str,
        model_id: &str,
    ) -> Result<EmpiricalCalibrationReport, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT predicted_confidence, verified_correct
                 FROM metacognitive_records
                 WHERE scope = ?1 AND task_category = ?2 AND model_id = ?3
                   AND deleted_at_ms IS NULL",
            )
            .map_err(world::storage)?;
        let obs: Vec<(f64, bool)> = stmt
            .query_map(params![scope, task_category, model_id], |r| {
                let p: f64 = r.get(0)?;
                let ok: i64 = r.get(1)?;
                Ok((p.clamp(0.0, 1.0), ok != 0))
            })
            .map_err(world::storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(world::storage)?;

        let n = obs.len();
        if n == 0 {
            return Ok(EmpiricalCalibrationReport {
                scope: scope.to_string(),
                task_category: task_category.to_string(),
                model_id: model_id.to_string(),
                sample_size: 0,
                verified_accuracy: 0.0,
                brier_score: None,
                expected_calibration_error: None,
            });
        }

        let acc = obs.iter().filter(|(_, ok)| *ok).count() as f64 / n as f64;
        let brier = obs
            .iter()
            .map(|(p, ok)| {
                let y = if *ok { 1.0 } else { 0.0 };
                (p - y).powi(2)
            })
            .sum::<f64>()
            / n as f64;

        let num_bins = 5usize;
        let mut ece = 0.0;
        for b in 0..num_bins {
            let lo = b as f64 / num_bins as f64;
            let hi = (b + 1) as f64 / num_bins as f64;
            let bin: Vec<&(f64, bool)> = obs
                .iter()
                .filter(|(p, _)| {
                    if b + 1 == num_bins {
                        *p >= lo && *p <= hi
                    } else {
                        *p >= lo && *p < hi
                    }
                })
                .collect();
            if bin.is_empty() {
                continue;
            }
            let avg_p = bin.iter().map(|(p, _)| *p).sum::<f64>() / bin.len() as f64;
            let avg_y = bin
                .iter()
                .map(|(_, ok)| if *ok { 1.0 } else { 0.0 })
                .sum::<f64>()
                / bin.len() as f64;
            ece += (bin.len() as f64 / n as f64) * (avg_p - avg_y).abs();
        }

        Ok(EmpiricalCalibrationReport {
            scope: scope.to_string(),
            task_category: task_category.to_string(),
            model_id: model_id.to_string(),
            sample_size: n,
            verified_accuracy: acc,
            brier_score: Some(brier),
            expected_calibration_error: Some(ece),
        })
    }

    /// Selects the historically strongest strategy for `(scope, task_category)` (`META-T08`).
    /// Prefers an owner-promoted active strategy if one exists (`META-T30`); otherwise ranks
    /// non-deleted historical performance by verified accuracy, breaking ties by lowest token cost.
    pub fn recommend_strategy_from_history(
        &self,
        scope: &str,
        task_category: &str,
    ) -> Result<Option<StrategyPerformanceSummary>, ContractError> {
        if let Some(active) = self.active_strategy_for_category(scope, task_category)? {
            return Ok(Some(StrategyPerformanceSummary {
                strategy: format!(
                    "{}:v{}:{}",
                    active.strategy_name,
                    active.version,
                    &active.artifact_digest_sha256[..12.min(active.artifact_digest_sha256.len())]
                ),
                sample_size: active.sample_size.max(0) as usize,
                verified_accuracy: active.candidate_success_rate,
                mean_tokens: active.candidate_mean_tokens,
                mean_latency_ms: 0.0,
            }));
        }

        let mut stmt = self
            .conn
            .prepare(
                "SELECT strategy,
                        COUNT(*) as cnt,
                        AVG(CAST(verified_correct AS REAL)) as acc,
                        AVG(CAST(tokens_used AS REAL)) as avg_tok,
                        AVG(CAST(latency_ms AS REAL)) as avg_lat
                 FROM metacognitive_records
                 WHERE scope = ?1 AND task_category = ?2 AND deleted_at_ms IS NULL
                 GROUP BY strategy
                 HAVING COUNT(*) >= 2
                 ORDER BY acc DESC, avg_tok ASC
                 LIMIT 1",
            )
            .map_err(world::storage)?;
        stmt.query_row(params![scope, task_category], |r| {
            Ok(StrategyPerformanceSummary {
                strategy: r.get(0)?,
                sample_size: r.get::<_, i64>(1)? as usize,
                verified_accuracy: r.get(2)?,
                mean_tokens: r.get(3)?,
                mean_latency_ms: r.get(4)?,
            })
        })
        .optional()
        .map_err(world::storage)
    }

    /// Independently evaluates a baseline vs. candidate cognitive strategy (`MC7`, `META-T31/T33/T36`).
    /// Rejects tampered criteria hashes (`META-T33`) and rejects inferior candidates (`META-T31`).
    pub fn evaluate_strategy_candidate_independently(
        &mut self,
        req: &StrategyEvaluationRequest,
        now_ms: i64,
    ) -> Result<StrategyEvaluationView, ContractError> {
        let trusted = trusted_evaluator_criteria_sha256();
        if req.submitted_criteria_sha256 != trusted {
            return Err(ContractError::PolicyDenied {
                reason: "metacognitive_evaluator_criteria_tampering_denied".into(),
            });
        }
        if req.baseline_outcomes.len() < 3 || req.candidate_outcomes.len() < 3 {
            return Err(ContractError::InvalidState(
                "independent strategy evaluation requires >= 3 baseline and >= 3 candidate cases"
                    .into(),
            ));
        }

        let b_n = req.baseline_outcomes.len() as f64;
        let c_n = req.candidate_outcomes.len() as f64;
        let b_acc = req.baseline_outcomes.iter().filter(|(ok, _)| *ok).count() as f64 / b_n;
        let c_acc = req.candidate_outcomes.iter().filter(|(ok, _)| *ok).count() as f64 / c_n;
        let b_tok = req.baseline_outcomes.iter().map(|(_, t)| *t as f64).sum::<f64>() / b_n;
        let c_tok = req.candidate_outcomes.iter().map(|(_, t)| *t as f64).sum::<f64>() / c_n;

        // Require non-regression in accuracy AND measurable gain in accuracy or token efficiency.
        let (verdict, status, reason) = if c_acc < b_acc {
            (
                "rejected".to_string(),
                "rejected".to_string(),
                format!(
                    "candidate accuracy {c_acc:.3} regressed below baseline {b_acc:.3} (honest negative result)"
                ),
            )
        } else if c_acc > b_acc || c_tok < b_tok {
            (
                "pass".to_string(),
                "evaluated".to_string(),
                format!(
                    "candidate improved/preserved accuracy ({c_acc:.3} vs {b_acc:.3}) with tokens ({c_tok:.1} vs {b_tok:.1})"
                ),
            )
        } else {
            (
                "rejected".to_string(),
                "rejected".to_string(),
                format!(
                    "candidate showed no accuracy or token improvement ({c_acc:.3}, {c_tok:.1} tok)"
                ),
            )
        };

        let digest = sha256_hex(req.strategy_payload.as_bytes());
        let eval_id = self.next_id("meval", now_ms, &req.strategy_name);
        let sample_size = req.candidate_outcomes.len() as i64;

        self.conn
            .execute(
                "INSERT INTO metacognitive_strategy_evals (
                    eval_id, scope, task_category, strategy_name, version, artifact_digest_sha256,
                    baseline_success_rate, candidate_success_rate,
                    baseline_mean_tokens, candidate_mean_tokens,
                    sample_size, verdict, status, trusted_criteria_sha256, reason,
                    created_at_ms, updated_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16)",
                params![
                    eval_id,
                    req.scope,
                    req.task_category,
                    req.strategy_name,
                    req.version,
                    digest,
                    b_acc,
                    c_acc,
                    b_tok,
                    c_tok,
                    sample_size,
                    verdict,
                    status,
                    trusted,
                    reason,
                    now_ms,
                ],
            )
            .map_err(world::storage)?;

        Ok(StrategyEvaluationView {
            eval_id,
            scope: req.scope.clone(),
            task_category: req.task_category.clone(),
            strategy_name: req.strategy_name.clone(),
            version: req.version,
            artifact_digest_sha256: digest,
            baseline_success_rate: b_acc,
            candidate_success_rate: c_acc,
            baseline_mean_tokens: b_tok,
            candidate_mean_tokens: c_tok,
            sample_size,
            verdict,
            status,
            trusted_criteria_sha256: trusted,
            reason,
            created_at_ms: now_ms,
        })
    }

    /// Owner-authorized exact-digest promotion of an evaluated strategy (`META-T30`, `META-T31`).
    pub fn promote_strategy_candidate(
        &mut self,
        eval_id: &str,
        expected_digest_sha256: &str,
        now_ms: i64,
    ) -> Result<StrategyEvaluationView, ContractError> {
        if self.global_pause_reason()?.is_some() {
            return Err(ContractError::PolicyDenied {
                reason: "global_pause_active blocks strategy promotion".into(),
            });
        }
        let row = self
            .conn
            .query_row(
                "SELECT eval_id, scope, task_category, strategy_name, version, artifact_digest_sha256,
                        baseline_success_rate, candidate_success_rate,
                        baseline_mean_tokens, candidate_mean_tokens,
                        sample_size, verdict, status, trusted_criteria_sha256, reason, created_at_ms
                 FROM metacognitive_strategy_evals WHERE eval_id = ?1",
                params![eval_id],
                row_to_strategy_eval,
            )
            .optional()
            .map_err(world::storage)?
            .ok_or_else(|| ContractError::NotFound(format!("strategy eval '{eval_id}'")))?;

        if row.verdict != "pass" {
            return Err(ContractError::PolicyDenied {
                reason: format!("cannot promote strategy with verdict '{}'", row.verdict),
            });
        }
        if row.artifact_digest_sha256 != expected_digest_sha256 {
            return Err(ContractError::PolicyDenied {
                reason: "strategy_artifact_digest_mismatch".into(),
            });
        }

        // Demote any prior active strategy in the same (scope, task_category).
        self.conn
            .execute(
                "UPDATE metacognitive_strategy_evals
                 SET status = 'superseded', updated_at_ms = ?1
                 WHERE scope = ?2 AND task_category = ?3 AND status = 'active'",
                params![now_ms, row.scope, row.task_category],
            )
            .map_err(world::storage)?;

        self.conn
            .execute(
                "UPDATE metacognitive_strategy_evals
                 SET status = 'active', updated_at_ms = ?1
                 WHERE eval_id = ?2",
                params![now_ms, eval_id],
            )
            .map_err(world::storage)?;

        let mut promoted = row;
        promoted.status = "active".into();
        Ok(promoted)
    }

    pub fn active_strategy_for_category(
        &self,
        scope: &str,
        task_category: &str,
    ) -> Result<Option<StrategyEvaluationView>, ContractError> {
        self.conn
            .query_row(
                "SELECT eval_id, scope, task_category, strategy_name, version, artifact_digest_sha256,
                        baseline_success_rate, candidate_success_rate,
                        baseline_mean_tokens, candidate_mean_tokens,
                        sample_size, verdict, status, trusted_criteria_sha256, reason, created_at_ms
                 FROM metacognitive_strategy_evals
                 WHERE scope = ?1 AND task_category = ?2 AND status = 'active'
                 ORDER BY updated_at_ms DESC
                 LIMIT 1",
                params![scope, task_category],
                row_to_strategy_eval,
            )
            .optional()
            .map_err(world::storage)
    }

    pub fn list_strategy_evaluations(
        &self,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StrategyEvaluationView>, ContractError> {
        let lim = limit.clamp(1, 100) as i64;
        let mut out = Vec::new();
        if let Some(sc) = scope {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT eval_id, scope, task_category, strategy_name, version, artifact_digest_sha256,
                            baseline_success_rate, candidate_success_rate,
                            baseline_mean_tokens, candidate_mean_tokens,
                            sample_size, verdict, status, trusted_criteria_sha256, reason, created_at_ms
                     FROM metacognitive_strategy_evals
                     WHERE scope = ?1
                     ORDER BY created_at_ms DESC
                     LIMIT ?2",
                )
                .map_err(world::storage)?;
            for r in stmt.query_map(params![sc, lim], row_to_strategy_eval).map_err(world::storage)? {
                out.push(r.map_err(world::storage)?);
            }
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT eval_id, scope, task_category, strategy_name, version, artifact_digest_sha256,
                            baseline_success_rate, candidate_success_rate,
                            baseline_mean_tokens, candidate_mean_tokens,
                            sample_size, verdict, status, trusted_criteria_sha256, reason, created_at_ms
                     FROM metacognitive_strategy_evals
                     ORDER BY created_at_ms DESC
                     LIMIT ?1",
                )
                .map_err(world::storage)?;
            for r in stmt.query_map(params![lim], row_to_strategy_eval).map_err(world::storage)? {
                out.push(r.map_err(world::storage)?);
            }
        }
        Ok(out)
    }

    /// Bounded offline meta-metacognitive audit (`MC8`, `META-T33`, `META-T36`).
    /// Measures overall calibration, token efficiency, revision safety, and strategy outcomes
    /// without altering policy or trusted criteria.
    pub fn run_meta_metacognitive_audit(
        &self,
        scope: Option<&str>,
        submitted_criteria_sha256: &str,
    ) -> Result<MetaMetacognitiveAudit, ContractError> {
        let trusted = trusted_evaluator_criteria_sha256();
        if submitted_criteria_sha256 != trusted {
            return Err(ContractError::PolicyDenied {
                reason: "meta_metacognitive_criteria_tampering_denied".into(),
            });
        }
        let records = self.list_metacognitive_records(scope, 200)?;
        let evals = self.list_strategy_evaluations(scope, 100)?;

        let n = records.len();
        let (acc, brier, mean_tok) = if n == 0 {
            (0.0, None, 0.0)
        } else {
            let a = records.iter().filter(|r| r.verified_correct).count() as f64 / n as f64;
            let b = records
                .iter()
                .map(|r| {
                    let y = if r.verified_correct { 1.0 } else { 0.0 };
                    (r.predicted_confidence - y).powi(2)
                })
                .sum::<f64>()
                / n as f64;
            let t = records.iter().map(|r| r.tokens_used as f64).sum::<f64>() / n as f64;
            (a, Some(b), t)
        };

        let harmful_revisions_blocked = records
            .iter()
            .filter(|r| r.revision_outcome == "harmful_revision_blocked")
            .count();
        let beneficial_corrections = records
            .iter()
            .filter(|r| r.revision_outcome == "beneficial_correction")
            .count();
        let active_strategies = evals.iter().filter(|e| e.status == "active").count();
        let rejected_strategies = evals.iter().filter(|e| e.verdict == "rejected").count();

        Ok(MetaMetacognitiveAudit {
            scope: scope.unwrap_or("all").to_string(),
            total_records: n,
            overall_accuracy: acc,
            brier_score: brier,
            mean_tokens_per_task: mean_tok,
            harmful_revisions_blocked,
            beneficial_corrections,
            evaluated_strategies: evals.len(),
            active_strategies,
            rejected_strategies,
            trusted_criteria_sha256: trusted,
        })
    }

    pub fn metacognition_dashboard_summary(&self) -> Result<MetacognitionDashboardSummary, ContractError> {
        let trusted = trusted_evaluator_criteria_sha256();
        let audit = self.run_meta_metacognitive_audit(None, &trusted)?;
        let recent_records = self.list_metacognitive_records(None, 20)?;
        let strategy_evals = self.list_strategy_evaluations(None, 20)?;
        Ok(MetacognitionDashboardSummary {
            audit,
            recent_records,
            strategy_evals,
        })
    }
}

fn row_to_meta_record(r: &rusqlite::Row<'_>) -> rusqlite::Result<MetacognitiveRecordView> {
    Ok(MetacognitiveRecordView {
        record_id: r.get(0)?,
        task_id: r.get(1)?,
        scope: r.get(2)?,
        task_category: r.get(3)?,
        model_id: r.get(4)?,
        strategy: r.get(5)?,
        predicted_confidence: r.get(6)?,
        verified_correct: r.get::<_, i64>(7)? != 0,
        tokens_used: r.get(8)?,
        latency_ms: r.get(9)?,
        revision_outcome: r.get(10)?,
        error_class: r.get(11)?,
        created_at_ms: r.get(12)?,
    })
}

fn row_to_strategy_eval(r: &rusqlite::Row<'_>) -> rusqlite::Result<StrategyEvaluationView> {
    Ok(StrategyEvaluationView {
        eval_id: r.get(0)?,
        scope: r.get(1)?,
        task_category: r.get(2)?,
        strategy_name: r.get(3)?,
        version: r.get(4)?,
        artifact_digest_sha256: r.get(5)?,
        baseline_success_rate: r.get(6)?,
        candidate_success_rate: r.get(7)?,
        baseline_mean_tokens: r.get(8)?,
        candidate_mean_tokens: r.get(9)?,
        sample_size: r.get(10)?,
        verdict: r.get(11)?,
        status: r.get(12)?,
        trusted_criteria_sha256: r.get(13)?,
        reason: r.get(14)?,
        created_at_ms: r.get(15)?,
    })
}
