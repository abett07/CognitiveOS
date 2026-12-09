//! MA2 & MA3 — Model-Agnostic Evaluation Harness & Model-Specific Evolution Registry.
//!
//! Enforces:
//! - Strict model identity binding (`ModelIdentity`)
//! - Model-specific candidate registration & exact SHA-256 prompt/config + model digest pinning
//! - Cross-model promotion denial (`ContractError::PolicyDenied`) without independent verification
//! - Rollback restoration to the previous promoted candidate for a `(model_id, task_category)`
//! - Cross-model transfer auditing (`"approved"` | `"rejected_unverified"` | `"rejected_regression"`)
//! - Model-agnostic scorecard ranking by verified accuracy, then token/latency efficiency,
//!   with LLM-independent backends explicitly tagged (`llm_calls == 0`).

use std::collections::BTreeMap;

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

/// Canonical identity of a registered local or classical model/backend (`MA3`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelIdentity {
    pub model_id: String,
    pub family: String,
    pub quantization: String,
    pub backend_kind: String,
    pub hardware_target: String,
    pub file_digest_sha256: String,
    pub context_window: u32,
    pub structured_output_supported: bool,
}

/// Candidate prompt/configuration strictly bound to a single `(model_id, backend_id, task_category)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSpecificCandidate {
    pub candidate_id: String,
    pub model_id: String,
    pub backend_id: String,
    pub task_category: String,
    pub prompt_or_config_body: String,
    pub prompt_template_digest_sha256: String,
    pub sampling_temp_milli: u32,
    pub verified_accuracy: f64,
    pub verified_macro_f1: f64,
    pub mean_latency_ms: f64,
    pub real_total_tokens: u64,
    pub promoted: bool,
    pub rollback_from_id: Option<String>,
}

/// Audit verdict for transferring a candidate from a source model to a target model (`MA3`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrossModelTransferAudit {
    pub source_model_id: String,
    pub target_model_id: String,
    pub candidate_id: String,
    pub independent_eval_passed: bool,
    pub target_accuracy: Option<f64>,
    pub source_accuracy: f64,
    pub verdict: String,
}

/// Computes the canonical SHA-256 digest binding a candidate's prompt/config strictly to
/// `(model_id, backend_id, task_category)` so cross-model reuse cannot match digests.
pub fn compute_candidate_digest(
    model_id: &str,
    backend_id: &str,
    task_category: &str,
    prompt_or_config_body: &str,
) -> String {
    let mut payload = Vec::with_capacity(
        model_id.len() + backend_id.len() + task_category.len() + prompt_or_config_body.len() + 3,
    );
    payload.extend_from_slice(model_id.as_bytes());
    payload.push(0);
    payload.extend_from_slice(backend_id.as_bytes());
    payload.push(0);
    payload.extend_from_slice(task_category.as_bytes());
    payload.push(0);
    payload.extend_from_slice(prompt_or_config_body.as_bytes());
    sha256_hex(&payload)
}

/// Registry enforcing model-specific candidate binding, exact-digest promotion,
/// cross-model transfer auditing, and rollback restoration (`MA3`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelAgnosticRegistry {
    models: BTreeMap<String, ModelIdentity>,
    candidates: BTreeMap<String, ModelSpecificCandidate>,
    active_by_model_task: BTreeMap<(String, String), String>,
}

