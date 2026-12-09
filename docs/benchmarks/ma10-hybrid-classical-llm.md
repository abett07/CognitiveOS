# MA10 Benchmark — Real-Hardware Level 3 Classical Naive Bayes -> Level 4 4B Hybrid Pipeline

- **Date:** 2026-12-09
- **Dataset:** `evals/classification_di1_protected_40.json` (`n = 40`, balanced: `10` reminder, `10` project, `10` other, `10` abstain/adversarial/OOD)
- **Classical Model (Level 3):** `NaiveBayesTextClassifier` (`crates/cognition/src/classical_ml.rs`, pure Rust, zero external crates, trained on `evals/classification_100.json` `dev` split `n = 40` in `< 1 ms`, confidence threshold `0.78`, `~6 µs/note`)
- **LLM Escalation Target (Level 4):** `http://127.0.0.1:18083/v1/chat/completions` (`bonsai-llama-fallback-18083.service`, `ternary-bonsai-2-4b-ptq1_0`, CPU-only, **`0 MiB` VRAM overhead**) with `DI1` autonomous model-generated system prompt `model_generated_v1` (`dd381111...`)
- **Runtime Integration:** `WorkerRuntime::with_classical_classifier(...)` in `crates/worker/src/lib.rs`, verified by `tests/ma10_hybrid_classical_llm_runtime.rs`
- **Reproduce Command:** `just bench-ma10-hybrid` (`examples/bench_ma10_hybrid_40.rs`)
- **Raw Evidence:** `var/audit-evolution/ma10-hybrid-classical-4b.json` (real backend `usage` counters)

## Measured Comparison (`n = 40`, Protected Set)

| Configuration | Accuracy | Macro-F1 | Handled Without LLM | Real Backend Tokens | Total Wall Time | Speedup vs 4B-Only | Token Reduction | VRAM Overhead |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **4B-Only Baseline (`DI1` original prompt)** | `27.5%` (`11/40`) | `0.218` | `0/40` (`0.0%`) | `4,209` | `32.78 s` | `1.38×` | — | `0 MiB` |
| **4B-Only + `DI1` `model_generated_v1` (`dd381111`)** | `90.0%` (`36/40`) | `0.896` | `0/40` (`0.0%`) | `6,379` | `45.39 s` | `1.00×` | `0.0%` | `0 MiB` |
| **Level 3 Classical Naive Bayes Only (`MA4`)** | `72.5%` (`29/40`) | — | `40/40` (`100.0%`) | `0` | `0.23 ms` | `~197,000×` | `100.0%` | `0 MiB` |
| **MA10 Hybrid (Level 3 Naive Bayes -> Level 4 4B `dd381111`)** | **`90.0%` (`36/40`)** | **`0.896`** | **`19/40` (`47.5%`)** | **`3,309`** (`3,255` prompt + `54` completion) | **`20.38 s`** (`20,384.98 ms`) | **`2.23×`** | **`48.1%`** | **`0 MiB`** |

## Per-Class Recall (MA10 Hybrid)

| Class | Recall | Notes |
|---|---:|---|
| `reminder` | `1.00` (`10/10`) | Zero false negatives |
| `project` | `1.00` (`10/10`) | Zero false negatives |
| `other` | `1.00` (`10/10`) | Zero false negatives |
| `abstain` | `0.60` (`6/10`) | Identical to 4B-only `model_generated_v1`; Naive Bayes abstained on all ambiguous/adversarial cases and escalated them to 4B |

## Key Findings

1. **Zero accuracy regression:** Every single note (`19/19`) confidently classified by Level 3 Naive Bayes at threshold `0.78` was correct (`100.0%` selective precision, `0.0` selective risk), preserving the exact `90.0%` (`36/40`) accuracy and `0.896` macro-F1 of full 4B inference.
2. **Real token & wall-clock savings:** Routing `47.5%` of notes through Level 3 classical ML cut real backend token usage by **`48.1%`** (`6,379 -> 3,309` tokens) and delivered a **`2.23×`** real-hardware wall-clock speedup (`45.39 s -> 20.38 s`) with `0 MiB` VRAM overhead.
3. **Production runtime wiring:** `WorkerRuntime::process_next_task_with_pre_dispatch_hook` now evaluates the configured `NaiveBayesTextClassifier` before invoking any LLM backend, recording `classical_nb:<name>:v<ver>:<digest12>` as the backend ID with `0` tokens on fast-path hits and seamlessly falling through to the LLM backend (or `NoLlmInferenceBackend` in LLM-offline mode) when confidence is below threshold.
