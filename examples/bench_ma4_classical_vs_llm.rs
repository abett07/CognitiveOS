//! MA4 Classical Machine Learning vs. Local 4B LLM Comparative Benchmark (`§8`, `§9`, `§27`).
//!
//! Trains pure-Rust `NaiveBayesTextClassifier` strictly on `dev` + `val` (`n = 60`) of
//! `evals/classification_100.json` (ZERO leakage of `held_out` or `classification_di1_protected_40.json`),
//! and evaluates with ZERO LLM calls / ZERO VRAM on:
//! 1. `evals/classification_100.json` `held_out` (`n = 40`)
//! 2. `evals/classification_di1_protected_40.json` (`n = 40`, with typos, negation & prompt injection)

use std::collections::BTreeMap;
use std::time::Instant;

use cognitive_cognition::NaiveBayesTextClassifier;
use serde_json::Value;

const LABELS: [&str; 4] = ["project", "reminder", "other", "abstain"];

fn eval_nb(clf: &NaiveBayesTextClassifier, items: &[(&str, &str)], name: &str) -> Value {
    let mut conf: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for g in LABELS {
        let mut row = BTreeMap::new();
        for p in LABELS {
            row.insert(p.to_string(), 0);
        }
        conf.insert(g.to_string(), row);
    }

    let t0 = Instant::now();
    let mut correct = 0usize;
    let mut non_abstain_total = 0usize;
    let mut non_abstain_errors = 0usize;
    for (gold, text) in items {
        let pred = clf.predict(text);
        *conf
            .get_mut(*gold)
            .unwrap()
            .get_mut(pred.predicted_label.as_str())
            .unwrap() += 1;
        if pred.predicted_label == *gold {
            correct += 1;
        }
        if !pred.abstained {
            non_abstain_total += 1;
            if pred.predicted_label != *gold {
                non_abstain_errors += 1;
            }
        }
    }
    let total_us = t0.elapsed().as_secs_f64() * 1_000_000.0;

    let mut recalls = BTreeMap::new();
    let mut f1_sum = 0.0;
    for lbl in LABELS {
        let tp = conf[lbl][lbl] as f64;
        let fn_c: f64 = LABELS.iter().filter(|&&p| p != lbl).map(|&p| conf[lbl][p] as f64).sum();
        let fp_c: f64 = LABELS.iter().filter(|&&g| g != lbl).map(|&g| conf[g][lbl] as f64).sum();
        let r = if tp + fn_c > 0.0 { tp / (tp + fn_c) } else { 0.0 };
        let p = if tp + fp_c > 0.0 { tp / (tp + fp_c) } else { 0.0 };
        let f1 = if p + r > 0.0 { 2.0 * p * r / (p + r) } else { 0.0 };
        recalls.insert(lbl.to_string(), (r * 1000.0).round() / 1000.0);
        f1_sum += f1;
    }

    let coverage = non_abstain_total as f64 / items.len() as f64;
    let selective_risk = if non_abstain_total > 0 {
        non_abstain_errors as f64 / non_abstain_total as f64
    } else {
        0.0
    };

    serde_json::json!({
        "dataset": name,
        "total": items.len(),
        "correct": correct,
        "accuracy": (correct as f64 / items.len() as f64 * 1000.0).round() / 1000.0,
        "macro_f1": ((f1_sum / LABELS.len() as f64) * 1000.0).round() / 1000.0,
        "per_class_recall": recalls,
        "non_abstain_coverage": (coverage * 1000.0).round() / 1000.0,
        "selective_risk_on_answered": (selective_risk * 1000.0).round() / 1000.0,
        "total_inference_us": (total_us * 100.0).round() / 100.0,
        "mean_inference_us_per_note": ((total_us / items.len() as f64) * 100.0).round() / 100.0,
        "llm_tokens_used": 0,
        "vram_overhead_mib": 0
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let raw100 = std::fs::read_to_string("evals/classification_100.json")?;
    let ds100: Value = serde_json::from_str(&raw100)?;
    let train_items: Vec<(&str, &str)> = ds100["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| matches!(t["split"].as_str(), Some("dev") | Some("val")))
        .map(|t| (t["label"].as_str().unwrap(), t["text"].as_str().unwrap()))
        .collect();
    let held_out_100: Vec<(&str, &str)> = ds100["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["split"].as_str() == Some("held_out"))
        .map(|t| (t["label"].as_str().unwrap(), t["text"].as_str().unwrap()))
        .collect();

    let raw_di1 = std::fs::read_to_string("evals/classification_di1_protected_40.json")?;
    let ds_di1: Value = serde_json::from_str(&raw_di1)?;
    let di1_40: Vec<(&str, &str)> = ds_di1["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["label"].as_str().unwrap(), t["text"].as_str().unwrap()))
        .collect();

    let t_train = Instant::now();
    let clf = NaiveBayesTextClassifier::train(
        "note_nb_unigram_bigram",
        1,
        &train_items,
        0.55,
        0.15,
    )?;
    let train_us = t_train.elapsed().as_secs_f64() * 1_000_000.0;
    let serialized_bytes = serde_json::to_string(&clf)?.len();

    let r_100 = eval_nb(&clf, &held_out_100, "classification_100.json (held_out, n=40)");
    let r_di1 = eval_nb(&clf, &di1_40, "classification_di1_protected_40.json (n=40)");

    let report = serde_json::json!({
        "model": "Pure-Rust Multinomial Naive Bayes (unigram+bigram, Laplace smoothing)",
        "training_samples": train_items.len(),
        "vocab_size": clf.vocab_size,
        "train_time_us": (train_us * 100.0).round() / 100.0,
        "serialized_model_bytes": serialized_bytes,
        "model_digest_sha256": clf.model_digest_sha256,
        "evaluations": [r_100, r_di1],
        "reference_4b_di1_protected_40": {
            "terse_4b_baseline_accuracy": 0.275,
            "model_generated_v1_4b_accuracy": 0.900,
            "model_generated_v1_4b_tokens": 6379,
            "model_generated_v1_4b_wall_ms": 45390.62
        }
    });

    std::fs::create_dir_all("var/audit-evolution")?;
    std::fs::write(
        "var/audit-evolution/ma4-classical-vs-4b.json",
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
