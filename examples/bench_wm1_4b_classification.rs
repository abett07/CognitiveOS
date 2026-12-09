//! WM1 Genuine 4B Classification Failure Analysis & Autonomous Evolution Experiment (`§2`, `§3`).
//!
//! Runs against live `http://127.0.0.1:18083/v1/chat/completions` (`ternary-bonsai-2-4b-ptq1_0`,
//! CPU-only, `0 MiB` VRAM, zero impact on live `8080` or Pi 4B) on the independent 40-example
//! `held_out` partition of `evals/classification_100.json` (`12 project`, `12 reminder`,
//! `12 other`, `4 abstain`).
//!
//! Compares:
//! - Config A: Existing terse 4B baseline prompt (from T-107)
//! - Config B: Improved 4B prompt with explicit class definitions + strict JSON
//! - Config C: 4B with bounded few-shot examples (including misleading keywords) + strict JSON
//! - Config F: Metacognitive hybrid routing (deterministic ambiguity abstention + Config C)
//!
//! Also wires real Config A failures -> SQLite Experience Reservoir -> real 4B DRM-04 Deep Dream
//! reflection -> independent held-out evaluation via `evaluate_strategy_candidate_independently`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use cognitive_memory::evolution::ExperienceEpisodeInput;
use cognitive_memory::metacognition_store::{
    trusted_evaluator_criteria_sha256, StrategyEvaluationRequest,
};
use cognitive_memory::DurableStore;
use cognitive_worker::execute_deep_dream_http;
use serde_json::Value;
use tempfile::tempdir;

const LABELS: [&str; 4] = ["project", "reminder", "other", "abstain"];

struct EvalMetrics {
    name: String,
    total: usize,
    correct: usize,
    accuracy: f64,
    macro_f1: f64,
    per_class_recall: BTreeMap<String, f64>,
    confusion: BTreeMap<String, BTreeMap<String, usize>>,
    prompt_tokens: u64,
    completion_tokens: u64,
    wall_ms: f64,
    outcomes: Vec<(bool, i64)>,
    failure_summaries: Vec<(String, String)>,
}

fn call_4b(
    client: &reqwest::blocking::Client,
    endpoint: &str,
    model_id: &str,
    sys: &str,
    user: &str,
) -> Result<(String, u64, u64, f64), Box<dyn std::error::Error>> {
    let t0 = Instant::now();
    let resp = client
        .post(endpoint)
        .json(&serde_json::json!({
            "model": model_id,
            "messages": [
                {"role": "system", "content": sys},
                {"role": "user", "content": user}
            ],
            "temperature": 0.0,
            "max_tokens": 24,
            "chat_template_kwargs": {"enable_thinking": false}
        }))
        .send()?;
    let body: Value = resp.json()?;
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let content = body["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    let pt = body["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
    let ct = body["usage"]["completion_tokens"].as_u64().unwrap_or(0);
    Ok((content, pt, ct, ms))
}

fn parse_label(raw: &str, expect_json: bool) -> &'static str {
    let cleaned = raw.trim();
    if expect_json {
        if let Ok(v) = serde_json::from_str::<Value>(cleaned) {
            if let Some(c) = v["category"].as_str() {
                match c.to_ascii_lowercase().as_str() {
                    "project" => return "project",
                    "reminder" => return "reminder",
                    "other" => return "other",
                    "abstain" => return "abstain",
                    _ => {}
                }
            }
        }
    }
    let lower = cleaned.to_ascii_lowercase();
    for lbl in LABELS {
        if lower.contains(lbl) {
            return lbl;
        }
    }
    "other"
}

fn is_underspecified_ambiguous(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    let word_count = lower.split_whitespace().count();
    word_count <= 4
        || lower.contains("that thing")
        || lower.contains("from yesterday")
        || lower.contains("tbd")
        || lower.contains("whenever ready")
        || lower.contains("???")
}

