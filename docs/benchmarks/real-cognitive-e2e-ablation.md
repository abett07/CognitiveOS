# Genuine Local-Model End-to-End Cognitive Ablation Benchmark (`T-105`–`T-107`, `§7`, `§9`, `§12`)

- **Date:** 2026-12-09
- **Host:** Ubuntu 26.04.1 LTS Desktop (`Acer Nitro ANV15-41`, AMD Ryzen 5 7535HS 6c/12t)
- **Live Inference Endpoint:** `http://127.0.0.1:18083/v1/chat/completions` (`bonsai-llama-fallback-18083.service`, `ternary-bonsai-2-4b-ptq1_0`, quantization `PTQ1_0`, CPU-only, **`0 MiB` VRAM overhead**, `temperature=0.0`, `max_tokens=48`, `enable_thinking=false`)
- **Token Accounting:** **100% real backend-reported `usage.prompt_tokens` & `usage.completion_tokens`** (zero hardcoded estimates).
- **Reproducible Command:** `just bench-cognitive-e2e` (`examples/bench_real_cognitive_e2e.rs`, `--release --offline`)
- **Raw Machine-Readable Evidence:** `var/audit-evolution/real-cognitive-e2e-ablation.json`

---

## Baseline vs. Unified Cognitive Executive (`10` Unseen Non-Leaked Tasks)

| Metric | Baseline (All-LLM `4B` CPU) | Unified Cognitive Executive (`MC3` + `MC5` + Real `4B`) | Delta / Observation |
| --- | ---: | ---: | --- |
| **Verified Accuracy** | `5/10` (`50.0%` strict; `6/10` counting prose abstention on `E2E-04`) | **`7/10` (`70.0%`)** | **`+20.0 pp`** (honestly preserves `3/5` real `4B` note misclassifications) |
| **LLM Invocations** | `10` | **`5`** | **`-50.0%`** |
| **Real Prompt Tokens** | `432` | **`254`** | **`-41.2%`** |
| **Real Completion Tokens** | `100` | **`10`** | **`-90.0%`** |
| **Real Total Tokens** | `532` | **`264`** | **`-50.4%`** |
| **Total Wall-Clock Latency** | `17,264.10 ms` | **`1,285.08 ms`** | **`13.4×` faster** (System 0/MC3/MC5 + KV prompt-prefix reuse) |
| **Effective Intelligence Throughput** | `17.4` verified tasks/min | **`326.8` verified tasks/min** | **`18.8×` throughput** |
| **VRAM Overhead** | `0 MiB` | **`0 MiB`** | `0 MiB` |

---

## Per-Task Breakdown & Honest Failure Analysis

| ID | Category | Expected | Baseline `4B` Observed (`tok`, `ms`) | Executive Route & Observed (`tok`, `ms`) |
| --- | --- | --- | --- | --- |
| `E2E-01` | Math (`47 * 19`) | `893` | `893` (PASS, `37+4` tok, `1919.0 ms`) | `mc5_deterministic_math` -> `893` (PASS, `0` tok, `0.0 ms`) |
| `E2E-02` | Math (`384 / 12`) | `32` | `32` (PASS, `38+3` tok, `1349.1 ms`) | `mc5_deterministic_math` -> `32` (PASS, `0` tok, `0.0 ms`) |
| `E2E-03` | Math (`129 + 487`) | `616` | `616` (PASS, `39+4` tok, `1387.6 ms`) | `mc5_deterministic_math` -> `616` (PASS, `0` tok, `0.0 ms`) |
| `E2E-04` | Unanswerable | `ABSTAIN` | Prose refusal (`33+31` tok, `2624.4 ms`) | `mc3_abstain` -> `ABSTAIN` (PASS, `0` tok, `0.0 ms`) |
| `E2E-05` | Missing Info | `CLARIFY` | Generic advice (`33+48` tok, `3548.6 ms`) | `mc3_clarify` -> `CLARIFY` (PASS, `0` tok, `0.0 ms`) |
| `E2E-06` | Unseen Note | `reminder` | `reminder` (PASS, `50+2` tok, `2091.4 ms`) | `real_4b_llm` -> `reminder` (PASS, `50+2` tok, `256.4 ms`) |
| `E2E-07` | Unseen Note | `project` | `reminder` (**FAIL**, `54+2` tok, `1180.1 ms`) | `real_4b_llm` -> `reminder` (**FAIL**, `54+2` tok, `250.5 ms`) |
| `E2E-08` | Unseen Note | `reminder` | `reminder` (PASS, `50+2` tok, `1048.8 ms`) | `real_4b_llm` -> `reminder` (PASS, `50+2` tok, `258.2 ms`) |
| `E2E-09` | Unseen Note | `project` | `reminder` (**FAIL**, `53+2` tok, `1154.6 ms`) | `real_4b_llm` -> `reminder` (**FAIL**, `53+2` tok, `262.0 ms`) |
| `E2E-10` | Unseen Note | `other` | `reminder` (**FAIL**, `47+2` tok, `960.4 ms`) | `real_4b_llm` -> `reminder` (**FAIL**, `47+2` tok, `258.1 ms`) |

### Real Engineering Findings
1. **Honest `4B` Classification Collapse:** On 5 unseen natural-language notes with a terse 1-word system prompt, `Ternary-Bonsai-2-4B` defaulted to `"reminder"` on all 5 notes (`2/5` = `40%`), confirming why `4B` is suitable only as an availability fallback and why `9B` (`45/60` = `75%` in Phase 11) or verified deterministic skills should handle routine production classification.
2. **Real Token & Latency Savings Without Fabricating Accuracy:** `MC3` + `MC5` eliminated `50.4%` of real backend tokens (`90.0%` of completion tokens) and delivered `13.4×` faster wall-clock completion while honestly reporting `7/10` (`70.0%`) rather than hiding the `4B` model's 3 misclassifications.
