//! MA4 — Non-LLM Classical ML Dream Learning Loop.
//!
//! Learns a pure-Rust `NaiveBayesTextClassifier` strictly from verified, non-deleted
//! `experience_episodes` in a single scope with **zero LLM calls** (`llm_tokens_used = 0`),
//! independently evaluates it on a held-out evaluation set, and gates promotion on minimum
//! training sample count and minimum held-out accuracy.

use std::collections::HashSet;

use cognitive_cognition::NaiveBayesTextClassifier;
use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::DurableStore;
use crate::world::storage;

const MAX_SCHEDULED_TRAINING_ROWS: i64 = 512;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassicalDreamEvaluation {
    pub scope: String,
    pub examples: Vec<(String, String)>,
}

impl ClassicalDreamEvaluation {
    pub fn validate(&self) -> Result<(), ContractError> {
        let mut labels = HashSet::new();
        let mut notes = HashSet::new();
        if self.scope.is_empty() || self.scope.len() > 128 || self.scope.trim() != self.scope
            || self.examples.len() > 128
            || self.examples.iter().any(|(text, label)| {
                let key = evaluation_key(text);
                labels.insert(label.as_str());
                text.len() > 4096 || key.is_empty() || !notes.insert(key)
                    || !matches!(label.as_str(), "project" | "reminder" | "other")
            })
            || labels.len() != 3
        {
            return Err(ContractError::InvalidState(
                "classical dream requires a scope and distinct, bounded evaluation notes covering project, reminder and other".into(),
            ));
        }
        Ok(())
    }
}

fn evaluation_key(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Configuration for a bounded, zero-LLM classical ML learning dream (`MA4`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassicalLearningDreamConfig {
    pub scope: String,
    pub model_name: String,
    pub min_training_samples: usize,
    pub min_eval_accuracy: f64,
    pub confidence_threshold: f64,
}

/// Outcome of `DurableStore::run_classical_ml_learning_dream`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassicalLearningDreamOutcome {
    pub dream_id: String,
    pub trained_samples: usize,
    pub eval_samples: usize,
    pub eval_accuracy: f64,
    pub promoted: bool,
    pub rejected_reason: Option<String>,
    pub classifier_digest_sha256: Option<String>,
    pub classifier: Option<NaiveBayesTextClassifier>,
    pub llm_tokens_used: u64,
}

/// Outcome of consuming a queued `classical_ml_learning` dream job from `dream_runs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsumedClassicalDream {
    pub run_id: String,
    pub scope: String,
    pub dream_status: String,
    pub trained_samples: usize,
    pub eval_samples: usize,
    pub eval_accuracy: f64,
    pub registered_candidate_id: Option<String>,
    pub classifier_digest_sha256: Option<String>,
    pub classifier: Option<NaiveBayesTextClassifier>,
    pub llm_tokens_used: u64,
    pub error_message: Option<String>,
}

/// Extracts `(text, label)` from an episode `summary` string.
///
/// Supported formats:
/// 1. JSON object with text field (`input_summary` | `text` | `note` | `input` | `content`)
///    and label field (`output_summary` | `label` | `category` | `class`).
/// 2. Bracketed prefix: `"[project] refactor rust sqlite wal"`
/// 3. Colon prefix: `"project: refactor rust sqlite wal"` (single-token label before `:`).
fn extract_text_and_label(summary: &str) -> Option<(String, String)> {
    let trimmed = summary.trim();
    if trimmed.is_empty() {
        return None;
    }

    if trimmed.starts_with('{') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(obj) = val.as_object() {
                let text = ["input_summary", "text", "note", "input", "content"]
                    .iter()
                    .find_map(|k| obj.get(*k).and_then(|v| v.as_str()))
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let label = ["output_summary", "label", "category", "class"]
                    .iter()
                    .find_map(|k| obj.get(*k).and_then(|v| v.as_str()))
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let (Some(t), Some(l)) = (text, label) {
                    return Some((t.to_string(), l.to_ascii_lowercase()));
                }
            }
        }
    }

    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some((raw_label, raw_text)) = rest.split_once(']') {
            let label = raw_label.trim().to_ascii_lowercase();
            let text = raw_text.trim();
            if !label.is_empty() && !label.contains(char::is_whitespace) && !text.is_empty() {
                return Some((text.to_string(), label));
            }
        }
    }

    if let Some((raw_label, raw_text)) = trimmed.split_once(':') {
        let label = raw_label.trim().to_ascii_lowercase();
        let text = raw_text.trim();
        if !label.is_empty() && !label.contains(char::is_whitespace) && !text.is_empty() {
            return Some((text.to_string(), label));
        }
    }

    None
}

