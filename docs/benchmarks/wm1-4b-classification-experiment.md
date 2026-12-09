# WM1 Real-Hardware Experiment: Diagnosing & Resolving the `4B` Classification Failure (`T-108`–`T-110`)

- **Date:** 2026-12-09
- **Host:** Ubuntu 26.04.1 LTS Desktop (`Acer Nitro ANV15-41`, AMD Ryzen 5 7535HS 6c/12t)
- **Live Inference Endpoint:** `http://127.0.0.1:18083/v1/chat/completions` (`bonsai-llama-fallback-18083.service`, `ternary-bonsai-2-4b-ptq1_0`, CPU-only, **`0 MiB` VRAM overhead**, zero impact on live `8080` or Pi 4B)
- **Dataset:** `evals/classification_100.json` (**`40`-example independent `held_out` partition**: `12 project`, `12 reminder`, `12 other`, `4 abstain`, including misleading-keyword items)
- **Token Accounting:** **100% real backend-reported `usage.{prompt_tokens, completion_tokens}`**
- **Reproducible Command:** `just bench-wm1-4b` (`examples/bench_wm1_4b_classification.rs`, `--release --offline`)
- **Raw Machine-Readable Evidence:** `var/audit-evolution/wm1-4b-classification-experiment.json`

---

## Key Scientific Result

**The `4B` collapse in `T-107` was caused primarily by an underspecified system prompt — NOT a hard `4B` semantic capacity ceiling.**
Adding explicit operational class definitions + strict JSON (`Config B`) raised the exact same `Ternary-Bonsai-2-4B-PTQ1_0` CPU model from **`35.0%` (`0.192` macro-F1)** to **`92.5%` (`0.877` macro-F1)** — a **`+57.5 pp`** accuracy jump with **`100%` recall on both `project` (`12/12`) and `reminder` (`12/12`)** and **`91.7%` on `other` (`11/12`)**, at **`0 MiB` VRAM**!

---

## Held-Out Comparison (`n = 40`, Real `4B` CPU Inference)

| Configuration | Accuracy | Macro-F1 | `project` Recall | `reminder` Recall | `other` Recall | `abstain` Recall | Real Tokens (P + C) | Wall Time | Independent Eval |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| **A:** Existing Terse `4B` Baseline | `14/40` (`35.0%`) | `0.192` | `16.7%` (`2/12`) | `100.0%` (`12/12`) | `0.0%` (`0/12`) | `0.0%` (`0/4`) | `1,981 + 80 = 2,061` | `40.63 s` | Baseline |
| **B:** Explicit Class Defs + Strict JSON | **`37/40` (`92.5%`)** | **`0.877`** | **`100.0%` (`12/12`)** | **`100.0%` (`12/12`)** | **`91.7%` (`11/12`)** | `50.0%` (`2/4`) | `4,981 + 363 = 5,344` | `59.12 s` | **`pass`** (`becda28b...`) |
| **C:** Few-Shot Counterexamples + JSON | `28/40` (`70.0%`) | `0.557` | `91.7%` (`11/12`) | `66.7%` (`8/12`) | `75.0%` (`9/12`) | `0.0%` (`0/4`) | `5,061 + 245 = 5,306` | `52.80 s` | `pass` (`7d927410...`) |
| **F:** Hybrid Abstain + Few-Shot `4B` | `32/40` (`80.0%`) | `0.838` | `91.7%` (`11/12`) | `66.7%` (`8/12`) | `75.0%` (`9/12`) | **`100.0%` (`4/4`)** | `4,591 + 221 = 4,812` | `45.51 s` | `pass` (`1bd87218...`) |

---

## Autonomous Failure -> Dream Engine Diagnosis (`§3`)

1. Four real `Config A` misclassifications were persisted as `failed` `experience_episodes` in SQLite (`ep-56f4a5506c38cbbf`, `ep-7006f7b30c3ab04e`, `ep-16f1fb985bfcf245`, `ep-744b89013bd2b710`).
2. `execute_deep_dream_http` ran a real `4B` `DRM-04` Deep Dream over those 4 episodes (`270` prompt / `154` completion tokens), returning valid structured JSON citing all 4 episode IDs:
   > *"The Deep Dream Processor frequently misclassifies project-related tasks and natural language descriptions as 'reminder' entries."*
3. **Honest Finding on Config C vs. B:** Few-shot examples *without* explicit class definitions (`Config C`, `70.0%`) actually underperformed explicit class definitions (`Config B`, `92.5%`) because `4B` over-generalized the `"project"` counterexample onto `4/12` reminders (`reminder` recall dropped to `66.7%`). Pairing `Config B` with `Config F`'s deterministic ambiguity abstention is the clear next candidate (`Config B+F`) without needing to touch the live production model yet.

---

## Honest Limitations

- Live production `8080` (`27B` CUDA) and `cognitive-worker.service` were NOT modified or interrupted; isolated `9B` comparison (`Config D`) remains optional in a maintenance window when GPU VRAM is freed.
- Candidate prompt `Config B` (`becda28b8e52...`) remains staged/unelevated in production until owner authorization (`MC9`).
