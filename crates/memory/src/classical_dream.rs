//! MA4 — Non-LLM Classical ML Dream Learning Loop.
//!
//! Learns a pure-Rust `NaiveBayesTextClassifier` strictly from verified, non-deleted
//! `experience_episodes` in a single scope with **zero LLM calls** (`llm_tokens_used = 0`),
//! independently evaluates it on a held-out evaluation set, and gates promotion on minimum
//! training sample count and minimum held-out accuracy.

use cognitive_cognition::NaiveBayesTextClassifier;
use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::DurableStore;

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
                "SELECT summary
                 FROM experience_episodes
                 WHERE scope = ?1
                   AND outcome_class = 'verified_success'
                   AND deleted_at_ms IS NULL
                 ORDER BY created_at_ms ASC, episode_id ASC",
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let rows = stmt
            .query_map(params![cfg.scope], |r| r.get::<_, String>(0))
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let mut samples: Vec<(String, String)> = Vec::new();
        for row in rows {
            let summary = row.map_err(|e| ContractError::Storage(e.to_string()))?;
            if let Some((text, label)) = extract_text_and_label(&summary) {
                samples.push((text, label));
            }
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
}
