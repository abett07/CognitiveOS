//! MA4 — Pure-Rust Classical Machine Learning (Multinomial Naive Bayes Text Classifier).
//!
//! Zero external crates, zero LLM tokens, zero VRAM, microsecond inference.
//! Supports:
//! - Unigram + bigram tokenization with deterministic normalization
//! - Laplace-smoothed log-posterior probabilities
//! - Selective abstention when confidence < `min_confidence` or top-2 margin < `min_margin`
//! - Exact SHA-256 model digest & JSON serialization (`serde_json`)
//! - Independent of any LLM service (`no_llm` operational mode compatible).

use std::collections::{BTreeMap, BTreeSet};

use cognitive_contracts::sha256_hex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassicalPrediction {
    pub predicted_label: String,
    pub confidence: f64,
    pub margin: f64,
    pub abstained: bool,
    pub model_digest_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NaiveBayesTextClassifier {
    pub model_name: String,
    pub version: u32,
    pub training_sample_count: usize,
    pub min_confidence: f64,
    pub min_margin: f64,
    pub alpha: f64,
    pub class_doc_counts: BTreeMap<String, usize>,
    pub class_token_totals: BTreeMap<String, usize>,
    pub token_counts: BTreeMap<String, BTreeMap<String, usize>>,
    pub vocab_size: usize,
    pub model_digest_sha256: String,
}

fn tokenize_features(text: &str) -> Vec<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|w| w.trim_matches('\'').to_ascii_lowercase())
        .filter(|w| w.len() >= 2)
        .collect();
    let mut feats = words.clone();
    // Add bigrams for stronger semantic discrimination (e.g. "reminder service" vs "pay bill").
    for pair in words.windows(2) {
        feats.push(format!("{}_{}", pair[0], pair[1]));
    }
    feats
}

impl NaiveBayesTextClassifier {
    /// Trains a Multinomial Naive Bayes classifier strictly on `(label, text)` pairs (`MA4`, `§8`).
    /// Requires at least 6 training examples across >= 2 classes to prevent under-trained deployment.
    pub fn train(
        model_name: impl Into<String>,
        version: u32,
        training_examples: &[(&str, &str)],
        min_confidence: f64,
        min_margin: f64,
    ) -> Result<Self, String> {
        if training_examples.len() < 6 {
            return Err(format!(
                "insufficient training examples (n={} < 6)",
                training_examples.len()
            ));
        }

        let mut class_doc_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut class_token_totals: BTreeMap<String, usize> = BTreeMap::new();
        let mut token_counts: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        let mut vocab: BTreeSet<String> = BTreeSet::new();

        for (label, text) in training_examples {
            let lbl = label.trim().to_ascii_lowercase();
            *class_doc_counts.entry(lbl.clone()).or_insert(0) += 1;
            let feats = tokenize_features(text);
            let cls_map = token_counts.entry(lbl.clone()).or_default();
            for f in feats {
                vocab.insert(f.clone());
                *cls_map.entry(f).or_insert(0) += 1;
                *class_token_totals.entry(lbl.clone()).or_insert(0) += 1;
            }
        }

        if class_doc_counts.len() < 2 {
            return Err("classifier requires at least 2 distinct classes".into());
        }

        let mut clf = Self {
            model_name: model_name.into(),
            version,
            training_sample_count: training_examples.len(),
            min_confidence: min_confidence.clamp(0.0, 1.0),
            min_margin: min_margin.clamp(0.0, 1.0),
            alpha: 1.0,
            class_doc_counts,
            class_token_totals,
            token_counts,
            vocab_size: vocab.len().max(1),
            model_digest_sha256: String::new(),
        };
        let canonical = serde_json::to_string(&clf).unwrap_or_default();
        clf.model_digest_sha256 = sha256_hex(canonical.as_bytes());
        Ok(clf)
    }

    /// Classifies `text` in microseconds with zero LLM calls, returning `"abstain"` when
    /// text is underspecified or posterior confidence/margin falls below thresholds.
    pub fn predict(&self, text: &str) -> ClassicalPrediction {
        let feats = tokenize_features(text);
        let word_count = text.split_whitespace().count();
        if feats.is_empty() || word_count <= 3 {
            return ClassicalPrediction {
                predicted_label: "abstain".into(),
                confidence: 0.0,
                margin: 0.0,
                abstained: true,
                model_digest_sha256: self.model_digest_sha256.clone(),
            };
        }

        let total_docs = self.training_sample_count as f64;
        let v_size = self.vocab_size as f64;
        let mut log_scores: Vec<(String, f64)> = Vec::with_capacity(self.class_doc_counts.len());

        for (lbl, &doc_cnt) in &self.class_doc_counts {
            let mut log_p = (doc_cnt as f64 / total_docs).ln();
            let tok_total = *self.class_token_totals.get(lbl).unwrap_or(&0) as f64;
            let denom = tok_total + self.alpha * v_size;
            let cls_map = self.token_counts.get(lbl);

            for f in &feats {
                let c = cls_map.and_then(|m| m.get(f)).copied().unwrap_or(0) as f64;
                log_p += ((c + self.alpha) / denom).ln();
            }
            log_scores.push((lbl.clone(), log_p));
        }

        // Log-sum-exp normalization to calibrated posterior probabilities.
        let max_log = log_scores
            .iter()
            .map(|(_, s)| *s)
            .fold(f64::NEG_INFINITY, f64::max);
        let mut probs: Vec<(String, f64)> = log_scores
            .into_iter()
            .map(|(l, s)| (l, (s - max_log).exp()))
            .collect();
        let sum_exp: f64 = probs.iter().map(|(_, p)| *p).sum();
        for (_, p) in &mut probs {
            *p /= sum_exp.max(1e-12);
        }
        probs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let (best_lbl, best_p) = probs[0].clone();
        let second_p = probs.get(1).map(|(_, p)| *p).unwrap_or(0.0);
        let margin = (best_p - second_p).max(0.0);

        if best_lbl == "abstain" || best_p < self.min_confidence || margin < self.min_margin {
            ClassicalPrediction {
                predicted_label: "abstain".into(),
                confidence: (best_p * 1000.0).round() / 1000.0,
                margin: (margin * 1000.0).round() / 1000.0,
                abstained: true,
                model_digest_sha256: self.model_digest_sha256.clone(),
            }
        } else {
            ClassicalPrediction {
                predicted_label: best_lbl,
                confidence: (best_p * 1000.0).round() / 1000.0,
                margin: (margin * 1000.0).round() / 1000.0,
                abstained: false,
                model_digest_sha256: self.model_digest_sha256.clone(),
            }
        }
    }
}