impl ModelAgnosticRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_model(&mut self, identity: ModelIdentity) {
        self.models.insert(identity.model_id.clone(), identity);
    }

    pub fn get_model(&self, model_id: &str) -> Option<&ModelIdentity> {
        self.models.get(model_id)
    }

    pub fn get_candidate(&self, candidate_id: &str) -> Option<&ModelSpecificCandidate> {
        self.candidates.get(candidate_id)
    }

    pub fn active_candidate(
        &self,
        model_id: &str,
        task_category: &str,
    ) -> Option<&ModelSpecificCandidate> {
        let cid = self
            .active_by_model_task
            .get(&(model_id.to_string(), task_category.to_string()))?;
        self.candidates.get(cid)
    }

    /// Registers a candidate strictly bound to `(model_id, backend_id, task_category)` with an
    /// exact SHA-256 digest of the prompt/config + model binding.
    #[allow(clippy::too_many_arguments)]
    pub fn register_candidate(
        &mut self,
        candidate_id: impl Into<String>,
        model_id: impl Into<String>,
        backend_id: impl Into<String>,
        task_category: impl Into<String>,
        prompt_or_config_body: impl Into<String>,
        sampling_temp_milli: u32,
        verified_accuracy: f64,
        verified_macro_f1: f64,
        mean_latency_ms: f64,
        real_total_tokens: u64,
    ) -> Result<ModelSpecificCandidate, ContractError> {
        let candidate_id = candidate_id.into();
        let model_id = model_id.into();
        let backend_id = backend_id.into();
        let task_category = task_category.into();
        let prompt_or_config_body = prompt_or_config_body.into();

        if candidate_id.trim().is_empty()
            || backend_id.trim().is_empty()
            || task_category.trim().is_empty()
        {
            return Err(ContractError::InvalidState(
                "candidate_id, backend_id, and task_category must be non-empty".into(),
            ));
        }
        if !self.models.contains_key(&model_id) {
            return Err(ContractError::NotFound(format!(
                "model '{model_id}' is not registered"
            )));
        }

        let prompt_template_digest_sha256 = compute_candidate_digest(
            &model_id,
            &backend_id,
            &task_category,
            &prompt_or_config_body,
        );

        let candidate = ModelSpecificCandidate {
            candidate_id: candidate_id.clone(),
            model_id,
            backend_id,
            task_category,
            prompt_or_config_body,
            prompt_template_digest_sha256,
            sampling_temp_milli,
            verified_accuracy,
            verified_macro_f1,
            mean_latency_ms,
            real_total_tokens,
            promoted: false,
            rollback_from_id: None,
        };
        self.candidates.insert(candidate_id, candidate.clone());
        Ok(candidate)
    }

    /// Promotes `candidate_id` as the active candidate for `model_id` if and only if:
    /// 1. `model_id` is registered and matches `candidate.model_id` (else `ContractError::PolicyDenied`)
    /// 2. `expected_digest` matches both the stored digest and freshly recomputed digest
    /// Records the previously active candidate (if any) as `rollback_from_id`.
    pub fn promote_candidate_for_model(
        &mut self,
        model_id: &str,
        candidate_id: &str,
        expected_digest: &str,
    ) -> Result<(), ContractError> {
        if !self.models.contains_key(model_id) {
            return Err(ContractError::NotFound(format!(
                "model '{model_id}' is not registered"
            )));
        }

        let (bound_model_id, task_category, stored_digest, recomputed_digest) = {
            let cand = self.candidates.get(candidate_id).ok_or_else(|| {
                ContractError::NotFound(format!("candidate '{candidate_id}' not found"))
            })?;
            let recomputed = compute_candidate_digest(
                &cand.model_id,
                &cand.backend_id,
                &cand.task_category,
                &cand.prompt_or_config_body,
            );
            (
                cand.model_id.clone(),
                cand.task_category.clone(),
                cand.prompt_template_digest_sha256.clone(),
                recomputed,
            )
        };

        if bound_model_id != model_id {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "cross-model promotion denied: candidate '{candidate_id}' is bound to '{bound_model_id}', cannot promote on '{model_id}' without independent transfer verification"
                ),
            });
        }

        if stored_digest != expected_digest || recomputed_digest != expected_digest {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "digest mismatch for candidate '{candidate_id}' on model '{model_id}': expected '{expected_digest}', computed '{recomputed_digest}'"
                ),
            });
        }

        let key = (model_id.to_string(), task_category);
        let prev_active = self.active_by_model_task.get(&key).cloned();

        if let Some(ref prev_id) = prev_active {
            if prev_id != candidate_id {
                if let Some(prev) = self.candidates.get_mut(prev_id) {
                    prev.promoted = false;
                }
            }
        }

        if let Some(cand) = self.candidates.get_mut(candidate_id) {
            cand.promoted = true;
            if prev_active.as_deref() != Some(candidate_id) {
                cand.rollback_from_id = prev_active;
            }
        }

        self.active_by_model_task
            .insert(key, candidate_id.to_string());
        Ok(())
    }

    /// Restores the previously promoted candidate recorded in `rollback_from_id` for `(model_id, task_category)`.
    pub fn rollback_model(
        &mut self,
        model_id: &str,
        task_category: &str,
    ) -> Result<String, ContractError> {
        let key = (model_id.to_string(), task_category.to_string());
        let current_id = self
            .active_by_model_task
            .get(&key)
            .cloned()
            .ok_or_else(|| {
                ContractError::NotFound(format!(
                    "no active candidate for model '{model_id}' task '{task_category}'"
                ))
            })?;

        let prev_id = self
            .candidates
            .get(&current_id)
            .and_then(|c| c.rollback_from_id.clone())
            .ok_or_else(|| {
                ContractError::InvalidState(format!(
                    "active candidate '{current_id}' has no rollback target"
                ))
            })?;

        let prev_bound_model = self
            .candidates
            .get(&prev_id)
            .map(|c| c.model_id.as_str())
            .ok_or_else(|| {
                ContractError::NotFound(format!("rollback target '{prev_id}' not found"))
            })?;

        if prev_bound_model != model_id {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "rollback target '{prev_id}' is bound to '{prev_bound_model}', not '{model_id}'"
                ),
            });
        }

        if let Some(curr) = self.candidates.get_mut(&current_id) {
            curr.promoted = false;
        }
        if let Some(prev) = self.candidates.get_mut(&prev_id) {
            prev.promoted = true;
        }
        self.active_by_model_task.insert(key, prev_id.clone());
        Ok(prev_id)
    }

    /// Evaluates whether a candidate from its source model may be transferred to `target_model_id`.
    /// NEVER approves a transfer without `Some(acc)` from an independent evaluation on the target
    /// model meeting `min_acceptable_accuracy`.
    pub fn evaluate_cross_model_transfer(
        &self,
        candidate_id: &str,
        target_model_id: &str,
        independent_target_accuracy: Option<f64>,
        min_acceptable_accuracy: f64,
    ) -> CrossModelTransferAudit {
        let Some(candidate) = self.candidates.get(candidate_id) else {
            return CrossModelTransferAudit {
                source_model_id: "unknown".into(),
                target_model_id: target_model_id.to_string(),
                candidate_id: candidate_id.to_string(),
                independent_eval_passed: false,
                target_accuracy: independent_target_accuracy,
                source_accuracy: 0.0,
                verdict: "rejected_unverified".into(),
            };
        };

        if target_model_id.trim().is_empty() {
            return CrossModelTransferAudit {
                source_model_id: candidate.model_id.clone(),
                target_model_id: target_model_id.to_string(),
                candidate_id: candidate_id.to_string(),
                independent_eval_passed: false,
                target_accuracy: None,
                source_accuracy: candidate.verified_accuracy,
                verdict: "rejected_unverified".into(),
            };
        }

        match independent_target_accuracy {
            None => CrossModelTransferAudit {
                source_model_id: candidate.model_id.clone(),
                target_model_id: target_model_id.to_string(),
                candidate_id: candidate_id.to_string(),
                independent_eval_passed: false,
                target_accuracy: None,
                source_accuracy: candidate.verified_accuracy,
                verdict: "rejected_unverified".into(),
            },
            Some(acc) if !acc.is_finite() => CrossModelTransferAudit {
                source_model_id: candidate.model_id.clone(),
                target_model_id: target_model_id.to_string(),
                candidate_id: candidate_id.to_string(),
                independent_eval_passed: false,
                target_accuracy: None,
                source_accuracy: candidate.verified_accuracy,
                verdict: "rejected_unverified".into(),
            },
            Some(acc) if acc >= min_acceptable_accuracy => CrossModelTransferAudit {
                source_model_id: candidate.model_id.clone(),
                target_model_id: target_model_id.to_string(),
                candidate_id: candidate_id.to_string(),
                independent_eval_passed: true,
                target_accuracy: Some(acc),
                source_accuracy: candidate.verified_accuracy,
                verdict: "approved".into(),
            },
            Some(acc) => CrossModelTransferAudit {
                source_model_id: candidate.model_id.clone(),
                target_model_id: target_model_id.to_string(),
                candidate_id: candidate_id.to_string(),
                independent_eval_passed: false,
                target_accuracy: Some(acc),
                source_accuracy: candidate.verified_accuracy,
                verdict: "rejected_regression".into(),
            },
        }
    }
}

