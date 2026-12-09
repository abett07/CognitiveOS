//! Sandboxed deterministic local tools, atomic same-FS publication, and artifact verification (§8.1, §11).

pub mod asda_vertical_slice;
pub mod browser_skill_acquisition;
pub mod multimodal;
pub mod obsidian_bridge;
pub mod public_research;
pub use multimodal::{
    analyze_csv_numeric_column, answer_from_document_sections, generate_validated_csv,
    generate_validated_markdown_report, parse_bounded_text_document, DocumentAnswer,
    DocumentSection, MediaConsentConfig, SpreadsheetColumnStats, VoiceTurnController,
};

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use cognitive_contracts::{
    sha256_hex, ClassificationArtifact, ContractError, IssuedApproval, ProposedAction,
    VerifiedEffectEvidence, ARTIFACT_SCHEMA_VERSION,
};
use cognitive_policy::PolicyEngine;

pub const VERIFIER_VERSION: &str = "artifact-verifier-v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionFault {
    None,
    /// Simulates process termination immediately after atomic file publication and before ack (§8.1 Case 6).
    CrashAfterAtomicWriteBeforeAck,
}

pub struct WriteClassificationArtifactTool;

impl WriteClassificationArtifactTool {
    pub fn canonical_target_path(sandbox_root: &Path, task_id: &str) -> PathBuf {
        sandbox_root.join(task_id).join("classification.json")
    }

    /// Reconciles any existing published artifact before executing a side effect (§8.2, §8.1 Case 6).
    /// - If absent: returns `Ok(None)` so execution can proceed.
    /// - If present and schema/provenance match: returns `Ok(Some(VerifiedEffectEvidence))` (`adopted = true`).
    /// - If present with conflicting bytes/metadata: returns `Err(ContractError::AmbiguousEffect)`.
    pub fn reconcile_existing(
        policy: &PolicyEngine,
        proposal: &ProposedAction,
        approval: &IssuedApproval,
    ) -> Result<Option<VerifiedEffectEvidence>, ContractError> {
        let target = Path::new(&proposal.target_path);
        policy.validate_target_within_sandbox(target, &proposal.task_id)?;

        if !target.exists() {
            return Ok(None);
        }

        let meta = fs::symlink_metadata(target)
            .map_err(|e| ContractError::Storage(format!("stat existing artifact: {e}")))?;
        if meta.file_type().is_symlink() {
            return Err(ContractError::SandboxViolation(
                "existing artifact target is a symlink".to_string(),
            ));
        }

        let raw_bytes = fs::read(target)
            .map_err(|e| ContractError::Storage(format!("read existing artifact: {e}")))?;
        let digest = sha256_hex(&raw_bytes);

        let parsed: ClassificationArtifact =
            serde_json::from_slice(&raw_bytes).map_err(|e| ContractError::AmbiguousEffect {
                effect_key: approval.effect_key.clone(),
                reason: format!("existing artifact corrupt JSON (sha256={digest}): {e}"),
            })?;

        if parsed.schema_version != ARTIFACT_SCHEMA_VERSION
            || parsed.goal_id != proposal.args.goal_id
            || parsed.task_id != proposal.args.task_id
            || parsed.source_sha256 != proposal.args.source_sha256
            || parsed.category != proposal.args.category
        {
            return Err(ContractError::AmbiguousEffect {
                effect_key: approval.effect_key.clone(),
                reason: format!(
                    "conflicting existing artifact digest {digest} requires operator review"
                ),
            });
        }

        Ok(Some(VerifiedEffectEvidence {
            effect_key: approval.effect_key.clone(),
            approval_id: approval.approval_id.clone(),
            action_digest_sha256: approval.action_digest_sha256.clone(),
            artifact_path: proposal.target_path.clone(),
            artifact_sha256: digest,
            category: parsed.category,
            backend_id: parsed.backend_id,
            adopted_from_prior_attempt: true,
            verifier_version: VERIFIER_VERSION.to_string(),
        }))
    }

