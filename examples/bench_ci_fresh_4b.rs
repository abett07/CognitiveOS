//! §23 Fresh Protected 30-Example 4B Classification Evaluation (`evals/classification_fresh_30.json`).
//!
//! Zero overlap with `classification_100.json`. Compares:
//! - Config A: Original terse 4B baseline prompt
//! - Config B: Explicit class definitions + strict JSON (human-designed)
//! - Config B+F: Combined explicit class definitions + hybrid ambiguity abstention (human-designed)
//!
//! Uses live `http://127.0.0.1:18083/v1/chat/completions` (`ternary-bonsai-2-4b-ptq1_0`, CPU-only,
//! `0 MiB` VRAM) and records 100% real backend-reported `usage.{prompt_tokens, completion_tokens}`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde_json::Value;

const LABELS: [&str; 4] = ["project", "reminder", "other", "abstain"];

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
    let words = lower.split_whitespace().count();
    words <= 4
        || lower.contains("deal with that")
        || lower.contains("see notes")
        || lower.contains("tbd")
}

fn run_eval(
    name: &str,
    provenance: &str,
    client: &reqwest::blocking::Client,
    endpoint: &str,
    model_id: &str,
    items: &[(&str, &str)],
    sys_prompt: &str,
    expect_json: bool,
    hybrid_abstain: bool,
) -> Result<Value, Box<dyn std::error::Error>> {
    let mut confusion: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for g in LABELS {
        let mut row = BTreeMap::new();
        for p in LABELS {
            row.insert(p.to_string(), 0);
        }
        confusion.insert(g.to_string(), row);
    }

    let mut correct = 0usize;
    let mut pt_sum = 0u64;
    let mut ct_sum = 0u64;
    let mut wall_ms = 0.0f64;

    for (gold, text) in items {
        let (pred, pt, ct, ms) = if hybrid_abstain && is_underspecified_ambiguous(text) {
            ("abstain", 0u64, 0u64, 0.01f64)
        } else {
            let (raw, pt, ct, ms) = call_4b(client, endpoint, model_id, sys_prompt, text)?;
            (parse_label(&raw, expect_json), pt, ct, ms)
        };
        pt_sum += pt;
        ct_sum += ct;
        wall_ms += ms;
        *confusion.get_mut(*gold).unwrap().get_mut(pred).unwrap() += 1;
        if pred == *gold {
            correct += 1;
        }
    }

    let mut recall_map = BTreeMap::new();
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
        let r = if tp + fn_cnt > 0.0 { tp / (tp + fn_cnt) } else { 0.0 };
        let p = if tp + fp_cnt > 0.0 { tp / (tp + fp_cnt) } else { 0.0 };
        let f1 = if p + r > 0.0 { 2.0 * p * r / (p + r) } else { 0.0 };
        recall_map.insert(lbl.to_string(), (r * 1000.0).round() / 1000.0);
        f1_sum += f1;
    }

    Ok(serde_json::json!({
        "config": name,
        "candidate_origin": provenance,
        "total": items.len(),
        "correct": correct,
        "accuracy": (correct as f64 / items.len() as f64 * 1000.0).round() / 1000.0,
        "macro_f1": ((f1_sum / LABELS.len() as f64) * 1000.0).round() / 1000.0,
        "per_class_recall": recall_map,
        "real_prompt_tokens": pt_sum,
        "real_completion_tokens": ct_sum,
        "real_total_tokens": pt_sum + ct_sum,
        "total_wall_ms": (wall_ms * 100.0).round() / 100.0
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let endpoint = "http://127.0.0.1:18083/v1/chat/completions";
    let model_id = "ternary-bonsai-2-4b-ptq1_0";
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()?;

    let raw = std::fs::read_to_string("evals/classification_fresh_30.json")?;
    let ds: Value = serde_json::from_str(&raw)?;
    let items: Vec<(&str, &str)> = ds["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .map(|t| (t["label"].as_str().unwrap(), t["text"].as_str().unwrap()))
        .collect();
    assert_eq!(items.len(), 30);

    let prompt_a = "Classify the note into exactly one word: project, reminder, or other. Output only that word.";
    let prompt_b = "Classify the note into JSON {\"category\":\"project|reminder|other|abstain\"}.\n\
        Definitions:\n\
        - project: software engineering, coding, architecture, benchmarks, or technical work.\n\
        - reminder: personal errands, bills, appointments, shopping, or time-bound chores.\n\
        - other: journal reflections, nature observations, quotes, recipes, or reading notes.\n\
        - abstain: vague fragments lacking enough context to classify.\n\
        Output ONLY valid JSON.";

    let r_a = run_eval("A: Terse 4B Baseline", "baseline", &client, endpoint, model_id, &items, prompt_a, false, false)?;
    let r_b = run_eval("B: Explicit Class Defs + Strict JSON", "human_designed_prompt", &client, endpoint, model_id, &items, prompt_b, true, false)?;
    let r_bf = run_eval("B+F: Explicit Class Defs + Hybrid Abstain", "human_designed_hybrid", &client, endpoint, model_id, &items, prompt_b, true, true)?;

    let report = serde_json::json!({
        "dataset": "evals/classification_fresh_30.json (fresh protected unseen set, n=30)",
        "hardware_endpoint": endpoint,
        "model_id": model_id,
        "vram_overhead_mib": 0,
        "token_source": "real_backend_usage_counters",
        "configs": [r_a, r_b, r_bf]
    });

    std::fs::create_dir_all("var/audit-evolution")?;
    std::fs::write(
        "var/audit-evolution/ci-fresh-4b-eval.json",
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
