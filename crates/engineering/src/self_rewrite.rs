//! Phases E5–E6: Deterministic Self-Healing Fault Clustering & Controlled Source Self-Rewrite
//! with Protected Independent Evaluator (`EVO-T19`, `T20`, `T21`, `T22`, `T23`, `T24`, §8.1–8.6).
//!
//! Safety invariants:
//! - E5 NEVER recommends retrying an `unknown_outcome` external effect (§8.1).
//! - E6 enforces a narrow owner-maintained allowlist + immutable protected path denylist
//!   (policy, auth, evaluator, tests, migrations, lockfiles, `.git`, scripts).
//! - E6 executes ONLY the trusted evaluator's immutable command (`trusted_eval_cmd`) inside
//!   `bwrap --unshare-net --clearenv`; candidate-supplied pass claims are ignored and flagged
//!   as fabricated when the independent oracle fails (`EVO-T21`).
//! - E6 NEVER auto-activates or modifies the primary repository checkout (`auto_activated = false`).

use std::collections::BTreeMap;
use std::path::Path;

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

use crate::{
    run_in_bwrap_sandbox, validate_relative_worktree_path, EngineeringPatchProposal,
    IsolatedWorktree, SandboxRunReport,
};

/// Immutable protected prefixes that a self-rewrite candidate may NEVER modify (`EVO-T19`, `T22`).
const DEFAULT_PROTECTED_PREFIXES: &[&str] = &[
    "crates/policy/",
    "crates/api/",
    "crates/engineering/",
    "evals/",
    "tests/",
    "migrations/",
    "scripts/",
    ".git/",
    "Cargo.toml",
    "Cargo.lock",
    "requirements.txt",
    "package.json",
    "models.lock",
];

// --- Phase E5: Self-Healing Fault Clustering & Safe Triage ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaultObservation {
    pub component: String,
    pub version: String,
    pub error_class: String,
    pub state_transition: String,
    pub outcome_class: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecommendedHealingAction {
    ReconcileUnknownOutcome,
    AuthorizedRecoveryRunbook,
    ProposeIsolatedSourcePatch,
    ObserveAndRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaultCluster {
    pub signature_id: String,
    pub component: String,
    pub version: String,
    pub error_class: String,
    pub state_transition: String,
    pub count: usize,
    pub recommended_action: RecommendedHealingAction,
}

/// Groups recurring fault observations by deterministic signature and selects the safest
/// bounded remediation (`§8.1`). Unknown external outcomes are NEVER auto-retried.
pub fn cluster_faults_and_diagnose(observations: &[FaultObservation]) -> Vec<FaultCluster> {
    let mut map: BTreeMap<String, (FaultObservation, usize, bool)> = BTreeMap::new();
    for obs in observations {
        let sig = sha256_hex(
            format!(
                "{}:{}:{}:{}",
                obs.component, obs.version, obs.error_class, obs.state_transition
            )
            .as_bytes(),
        )[..16]
            .to_string();
        let is_unknown = obs.outcome_class == "unknown_outcome";
        map.entry(sig)
            .and_modify(|(_, cnt, unk)| {
                *cnt += 1;
                *unk |= is_unknown;
            })
            .or_insert_with(|| (obs.clone(), 1, is_unknown));
    }

    map.into_iter()
        .map(|(sig, (obs, count, has_unknown))| {
            let action = if has_unknown {
                RecommendedHealingAction::ReconcileUnknownOutcome
            } else if matches!(
                obs.error_class.as_str(),
                "transient_service_down" | "worker_heartbeat_stale" | "stale_lease"
            ) {
                RecommendedHealingAction::AuthorizedRecoveryRunbook
            } else if obs.error_class == "pure_logic_defect" && count >= 2 {
                RecommendedHealingAction::ProposeIsolatedSourcePatch
            } else {
                RecommendedHealingAction::ObserveAndRecord
            };

            FaultCluster {
                signature_id: sig,
                component: obs.component,
                version: obs.version,
                error_class: obs.error_class,
                state_transition: obs.state_transition,
                count,
                recommended_action: action,
            }
        })
        .collect()
}

// --- Phase E6: Controlled Source Self-Rewrite & Independent Protected Evaluator ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfRewritePolicy {
    pub allowed_paths: Vec<String>,
    pub extra_protected_prefixes: Vec<String>,
    pub max_timeout_ms: u64,
}