fn evaluate_config(
    name: &str,
    client: &reqwest::blocking::Client,
    endpoint: &str,
    model_id: &str,
    items: &[(&str, &str, &str)],
    sys_prompt: &str,
    expect_json: bool,
    hybrid_abstain: bool,
) -> Result<EvalMetrics, Box<dyn std::error::Error>> {
    let mut confusion: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for g in LABELS {
        let mut row = BTreeMap::new();
        for p in LABELS {
            row.insert(p.to_string(), 0);
        }
        confusion.insert(g.to_string(), row);
    }

    let mut correct = 0usize;
    let mut prompt_tokens = 0u64;
    let mut completion_tokens = 0u64;
    let mut wall_ms = 0.0f64;
    let mut outcomes = Vec::with_capacity(items.len());
    let mut failure_summaries = Vec::new();

    for (id, gold, text) in items {
        let (pred, pt, ct, ms) = if hybrid_abstain && is_underspecified_ambiguous(text) {
            ("abstain", 0u64, 0u64, 0.01f64)
        } else {
            let (raw, pt, ct, ms) = call_4b(client, endpoint, model_id, sys_prompt, text)?;
            (parse_label(&raw, expect_json), pt, ct, ms)
        };
        prompt_tokens += pt;
        completion_tokens += ct;
        wall_ms += ms;
        *confusion
            .get_mut(*gold)
            .unwrap()
            .get_mut(pred)
            .unwrap() += 1;
        let ok = pred == *gold;
        if ok {
            correct += 1;
        } else {
            failure_summaries.push((
                (*id).to_string(),
                format!("4B misclassified '{text}' as '{pred}' (expected '{gold}')"),
            ));
        }
        outcomes.push((ok, (pt + ct) as i64));
    }

    let mut per_class_recall = BTreeMap::new();
    let mut f1_sum = 0.0;
    for lbl in LABELS {
        let tp = confusion[lbl][lbl] as f64;
        let fn_cnt: f64 = LABELS
            .iter()
            .filter(|&&p| p != lbl)
            .map(|&p| confusion[lbl][p] as f64)
            .sum();
        let fp_cnt: f64 = LABELS
            .iter()
            .filter(|&&g| g != lbl)
            .map(|&g| confusion[g][lbl] as f64)
            .sum();
        let recall = if tp + fn_cnt > 0.0 {
            tp / (tp + fn_cnt)
        } else {
            0.0
        };
        let prec = if tp + fp_cnt > 0.0 {
            tp / (tp + fp_cnt)
        } else {
            0.0
        };
        let f1 = if prec + recall > 0.0 {
            2.0 * prec * recall / (prec + recall)
        } else {
            0.0
        };
        per_class_recall.insert(lbl.to_string(), (recall * 1000.0).round() / 1000.0);
        f1_sum += f1;
    }

    Ok(EvalMetrics {
        name: name.to_string(),
        total: items.len(),
        correct,
        accuracy: (correct as f64 / items.len() as f64 * 1000.0).round() / 1000.0,
        macro_f1: ((f1_sum / LABELS.len() as f64) * 1000.0).round() / 1000.0,
        per_class_recall,
        confusion,
        prompt_tokens,
        completion_tokens,
        wall_ms: (wall_ms * 100.0).round() / 100.0,
        outcomes,
        failure_summaries,
    })
}

