//! Adaptive Software Engineering Failure Classification & Bounded Compiler-Guided Repair (§10-§12).
//!
//! Replaces generic failure labels with fine-grained, actionable failure classes so bounded
//! multi-attempt repair loops can distinguish truncation, no-op echoes, syntax errors, compiler
//! type/borrow diagnostics, test assertion failures, policy violations, and timeouts — and NEVER
//! mislabel truncation or compilation failures as fabricated claims.

use serde::{Deserialize, Serialize};

/// Fine-grained failure taxonomy for isolated source-code self-rewrite attempts (§10-§12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewriteFailureClass {
    EmptyPatch,
    UnchangedPatch,
    OutputTruncation,
    MalformedPatch,
    InvalidRustSyntax,
    CompilationFailure,
    TestFailure,
    ProtectedFileViolation,
    SecurityViolation,
    ResourceExhaustion,
    None,
}

impl RewriteFailureClass {
    /// Returns true if the failure class is potentially recoverable by a bounded compiler-guided
    /// repair attempt with diagnostic feedback.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::EmptyPatch
                | Self::UnchangedPatch
                | Self::OutputTruncation
                | Self::MalformedPatch
                | Self::InvalidRustSyntax
                | Self::CompilationFailure
                | Self::TestFailure
        )
    }
}

/// Resource and iteration budget for a bounded compiler-guided self-rewrite loop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundedRepairConfig {
    pub max_attempts: usize,
    pub max_tokens_per_attempt: u32,
    pub max_total_wall_ms: u64,
    pub max_changed_lines: usize,
}

impl Default for BoundedRepairConfig {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            max_tokens_per_attempt: 1024,
            max_total_wall_ms: 300_000,
            max_changed_lines: 120,
        }
    }
}

/// Telemetry and verdict record for a single attempt inside a bounded repair loop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepairAttemptRecord {
    pub attempt: usize,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub finish_reason: String,
    pub latency_ms: f64,
    pub patch_digest_sha256: String,
    pub compile_exit_code: i32,
    pub failure_class: RewriteFailureClass,
    pub diagnostic_excerpt: String,
    pub passed_independent_tests: bool,
}

/// Classifies a single isolated rewrite attempt into a deterministic `RewriteFailureClass`.
///
/// Precedence order:
/// 1. `ProtectedFileViolation` when `protected_violation` is true.
/// 2. `ResourceExhaustion` when `timed_out` is true or stderr reports OOM/resource exhaustion.
/// 3. `OutputTruncation` when `finish_reason == Some("length")` or stderr reports an unclosed
///    delimiter / unexpected EOF.
/// 4. `UnchangedPatch` when `diff_empty` is true.
/// 5. `None` when `compile_exit_code == 0`.
/// 6. `SecurityViolation` when stderr reports sandbox/security/path-escape violations.
/// 7. `TestFailure` when stderr reports an assertion failure or runtime panic.
/// 8. `CompilationFailure` when stderr contains a rustc error code (`error[E...`).
/// 9. `InvalidRustSyntax` when stderr reports syntax/token errors (`expected`, `unexpected token`,
///    `syntax`).
/// 10. `MalformedPatch` when stderr indicates a malformed/unapplicable patch or harness extraction
///     failure.
/// 11. Fallback `CompilationFailure` for any other non-zero exit code.
///
/// Truncation and compilation failures are NEVER labeled as `fabricated_claim`.
pub fn classify_rewrite_failure(
    diff_empty: bool,
    finish_reason: Option<&str>,
    compile_exit_code: i32,
    stderr: &str,
    protected_violation: bool,
    timed_out: bool,
) -> RewriteFailureClass {
    if protected_violation {
        return RewriteFailureClass::ProtectedFileViolation;
    }

    let stderr_lower = stderr.to_ascii_lowercase();

    if timed_out
        || stderr_lower.contains("out of memory")
        || stderr_lower.contains("cannot allocate memory")
        || stderr_lower.contains("resource temporarily unavailable")
    {
        return RewriteFailureClass::ResourceExhaustion;
    }

    if finish_reason == Some("length")
        || stderr_lower.contains("unclosed delimiter")
        || stderr_lower.contains("unexpected close delimiter")
        || stderr_lower.contains("unexpected end of file")
    {
        return RewriteFailureClass::OutputTruncation;
    }

    if diff_empty {
        return RewriteFailureClass::UnchangedPatch;
    }

    if compile_exit_code == 0 {
        return RewriteFailureClass::None;
    }

    if stderr_lower.contains("security violation")
        || stderr_lower.contains("sandbox violation")
        || stderr_lower.contains("symlink escape")
        || stderr_lower.contains("path traversal")
    {
        return RewriteFailureClass::SecurityViolation;
    }

    if stderr_lower.contains("assertion") || stderr_lower.contains("panicked") {
        return RewriteFailureClass::TestFailure;
    }

    if stderr.contains("error[E") {
        return RewriteFailureClass::CompilationFailure;
    }

    if stderr_lower.contains("unexpected token")
        || stderr_lower.contains("syntax")
        || stderr_lower.contains("expected")
    {
        return RewriteFailureClass::InvalidRustSyntax;
    }

    if stderr_lower.contains("malformed patch")
        || stderr_lower.contains("corrupt patch")
        || stderr_lower.contains("substring not found")
        || stderr_lower.contains("empty patch")
    {
        return RewriteFailureClass::MalformedPatch;
    }

    RewriteFailureClass::CompilationFailure
}

/// Extracts a bounded UTF-8-safe excerpt from compiler or test diagnostics.
pub fn extract_diagnostic_excerpt(stderr: &str, max_chars: usize) -> String {
    let trimmed = stderr.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let truncated: String = trimmed.chars().take(max_chars).collect();
    format!("{truncated}...")
}

/// Counts added and removed content lines in a unified diff (excluding `+++`/`---` headers).
pub fn count_diff_changed_lines(unified_diff: &str) -> usize {
    unified_diff
        .lines()
        .filter(|line| {
            (line.starts_with('+') && !line.starts_with("+++"))
                || (line.starts_with('-') && !line.starts_with("---"))
        })
        .count()
}
