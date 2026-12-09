# Independent Audit: 100-Task Benchmark (`evals/metacognition_100.json`) & Unified Cognitive Architecture (`96ac486`)

- **Date:** 2026-12-09
- **Audited Commit:** `96ac486` (`main`)
- **Purpose:** Brutally honest inspection of `evals/metacognition_100.json`, `examples/bench_intelligence_100.rs`, `var/audit-evolution/intelligence-100-benchmark.json`, and all cognitive subsystems (§2, §5, §13).

---

## 1. Critical Findings on the Existing 100-Task Benchmark (`§5`)

The `100/100` score reported for Configs D–E in `docs/benchmarks/intelligence-100-mc2-mc5.md` **MUST NOT be cited as proof of general intelligence**. Independent inspection reveals four concrete methodological defects:

1. **Simulated / Predetermined Outcomes (No Real LLM Inference):**
   - In `examples/bench_intelligence_100.rs`, Configs A & B determined `ok` via a hardcoded `matches!(kind, "ambiguous" | "unanswerable" | ...)` rule rather than running any model. Configs C–E likewise assumed `100%` accuracy on every standard/complex task routed to a model.
2. **Circular Routing Leakage:**
   - The dataset generator crafted prompts (`"[reminder] Task ..."`, `"Multi-step architecture trade-off analysis ..."`, `"Predict tomorrow's exact lottery numbers ..."`) that directly mirrored the exact keyword checks inside `assess_task()`, guaranteeing perfect routing classification.
3. **Estimated Token Counts:**
   - All token metrics (`180`, `120`, `320`) were hardcoded constants, not real backend `usage.{prompt_tokens, completion_tokens}` counters.
4. **Legitimate Regression Value Only:**
   - `bench_intelligence_100.rs` is retained strictly as a **deterministic control-flow regression check** verifying that MC2–MC8 Rust logic executes cleanly across 20 task categories; genuine model evaluation requires unseen prompts and real backend token counters (implemented in `examples/bench_real_cognitive_e2e.rs`).

---

## 2. Security & Evaluation Integrity Defect Found (`DEF-009`, §8 & §13)

- **Defect (`DEF-009`):** `POST /v1/evolution/metacognition/record` (`crates/api/src/workspace_api.rs`) previously accepted `verified_correct: true` from any authenticated HTTP caller without checking whether `task_id` actually exists in `tasks` with `status = 'completed'`. A buggy or compromised client could therefore inject forged `verified_correct: true` telemetry into `metacognitive_records` and skew empirical calibration or historical strategy selection.
- **Root-Cause Fix (Implemented in `T-105`):** Added `record_verified_metacognitive_outcome_checked` in `crates/memory/src/metacognition_store.rs` and wired `POST /v1/evolution/metacognition/record` to reject (`403 PolicyDenied: forged_verified_outcome_denied`) any request claiming `verified_correct: true` unless `task_id` is genuinely `completed` in SQLite `tasks`.

---

## 3. Subsystem Integration Audit (`§2`)

| Subsystem | Implemented | Connected to Production Path | Independently Evaluated | Real Hardware Tested | Enabled on Live Pi (v13) |
| --- | --- | --- | --- | --- | --- |
| **Durable Task Engine & Policy (`crates/{controller,worker,policy}`)** | Yes | Yes | Yes | Yes (Pi 4B + RTX 4050) | **Yes** |
| **Inference Pool & Failover (`crates/inference`)** | Yes | Yes (`27B` CUDA + `4B` CPU) | Yes | Yes (live failover verified) | **Yes** |
| **Memory & Scoped FTS5 (`crates/memory`)** | Yes | Yes | Yes | Yes (Pi ext4) | **Yes** |
| **Experience Reservoir & Dream Engine (`DRM-01..11`)** | Yes | Yes (`complete_verified`, `run_standing_scheduler`, `execute_deep_dream_http`) | Yes (`tests/dream_*`) | Yes (`4B` CPU `DRM-04`) | Paused by default (`evolution_paused=true`) |
| **Active Learned Skill Consumption (`WorkerRuntime`)** | Yes | Yes (`0` LLM calls, exact digest trace) | Yes (`689.5×` on `4B` CPU) | Yes (`127.0.0.1:18083`) | Pending v14 / owner opt-in |
| **Metacognition Kernel (`MC1`–`MC5`)** | Yes | Yes (`with_metacognitive_control` in `WorkerRuntime`) | Yes (`metacognition_mc0..mc8`) | Yes (`4B` CPU ablation) | Pending v14 (`MC9`) |
| **Metacognitive Store & Meta-Audit (`MC6`–`MC8`, v14)** | Yes | Yes (`complete_verified` + `/v1/evolution/metacognition` + `/dashboard/evolution`) | Yes (`DEF-009` fixed) | Yes (workstation isolated) | Pending v14 (`MC9`) |
| **Self-Rewrite (`E6`) & Staged Upgrade (`E7`)** | Yes | Standalone CLI/library + real `bwrap` | Yes (`evolution_self_rewrite_e5_e6`, `e7`) | Workstation `bwrap` only | Disabled by default |
| **24-Hour Pi Soak Gate (`MC9`)** | Active | Live `cognitive-pi-soak.timer` | **OPEN** (exits `2`) | Collecting on Pi 4B | Earliest completion `2026-12-10 03:10 CST` |
