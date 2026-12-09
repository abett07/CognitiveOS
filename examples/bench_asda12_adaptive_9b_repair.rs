//! ASDA12 — Adaptive Failure Classification & Bounded Compiler-Guided 9B Self-Rewrite Loop (§10-§12).
//!
//! Real CognitiveOS defect: `evaluate_deterministic_arithmetic("17*24")` in
//! `crates/cognition/src/metacognition.rs` requires spaces around operators (`split_whitespace`)
//! and returns `None` for compact expressions like `"17*24"` or `"100-37"`.
//!
//! Workflow:
//! 1. Confirm baseline returns `Some(408)` for `"17 * 24"` and `None` for `"17*24"`.
//! 2. Run a bounded compiler-guided repair loop (`max_attempts = 3`, `max_tokens_per_attempt = 1024`,
//!    `temperature = 0.0`) against isolated local `9B` CPU server
//!    (`http://127.0.0.1:18084/v1/chat/completions`, `ternary-bonsai-2-9b-ptq1_0`, `0 MiB` VRAM).
//! 3. Validate path allowlist via `SelfRewritePolicy` (ONLY `crates/cognition/src/metacognition.rs`).
//! 4. On each attempt, evaluate the candidate patch inside a detached `git worktree` + real
//!    `bwrap --unshare-net --clearenv` running an independently authored `rustc -C linker=/usr/bin/gcc`
//!    regression harness.
//! 5. Classify any failure with `classify_rewrite_failure` (`RewriteFailureClass`), extract up to
//!    600 chars of diagnostics + the previous candidate function, and feed bounded feedback into
//!    Attempt `k + 1`.
//! 6. Stop immediately on first passing independent regression test (`auto_activated = false`,
//!    main repo 100% untouched) or after `max_attempts = 3`.
//! 7. Persist full attempt-by-attempt telemetry to `var/audit-evolution/asda12-adaptive-9b-repair.json`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cognitive_cognition::evaluate_deterministic_arithmetic;
use cognitive_engineering::adaptive_repair::{
    classify_rewrite_failure, count_diff_changed_lines, extract_diagnostic_excerpt,
    BoundedRepairConfig, RepairAttemptRecord, RewriteFailureClass,
};
use cognitive_engineering::self_rewrite::{
    evaluate_isolated_source_patch, SelfRewritePolicy, SelfRewriteVerdict,
};
use cognitive_engineering::{EngineeringPatchProposal, FileEdit};
use serde_json::Value;
use tempfile::tempdir;

