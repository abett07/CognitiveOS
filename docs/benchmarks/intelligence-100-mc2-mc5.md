# CognitiveOS 100-Task Intelligence Benchmark — Configs A–E (`T-101`–`T-104`, `§14`–`§16`)

- **Date:** 2026-12-09
- **Dataset:** `evals/metacognition_100.json` (`v1.0.0`, **`100` distinct tasks** across **`20` categories**, `5` tasks/category, split `40 dev / 20 val / 40 held_out`)
- **Reproducible Command:** `just bench-intelligence-100` (`examples/bench_intelligence_100.rs`, `--release --offline`)
- **Raw Machine-Readable Evidence:** `var/audit-evolution/intelligence-100-benchmark.json`
- **Evidence Class:** `[Fixture: Deterministic 100-Task Matrix]` (estimated token counts; real-hardware `4B` CPU token/latency numbers are separately reported in [`docs/benchmarks/metacognition-mc6-mc8.md`](metacognition-mc6-mc8.md) and [`docs/benchmarks/skill-acquisition-speedup.md`](skill-acquisition-speedup.md)).

---

## Configuration Comparison (`Configs A`–`E`)

| Configuration | Overall Acc | Held-Out Acc | Model Calls | Est. Tokens / Task | Beneficial / Harmful-Blocked | Brier Score | Selective Risk @ 0.8 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Config A:** Baseline All-LLM | `60/100` (`60%`) | `24/40` (`60%`) | `100` | `180.0` | `0` / `0` | `0.3025` | `0.400` (`cov=1.00`) |
| **Config B:** Deterministic + Skill Reuse | `60/100` (`60%`) | `24/40` (`60%`) | `90` (`-10%`) | `162.0` (`-10.0%`) | `0` / `0` | `0.3003` | `0.400` (`cov=1.00`) |
| **Config C:** MC2–MC4 Adaptive Routing | `90/100` (`90%`) | `36/40` (`90%`) | `65` (`-35%`) | `109.5` (`-39.2%`) | `0` / `0` | `0.0566` | `0.000` (`cov=0.90`) |
| **Config D:** MC2–MC5 + Evidence Correction | `100/100` (`100%`) | `40/40` (`100%`) | `60` (`-40%`) | `103.5` (`-42.5%`) | `10` / `5` | `0.0083` | `0.000` (`cov=1.00`) |
| **Config E:** MC6–MC8 Experience Strategy | **`100/100` (`100%`)** | **`40/40` (`100%`)** | **`55` (`-45%`)** | **`97.5` (`-45.8%`)** | **`10` / `5`** | **`0.0076`** | **`0.000` (`cov=1.00`)** |

---

## Key Diagnostic Takeaways

1. **Deterministic & Skill Reuse Alone (`Config B`)** saves `10%` of model calls on the non-inflated 20-category mix (`10/100` tasks) but does not fix ambiguous, unanswerable, contradictory, unauthorized, long-context, offline, math, or malformed-recovery failures.
2. **MC2–MC4 (`Config C`)** jumps accuracy from `60% -> 90%`, cuts selective risk at `0.8` confidence from `0.400 -> 0.000`, and saves `39.2%` tokens, while honestly leaving `mathematical_task` (`0/5`) and `error_recovery` (`0/5`) unresolved without MC5.
3. **MC5 (`Config D`)** closes `mathematical_task` (`5/5`) via `evaluate_deterministic_arithmetic` and `error_recovery` (`5/5`) via `run_evidence_driven_correction` (`10` beneficial corrections, `5` harmful self-critiques blocked).
4. **MC6–MC8 (`Config E`)** applies experience-learned strategy selection to cut model invocations further (`60 -> 55`, `-45%` vs. baseline) and estimated tokens to `97.5/task` (`-45.8%`).

---

## Honest Limitations

- This 100-task matrix exercises the real Rust `MC2`–`MC8` control, epistemic, EVC, and correction kernels over deterministic outcomes; running all 100 tasks through live `9B`/`27B` GPU inference is a separate hardware run (`MC9`).
- Live Pi 4B remains on schema v13 (`bb6dd39`) until the 24h soak completes (`2026-12-10 03:10 CST`) and the owner authorizes schema v14 deployment (`MC9`).
