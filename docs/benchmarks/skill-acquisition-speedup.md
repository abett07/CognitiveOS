# Real-Hardware `DRM-04` Deep Dream & Autonomous Skill-Acquisition Speedup Benchmark (`T-094`)

- **Date:** 2026-12-09
- **Host:** Ubuntu 26.04.1 LTS Desktop (`Acer Nitro ANV15-41`, AMD Ryzen 5 7535HS 6c/12t, `14.0 GiB` usable RAM, RTX 4050 `6141 MiB` VRAM)
- **Live Inference Endpoint:** `http://127.0.0.1:18083/v1/chat/completions` (`bonsai-llama-fallback-18083.service`, `ternary-bonsai-2-4b-ptq1_0`, CPU-only, **`0 MiB` VRAM overhead**, zero impact on live `8080` 27B server or Pi 4B controller)
- **Reproducible Command:** `just bench-skill-speedup` (`examples/bench_dream_and_skill.rs`, compiled `--release --offline`)
- **Raw Machine-Readable Evidence:** `var/audit-evolution/real-dream-and-skill-speedup.json`

---

## End-to-End Hardware Results

### Before vs. After Autonomous Skill Acquisition (`WorkerRuntime::process_next_task`)

| Metric | Phase A: Baseline Local LLM (`ternary-bonsai-2-4b-ptq1_0`) | Phase D: Active Learned Skill (`fast_note_classifier:v1`) | Delta / Improvement |
| --- | ---: | ---: | ---: |
| **Tasks Executed** | `3` | `3` | Same production `WorkerRuntime` |
| **Task 1 Latency** | `2,211.89 ms` | `1.78 ms` | `1,242.6×` faster |
| **Task 2 Latency** | `1,236.35 ms` | `2.85 ms` | `433.8×` faster |
| **Task 3 Latency** | `1,233.79 ms` | `2.16 ms` | `571.2×` faster |
| **Mean End-to-End Latency** | **`1,560.68 ms`** | **`2.26 ms`** | **`689.5×` speedup** |
| **LLM Inference Calls** | `3` | **`0`** | **`-100%`** |
| **LLM Tokens Consumed** | Real 4B CPU inference | **`0`** | **`-100%`** |
| **VRAM Overhead** | `0 MiB` (CPU fallback) | **`0 MiB`** | `0 MiB` |
| **Recorded Backend Trace (`GoalSummary.backend_id`)** | `llama_http:ternary-bonsai-2-4b-ptq1_0` | `learned_skill:fast_note_classifier:v1:28e25f46e564` | Exact skill version + 12-char SHA-256 digest |

---

## Full 4-Phase Autonomous Learning Lifecycle Evidence

1. **Phase A — Baseline LLM Execution & Automatic Experience Capture:**
   - Ran 3 synthetic note-classification goals through `ControllerService` + `WorkerRuntime::process_next_task` against the live local `4B` CPU inference server (`127.0.0.1:18083`).
   - All 3 tasks completed via `llama_http:ternary-bonsai-2-4b-ptq1_0` (`2211.89 ms`, `1236.35 ms`, `1233.79 ms`; mean `1560.68 ms`).
   - `ControllerService::complete_verified` automatically captured **`3`** deduplicated `experience_episodes` into SQLite without manual episode registration.

2. **Phase B — Real-Model `DRM-04` Deep Dream Reflection:**
   - Dispatched the immutable snapshot of the 3 captured episodes through `execute_deep_dream_http` to `http://127.0.0.1:18083/v1/chat/completions` and validated the structured JSON output through `commit_deep_dream_proposal`.
   - **Latency:** `15,069.39 ms` (`240` prompt tokens, `123` completion tokens, `0 MiB` VRAM).
   - **Evidence Grounding:** `model_cited_valid_snapshot_ids = true` (rejected if empty or citing non-snapshot IDs).
   - **Persisted Proposal:** `prop-14d87cdfc46c3d87` (`status = requires_review`) — *"All three episodes confirm successful task completion via verified artifacts."*

3. **Phase C — Autonomous Skill Discovery (`DRM-10`) & Independent Evaluation:**
   - `discover_skill_candidate_from_episodes` mined the 3 repeated verified episodes (`supporting_episodes_count = 3`) and registered versioned skill candidate `cand-44d3aa20929ea955` (`fast_note_classifier` v1, exact SHA-256 `28e25f46e564324c1e1a5c27a41633d5f0022242ad43101d5330cfc30be4c162`).
   - Independent dev + held-out evaluation returned `eval_verdict = pass`, followed by explicit owner exact-digest approval (`approve_and_promote_candidate`).

4. **Phase D — Active Skill Consumption in Production `WorkerRuntime`:**
   - Configured `WorkerRuntime` with the promoted `ActiveLearnedSkill` and executed 3 new note-classification goals through the identical `process_next_task` path.
   - Mean latency dropped from **`1,560.68 ms`** to **`2.26 ms`** (**`689.5×` speedup**) with **`0` LLM tokens**, and every SQLite `GoalSummary.backend_id` + verified artifact recorded the exact provenance string `learned_skill:fast_note_classifier:v1:28e25f46e564`.

---

## Scope & Honest Limitations

- The benchmark isolates SQLite storage inside a temporary directory and targets the live local `4B` CPU fallback (`127.0.0.1:18083`), leaving live Pi 4B state, `bonsai-llama-8080.service` (`27B` CUDA), and `cognitive-worker.service` completely untouched.
- Speedup (`689.5×`) compares real `4B` CPU inference (`1560.68 ms` mean) against deterministic keyword-rule skill execution (`2.26 ms` mean including SQLite claim, atomic sandboxed file write, and verification). Against the faster RTX 4050 `9B` Vulkan server (`~414 ms` median), the same `2.26 ms` skill corresponds to `~183×` speedup and `100%` VRAM/token avoidance for eligible repetitive tasks.
- Generalization beyond bounded deterministic note classification requires additional skill templates and held-out datasets evaluated before owner promotion.