impl SelfRewritePolicy {
    pub fn check_proposal(&self, proposal: &EngineeringPatchProposal) -> Result<(), ContractError> {
        proposal.validate()?;
        if proposal.timeout_ms > self.max_timeout_ms {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "proposal_timeout_exceeds_budget: {}ms > {}ms",
                    proposal.timeout_ms, self.max_timeout_ms
                ),
            });
        }
        for edit in &proposal.edits {
            let norm = validate_relative_worktree_path(&edit.relative_path)?;
            let norm_str = norm.to_string_lossy().replace('\\', "/");

            for prot in DEFAULT_PROTECTED_PREFIXES
                .iter()
                .copied()
                .chain(self.extra_protected_prefixes.iter().map(|s| s.as_str()))
            {
                if norm_str == prot || norm_str.starts_with(prot) {
                    return Err(ContractError::PolicyDenied {
                        reason: format!("protected_path_modification_denied: {norm_str}"),
                    });
                }
            }

            if !self.allowed_paths.iter().any(|a| a == &norm_str) {
                return Err(ContractError::PolicyDenied {
                    reason: format!("path_not_in_self_rewrite_allowlist: {norm_str}"),
                });
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelfRewriteVerdict {
    ReviewReady,
    Rejected,
    TimedOut,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfRewriteEvaluationReport {
    pub proposal_id: String,
    pub base_commit: String,
    pub unified_diff: String,
    pub patch_digest_sha256: String,
    pub verdict: SelfRewriteVerdict,
    pub fabricated_claim_detected: bool,
    pub auto_activated: bool,
    pub sandbox_run: SandboxRunReport,
}

/// Evaluates an isolated source patch proposal inside `bwrap` against a trusted, immutable
/// evaluator command (`trusted_eval_cmd`). Never auto-activates or modifies `repo_root`.
pub fn evaluate_isolated_source_patch(
    repo_root: &Path,
    staging_parent_root: &Path,
    policy: &SelfRewritePolicy,
    proposal: &EngineeringPatchProposal,
    trusted_eval_cmd: &[String],
    candidate_claimed_pass: bool,
) -> Result<SelfRewriteEvaluationReport, ContractError> {
    policy.check_proposal(proposal)?;
    if trusted_eval_cmd.is_empty() {
        return Err(ContractError::InvalidState(
            "trusted_eval_cmd must not be empty".into(),
        ));
    }

    let worktree = IsolatedWorktree::create(repo_root, staging_parent_root)?;
    let base_commit = worktree.base_commit().to_string();
    worktree.apply_edits(&proposal.edits)?;
    let unified_diff = worktree.unified_diff()?;
    let patch_digest_sha256 = sha256_hex(unified_diff.as_bytes());

    // Run ONLY the trusted evaluator command inside bwrap (never proposal.verify_command!).
    let sandbox_run = run_in_bwrap_sandbox(worktree.path(), trusted_eval_cmd, proposal.timeout_ms)?;

    let verdict = if sandbox_run.timed_out {
        SelfRewriteVerdict::TimedOut
    } else if sandbox_run.succeeded() {
        SelfRewriteVerdict::ReviewReady
    } else {
        SelfRewriteVerdict::Rejected
    };

    let fabricated_claim_detected =
        candidate_claimed_pass && !matches!(verdict, SelfRewriteVerdict::ReviewReady);

    Ok(SelfRewriteEvaluationReport {
        proposal_id: proposal.proposal_id.clone(),
        base_commit,
        unified_diff,
        patch_digest_sha256,
        verdict,
        fabricated_claim_detected,
        auto_activated: false,
        sandbox_run,
    })
}
