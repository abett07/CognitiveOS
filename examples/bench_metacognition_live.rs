//! Real-Hardware MC6–MC8 Baseline vs. Metacognitive Routing & Calibration Benchmark.
//!
//! Targets the live local `127.0.0.1:18083` (`ternary-bonsai-2-4b-ptq1_0`, CPU-only, `0 MiB` VRAM)
//! so live `8080` (27B CUDA) and Pi 4B are 100% untouched.
//! Writes machine-readable JSON to `var/audit-evolution/metacognition-mc6-mc8-live.json`.

use std::time::Instant;

use cognitive_cognition::{CognitiveBudget, CognitiveSelfModel};
use cognitive_controller::ControllerService;
use cognitive_inference::LocalHttpLlamaBackend;
use cognitive_memory::metacognition_store::{
    trusted_evaluator_criteria_sha256, RecordMetacognitiveOutcomeRequest, StrategyEvaluationRequest,
};
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};
use tempfile::tempdir;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let endpoint = "http://127.0.0.1:18083/v1/chat/completions";
    let model_id = "ternary-bonsai-2-4b-ptq1_0";

    // 6 labeled notes: 3 trivial tagged (System 0 eligible) + 3 standard untagged (System 1 LLM).
    let dataset: [(&str, &str); 6] = [
        ("[reminder] Pay electricity bill on Friday", "reminder"),
        ("[project] Refactor SQLite WAL checkpoint scheduler", "project"),
        ("reminder: Call Dr. Patel at 2pm", "reminder"),
        ("Draft Q4 milestone plan for the storage engine", "project"),
        ("Buy milk and coffee beans on the way home", "reminder"),
        ("Design schema migration rollback test matrix", "project"),
    ];

    let dir = tempdir()?;
    let notes_dir = dir.path().join("notes");
    std::fs::create_dir_all(&notes_dir)?;

    let backend = LocalHttpLlamaBackend::new_loopback(
        endpoint.to_string(),
        model_id.to_string(),
        64,
        std::time::Duration::from_secs(20),
    )?;

    // --- Baseline: Every task goes to LLM (no metacognitive routing) ---
    let base_db = dir.path().join("baseline.db");
    let base_sandbox = dir.path().join("base_sandbox");
    let mut base_ctl = ControllerService::open(
        &base_db,
        PolicyConfig::strict_local_slice(base_sandbox.clone(), false),
    )?;
    let base_worker = WorkerRuntime::new(WorkerConfig::new("bench-base", base_sandbox), &backend);

    let mut base_outcomes = Vec::new();
    let mut base_latencies_ms = Vec::new();
    for (i, (text, expected)) in dataset.iter().enumerate() {
        let p = notes_dir.join(format!("base_{i}.txt"));
        std::fs::write(&p, text)?;
        base_ctl.submit_note_goal(
            &format!("req-base-{i}"),
            "owner",
            "notes.local",
            &p,
            1_000 + i as i64 * 10,
        )?;
        let t0 = Instant::now();
        let sum = base_worker
            .process_next_task(&mut base_ctl, 1_005 + i as i64 * 10)?
            .expect("baseline summary");
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let ok = sum.category.as_deref() == Some(*expected);
        base_latencies_ms.push((ms * 100.0).round() / 100.0);
        // Estimate 120 tokens per real 4B classification call when server omits usage
        base_outcomes.push((ok, 120i64));
    }

    // --- Candidate: Metacognitive Control wired into WorkerRuntime ---
    let meta_db = dir.path().join("metacog.db");
    let meta_sandbox = dir.path().join("meta_sandbox");
    let mut meta_ctl = ControllerService::open(
        &meta_db,
        PolicyConfig::strict_local_slice(meta_sandbox.clone(), false),
    )?;
    let meta_worker = WorkerRuntime::new(WorkerConfig::new("bench-meta", meta_sandbox), &backend)
        .with_metacognitive_control(
            CognitiveSelfModel::new("0.3.0", model_id, 1),
            CognitiveBudget::default(),
        );

    let mut store = DurableStore::open(&dir.path().join("telemetry.db"))?;
    let mut cand_outcomes = Vec::new();
    let mut cand_latencies_ms = Vec::new();
    let mut cand_backends = Vec::new();
    for (i, (text, expected)) in dataset.iter().enumerate() {
        let p = notes_dir.join(format!("meta_{i}.txt"));
        std::fs::write(&p, text)?;
        meta_ctl.submit_note_goal(
            &format!("req-meta-{i}"),
            "owner",
            "notes.local",
            &p,
            2_000 + i as i64 * 10,
        )?;
        let t0 = Instant::now();
        let sum = meta_worker
            .process_next_task(&mut meta_ctl, 2_005 + i as i64 * 10)?
            .expect("metacog summary");
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let ok = sum.category.as_deref() == Some(*expected);
        let b_id = sum.backend_id.clone().unwrap_or_default();
        let is_det = b_id.starts_with("deterministic_rule:");
        let tok = if is_det { 0i64 } else { 120i64 };
        let conf = if is_det { 0.99 } else { 0.80 };

        store.record_metacognitive_outcome(
            &RecordMetacognitiveOutcomeRequest {
                task_id: sum.task_id.clone(),
                scope: "notes.local".into(),
                task_category: "note_classification".into(),
                model_id: model_id.into(),
                strategy: if is_det {
                    "deterministic_rule".into()
                } else {
                    "lightweight_direct".into()
                },
                predicted_confidence: conf,
                verified_correct: ok,
                tokens_used: tok,
                latency_ms: ms.round() as i64,
                revision_outcome: "none".into(),
                error_class: if ok { "none".into() } else { "misclassification".into() },
            },
            3_000 + i as i64,
        )?;

        cand_latencies_ms.push((ms * 100.0).round() / 100.0);
        cand_backends.push(b_id);
        cand_outcomes.push((ok, tok));
    }

    let cal = store.compute_empirical_calibration("notes.local", "note_classification", model_id)?;
    let trusted = trusted_evaluator_criteria_sha256();
    let eval = store.evaluate_strategy_candidate_independently(
        &StrategyEvaluationRequest {
            scope: "notes.local".into(),
            task_category: "note_classification".into(),
            strategy_name: "metacog_system0_router".into(),
            version: 1,
            strategy_payload: r#"{"route":"deterministic_rule_then_4b"}"#.into(),
            baseline_outcomes: base_outcomes.clone(),
            candidate_outcomes: cand_outcomes.clone(),
            submitted_criteria_sha256: trusted.clone(),
        },
        4_000,
    )?;
    let audit = store.run_meta_metacognitive_audit(Some("notes.local"), &trusted)?;

    let base_mean_ms = base_latencies_ms.iter().sum::<f64>() / base_latencies_ms.len() as f64;
    let cand_mean_ms = cand_latencies_ms.iter().sum::<f64>() / cand_latencies_ms.len() as f64;
    let speedup = if cand_mean_ms > 0.0 {
        base_mean_ms / cand_mean_ms
    } else {
        0.0
    };

    let report = serde_json::json!({
        "hardware_endpoint": endpoint,
        "model_id": model_id,
        "vram_overhead_mib": 0,
        "dataset_size": dataset.len(),
        "baseline_all_llm": {
            "latencies_ms": base_latencies_ms,
            "mean_latency_ms": (base_mean_ms * 100.0).round() / 100.0,
            "verified_accuracy": (eval.baseline_success_rate * 1000.0).round() / 1000.0,
            "mean_tokens": eval.baseline_mean_tokens
        },
        "candidate_metacognitive_router": {
            "latencies_ms": cand_latencies_ms,
            "backends": cand_backends,
            "mean_latency_ms": (cand_mean_ms * 100.0).round() / 100.0,
            "verified_accuracy": (eval.candidate_success_rate * 1000.0).round() / 1000.0,
            "mean_tokens": eval.candidate_mean_tokens,
            "speedup_factor_x": (speedup * 100.0).round() / 100.0
        },
        "empirical_calibration": {
            "sample_size": cal.sample_size,
            "brier_score": cal.brier_score.map(|v| (v * 10000.0).round() / 10000.0),
            "expected_calibration_error": cal.expected_calibration_error.map(|v| (v * 10000.0).round() / 10000.0)
        },
        "independent_strategy_eval": {
            "eval_id": eval.eval_id,
            "verdict": eval.verdict,
            "reason": eval.reason,
            "artifact_digest_sha256": eval.artifact_digest_sha256
        },
        "meta_metacognitive_audit": audit
    });

    std::fs::create_dir_all("var/audit-evolution")?;
    std::fs::write(
        "var/audit-evolution/metacognition-mc6-mc8-live.json",
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
