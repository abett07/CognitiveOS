# Real-Hardware Metacognitive Routing, Calibration & Strategy Evolution Benchmark — MC6–MC8 (`T-097`–`T-100`)

- **Date:** 2026-12-09
- **Host:** Ubuntu 26.04.1 LTS Desktop (`Acer Nitro ANV15-41`, AMD Ryzen 5 7535HS 6c/12t)
- **Live Inference Endpoint:** `http://127.0.0.1:18083/v1/chat/completions` (`bonsai-llama-fallback-18083.service`, `ternary-bonsai-2-4b-ptq1_0`, CPU-only, **`0 MiB` VRAM overhead**, zero impact on live `8080` 27B server or Pi 4B)
- **Reproducible Command:** `just bench-metacognition-live` (`examples/bench_metacognition_live.rs`, `--release --offline`)
- **Raw Machine-Readable Evidence:** `var/audit-evolution/metacognition-mc6-mc8-live.json`

---

## Baseline vs. Metacognitive Router (`WorkerRuntime`, 6 Labeled Notes)

| Metric | Baseline (All-LLM `4B` CPU) | Candidate (Metacognitive Router `System 0 + System 1`) | Delta / Improvement |
| --- | ---: | ---: | ---: |
| **Dataset Size** | `6` (`3` tagged + `3` untagged) | `6` (`3` tagged + `3` untagged) | Identical inputs |
| **Verified Accuracy** | **`100.0%` (`6/6`)** | **`100.0%` (`6/6`)** | `0.0%` regression |
| **Mean End-to-End Latency** | **`1,340.24 ms`** | **`536.00 ms`** | **`2.50×` speedup** |
| **Per-Task Latencies** | `2126.33`, `1613.95`, `1126.43`, `1092.85`, `1094.82`, `987.05 ms` | `1.88`, `2.16`, `1.99 ms` (Sys 0) + `1095.17`, `1124.42`, `990.39 ms` (Sys 1) | `~550×` on Sys 0 tasks |
| **Estimated Mean Tokens / Task** | `120.0` | **`60.0`** | **`-50.0%` LLM calls & tokens** |
| **VRAM Overhead** | `0 MiB` | **`0 MiB`** | `0 MiB` |

---

## Empirical Calibration (`MC6`), Strategy Evaluation (`MC7`) & Meta-Audit (`MC8`)

- **Empirical Calibration (`metacognitive_records` SQLite v14):**
  - `sample_size = 6`
  - **Brier Score:** **`0.0200`**
  - **Expected Calibration Error (ECE, 5 bins):** **`0.1050`**
- **Independent Strategy Evaluation (`meval-2ea0357185993ecf`):**
  - **Verdict:** **`pass`** (*"candidate improved/preserved accuracy (1.000 vs 1.000) with tokens (60.0 vs 120.0)"*)
  - **Artifact Digest:** `b575cd2fd7a55493a9210f13b91513f26d34f95148857e15d9765b00459c737e`
  - **Trusted Criteria SHA-256:** `2d8a8fa4a7d0131e53289466751596b156607020ebeddbc3735560376e66e610`

---

## Honest Limitations & Production Qualification (`MC9`)

- Sample size (`n = 6`) demonstrates end-to-end calibration math, SQLite persistence, and real-hardware latency/token savings on a bounded mix (50% System 0 eligible); broader multi-domain labeled datasets (`n >= 50`) are recommended before generalizing Brier/ECE estimates across task categories.
- Schema **v14** (`migrations/0014_metacognition_memory.sql`) is verified offline and on isolated loopback HTTP; live Pi 4B remains on schema **v13** (`bb6dd39`) until the 24h Pi soak window completes (`2026-12-10 03:10 CST`) and the owner authorizes rollout (`MC9`).
