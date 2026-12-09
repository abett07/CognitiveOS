# DI0 — Unified Architecture & Acceptance Evidence Matrix (`38291ae`)

- **Date:** 2026-12-09
- **Audited Commit:** `38291ae` (`main`)
- **Purpose:** Reconcile all cognitive subsystems and call sites honestly (§2, §3), explicitly separating production-wired capabilities from kernel-only / test-only functions.

---

## Subsystem & Runtime Call-Site Reconciliation

| Subsystem / Mechanism | Implementation Location | Actual Production Caller | Test Suite | Evidence Class | Live Pi Status (v13) | Remaining Work |
| --- | --- | --- | --- | --- | --- | --- |
| **Durable Task Engine & Policy** | `crates/{controller,worker,policy}` | `cognitive-controller`, `cognitive-worker` | `slice_note_classification`, `p0_security_and_admission` | Live Two-Node Hardware | **Active** | 24h Pi soak (`2026-12-10 03:10 CST`) |
| **Inference Pool & Failover** | `crates/inference/src/lib.rs` | `cognitive-worker` (`8080` -> `18083`) | `hybrid_and_chromium_e2e`, live journald failover | Live Two-Node Hardware | **Active** | Optional owner switch `27B` -> `9B` |
| **Experience Reservoir & Dream Scheduler** | `crates/memory/src/{evolution,dream_router}.rs` | `ControllerService::complete_verified`, `run_standing_scheduler`, `execute_deep_dream_http` | `evolution_dream_e1_e2`, `evolution_dream_cycles`, `dream_intelligence_and_skill_acquisition` | Fixture + Real `4B` CPU | Paused by default (`evolution_paused=true`) | Observation-only opt-in after v15 rollout |
| **Active Learned Skill Consumption** | `crates/worker/src/lib.rs` (`ActiveLearnedSkill`) | `WorkerRuntime::process_next_task` | `dream_intelligence_and_skill_acquisition`, `bench_dream_and_skill` (`689.5×` on `4B` CPU) | Real `4B` CPU | Pending v15 rollout | Wire CLI loader from SQLite active skills |
| **Metacognition Kernel (`MC1`–`MC5`)** | `crates/cognition/src/metacognition.rs` | `WorkerRuntime::with_metacognitive_control` | `metacognition_mc0_mc1`, `metacognition_mc2_mc5`, `bench_metacognition_live` | Fixture + Real `4B` CPU | Pending v15 rollout | Enable opt-in flag in `cognitive-worker` CLI |
| **Trusted Bound Telemetry (`MC6`–`MC8`, `WM2`)** | `crates/memory/src/metacognition_store.rs` | `ControllerService::complete_verified`, `/v1/evolution/metacognition*` | `metacognition_mc6_mc8`, `adversarial_cognitive_eval`, `wm0_wm2_telemetry_and_4b_evolution` | Fixture + Loopback HTTP | Pending v15 rollout | Bind HTTP POST to `TrustedTelemetryBinding` |
| **Temporal World Model & Causal (`WM3`, `WM5`)** | `crates/memory/src/world_model_wm3.rs` | `/v1/evolution/world-model`, `/dashboard/evolution` | `wm3_wm5_world_model_and_causal` | Fixture + Loopback HTTP | Pending v15 rollout | Auto-populate observations from worker heartbeats |
| **Prediction & Counterfactual (`WM6`)** | `crates/cognition/src/world_intelligence.rs` | **Test-only (not yet in controller loop)** | `wm6_wm8_predictive_counterfactual_composition` | Synthetic Fixture Only | Not enabled | Wire pre-task prediction logging into controller |
| **Active Perception, Concepts & Analogy (`WM4`, `WM7`)** | `crates/cognition/src/conceptual_intelligence.rs` | **Test-only (not yet in controller loop)** | `ci_wm4_wm7_wm8_integration` | Synthetic Fixture Only | Not enabled | Persist concepts in SQLite & wire into scheduler (`DI2`–`DI3`) |
| **Compositional Execution (`WM8`)** | `execute_composed_workflow` (`crates/cognition`) | **Test-only (simulated handlers in tests)** | `ci_wm4_wm7_wm8_integration` | Synthetic Fixture Only | Not enabled | Wire real durable task-lease step dispatch (`DI5`) |
| **Self-Rewrite (`E6`) & Staged Upgrade (`E7`)** | `crates/engineering/src/{self_rewrite,staged_upgrade}.rs` | `cogctl engineering-eval` + library | `evolution_self_rewrite_e5_e6`, `evolution_staged_upgrade_e7` | Real `bwrap` Sandbox | Disabled by default | Genuine coding-model repair experiment (`DI8`) |
| **Autonomous Model-Generated Prompt Opt (`DI1`)** | `examples/bench_di1_autonomous_prompt_opt.rs` | Isolated real `4B` CPU experiment | `tests/di1_autonomous_prompt_lifecycle.rs` | Real `4B` CPU (`0 MiB` VRAM) | Isolated experiment | Executed in `T-122`–`T-125` |

---

## Key Gaps Honestly Identified

1. `execute_composed_workflow`, `extract_concept_from_experiences`, `evaluate_analogical_transfer`, and `predict_task_outcome` are currently pure kernel functions exercised by integration tests, **not** yet invoked by the live `cognitive-worker` daemon loop.
2. Live Pi 4B runs schema **v13** (`bb6dd39`) while the repo is at schema **v15** (`38291ae`). Upgrading the Pi remains gated on the 24h soak (`2026-12-10 03:10 CST`) and owner authorization.
3. Previous `4B` prompt wins (`92.5%` on `classification_100`, `100%` on `classification_fresh_30`) were **human-designed**; `DI1` tests whether `4B` itself can autonomously generate an improved non-policy prompt from real failure episodes without ever seeing the protected test set.