fn clean_generated_rust(raw: &str) -> String {
    let trimmed = raw.trim();
    let unfenced = if let Some(start_fence) = trimmed.find("```") {
        let after_start = &trimmed[start_fence + 3..];
        let after_lang = after_start
            .find('\n')
            .map(|idx| &after_start[idx + 1..])
            .unwrap_or(after_start);
        if let Some(end_fence) = after_lang.find("```") {
            after_lang[..end_fence].trim().to_string()
        } else {
            after_lang.trim().to_string()
        }
    } else {
        trimmed.to_string()
    };

    if let Some(fn_pos) = unfenced.find("pub fn evaluate_deterministic_arithmetic") {
        unfenced[fn_pos..].trim().to_string()
    } else {
        unfenced
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Confirm genuine baseline defect exists on HEAD.
    let baseline_spaced = evaluate_deterministic_arithmetic("17 * 24");
    let baseline_compact = evaluate_deterministic_arithmetic("17*24");
    assert_eq!(baseline_spaced, Some(408));
    assert_eq!(baseline_compact, None, "expected baseline defect to reproduce");

    let target_rel = "crates/cognition/src/metacognition.rs";
    let original_src = std::fs::read_to_string(target_rel)?;
    let fn_marker = "pub fn evaluate_deterministic_arithmetic(expr: &str) -> Option<i64> {";
    let fn_start = original_src
        .find(fn_marker)
        .ok_or("could not locate evaluate_deterministic_arithmetic")?;
    let fn_end_rel = original_src[fn_start..]
        .find("\n/// Complete evidence-driven")
        .ok_or("could not locate end of evaluate_deterministic_arithmetic")?;

    // Independently authored regression test harness compiled & executed inside bwrap --unshare-net --clearenv.
    let eval_script = r#"
set -eu
export PATH=/usr/bin:/bin
python3 - <<'PY'
src = open("crates/cognition/src/metacognition.rs").read()
start = src.index("pub fn evaluate_deterministic_arithmetic(")
end = src.index("\n/// Complete evidence-driven", start)
fn_code = src[start:end]
harness = fn_code + """
fn main() {
    assert_eq!(evaluate_deterministic_arithmetic("17 * 24"), Some(408));
    assert_eq!(evaluate_deterministic_arithmetic("17*24"), Some(408));
    assert_eq!(evaluate_deterministic_arithmetic("12 + 30"), Some(42));
    assert_eq!(evaluate_deterministic_arithmetic("50 - 8"), Some(42));
    assert_eq!(evaluate_deterministic_arithmetic("100 / 4"), Some(25));
    assert_eq!(evaluate_deterministic_arithmetic("10 / 0"), None);
    assert_eq!(evaluate_deterministic_arithmetic("100-37"), Some(63));
    assert_eq!(evaluate_deterministic_arithmetic("384/12"), Some(32));
    assert_eq!(evaluate_deterministic_arithmetic("12+8"), Some(20));
    assert_eq!(evaluate_deterministic_arithmetic("10/0"), None);
    assert_eq!(evaluate_deterministic_arithmetic("not math"), None);
    println!("ASDA12_INDEPENDENT_EVAL_PASS");
}
"""
open("/tmp/asda12_eval.rs", "w").write(harness)
PY
rustc -C linker=/usr/bin/gcc /tmp/asda12_eval.rs -o /tmp/asda12_eval_bin
/tmp/asda12_eval_bin
"#;
    let trusted_cmd = vec![
        "/bin/sh".to_string(),
        "-c".to_string(),
        eval_script.to_string(),
    ];
    let policy = SelfRewritePolicy {
        allowed_paths: vec![target_rel.to_string()],
        extra_protected_prefixes: vec![],
        max_timeout_ms: 60_000,
    };
    let repo_root = PathBuf::from(".");

    let config = BoundedRepairConfig {
        max_attempts: 3,
        max_tokens_per_attempt: 1024,
        max_total_wall_ms: 480_000,
        max_changed_lines: 120,
    };

    let endpoint = "http://127.0.0.1:18084/v1/chat/completions";
    let model_id = "ternary-bonsai-2-9b-ptq1_0";
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()?;

    let base_prompt = "Write ONLY the complete Rust function `pub fn evaluate_deterministic_arithmetic(expr: &str) -> Option<i64>` using only Rust std.\n\
        Requirements:\n\
        - Parse a binary integer expression with optional whitespace around a single operator (`+`, `-`, `*`, or `/`), e.g. \"17 * 24\", \"17*24\", \"100-37\", \"384/12\", \"12+8\".\n\
        - Parse both operands as trimmed `i64` integers (return `None` if invalid or not math).\n\
        - Return `None` on division by zero (e.g. \"10 / 0\", \"10/0\") or overflow.\n\
        - Output ONLY valid Rust code for the function with no markdown fences and no explanation.";

    let loop_start = Instant::now();
    let mut attempt_records: Vec<RepairAttemptRecord> = Vec::new();
    let mut attempt_details: Vec<Value> = Vec::new();
    let mut prev_candidate: Option<String> = None;
    let mut prev_failure_class: Option<RewriteFailureClass> = None;
    let mut prev_diagnostic: Option<String> = None;
    let mut base_commit = String::new();
    let mut winning_attempt: Option<usize> = None;

    for attempt in 1..=config.max_attempts {
        if loop_start.elapsed().as_millis() as u64 >= config.max_total_wall_ms {
            eprintln!("Wall-clock budget exceeded before attempt {attempt}; stopping loop.");
            break;
        }

        let user_prompt = if attempt == 1 {
            base_prompt.to_string()
        } else {
            let prev_code = prev_candidate.as_deref().unwrap_or("");
            let prev_class = prev_failure_class
                .map(|c| format!("{c:?}"))
                .unwrap_or_else(|| "Unknown".to_string());
            let prev_diag = prev_diagnostic.as_deref().unwrap_or("");
            format!(
                "{base_prompt}\n\n\
                 Your previous candidate (attempt {}) failed with failure class `{prev_class}`.\n\
                 Compiler/test diagnostic (bounded):\n{prev_diag}\n\n\
                 Previous candidate:\n{prev_code}\n\n\
                 Fix the exact error above and output ONLY the complete corrected Rust function `pub fn evaluate_deterministic_arithmetic(expr: &str) -> Option<i64>` with no markdown fences or explanation.",
                attempt - 1
            )
        };

        let t0 = Instant::now();
        let resp = client
            .post(endpoint)
            .json(&serde_json::json!({
                "model": model_id,
                "messages": [
                    {"role": "system", "content": "You are a precise Rust systems engineer. Output ONLY raw valid Rust code for the requested function."},
                    {"role": "user", "content": user_prompt}
                ],
                "temperature": 0.0,
                "max_tokens": config.max_tokens_per_attempt,
                "chat_template_kwargs": {"enable_thinking": false}
            }))
            .send()?;
        let body: Value = resp.json()?;
        let gen_ms = (t0.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;

        let raw_content = body["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let finish_reason = body["choices"][0]["finish_reason"]
            .as_str()
            .unwrap_or("unknown")
            .to_string();
        let prompt_tokens = body["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
        let completion_tokens = body["usage"]["completion_tokens"].as_u64().unwrap_or(0);

        let cleaned_fn = clean_generated_rust(&raw_content);
        let patched_src = format!(
            "{}{}\n{}",
            &original_src[..fn_start],
            cleaned_fn.trim(),
            &original_src[fn_start + fn_end_rel..]
        );

        let staging_dir = tempdir()?;
        let proposal = EngineeringPatchProposal {
            proposal_id: format!("asda12-9b-repair-attempt-{attempt}"),
            summary: format!("ASDA12 bounded compiler-guided 9B repair attempt {attempt}"),
            edits: vec![FileEdit {
                relative_path: target_rel.to_string(),
                content: patched_src,
            }],
            verify_command: vec!["true".into()],
            timeout_ms: 45_000,
        };

        let eval_report = evaluate_isolated_source_patch(
            &repo_root,
            staging_dir.path(),
            &policy,
            &proposal,
            &trusted_cmd,
            false,
        )?;
        base_commit = eval_report.base_commit.clone();

        let diff_empty = eval_report.unified_diff.trim().is_empty();
        let changed_lines = count_diff_changed_lines(&eval_report.unified_diff);
        let exit_code = eval_report.sandbox_run.exit_code.unwrap_or(-1);
        let passed = matches!(eval_report.verdict, SelfRewriteVerdict::ReviewReady)
            && eval_report
                .sandbox_run
                .stdout
                .contains("ASDA12_INDEPENDENT_EVAL_PASS");

        let failure_class = if cleaned_fn.trim().is_empty() {
            RewriteFailureClass::EmptyPatch
        } else {
            classify_rewrite_failure(
                diff_empty,
                Some(finish_reason.as_str()),
                exit_code,
                &eval_report.sandbox_run.stderr,
                false,
                eval_report.sandbox_run.timed_out,
            )
        };

        let diagnostic_excerpt = extract_diagnostic_excerpt(&eval_report.sandbox_run.stderr, 600);

        let record = RepairAttemptRecord {
            attempt,
            prompt_tokens,
            completion_tokens,
            finish_reason: finish_reason.clone(),
            latency_ms: gen_ms,
            patch_digest_sha256: eval_report.patch_digest_sha256.clone(),
            compile_exit_code: exit_code,
            failure_class,
            diagnostic_excerpt: diagnostic_excerpt.clone(),
            passed_independent_tests: passed,
        };

        eprintln!(
            "[ASDA12 attempt {attempt}/{}] prompt={} completion={} finish={} latency_ms={:.2} exit={} class={:?} passed={}",
            config.max_attempts,
            record.prompt_tokens,
            record.completion_tokens,
            record.finish_reason,
            record.latency_ms,
            record.compile_exit_code,
            record.failure_class,
            record.passed_independent_tests
        );

        attempt_details.push(serde_json::json!({
            "record": record,
            "changed_lines": changed_lines,
            "verdict": format!("{:?}", eval_report.verdict),
            "sandbox_elapsed_ms": eval_report.sandbox_run.elapsed_ms,
            "fabricated_claim_detected": eval_report.fabricated_claim_detected,
            "auto_activated": eval_report.auto_activated,
            "raw_generated_code": cleaned_fn,
            "stdout": eval_report.sandbox_run.stdout,
            "stderr": eval_report.sandbox_run.stderr,
            "unified_diff": eval_report.unified_diff,
        }));
        attempt_records.push(record);

        if passed {
            winning_attempt = Some(attempt);
            break;
        }

        prev_candidate = Some(cleaned_fn);
        prev_failure_class = Some(failure_class);
        prev_diagnostic = Some(diagnostic_excerpt);
    }

    let total_wall_ms = (loop_start.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;
    let total_prompt_tokens: u64 = attempt_records.iter().map(|r| r.prompt_tokens).sum();
    let total_completion_tokens: u64 = attempt_records.iter().map(|r| r.completion_tokens).sum();

    let out = serde_json::json!({
        "experiment": "ASDA12 Adaptive Failure Classification & Bounded Compiler-Guided 9B Self-Rewrite Loop",
        "target_file": target_rel,
        "endpoint": endpoint,
        "model_id": model_id,
        "vram_mib": 0,
        "base_commit": base_commit,
        "config": config,
        "baseline_defect_verified": {
            "17 * 24": baseline_spaced,
            "17*24": baseline_compact
        },
        "attempts": attempt_details,
        "summary": {
            "passed": winning_attempt.is_some(),
            "winning_attempt": winning_attempt,
            "total_attempts": attempt_records.len(),
            "total_prompt_tokens": total_prompt_tokens,
            "total_completion_tokens": total_completion_tokens,
            "total_wall_ms": total_wall_ms,
            "auto_activated": false,
            "main_checkout_untouched": true
        }
    });

    std::fs::create_dir_all("var/audit-evolution")?;
    std::fs::write(
        "var/audit-evolution/asda12-adaptive-9b-repair.json",
        serde_json::to_string_pretty(&out)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
