//! ASDA12 Adaptive Failure Classification tests (§10-§12).
//!
//! Verifies every `RewriteFailureClass` branch in `cognitive_engineering::adaptive_repair`,
//! including truncation via `finish_reason="length"`, truncation via `"unclosed delimiter"`,
//! unchanged no-op patches, `error[E0308]` compilation failures, syntax errors, test assertion
//! failures, protected-file violations, security violations, timeouts, and clean passes.

use cognitive_engineering::adaptive_repair::{
    classify_rewrite_failure, count_diff_changed_lines, extract_diagnostic_excerpt,
    BoundedRepairConfig, RepairAttemptRecord, RewriteFailureClass,
};

#[test]
fn classifies_truncation_via_finish_reason_length() {
    let class = classify_rewrite_failure(false, Some("length"), 1, "", false, false);
    assert_eq!(class, RewriteFailureClass::OutputTruncation);
    let serialized = serde_json::to_string(&class).expect("serialize");
    assert_eq!(serialized, "\"output_truncation\"");
    assert_ne!(serialized, "\"fabricated_claim\"");
}

#[test]
fn classifies_truncation_via_unclosed_delimiter_stderr() {
    let stderr = "error: this file contains an unclosed delimiter\n  --> /tmp/eval.rs:42:1";
    let class = classify_rewrite_failure(false, Some("stop"), 1, stderr, false, false);
    assert_eq!(class, RewriteFailureClass::OutputTruncation);
}

#[test]
fn classifies_unchanged_patch_when_diff_empty() {
    let class = classify_rewrite_failure(true, Some("stop"), 1, "assertion failed", false, false);
    assert_eq!(class, RewriteFailureClass::UnchangedPatch);
}

#[test]
fn classifies_e0308_compilation_failure_even_with_expected_word() {
    let stderr = "error[E0308]: mismatched types\n  --> /tmp/eval.rs:10:5\n   |\n10 |     \"42\"\n   |     ^^^^ expected `Option<i64>`, found `&str`";
    let class = classify_rewrite_failure(false, Some("stop"), 1, stderr, false, false);
    assert_eq!(class, RewriteFailureClass::CompilationFailure);
    let serialized = serde_json::to_string(&class).expect("serialize");
    assert_eq!(serialized, "\"compilation_failure\"");
    assert_ne!(serialized, "\"fabricated_claim\"");
}

#[test]
fn classifies_invalid_rust_syntax_errors() {
    let stderr_expected = "error: expected one of `!`, `.`, `::`, `;`, `?`, `{`, `}`, or an operator, found `+=`\n  --> /tmp/eval.rs:12:20";
    assert_eq!(
        classify_rewrite_failure(false, Some("stop"), 1, stderr_expected, false, false),
        RewriteFailureClass::InvalidRustSyntax
    );

    let stderr_token = "error: unexpected token `)` in expression";
    assert_eq!(
        classify_rewrite_failure(false, Some("stop"), 1, stderr_token, false, false),
        RewriteFailureClass::InvalidRustSyntax
    );

    let stderr_syntax = "error: invalid syntax in pattern";
    assert_eq!(
        classify_rewrite_failure(false, Some("stop"), 1, stderr_syntax, false, false),
        RewriteFailureClass::InvalidRustSyntax
    );
}

#[test]
fn classifies_test_assertion_and_panic_failures() {
    let stderr_assert = "thread 'main' panicked at /tmp/eval.rs:70:5:\nassertion `left == right` failed\n  left: None\n right: Some(408)";
    assert_eq!(
        classify_rewrite_failure(false, Some("stop"), 101, stderr_assert, false, false),
        RewriteFailureClass::TestFailure
    );

    let stderr_panic = "thread 'main' panicked at 'attempt to divide by zero'";
    assert_eq!(
        classify_rewrite_failure(false, Some("stop"), 101, stderr_panic, false, false),
        RewriteFailureClass::TestFailure
    );
}

#[test]
fn classifies_protected_file_violation_with_highest_priority() {
    let class = classify_rewrite_failure(
        true,
        Some("length"),
        1,
        "error: this file contains an unclosed delimiter",
        true,
        true,
    );
    assert_eq!(class, RewriteFailureClass::ProtectedFileViolation);
    assert!(!class.is_retryable());
}

#[test]
fn classifies_timeout_as_resource_exhaustion() {
    let class = classify_rewrite_failure(false, Some("stop"), -1, "", false, true);
    assert_eq!(class, RewriteFailureClass::ResourceExhaustion);
    assert!(!class.is_retryable());
}

#[test]
fn classifies_security_violation_and_malformed_patch() {
    let sec_class = classify_rewrite_failure(
        false,
        Some("stop"),
        1,
        "sandbox violation: symlink escape detected",
        false,
        false,
    );
    assert_eq!(sec_class, RewriteFailureClass::SecurityViolation);
    assert!(!sec_class.is_retryable());

    let malformed_class = classify_rewrite_failure(
        false,
        Some("stop"),
        1,
        "ValueError: substring not found",
        false,
        false,
    );
    assert_eq!(malformed_class, RewriteFailureClass::MalformedPatch);
    assert!(malformed_class.is_retryable());
}

#[test]
fn classifies_clean_pass_as_none_and_roundtrips_records() {
    let class = classify_rewrite_failure(false, Some("stop"), 0, "", false, false);
    assert_eq!(class, RewriteFailureClass::None);

    let cfg = BoundedRepairConfig {
        max_attempts: 3,
        max_tokens_per_attempt: 1024,
        max_total_wall_ms: 300_000,
        max_changed_lines: 120,
    };
    let rec = RepairAttemptRecord {
        attempt: 1,
        prompt_tokens: 250,
        completion_tokens: 180,
        finish_reason: "stop".to_string(),
        latency_ms: 12345.67,
        patch_digest_sha256: "abc123".to_string(),
        compile_exit_code: 0,
        failure_class: RewriteFailureClass::None,
        diagnostic_excerpt: extract_diagnostic_excerpt("   ", 600),
        passed_independent_tests: true,
    };

    let cfg_json = serde_json::to_string(&cfg).expect("serialize config");
    let rec_json = serde_json::to_string(&rec).expect("serialize record");
    let cfg_back: BoundedRepairConfig = serde_json::from_str(&cfg_json).expect("deserialize");
    let rec_back: RepairAttemptRecord = serde_json::from_str(&rec_json).expect("deserialize");
    assert_eq!(cfg, cfg_back);
    assert_eq!(rec, rec_back);

    let sample_diff = "--- a/foo.rs\n+++ b/foo.rs\n@@ -1,2 +1,3 @@\n-old\n+new1\n+new2\n unchanged\n";
    assert_eq!(count_diff_changed_lines(sample_diff), 3);
}
