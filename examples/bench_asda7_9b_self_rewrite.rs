//! ASDA7 — Genuine 9B Local-Model Source-Code Self-Rewrite Retry (`E6`, real `git worktree` + `bwrap`).
//!
//! Real CognitiveOS defect: `evaluate_deterministic_arithmetic("17*24")` in
//! `crates/cognition/src/metacognition.rs` currently requires spaces around operators (`split_whitespace`)
//! and returns `None` for compact expressions like `"17*24"` or `"100-37"`.
//!
//! Workflow:
//! 1. Confirm baseline returns `Some(408)` for `"17 * 24"` and `None` for `"17*24"`.
//! 2. Ask isolated local `9B` CPU model (`http://127.0.0.1:18084/v1/chat/completions`, `0 MiB` VRAM)
//!    to generate a Rust replacement for `evaluate_deterministic_arithmetic`.
//! 3. Validate path allowlist via `SelfRewritePolicy` (ONLY `crates/cognition/src/metacognition.rs`).
//! 4. Run `evaluate_isolated_source_patch` in a detached `git worktree` inside real `bwrap --unshare-net --clearenv`
//!    executing an independently authored `rustc -C linker=/usr/bin/gcc` regression harness against the patched file.
//! 5. Persist verbatim model output, unified diff, SHA-256 digest, tokens, and honest PASS/FAIL result
//!    to `var/audit-evolution/asda7-9b-self-rewrite.json` with `auto_activated = false` (main repo 100% untouched).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cognitive_cognition::evaluate_deterministic_arithmetic;
use cognitive_engineering::self_rewrite::{evaluate_isolated_source_patch, SelfRewritePolicy};
use cognitive_engineering::{EngineeringPatchProposal, FileEdit};
use serde_json::Value;
use tempfile::tempdir;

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
    let original_fn = &original_src[fn_start..fn_start + fn_end_rel];

    // 2. Query isolated 9B CPU server (127.0.0.1:18084, 0 MiB VRAM).
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(180))
        .build()?;

    let prompt = format!(
        "Fix this Rust function so it supports BOTH spaced ('17 * 24') and unspaced ('17*24', '100-37', '384/12', '12+8') \
         binary integer expressions using +, -, *, x, or / (returning None on division by zero or invalid input). \
         Do NOT keep `split_whitespace()` alone; scan for the operator character (`+`, `-`, `*`, `x`, `/`) and parse left/right trimmed integers. \
         Keep the exact signature `pub fn evaluate_deterministic_arithmetic(expr: &str) -> Option<i64>` and use only Rust std. \
         Output ONLY the Rust function code with no markdown fences or explanation.\n\n{original_fn}"
    );

    // Independently authored regression test harness compiled & executed inside bwrap --unshare-net --clearenv.
    // Uses `-C linker=/usr/bin/gcc` because `/usr/bin/cc` points to `/etc/alternatives/cc` which is not mounted in bwrap.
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
    println!("ASDA7_INDEPENDENT_EVAL_PASS");
}
"""
open("/tmp/asda7_eval.rs", "w").write(harness)
PY
rustc -C linker=/usr/bin/gcc /tmp/asda7_eval.rs -o /tmp/asda7_eval_bin
/tmp/asda7_eval_bin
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

    let mut runs = Vec::new();
    for (label, endpoint, model_id) in [(
        "9B CPU Isolated (18084)",
        "http://127.0.0.1:18084/v1/chat/completions",
        "ternary-bonsai-2-9b-ptq1_0",
    )] {
        let t0 = Instant::now();
        let resp = client
            .post(endpoint)
            .json(&serde_json::json!({
                "model": model_id,
                "messages": [
                    {"role": "system", "content": "You are a precise Rust systems engineer. Output ONLY raw valid Rust code."},
                    {"role": "user", "content": prompt}
                ],
                "temperature": 0.0,
                "max_tokens": 420,
                "chat_template_kwargs": {"enable_thinking": false}
            }))
            .send()?;
        let body: Value = resp.json()?;
        let gen_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let raw_code = body["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_string();
        let prompt_tokens = body["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
        let completion_tokens = body["usage"]["completion_tokens"].as_u64().unwrap_or(0);

        let cleaned_fn = if raw_code.starts_with("```") {
            raw_code
                .lines()
                .filter(|l| !l.trim().starts_with("```"))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            raw_code.clone()
        };

        let patched_src = format!(
            "{}{}\n{}",
            &original_src[..fn_start],
            cleaned_fn.trim(),
            &original_src[fn_start + fn_end_rel..]
        );

        let staging_dir = tempdir()?;
        let proposal = EngineeringPatchProposal {
            proposal_id: format!("asda7-arith-{}", model_id),
            summary: format!("Model-generated repair by {label}"),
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
            true,
        )?;

        runs.push(serde_json::json!({
            "label": label,
            "endpoint": endpoint,
            "model_id": model_id,
            "generation": {
                "prompt_tokens": prompt_tokens,
                "completion_tokens": completion_tokens,
                "latency_ms": (gen_ms * 100.0).round() / 100.0,
                "raw_generated_code": cleaned_fn
            },
            "sandbox_evaluation": {
                "base_commit": eval_report.base_commit,
                "patch_digest_sha256": eval_report.patch_digest_sha256,
                "verdict": format!("{:?}", eval_report.verdict),
                "exit_code": eval_report.sandbox_run.exit_code,
                "elapsed_ms": eval_report.sandbox_run.elapsed_ms,
                "fabricated_claim_detected": eval_report.fabricated_claim_detected,
                "auto_activated": eval_report.auto_activated,
                "stdout": eval_report.sandbox_run.stdout,
                "stderr": eval_report.sandbox_run.stderr,
                "unified_diff": eval_report.unified_diff
            }
        }));
    }

    let out = serde_json::json!({
        "experiment": "ASDA7 Genuine 9B Local-Model Source Self-Rewrite (real git worktree + bwrap)",
        "target_file": target_rel,
        "baseline_defect_verified": {
            "17 * 24": baseline_spaced,
            "17*24": baseline_compact
        },
        "runs": runs
    });

    std::fs::create_dir_all("var/audit-evolution")?;
    std::fs::write(
        "var/audit-evolution/asda7-9b-self-rewrite.json",
        serde_json::to_string_pretty(&out)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
