# MA2–MA3 Benchmark — Real 4B vs 9B vs Naive Bayes vs Hybrid Cross-Model Evaluation & Prompt Transfer

- **Date:** 2026-12-09
- **Dataset:** `evals/classification_di1_protected_40.json` (balanced `n = 12` slice: first `3` notes per class — `DI1-11`, `DI1-12`, `DI1-13` (`reminder`); `DI1-01`, `DI1-02`, `DI1-03` (`project`); `DI1-21`, `DI1-22`, `DI1-23` (`other`); `DI1-31`, `DI1-32`, `DI1-33` (`abstain`))
- **Backends Evaluated (all `0 MiB` VRAM overhead, CPU-only):**
  - `NoLlm`: `NoLlmInferenceBackend` (typed `PolicyDenied(no_llm_mode_active)` refusal, `0` tokens)
  - `Level3_NaiveBayes`: `NaiveBayesTextClassifier` (`note_nb_dev40_v1`, digest `005b44796f2ba9c3b626b0a74de122c31f4555d6d9c437d5118b57cae70f5ebb`, trained on `evals/classification_100.json` `dev` split `n = 40`, `0` tokens)
  - `4B` CPU: `http://127.0.0.1:18083/v1/chat/completions` (`ternary-bonsai-2-4b-ptq1_0`)
  - `9B` CPU: isolated temporary `http://127.0.0.1:18084/v1/chat/completions` (`ternary-bonsai-2-9b-ptq1_0`, `--device none -ngl 0 -c 2048 -np 1 -t 6`, terminated immediately after run)
  - `Hybrid_NB_to_9B`: Level 3 Naive Bayes `>= 0.78` confidence fast-path -> `9B` CPU (`DI1` `model_generated_v1` prompt) escalation
- **Benchmark Harness:** `examples/bench_ma2_cross_model_4b_9b.rs`
- **Raw Evidence:** `var/audit-evolution/ma2-cross-model-4b-9b.json` (real backend `usage` counters)

## Measured Scorecard (`ModelAgnosticScorecard::rank_by_verified_efficiency`, `n = 12`)

| Rank | Configuration (`backend_id`) | Backend Kind | LLM-Independent | LLM Calls | Verified Accuracy | Macro-F1 | Real Tokens (Prompt + Completion) | Total Latency | Mean Latency | VRAM Overhead |
|---:|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| **1** | **`Level4_4B_CPU_DI1`** | `local_llm_cpu` | `false` | `12` | **`100.0%` (`12/12`)** | **`1.000`** | `1,918` (`1,888` + `30`) | `12,966.81 ms` | `1,080.57 ms` | `0 MiB` |
| **2** | **`Hybrid_NB_to_9B`** | `hybrid_classical_llm` | `false` | `7` (`5/12` fast-path) | **`83.3%` (`10/12`)** | **`0.804`** | **`1,100`** (`1,084` + `16`) | `14,452.09 ms` | `1,204.34 ms` | `0 MiB` |
| **3** | **`Level4_9B_CPU_Transfer_DI1`** | `local_llm_cpu` | `false` | `12` | `83.3%` (`10/12`) | `0.804` | `1,914` (`1,888` + `26`) | `31,229.85 ms` | `2,602.49 ms` | `0 MiB` |
| **4** | **`Level3_NaiveBayes`** | `classical_ml` | `true` | `0` | `75.0%` (`9/12`) | `0.727` | **`0`** (`0` + `0`) | **`0.12 ms`** | **`0.010 ms`** | `0 MiB` |
| **5** | **`Level4_9B_CPU_Baseline`** | `local_llm_cpu` | `false` | `12` | `66.7%` (`8/12`) | `0.575` | `580` (`556` + `24`) | `22,862.41 ms` | `1,905.20 ms` | `0 MiB` |
| **6** | **`NoLlm`** | `no_llm` | `true` | `0` (`12/12` refusals) | `0.0%` (`0/12`) | `0.000` | `0` (`0` + `0`) | `0.00 ms` | `0.000 ms` | `0 MiB` |

## Cross-Model Prompt Transfer Audit (`MA3`: `4B` `DI1` Prompt -> `9B`)

| Field | Measured Value |
|---|---|
| Source Model (`source_model_id`) | `ternary-bonsai-2-4b-ptq1_0` |
| Source Candidate (`candidate_id`) | `di1-model-generated-v1-4b` (digest `b490e79ca777c2dd2ceb09be61933b3d74be9f12eec2309c5384636f3f0ea871`) |
| Target Model (`target_model_id`) | `ternary-bonsai-2-9b-ptq1_0` |
| Direct Cross-Model Promotion Denied | `true` (`ContractError::PolicyDenied` without target-bound registration) |
| Source Verified Accuracy (`4B`) | `1.000` (`12/12`, Macro-F1 `1.000`) |
| Target Baseline Accuracy (`9B` terse prompt) | `0.667` (`8/12`, Macro-F1 `0.575`) |
| Target Transfer Accuracy (`9B` + `4B` `DI1` prompt) | `0.833` (`10/12`, Macro-F1 `0.804`) |
| Minimum Acceptable Transfer Accuracy | `0.800` |
| Independent Eval Passed (`independent_eval_passed`) | `true` |
| Transfer Verdict (`verdict`) | **`approved`** |
| Promoted Target Candidate | `di1-model-generated-v1-9b-transfer` (digest `4535dbd56c80e3a031c2357cdbb9ed8f4043a10958ee5f6b06246514315eb3f4`, `rollback_from_id = "baseline-terse-9b"`) |

## Key Findings

1. **Prompt transfer works but is not model-invariant (`MA3` validated):** Transferring `4B`'s `DI1` `model_generated_v1` prompt to `9B` lifted `9B` accuracy by **`+16.6 pp`** (`66.7% -> 83.3%`) and Macro-F1 by **`+0.229`** (`0.575 -> 0.804`), clearing the `0.80` independent transfer gate (`verdict = "approved"`). However, `9B` (`83.3%`, `2,602.49 ms/note`) still trailed `4B` (`100.0%`, `1,080.57 ms/note`) on the prompt evolved specifically for `4B` — confirming that larger parameter count does not automatically outperform a smaller model with a model-tuned prompt.
2. **Classical Level 3 ML beats unoptimized 9B LLM:** `Level3_NaiveBayes` achieved **`75.0%`** (`9/12`, Macro-F1 `0.727`) in **`0.12 ms`** total with **`0` tokens**, outperforming `Level4_9B_CPU_Baseline` (`66.7%`, Macro-F1 `0.575`, `580` tokens, `22,862.41 ms`) on both accuracy and latency (`~190,500×` faster).
3. **Hybrid routing cuts 9B cost & latency with zero accuracy loss:** `Hybrid_NB_to_9B` resolved **`5/12` (`41.7%`)** of notes locally via Naive Bayes at `>= 0.78` confidence, preserving the exact **`83.3%`** (`10/12`, Macro-F1 `0.804`) accuracy of full `9B` `Transfer_DI1` while cutting real backend tokens by **`42.5%`** (`1,914 -> 1,100`) and speeding up wall-clock latency by **`2.16×`** (`31,229.85 ms -> 14,452.09 ms`) at **`0 MiB` VRAM overhead**.
4. **LLM-offline safety preserved:** `NoLlm` deterministically returned typed `PolicyDenied(no_llm_mode_active)` refusals on all `12/12` notes with `0` tokens and `0.00 ms` latency.
