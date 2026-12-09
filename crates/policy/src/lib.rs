//! System 0 deterministic authorization and sandbox boundary checks (§5, §11, §15).
//! An LLM never has authority here.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use cognitive_contracts::{
    ActionType, ContractError, ProposedAction, ACTION_SCHEMA_VERSION,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyConfig {
    pub allowed_scopes: BTreeSet<String>,
    pub allowed_actions: BTreeSet<String>,
    pub sandbox_root: PathBuf,
    /// Optional expected sandbox root prefixes on remote workstation workers (e.g. `/home/gypsy/...`).
    pub remote_worker_sandbox_roots: Vec<PathBuf>,
    pub approval_ttl_ms: i64,
    pub allow_labeled_test_fake: bool,
}

impl PolicyConfig {
    pub fn strict_local_slice(sandbox_root: PathBuf, allow_labeled_test_fake: bool) -> Self {
        let mut allowed_scopes = BTreeSet::new();
        allowed_scopes.insert("notes.local".to_string());

        let mut allowed_actions = BTreeSet::new();
        allowed_actions.insert(ActionType::WriteClassificationArtifact.as_str().to_string());

        Self {
            allowed_scopes,
            allowed_actions,
            sandbox_root,
            remote_worker_sandbox_roots: Vec::new(),
            approval_ttl_ms: 300_000,
            allow_labeled_test_fake,
        }
    }

    pub fn with_remote_worker_sandbox_root(mut self, root: PathBuf) -> Self {
        self.remote_worker_sandbox_roots.push(root);
        self
    }
}

#[derive(Debug, Clone)]
pub struct PolicyEngine {
    config: PolicyConfig,
}

impl PolicyEngine {
    pub fn new(config: PolicyConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &PolicyConfig {
        &self.config
    }

    pub fn revoke_action(&mut self, action: ActionType) {
        self.config.allowed_actions.remove(action.as_str());
    }

    pub fn grant_action(&mut self, action: ActionType) {
        self.config
            .allowed_actions
            .insert(action.as_str().to_string());
    }

    /// Deterministically evaluates a proposed worker action before issuing an immutable approval.
    pub fn evaluate_proposal(
        &self,
        global_pause_reason: Option<&str>,
        proposal: &ProposedAction,
    ) -> Result<i64, ContractError> {
        if let Some(reason) = global_pause_reason {
            return Err(ContractError::GlobalPauseActive {
                reason: reason.to_string(),
            });
        }

        if proposal.schema_version != ACTION_SCHEMA_VERSION {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "unsupported action schema_version {} (expected {})",
                    proposal.schema_version, ACTION_SCHEMA_VERSION
                ),
            });
        }

        if !self.config.allowed_scopes.contains(&proposal.scope) {
            return Err(ContractError::PolicyDenied {
                reason: format!("scope '{}' is not authorized", proposal.scope),
            });
        }

        let action_name = proposal.action_type.as_str();
        if !self.config.allowed_actions.contains(action_name) {
            return Err(ContractError::PolicyDenied {
                reason: format!("action '{}' is revoked or not permitted", action_name),
            });
        }

        if proposal.args.is_test_fake && !self.config.allow_labeled_test_fake {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "test-fake backend '{}' rejected by production policy",
                    proposal.args.backend_id
                ),
            });
        }

        if proposal.args.task_id != proposal.task_id {
            return Err(ContractError::PolicyDenied {
                reason: "proposal args.task_id mismatch".to_string(),
            });
        }

        self.validate_target_within_sandbox(Path::new(&proposal.target_path), &proposal.task_id)?;

        Ok(self.config.approval_ttl_ms)
    }

    /// Rejects relative paths, `..` traversal, symlinks in existing prefixes, and targets outside
    /// `<sandbox_root>/<task_id>/`.
    pub fn validate_target_within_sandbox(
        &self,
        target_path: &Path,
        task_id: &str,
    ) -> Result<(), ContractError> {
        if !target_path.is_absolute() {
            return Err(ContractError::SandboxViolation(
                "target path must be absolute".to_string(),
            ));
        }

        for component in target_path.components() {
            if matches!(component, Component::ParentDir) {
                return Err(ContractError::SandboxViolation(
                    "parent-directory ('..') traversal prohibited".to_string(),
                ));
            }
        }

        let expected_lexical_dir = self.config.sandbox_root.join(task_id);
        let matches_root = |root: &Path| {
            let within_canonical = root
                .canonicalize()
                .ok()
                .map(|c| target_path.starts_with(c.join(task_id)))
                .unwrap_or(false);
            within_canonical || target_path.starts_with(root.join(task_id))
        };

        let allowed = matches_root(&self.config.sandbox_root)
            || self
                .config
                .remote_worker_sandbox_roots
                .iter()
                .any(|r| matches_root(r));

        if !allowed {
            return Err(ContractError::SandboxViolation(format!(
                "target '{}' escapes per-task sandbox '{}'",
                target_path.display(),
                expected_lexical_dir.display()
            )));
        }

        // Walk existing ancestor directories to verify zero symlinks exist along the path.
        let mut cursor = PathBuf::new();
        for component in target_path.components() {
            cursor.push(component.as_os_str());
            if cursor.exists() {
                let meta = std::fs::symlink_metadata(&cursor).map_err(|e| {
                    ContractError::SandboxViolation(format!(
                        "failed to inspect '{}': {e}",
                        cursor.display()
                    ))
                })?;
                if meta.file_type().is_symlink() {
                    return Err(ContractError::SandboxViolation(format!(
                        "symlink forbidden inside sandbox path '{}'",
                        cursor.display()
                    )));
                }
            }
        }

        Ok(())
    }
}
