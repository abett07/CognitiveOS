//! Measures actual deterministic metacognitive pre-assessment + monitoring overhead (`META-T32`).
//! Writes machine-readable JSON to `var/audit-evolution/metacognition-mc1-bench.json`.

use std::time::Instant;

use cognitive_cognition::{
    assess_task, CognitiveBudget, CognitiveSelfModel, ExecutiveMetaController, ProgressEvent,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let iterations: usize = 10_000;
    let self_model = CognitiveSelfModel::new("0.3.0", "bonsai-9b-v1", 1);
    let budget = CognitiveBudget::default();

    let mut samples_ns = Vec::with_capacity(iterations);
    let start_total = Instant::now();
    for i in 0..iterations {
        let t0 = Instant::now();
        let mut ctl = ExecutiveMetaController::new(self_model.clone(), budget);
        let text = match i % 4 {
            0 => "[reminder] Check backup status",
            1 => "Summarize weekly architecture milestones",
            2 => "Multi-step architecture trade-off analysis for distributed SQLite replication",
            _ => "Predict tomorrow's exact lottery winning numbers",
        };
        let assessment = assess_task("note_classification", text, false, false, Vec::new(), true);
        let _decision = ctl.decide_initial_strategy(&assessment, false);
        let _mon = ctl.monitor_and_decide(&ProgressEvent {
            step_index: 1,
            fingerprint: format!("step:{i}"),
            invalid_output: false,
            unknown_external_outcome: false,
            context_chars: text.len(),
            tokens_used: 0,
            elapsed_ms: 1,
            is_optional_experiment: false,
        });
        samples_ns.push(t0.elapsed().as_nanos() as u64);
    }
    let total_ms = start_total.elapsed().as_secs_f64() * 1000.0;
    samples_ns.sort_unstable();

    let median_us = samples_ns[iterations / 2] as f64 / 1000.0;
    let p95_us = samples_ns[(iterations * 95) / 100] as f64 / 1000.0;
    let p99_us = samples_ns[(iterations * 99) / 100] as f64 / 1000.0;
    let mean_us = (samples_ns.iter().sum::<u64>() as f64 / iterations as f64) / 1000.0;

    let report = serde_json::json!({
        "benchmark": "metacognition_mc1_monitoring_overhead",
        "iterations": iterations,
        "total_wall_ms": (total_ms * 100.0).round() / 100.0,
        "mean_us": (mean_us * 100.0).round() / 100.0,
        "median_us": (median_us * 100.0).round() / 100.0,
        "p95_us": (p95_us * 100.0).round() / 100.0,
        "p99_us": (p99_us * 100.0).round() / 100.0,
        "within_1ms_budget": p99_us < 1000.0,
        "llm_tokens_used": 0,
        "vram_overhead_mib": 0
    });

    std::fs::create_dir_all("var/audit-evolution")?;
    std::fs::write(
        "var/audit-evolution/metacognition-mc1-bench.json",
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