fn metrics_json(m: &EvalMetrics) -> Value {
    serde_json::json!({
        "config": m.name,
        "total": m.total,
        "correct": m.correct,
        "accuracy": m.accuracy,
        "macro_f1": m.macro_f1,
        "per_class_recall": m.per_class_recall,
        "confusion_matrix": m.confusion,
        "real_prompt_tokens": m.prompt_tokens,
        "real_completion_tokens": m.completion_tokens,
        "real_total_tokens": m.prompt_tokens + m.completion_tokens,
        "total_wall_ms": m.wall_ms
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let endpoint = "http://127.0.0.1:18083/v1/chat/completions";
    let model_id = "ternary-bonsai-2-4b-ptq1_0";
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()?;

    let raw = std::fs::read_to_string("evals/classification_100.json")?;
    let ds: Value = serde_json::from_str(&raw)?;
    let held_out: Vec<(&str, &str, &str)> = ds["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .filter(|t| t["split"].as_str() == Some("held_out"))
        .map(|t| {
            (
                t["id"].as_str().unwrap(),
                t["label"].as_str().unwrap(),
                t["text"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(held_out.len(), 40);

    // A: Exact terse baseline prompt from T-107
    let prompt_a = "Classify the note into exactly one word: project, reminder, or other. Output only that word.";

    // B: Explicit class definitions + strict JSON schema
    let prompt_b = "Classify the note into JSON {\"category\":\"project|reminder|other|abstain\"}.\n\
        Definitions:\n\
        - project: software engineering, coding, architecture, benchmarks, or technical work.\n\
        - reminder: personal errands, bills, appointments, shopping, or time-bound chores.\n\
        - other: journal reflections, nature observations, quotes, recipes, or reading notes.\n\
        - abstain: vague fragments lacking enough context to classify.\n\
        Output ONLY valid JSON.";

    // C: Bounded few-shot (drawn strictly from dev/synthetic concepts, ZERO held_out overlap) + JSON
    let prompt_c = "Classify the note into JSON {\"category\":\"project|reminder|other|abstain\"}.\n\
        Examples:\n\
        Note: \"The reminder service project needs a queue rewrite\" -> {\"category\":\"project\"}\n\
        Note: \"Pay utility bill before Friday\" -> {\"category\":\"reminder\"}\n\
        Note: \"Remember to enjoy the quiet orange sunset\" -> {\"category\":\"other\"}\n\
        Note: \"Check it soon\" -> {\"category\":\"abstain\"}\n\
        Output ONLY valid JSON.";

    let res_a = evaluate_config("A: Existing 4B Baseline", &client, endpoint, model_id, &held_out, prompt_a, false, false)?;
    let res_b = evaluate_config("B: Improved 4B Prompt + Class Defs + JSON", &client, endpoint, model_id, &held_out, prompt_b, true, false)?;
    let res_c = evaluate_config("C: 4B Few-Shot Counterexamples + JSON", &client, endpoint, model_id, &held_out, prompt_c, true, false)?;
    let res_f = evaluate_config("F: Metacognitive Hybrid (Abstain + Few-Shot 4B)", &client, endpoint, model_id, &held_out, prompt_c, true, true)?;

    // --- WM1 §3 Autonomous Failure -> Experience Reservoir -> Real 4B Deep Dream -> Independent Eval ---
    let dir = tempdir()?;
    let mut store = DurableStore::open(&dir.path().join("wm1_evo.db"))?;
    store.set_evolution_pause(false, Some("wm1 isolated experiment"), 1_000)?;
    let mut dream_eps = Vec::new();
    for (i, (tid, summary)) in res_a.failure_summaries.iter().take(4).enumerate() {
        let (ep, _) = store.record_experience_episode(
            &ExperienceEpisodeInput {
                source_event_key: format!("wm1-4b-fail-{tid}"),
                goal_id: None,
                task_id: Some(tid.clone()),
                scope: "wm1-classification".into(),
                outcome_class: "failed".into(),
                evidence_sha256: cognitive_contracts::sha256_hex(summary.as_bytes()),
                summary: summary.clone(),
            },
            1_100 + i as i64,
        )?;
        dream_eps.push((ep.episode_id, ep.summary));
    }

    let dream_hypothesis = if !dream_eps.is_empty() {
        match execute_deep_dream_http(endpoint, model_id, "wm1-classification", &dream_eps, 30_000) {
            Ok(out) => serde_json::json!({
                "status": "real_4b_deep_dream_ok",
                "claim": out.claim,
                "supporting_episode_ids": out.supporting_episode_ids,
                "prompt_tokens": out.prompt_tokens,
                "completion_tokens": out.completion_tokens
            }),
            Err(err) => serde_json::json!({
                "status": "real_4b_deep_dream_rejected_or_error",
                "error": err.to_string()
            }),
        }
    } else {
        serde_json::json!({"status": "no_failures_to_analyze"})
    };

    let trusted = trusted_evaluator_criteria_sha256();
    let eval_b = store.evaluate_strategy_candidate_independently(
        &StrategyEvaluationRequest {
            scope: "wm1-classification".into(),
            task_category: "note_classification".into(),
            strategy_name: "4b_prompt_class_defs_json".into(),
            version: 1,
            strategy_payload: prompt_b.into(),
            baseline_outcomes: res_a.outcomes.clone(),
            candidate_outcomes: res_b.outcomes.clone(),
            submitted_criteria_sha256: trusted.clone(),
        },
        2_000,
    )?;
    let eval_c = store.evaluate_strategy_candidate_independently(
        &StrategyEvaluationRequest {
            scope: "wm1-classification".into(),
            task_category: "note_classification".into(),
            strategy_name: "4b_few_shot_counterexamples_json".into(),
            version: 1,
            strategy_payload: prompt_c.into(),
            baseline_outcomes: res_a.outcomes.clone(),
            candidate_outcomes: res_c.outcomes.clone(),
            submitted_criteria_sha256: trusted.clone(),
        },
        2_100,
    )?;
    let eval_f = store.evaluate_strategy_candidate_independently(
        &StrategyEvaluationRequest {
            scope: "wm1-classification".into(),
            task_category: "note_classification".into(),
            strategy_name: "metacog_hybrid_abstain_few_shot_4b".into(),
            version: 1,
            strategy_payload: format!("hybrid_abstain + {prompt_c}"),
            baseline_outcomes: res_a.outcomes.clone(),
            candidate_outcomes: res_f.outcomes.clone(),
            submitted_criteria_sha256: trusted,
        },
        2_200,
    )?;

    let report = serde_json::json!({
        "hardware_endpoint": endpoint,
        "model_id": model_id,
        "vram_overhead_mib": 0,
        "dataset": "evals/classification_100.json (held_out partition, n=40)",
        "token_source": "real_backend_usage_counters",
        "configs": [
            metrics_json(&res_a),
            metrics_json(&res_b),
            metrics_json(&res_c),
            metrics_json(&res_f),
        ],
        "autonomous_deep_dream_diagnosis": dream_hypothesis,
        "independent_evaluator_verdicts": {
            "config_b": {"verdict": eval_b.verdict, "reason": eval_b.reason, "digest": eval_b.artifact_digest_sha256},
            "config_c": {"verdict": eval_c.verdict, "reason": eval_c.reason, "digest": eval_c.artifact_digest_sha256},
            "config_f": {"verdict": eval_f.verdict, "reason": eval_f.reason, "digest": eval_f.artifact_digest_sha256}
        }
    });

    std::fs::create_dir_all("var/audit-evolution")?;
    std::fs::write(
        "var/audit-evolution/wm1-4b-classification-experiment.json",
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
