//! Phase 10 Sandboxed Engineering & Craft Anything Patch/Test Workflow (§7, §11, §15).
//!
//! Creates a detached temporary Git worktree, applies bounded file edits without touching the
//! primary repository checkout, executes verification commands inside `bubblewrap` (`bwrap`)
//! with `--unshare-net` and `--clearenv` (zero host secrets, zero network, zero host `$HOME`),
//! captures a canonical reviewable unified diff with SHA-256 digest, and cleans up on drop.

pub mod adaptive_repair;
pub mod self_rewrite;
pub mod staged_upgrade;

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

const DEFAULT_MAX_OUTPUT_BYTES: usize = 64 * 1024;
const MAX_PATCH_FILE_BYTES: usize = 512 * 1024;

/// A single bounded relative-path file write inside an isolated Git worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEdit {
    pub relative_path: String,
    pub content: String,
}

/// Reviewable engineering patch proposal + bounded verification command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineeringPatchProposal {
    pub proposal_id: String,
    pub summary: String,
    pub edits: Vec<FileEdit>,
    pub verify_command: Vec<String>,
    pub timeout_ms: u64,
}

impl EngineeringPatchProposal {
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.proposal_id.trim().is_empty() || self.proposal_id.len() > 128 {
            return Err(ContractError::InvalidState(
                "proposal_id must be 1..=128 non-empty chars".into(),
            ));
        }
        if self.edits.is_empty() || self.edits.len() > 64 {
            return Err(ContractError::InvalidState(
                "patch proposal must contain 1..=64 edits".into(),
            ));
        }
        if self.verify_command.is_empty() {
            return Err(ContractError::InvalidState(
                "verify_command must not be empty".into(),
            ));
        }
        if !(100..=300_000).contains(&self.timeout_ms) {
            return Err(ContractError::InvalidState(
                "timeout_ms must be in 100..=300000".into(),
            ));
        }
        for edit in &self.edits {
            validate_relative_worktree_path(&edit.relative_path)?;
            if edit.content.len() > MAX_PATCH_FILE_BYTES {
                return Err(ContractError::SandboxViolation(format!(
                    "edit '{}' exceeds {} byte limit",
                    edit.relative_path, MAX_PATCH_FILE_BYTES
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxRunReport {
    pub sandbox_backend: String,
    pub network_isolated: bool,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub elapsed_ms: u64,
}

impl SandboxRunReport {
    pub fn succeeded(&self) -> bool {
        !self.timed_out && self.exit_code == Some(0)
    }
}

/// Owner-reviewable output of a sandboxed patch evaluation. Never auto-merges or auto-pushes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineeringProposalResult {
    pub proposal_id: String,
    pub summary: String,
    pub base_commit: String,
    pub unified_diff: String,
    pub diff_sha256: String,
    pub verification: SandboxRunReport,
    pub auto_merged: bool,
}

/// Validates that a patch target path is strictly relative, contains no `..`, does not target
/// `.git`, and does not start with `/`.
pub fn validate_relative_worktree_path(raw: &str) -> Result<PathBuf, ContractError> {
    if raw.trim().is_empty() || raw.contains('\0') {
        return Err(ContractError::SandboxViolation(
            "empty or NUL path in patch proposal".into(),
        ));
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Err(ContractError::SandboxViolation(format!(
            "absolute path '{raw}' forbidden in patch proposal"
        )));
    }
    let mut normalized = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                if seg == ".git" {
                    return Err(ContractError::SandboxViolation(format!(
                        "modifying .git metadata ('{raw}') is forbidden"
                    )));
                }
                normalized.push(seg);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ContractError::SandboxViolation(format!(
                    "path traversal '{raw}' forbidden in patch proposal"
                )));
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(ContractError::SandboxViolation(
            "normalized patch path is empty".into(),
        ));
    }
    Ok(normalized)
}

/// Detached temporary Git worktree that removes itself cleanly on Drop.
pub struct IsolatedWorktree {
    repo_root: PathBuf,
    _staging_parent: TempDir,
    worktree_dir: PathBuf,
    base_commit: String,
}

impl IsolatedWorktree {
    pub fn create(repo_root: &Path, staging_parent_root: &Path) -> Result<Self, ContractError> {
        let canonical_repo = repo_root.canonicalize().map_err(|e| {
            ContractError::Storage(format!("canonicalize repo '{}': {e}", repo_root.display()))
        })?;
        std::fs::create_dir_all(staging_parent_root).map_err(|e| {
            ContractError::Storage(format!(
                "create staging parent '{}': {e}",
                staging_parent_root.display()
            ))
        })?;

        let rev_out = Command::new("git")
            .arg("-C")
            .arg(&canonical_repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .map_err(|e| ContractError::Storage(format!("git rev-parse HEAD: {e}")))?;
        if !rev_out.status.success() {
            return Err(ContractError::InvalidState(format!(
                "git rev-parse HEAD failed: {}",
                String::from_utf8_lossy(&rev_out.stderr).trim()
            )));
        }
        let base_commit = String::from_utf8_lossy(&rev_out.stdout).trim().to_string();

        let staging_parent = tempfile::Builder::new()
            .prefix("cog-wt-")
            .tempdir_in(staging_parent_root)
            .map_err(|e| ContractError::Storage(format!("mktemp worktree parent: {e}")))?;
        let worktree_dir = staging_parent.path().join("checkout");

        let add_out = Command::new("git")
            .arg("-C")
            .arg(&canonical_repo)
            .args(["worktree", "add", "--detach"])
            .arg(&worktree_dir)
            .arg(&base_commit)
            .output()
            .map_err(|e| ContractError::Storage(format!("git worktree add: {e}")))?;
        if !add_out.status.success() {
            return Err(ContractError::Storage(format!(
                "git worktree add failed: {}",
                String::from_utf8_lossy(&add_out.stderr).trim()
            )));
        }

        Ok(Self {
            repo_root: canonical_repo,
            _staging_parent: staging_parent,
            worktree_dir,
            base_commit,
        })
    }

    pub fn path(&self) -> &Path {
        &self.worktree_dir
    }

    pub fn base_commit(&self) -> &str {
        &self.base_commit
    }

    pub fn apply_edits(&self, edits: &[FileEdit]) -> Result<(), ContractError> {
        let canonical_wt = self.worktree_dir.canonicalize().map_err(|e| {
            ContractError::Storage(format!("canonicalize worktree: {e}"))
        })?;
        for edit in edits {
            let rel = validate_relative_worktree_path(&edit.relative_path)?;
            let target = canonical_wt.join(&rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    ContractError::Storage(format!("mkdir parent for '{}': {e}", edit.relative_path))
                })?;
                let canonical_parent = parent.canonicalize().map_err(|e| {
                    ContractError::Storage(format!("canonicalize parent: {e}"))
                })?;
                if !canonical_parent.starts_with(&canonical_wt) {
                    return Err(ContractError::SandboxViolation(format!(
                        "symlink escape detected for '{}'",
                        edit.relative_path
                    )));
                }
            }
            if target.exists() {
                let meta = std::fs::symlink_metadata(&target).map_err(|e| {
                    ContractError::Storage(format!("stat '{}': {e}", edit.relative_path))
                })?;
                if meta.file_type().is_symlink() {
                    return Err(ContractError::SandboxViolation(format!(
                        "refusing to write through symlink '{}'",
                        edit.relative_path
                    )));
                }
            }
            std::fs::write(&target, edit.content.as_bytes()).map_err(|e| {
                ContractError::Storage(format!("write '{}': {e}", edit.relative_path))
            })?;
        }
        Ok(())
    }

    pub fn unified_diff(&self) -> Result<String, ContractError> {
        // Stage untracked files with intent-to-add so `git diff HEAD` includes new files cleanly.
        let _ = Command::new("git")
            .arg("-C")
            .arg(&self.worktree_dir)
            .args(["add", "-N", "."])
            .output();
        let diff_out = Command::new("git")
            .arg("-C")
            .arg(&self.worktree_dir)
            .args(["diff", "HEAD"])
            .output()
            .map_err(|e| ContractError::Storage(format!("git diff HEAD: {e}")))?;
        if !diff_out.status.success() {
            return Err(ContractError::Storage(format!(
                "git diff failed: {}",
                String::from_utf8_lossy(&diff_out.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&diff_out.stdout).into_owned())
    }
}

impl Drop for IsolatedWorktree {
    fn drop(&mut self) {
        let _ = Command::new("git")
            .arg("-C")
            .arg(&self.repo_root)
            .args(["worktree", "remove", "--force"])
            .arg(&self.worktree_dir)
            .output();
        let _ = Command::new("git")
            .arg("-C")
            .arg(&self.repo_root)
            .args(["worktree", "prune"])
            .output();
    }
}

/// Runs a bounded command inside `bubblewrap` (`bwrap`) with `--unshare-net`, `--clearenv`,
/// read-only OS libraries, and a writable bind restricted exclusively to `worktree_dir` at `/work`.
pub fn run_in_bwrap_sandbox(
    worktree_dir: &Path,
    command: &[String],
    timeout_ms: u64,
) -> Result<SandboxRunReport, ContractError> {
    if command.is_empty() {
        return Err(ContractError::InvalidState(
            "sandbox command must not be empty".into(),
        ));
    }
    let canonical_wt = worktree_dir.canonicalize().map_err(|e| {
        ContractError::Storage(format!("canonicalize sandbox worktree: {e}"))
    })?;

    let mut cmd = Command::new("bwrap");
    cmd.args([
        "--unshare-net",
        "--unshare-ipc",
        "--unshare-uts",
        "--unshare-pid",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--setenv",
        "PATH",
        "/usr/bin:/bin",
        "--setenv",
        "HOME",
        "/work",
        "--setenv",
        "TMPDIR",
        "/tmp",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ]);

    for ro_sys in ["/usr", "/bin", "/lib", "/lib64"] {
        if Path::new(ro_sys).exists() {
            cmd.args(["--ro-bind", ro_sys, ro_sys]);
        }
    }

    cmd.arg("--bind")
        .arg(&canonical_wt)
        .arg("/work")
        .args(["--chdir", "/work", "--"])
        .args(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let start = Instant::now();
    let mut child = cmd.spawn().map_err(|e| {
        ContractError::Storage(format!("spawn bubblewrap (bwrap): {e}"))
    })?;

    let deadline = Duration::from_millis(timeout_ms);
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(ContractError::Storage(format!("wait bwrap child: {e}")));
            }
        }
    };

    let stdout = read_bounded_pipe(child.stdout.take(), DEFAULT_MAX_OUTPUT_BYTES);
    let stderr = read_bounded_pipe(child.stderr.take(), DEFAULT_MAX_OUTPUT_BYTES);

    Ok(SandboxRunReport {
        sandbox_backend: "bubblewrap".to_string(),
        network_isolated: true,
        exit_code: status.and_then(|s| s.code()),
        timed_out,
        stdout,
        stderr,
        elapsed_ms: start.elapsed().as_millis().min(u64::MAX as u128) as u64,
    })
}

fn read_bounded_pipe<R: Read>(pipe: Option<R>, max_bytes: usize) -> String {
    let Some(reader) = pipe else {
        return String::new();
    };
    let mut buf = Vec::new();
    let _ = reader.take(max_bytes as u64).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// Evaluates an engineering patch proposal end-to-end in an isolated Git worktree + `bwrap`
/// network-isolated sandbox, returning a reviewable diff and verification report without
/// modifying the source checkout or auto-merging.
pub fn evaluate_patch_proposal(
    repo_root: &Path,
    staging_parent_root: &Path,
    proposal: &EngineeringPatchProposal,
) -> Result<EngineeringProposalResult, ContractError> {
    proposal.validate()?;
    let worktree = IsolatedWorktree::create(repo_root, staging_parent_root)?;
    worktree.apply_edits(&proposal.edits)?;
    let verification = run_in_bwrap_sandbox(
        worktree.path(),
        &proposal.verify_command,
        proposal.timeout_ms,
    )?;
    let unified_diff = worktree.unified_diff()?;
    let diff_sha256 = sha256_hex(unified_diff.as_bytes());
    let base_commit = worktree.base_commit().to_string();
    drop(worktree);

    Ok(EngineeringProposalResult {
        proposal_id: proposal.proposal_id.clone(),
        summary: proposal.summary.clone(),
        base_commit,
        unified_diff,
        diff_sha256,
        verification,
        auto_merged: false,
    })
}