impl DurableStore {
    /// Runs a zero-LLM classical ML learning dream over verified, non-deleted
    /// `experience_episodes` in `cfg.scope`, independently evaluates on `held_out_eval`
    /// (`(text, expected_label)` pairs), and promotes the trained `NaiveBayesTextClassifier`
    /// only when both sample-count and held-out accuracy gates pass (`MA4`).
    pub fn run_classical_ml_learning_dream(
        &self,
        cfg: &ClassicalLearningDreamConfig,
        held_out_eval: &[(String, String)],
        now_ms: i64,
    ) -> Result<ClassicalLearningDreamOutcome, ContractError> {
        self.train_classical_dream(cfg, held_out_eval, now_ms, false)
    }

    fn train_classical_dream(
        &self,
        cfg: &ClassicalLearningDreamConfig,
        held_out_eval: &[(String, String)],
        now_ms: i64,
        scheduled: bool,
    ) -> Result<ClassicalLearningDreamOutcome, ContractError> {
        if cfg.scope.trim().is_empty() || cfg.model_name.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "classical learning dream requires non-empty scope and model_name".into(),
            ));
        }

        let dream_id = format!(
            "dream-ml-{}",
            &sha256_hex(format!("{}:{}:{now_ms}", cfg.scope, cfg.model_name).as_bytes())[..16]
        );

        let mut stmt = self
            .conn
            .prepare(
                "SELECT CASE WHEN ?2 = 0 OR length(CAST(summary AS BLOB)) <= 4096
                             THEN summary ELSE '' END
                 FROM experience_episodes
                 WHERE scope = ?1
                   AND outcome_class = 'verified_success'
                   AND deleted_at_ms IS NULL
                 ORDER BY created_at_ms ASC, episode_id ASC LIMIT ?3",
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let rows = stmt
            .query_map(params![
                cfg.scope, scheduled,
                if scheduled { MAX_SCHEDULED_TRAINING_ROWS } else { -1 },
            ], |r| r.get::<_, String>(0))
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let mut samples: Vec<(String, String)> = Vec::new();
        for row in rows {
            let summary = row.map_err(|e| ContractError::Storage(e.to_string()))?;
            if let Some((text, label)) = extract_text_and_label(&summary) {
                samples.push((text, label));
            }
        }

        if scheduled {
            let held_out: HashSet<_> = held_out_eval.iter()
                .map(|(text, _)| evaluation_key(text))
                .collect();
            samples.retain(|(text, label)| {
                matches!(label.as_str(), "project" | "reminder" | "other")
                    && !held_out.contains(&evaluation_key(text))
            });
        }
        let trained_samples = samples.len();
        let eval_samples = held_out_eval.len();

        if trained_samples < cfg.min_training_samples || trained_samples < 6 {
            return Ok(ClassicalLearningDreamOutcome {
                dream_id,
                trained_samples,
                eval_samples,
                eval_accuracy: 0.0,
                promoted: false,
                rejected_reason: Some("insufficient_verified_episodes".into()),
                classifier_digest_sha256: None,
                classifier: None,
                llm_tokens_used: 0,
            });
        }

        let train_refs: Vec<(&str, &str)> = samples
            .iter()
            .map(|(text, label)| (label.as_str(), text.as_str()))
            .collect();

        let min_margin = 0.10_f64.min(cfg.confidence_threshold.clamp(0.0, 1.0));
        let clf = match NaiveBayesTextClassifier::train(
            &cfg.model_name,
            1,
            &train_refs,
            cfg.confidence_threshold,
            min_margin,
        ) {
            Ok(clf) => clf,
            Err(reason) => {
                return Ok(ClassicalLearningDreamOutcome {
                    dream_id,
                    trained_samples,
                    eval_samples,
                    eval_accuracy: 0.0,
                    promoted: false,
                    rejected_reason: Some(format!("training_rejected: {reason}")),
                    classifier_digest_sha256: None,
                    classifier: None,
                    llm_tokens_used: 0,
                });
            }
        };

        if held_out_eval.is_empty() {
            return Ok(ClassicalLearningDreamOutcome {
                dream_id,
                trained_samples,
                eval_samples: 0,
                eval_accuracy: 0.0,
                promoted: false,
                rejected_reason: Some("below_accuracy_threshold".into()),
                classifier_digest_sha256: Some(clf.model_digest_sha256),
                classifier: None,
                llm_tokens_used: 0,
            });
        }

        let mut correct = 0usize;
        for (text, expected_label) in held_out_eval {
            let pred = clf.predict(text);
            if !pred.abstained
                && pred.predicted_label == expected_label.trim().to_ascii_lowercase()
            {
                correct += 1;
            }
        }
        let eval_accuracy = correct as f64 / held_out_eval.len() as f64;
        let digest = clf.model_digest_sha256.clone();

        if eval_accuracy < cfg.min_eval_accuracy {
            return Ok(ClassicalLearningDreamOutcome {
                dream_id,
                trained_samples,
                eval_samples,
                eval_accuracy,
                promoted: false,
                rejected_reason: Some("below_accuracy_threshold".into()),
                classifier_digest_sha256: Some(digest),
                classifier: None,
                llm_tokens_used: 0,
            });
        }

        Ok(ClassicalLearningDreamOutcome {
            dream_id,
            trained_samples,
            eval_samples,
            eval_accuracy,
            promoted: true,
            rejected_reason: None,
            classifier_digest_sha256: Some(digest),
            classifier: Some(clf),
            llm_tokens_used: 0,
        })
    }

    /// Runs at most one bounded, scoped classical dream on an idle controller tick.
    pub fn tick_classical_dream(
        &mut self,
        evaluation: &ClassicalDreamEvaluation,
        now_ms: i64,
    ) -> Result<Option<ConsumedClassicalDream>, ContractError> {
        evaluation.validate()?;
        self.ensure_storage_writable()?;
        self.consume_classical_dream(Some(&evaluation.scope), &evaluation.examples, 0.80, now_ms)
    }

    /// Consumes the oldest already queued classical dream.
    pub fn consume_next_queued_classical_dream(
        &mut self,
        held_out_eval: &[(String, String)],
        min_eval_accuracy: f64,
        now_ms: i64,
    ) -> Result<Option<ConsumedClassicalDream>, ContractError> {
        self.consume_classical_dream(None, held_out_eval, min_eval_accuracy, now_ms)
    }

    fn consume_classical_dream(
        &self,
        scope: Option<&str>,
        held_out_eval: &[(String, String)],
        min_eval_accuracy: f64,
        now_ms: i64,
    ) -> Result<Option<ConsumedClassicalDream>, ContractError> {
        // The entire local operation is bounded for the timer. Committing the claim
        // with the result means a crash rolls back the claim instead of stranding it.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let deferred: bool = tx.query_row(
            "SELECT (SELECT evolution_paused FROM evolution_state WHERE id=1)
                 OR (SELECT global_pause FROM system_control WHERE singleton_id=1)
                 OR (?1 IS NOT NULL AND EXISTS (
                     SELECT 1 FROM tasks WHERE status IN
                     ('queued','leased','planning','executing','verifying','retry_wait')))",
            [scope],
            |row| row.get(0),
        ).map_err(storage)?;
        if deferred {
            return Ok(None);
        }

        let mut claimed: Option<(String, String)> = tx.query_row(
            "SELECT run_id, scope FROM dream_runs
             WHERE kind = 'classical_ml_learning' AND status = 'queued'
               AND (?1 IS NULL OR scope = ?1)
             ORDER BY created_at_ms ASC, run_id ASC LIMIT 1",
            [scope],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional().map_err(storage)?;
        if claimed.is_none() {
            if let Some(scope) = scope {
                let key = format!("sched-classical-ml:{scope}:h{}", now_ms / 3_600_000);
                let eligible: bool = tx.query_row(
                    "SELECT EXISTS (
                         SELECT 1 FROM experience_episodes WHERE scope=?1
                           AND outcome_class='verified_success' AND deleted_at_ms IS NULL
                         LIMIT 1 OFFSET 5
                     ) AND NOT EXISTS (
                         SELECT 1 FROM dream_runs WHERE scope=?1 AND kind='classical_ml_learning'
                           AND (idempotency_key=?2 OR updated_at_ms > ?3)
                     )",
                    params![scope, key, now_ms.saturating_sub(3_600_000)],
                    |row| row.get(0),
                ).map_err(storage)?;
                if eligible {
                    let run = self.queue_scheduled_dream_job(
                        scope, "classical_ml_learning", &key,
                        "Queued classical ML learning dream for configured scope.", now_ms,
                    )?;
                    claimed = Some((run.run_id, run.scope));
                }
            }
        }

        let Some((run_id, run_scope)) = claimed else {
            return Ok(None);
        };
        let scheduled = scope.is_some();
        let scope = run_scope;
        tx.execute(
            "UPDATE dream_runs SET status='running', updated_at_ms=?1 WHERE run_id=?2",
            params![now_ms, run_id],
        ).map_err(storage)?;

        let model_name = format!("classical_ml_nb_{scope}");
        let cfg = ClassicalLearningDreamConfig {
            scope: scope.clone(),
            model_name: model_name.clone(),
            min_training_samples: 6,
            min_eval_accuracy,
            confidence_threshold: 0.78,
        };

        let outcome = self.train_classical_dream(&cfg, held_out_eval, now_ms, scheduled)?;

        if outcome.promoted {
            if let (Some(clf), Some(digest)) = (
                outcome.classifier.clone(),
                outcome.classifier_digest_sha256.clone(),
            ) {
                let eval_bytes = serde_json::to_vec(held_out_eval)
                    .map_err(|error| ContractError::Serialization(error.to_string()))?;
                let suite_digest = sha256_hex(&eval_bytes);
                let content_json = serde_json::json!({
                    "origin": "classical_ml_dream",
                    "run_id": run_id,
                    "scope": scope,
                    "classifier_digest_sha256": digest,
                    "eval_accuracy": outcome.eval_accuracy,
                    "trained_samples": outcome.trained_samples,
                    "eval_samples": outcome.eval_samples,
                    "eval_suite_digest_sha256": suite_digest,
                    "classifier": clf,
                })
                .to_string();

                let prev: Option<(i64, String)> = tx
                    .query_row(
                        "SELECT version, artifact_digest_sha256
                         FROM evolution_candidates
                         WHERE kind = 'skill' AND scope = ?1 AND name = ?2
                         ORDER BY version DESC
                         LIMIT 1",
                        params![scope, model_name],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .map_err(|e| ContractError::Storage(e.to_string()))?;

                let (next_version, parent_digest) = match prev {
                    Some((v, d)) => (v + 1, d),
                    None => (1, "classical_ml_dream:genesis".to_string()),
                };

                let cand_id = format!(
                    "cand-{}",
                    &sha256_hex(
                        format!("skill:{scope}:{model_name}:{next_version}:{digest}").as_bytes()
                    )[..16]
                );

                tx.execute(
                    "INSERT INTO evolution_candidates
                     (candidate_id, parent_digest, kind, scope, name, version, content_json,
                      artifact_digest_sha256, allowed_tools_json, status, created_at_ms, updated_at_ms)
                     VALUES (?1, ?2, 'skill', ?3, ?4, ?5, ?6, ?7, '[\"classify_note\"]', 'proposed', ?8, ?8)",
                    params![
                        cand_id,
                        parent_digest,
                        scope,
                        model_name,
                        next_version,
                        content_json,
                        digest,
                        now_ms
                    ],
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;

                let summary = format!(
                    "classical_ml_completed:acc={:.3}:digest={digest}:eval_suite={suite_digest}",
                    outcome.eval_accuracy
                );
                tx.execute(
                    "UPDATE dream_runs
                     SET status = 'completed', tokens_used = 0, summary = ?1, updated_at_ms = ?2
                     WHERE run_id = ?3",
                    params![summary, now_ms, run_id],
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;

                tx.commit()
                    .map_err(|e| ContractError::Storage(e.to_string()))?;

                return Ok(Some(ConsumedClassicalDream {
                    run_id,
                    scope,
                    dream_status: "completed".into(),
                    trained_samples: outcome.trained_samples,
                    eval_samples: outcome.eval_samples,
                    eval_accuracy: outcome.eval_accuracy,
                    registered_candidate_id: Some(cand_id),
                    classifier_digest_sha256: Some(digest),
                    classifier: Some(clf),
                    llm_tokens_used: outcome.llm_tokens_used,
                    error_message: None,
                }));
            }
        }

        let reason = outcome
            .rejected_reason
            .unwrap_or_else(|| "classical_ml_rejected".into());
        let summary = format!("classical_ml_rejected:{reason}");
        tx
            .execute(
                "UPDATE dream_runs
                 SET status = 'failed', tokens_used = 0, summary = ?1, updated_at_ms = ?2
                 WHERE run_id = ?3",
                params![summary, now_ms, run_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        tx.commit().map_err(storage)?;

        Ok(Some(ConsumedClassicalDream {
            run_id,
            scope,
            dream_status: "failed".into(),
            trained_samples: outcome.trained_samples,
            eval_samples: outcome.eval_samples,
            eval_accuracy: outcome.eval_accuracy,
            registered_candidate_id: None,
            classifier_digest_sha256: outcome.classifier_digest_sha256,
            classifier: None,
            llm_tokens_used: outcome.llm_tokens_used,
            error_message: Some(reason),
        }))
    }
}