    /// Atomically stages, fsyncs, hard-links into place without clobbering, and reopens/verifies.
    pub fn execute_and_verify(
        policy: &PolicyEngine,
        proposal: &ProposedAction,
        approval: &IssuedApproval,
        fault: ExecutionFault,
    ) -> Result<VerifiedEffectEvidence, ContractError> {
        if let Some(adopted) = Self::reconcile_existing(policy, proposal, approval)? {
            return Ok(adopted);
        }

        let target = Path::new(&proposal.target_path);
        let task_dir = target.parent().ok_or_else(|| {
            ContractError::SandboxViolation("target artifact has no parent directory".to_string())
        })?;
        fs::create_dir_all(task_dir)
            .map_err(|e| ContractError::Storage(format!("create task sandbox dir: {e}")))?;
        policy.validate_target_within_sandbox(target, &proposal.task_id)?;

        let artifact = ClassificationArtifact {
            schema_version: ARTIFACT_SCHEMA_VERSION,
            goal_id: proposal.args.goal_id.clone(),
            task_id: proposal.args.task_id.clone(),
            source_ref: proposal.args.source_ref.clone(),
            source_sha256: proposal.args.source_sha256.clone(),
            category: proposal.args.category,
            backend_id: proposal.args.backend_id.clone(),
            is_test_fake: proposal.args.is_test_fake,
        };
        let mut serialized = serde_json::to_vec_pretty(&artifact)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        serialized.push(b'\n');

        let stage_path = task_dir.join(format!(".staging-{}.tmp", proposal.attempt_id));
        {
            let mut stage_file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&stage_path)
                .map_err(|e| ContractError::Storage(format!("open staging file: {e}")))?;
            stage_file
                .write_all(&serialized)
                .map_err(|e| ContractError::Storage(format!("write staging file: {e}")))?;
            stage_file
                .sync_all()
                .map_err(|e| ContractError::Storage(format!("fsync staging file: {e}")))?;
        }

        // Atomic non-overwriting publication in the same filesystem via hard_link + unlink.
        let link_res = fs::hard_link(&stage_path, target);
        let _ = fs::remove_file(&stage_path);
        if let Err(err) = link_res {
            return Err(ContractError::AmbiguousEffect {
                effect_key: approval.effect_key.clone(),
                reason: format!("atomic publication collision at '{}': {err}", target.display()),
            });
        }

        if let Ok(dir_handle) = File::open(task_dir) {
            let _ = dir_handle.sync_all();
        }

        if fault == ExecutionFault::CrashAfterAtomicWriteBeforeAck {
            return Err(ContractError::Storage(
                "simulated_worker_crash_after_atomic_write_before_ack".to_string(),
            ));
        }

        Self::verify_published(target, proposal, approval, false)
    }

    pub fn verify_published(
        target: &Path,
        proposal: &ProposedAction,
        approval: &IssuedApproval,
        adopted_from_prior_attempt: bool,
    ) -> Result<VerifiedEffectEvidence, ContractError> {
        let reopened = fs::read(target)
            .map_err(|e| ContractError::Storage(format!("verifier reopen failed: {e}")))?;
        let digest = sha256_hex(&reopened);
        let decoded: ClassificationArtifact = serde_json::from_slice(&reopened).map_err(|e| {
            ContractError::Serialization(format!("verifier JSON validation failed: {e}"))
        })?;

        if decoded.schema_version != ARTIFACT_SCHEMA_VERSION
            || decoded.goal_id != proposal.args.goal_id
            || decoded.task_id != proposal.args.task_id
            || decoded.source_sha256 != proposal.args.source_sha256
            || decoded.category != proposal.args.category
        {
            return Err(ContractError::SandboxViolation(
                "verifier detected post-write artifact mismatch".to_string(),
            ));
        }

        Ok(VerifiedEffectEvidence {
            effect_key: approval.effect_key.clone(),
            approval_id: approval.approval_id.clone(),
            action_digest_sha256: approval.action_digest_sha256.clone(),
            artifact_path: proposal.target_path.clone(),
            artifact_sha256: digest,
            category: decoded.category,
            backend_id: decoded.backend_id,
            adopted_from_prior_attempt,
            verifier_version: VERIFIER_VERSION.to_string(),
        })
    }
}
