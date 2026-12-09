# Fresh Protected 30-Note `4B` Generalization Eval & `WM4`/`WM7`/`WM8` Integration (`T-118`–`T-121`)

- **Date:** 2026-12-09
- **Host:** Ubuntu 26.04.1 LTS Desktop (`Acer Nitro ANV15-41`, AMD Ryzen 5 7535HS 6c/12t)
- **Live Inference Endpoint:** `http://127.0.0.1:18083/v1/chat/completions` (`bonsai-llama-fallback-18083.service`, `ternary-bonsai-2-4b-ptq1_0`, CPU-only, **`0 MiB` VRAM overhead**, zero impact on live `8080` or Pi 4B)
- **Fresh Protected Dataset:** `evals/classification_fresh_30.json` (**`30` brand-new unseen notes**, zero overlap with `classification_100.json`: `10 project`, `10 reminder`, `8 other`, `2 abstain`, including misleading keywords like *"Refactor the reminder notification daemon..."* and *"Remember how peaceful the mountain lake looked..."*)
- **Token Accounting:** **100% real backend-reported `usage.{prompt_tokens, completion_tokens}`**
- **Reproducible Command:** `just bench-ci-fresh-4b` (`examples/bench_ci_fresh_4b.rs`, `--release --offline`)
- **Raw Machine-Readable Evidence:** `var/audit-evolution/ci-fresh-4b-eval.json`

---

## Fresh Protected Generalization Results (`n = 30`, Real `4B` CPU Inference)

| Configuration | Origin (`§23`) | Accuracy | Macro-F1 | `project` | `reminder` | `other` | `abstain` | Real Tokens (P + C) | Wall Time |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **A:** Terse `4B` Baseline | `baseline` | `11/30` (`36.7%`) | `0.177` | `10.0%` | `100.0%` | `0.0%` | `0.0%` | `1,478 + 60 = 1,538` | `30.54 s` |
| **B:** Explicit Class Defs + Strict JSON | `human_designed_prompt` | **`30/30` (`100.0%`)** | **`1.000`** | **`100.0%`** | **`100.0%`** | **`100.0%`** | **`100.0%`** | `3,728 + 262 = 3,990` | `40.61 s` |
| **B+F:** Explicit Class Defs + Hybrid Abstain | `human_designed_hybrid` | **`30/30` (`100.0%`)** | **`1.000`** | **`100.0%`** | **`100.0%`** | **`100.0%`** | **`100.0%`** | **`3,494 + 246 = 3,740`** | **`38.57 s`** |

### Key Conclusions & Honest Provenance
- **Zero-Overlap Generalization Confirmed:** On 30 completely unseen notes, `Config B` and `Config B+F` achieved **`30/30` (`100.0%`, `1.000` macro-F1)** vs. `11/30` (`36.7%`) for the terse baseline — proving the `WM1` improvement (`35.0% -> 92.5%`) generalizes cleanly without overfitting `classification_100.json`.
- **Token & Latency Savings of `B+F` over `B`:** Adding deterministic ambiguity abstention saved `250` real tokens (`3,990 -> 3,740`) and `2.05 s` while preserving `100%` accuracy.
- **Honest Origin Attribution (`§23`):** `Config B` and `Config B+F` are explicitly recorded as `human_designed_prompt` and `human_designed_hybrid` (informed by the real `4B` `DRM-04` Deep Dream failure diagnosis in `WM1`), not autonomously synthesized prompts.
- **Production Status:** Live `8080` (`27B` CUDA), `cognitive-worker.service`, and Pi 4B (`bb6dd39`, schema v13) remain untouched pending 24h soak completion (`2026-12-10 03:10 CST`) and owner authorization.