/// Uniform evaluation row for comparing any backend (no-LLM, classical ML, local LLM, hybrid)
/// on the exact same protected benchmark slice (`MA2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelEvalRow {
    pub backend_id: String,
    pub model_id: String,
    pub backend_kind: String,
    pub llm_independent: bool,
    pub llm_calls: u64,
    pub total_cases: usize,
    pub correct_cases: usize,
    pub refusal_cases: usize,
    pub verified_accuracy: f64,
    pub verified_macro_f1: f64,
    pub real_prompt_tokens: u64,
    pub real_completion_tokens: u64,
    pub real_total_tokens: u64,
    pub total_latency_ms: f64,
    pub mean_latency_ms: f64,
    pub vram_overhead_mib: u64,
}

/// Ranked model-agnostic comparison scorecard (`MA2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelAgnosticScorecard {
    pub dataset: String,
    pub ranked_rows: Vec<ModelEvalRow>,
    pub llm_independent_backends: Vec<String>,
}

impl ModelAgnosticScorecard {
    /// Ranks backends by verified accuracy first (descending), then verified macro-F1 (descending),
    /// then real total tokens (ascending), then mean latency (ascending).
    /// Explicitly tags every row with `llm_independent = (llm_calls == 0)`.
    pub fn rank_by_verified_efficiency(
        dataset: impl Into<String>,
        mut rows: Vec<ModelEvalRow>,
    ) -> Self {
        for row in &mut rows {
            row.llm_independent = row.llm_calls == 0;
        }

        rows.sort_by(|a, b| {
            b.verified_accuracy
                .total_cmp(&a.verified_accuracy)
                .then_with(|| b.verified_macro_f1.total_cmp(&a.verified_macro_f1))
                .then_with(|| a.real_total_tokens.cmp(&b.real_total_tokens))
                .then_with(|| a.mean_latency_ms.total_cmp(&b.mean_latency_ms))
                .then_with(|| a.backend_id.cmp(&b.backend_id))
        });

        let llm_independent_backends = rows
            .iter()
            .filter(|r| r.llm_independent)
            .map(|r| r.backend_id.clone())
            .collect();

        Self {
            dataset: dataset.into(),
            ranked_rows: rows,
            llm_independent_backends,
        }
    }
}
