# MA4 Classical Machine Learning vs. Local `4B` LLM Benchmark (`T-135`–`T-138`)

- **Date:** 2026-12-09
- **Model:** Pure-Rust `NaiveBayesTextClassifier` (`crates/cognition/src/classical_ml.rs`, unigram+bigram features, Laplace smoothing, confidence `>= 0.55`, margin `>= 0.15`, **zero external crates**)
- **Training Data:** Strictly `dev` + `val` (`n = 60`) of `evals/classification_100.json` (zero overlap with `held_out` or `classification_di1_protected_40.json`)
- **Training Cost & Footprint:** **`493.22 µs`** train time, **`938`** vocab features, **`13,943` bytes** serialized JSON, **`0` LLM tokens**, **`0 MiB` VRAM**
- **Reproducible Command:** `just bench-ma4-classical` (`examples/bench_ma4_classical_vs_llm.rs`, `--release --offline`)
- **Raw Machine-Readable Evidence:** `var/audit-evolution/ma4-classical-vs-4b.json`

---

## Head-to-Head Comparison on Protected 40-Note Set (`classification_di1_protected_40.json`, `n = 40`)

| Strategy | Accuracy | Macro-F1 | Selective Coverage | Selective Risk (on Answered) | Mean Latency / Note | Real LLM Tokens | VRAM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Level 3: Pure-Rust Naive Bayes (`n=60` train)** | `29/40` (`72.5%`) | `0.719` | **`47.5%` (`19/40`)** | **`0.000` (`19/19` exact!)** | **`5.86 µs`** | **`0`** | **`0 MiB`** |
| **Level 4: `4B` Terse Baseline** | `11/40` (`27.5%`) | `0.144` | `100.0%` | `0.725` | `1,000.3 ms` | `2,047` | `0 MiB` |
| **Level 4: `4B` Model-Generated v1 (`DI1`)** | **`36/40` (`90.0%`)** | **`0.896`** | `85.0%` | `0.059` | `1,134.8 ms` | `6,379` | `0 MiB` |

---

## Honest Limitations & Hybrid Routing Takeaway (`§8`, `§14`)

1. **High-Precision Level 3 Fast-Path:** On `classification_di1_protected_40.json`, Naive Bayes answered `47.5%` of notes in **`5.86 µs`** (`~193,000×` faster than `4B` CPU) with **`0.0%` error (`19/19` correct)** and `0` LLM tokens — making it an ideal Level 3 filter before escalating uncertain cases to Level 4/5 LLMs.
2. **Sparse-Vocabulary Limit (`n = 60`):** On the more lexically diverse `classification_100.json` `held_out` set (`n = 40`), standalone Naive Bayes abstained heavily (`coverage = 32.5%`, overall `15/40 = 37.5%`, selective risk `15.4%`), confirming that with only 60 training notes it must escalate abstained/uncertain notes to a local LLM rather than running standalone on unfamiliar vocabulary.
