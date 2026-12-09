# Independent Implementation Audit of Commit `22f1a9c` (Evolution Phases E0–E7)

**Audited Commit:** `22f1a9c` (`main`) | **Date:** `2026-12-09` | **Auditor:** Antigravity (independent code & runtime verification).

## Executive Verdict

Prior commit `22f1a9c` implemented clean, well-tested **building blocks** across SQLite migrations `0012`–`0013`, `crates/memory/src/evolution*.rs`, `crates/engineering/src/{self_rewrite,staged_upgrade}.rs`, and `/dashboard/evolution`. However, an independent audit of the actual call graphs confirms that **several core evolution capabilities were implemented as standalone tested components rather than wired into the live runtime loop**.

Specifically:
1. **Experience Reservoir (`E1`)** was **disconnected from the task engine**: `complete_task_with_evidence`, `fail_task`, and `report_ambiguous_effect` did not automatically write to `experience_episodes`; tests called `POST /v1/evolution/episodes` manually.
2. **Dream Engine (`E2`)** required caller-supplied `proposed_claim` and `requested_source_refs` rather than autonomously reading recorded episodes, clustering faults, or invoking local inference.
3. **Prompt/Skill Evolution (`E3`)** stored active candidates in `evolution_candidates`, but no runtime/worker path read `active` prompt/skill candidates back into subsequent execution.
4. **Phase E4 (Optimization & Dream Overhead)** had hardware benchmarks for `4B`/`9B`/`27B` and a Strata/Qwen4 capacity audit, but lacked a dedicated **dream-overhead benchmark** (`docs/benchmarks/dream-overhead.md`).
5. **Phases E5, E6, E7** (`cluster_faults_and_diagnose`, `evaluate_isolated_source_patch`, `stage_and_activate_release`) were standalone tested Rust functions in `crates/engineering` not reachable through `ControllerService` or `/dashboard/evolution`.
6. **Release Gate Honesty (`verify-release`)** returned exit code `0` on `6/7 PASS, 1/7 OPEN`, risking false-green automation.

---

## Phase-by-Phase Classification Table (`22f1a9c`)

| Phase | Requirement | Honest Status at `22f1a9c` | Actual Evidence / Gap | Immediate Integration Action |
| --- | --- | --- | --- | --- |
| **E0** | Readiness, harness, baseline, threat model | **Fully implemented and integrated** | `just doctor/check/inventory/test-all` (`92/92` pass), live Pi+workstation deployed (`f2d92ba`), controlled restart drill (`658.8ms`). **Gap:** `verify-release` returned exit `0` with 1 open gate. | Fix `verify-release` to return exit `2` whenever any gate is `open`. |
| **E1** | Automatic experience collection | **Implemented but disconnected from runtime** | `experience_episodes` table + dedupe + deletion invalidation exist in `crates/memory/src/evolution.rs`, but task completion/failure/ambiguous paths did not auto-record episodes. | Wire automatic idempotent episode capture directly into `DurableStore` task completion, failure, and ambiguous-effect commits. |
| **E2** | Autonomous Dream Engine | **Partially implemented (verified only using synthetic fixtures)** | Micro dream enforced pause/scope/budget/injection/cancel, but required manual claim/refs; no autonomous episode scan or real local-model dream run. | Add autonomous episode-driven `run_autonomous_micro_dream` + run real local-model smoke against `127.0.0.1:18083` (`4B` CPU, `0 MiB` VRAM). |
| **E3** | Prompt/Skill discovery, held-out eval & active use | **Implemented but disconnected from runtime** | Versioned candidates, `EVO-T16/T18/T25/T26/T27` gates, and rollback worked via API, but active candidates were not queried/consumed by runtime workflows and no Gen 0–3 loop existed. | Add `get_active_evolution_candidate` + `/v1/evolution/active/{kind}/{scope}/{name}` + wire into Evolution Center & Gen 0–3 E2E test. |
| **E4** | Autonomous optimization & dream overhead | **Partially implemented** | `4B`/`9B`/`27B` RTX 4050 benchmarks (`evals/results/baseline-2026-12-09.jsonl`) and Strata/Qwen4 capacity audit (`34e3b19`) exist, but dream-overhead latency/resource benchmark was missing. | Measure and publish `docs/benchmarks/dream-overhead.md` (no-dream vs deterministic micro-dream vs real local-model dream). |
| **E5** | Self-healing fault clustering | **Implemented but disconnected from runtime** | `cluster_faults_and_diagnose` existed in `crates/engineering/src/self_rewrite.rs`, not wired to `experience_episodes` or `/v1/evolution/faults` or `/dashboard/evolution`. | Wire `ControllerService::diagnose_runtime_faults` -> `GET /v1/evolution/faults` + render live fault clusters in `/dashboard/evolution`. |
| **E6** | Controlled source self-rewriting (`bwrap`) | **Verified only using synthetic fixtures** | Real `bwrap --unshare-net --clearenv` isolation, protected-path denial, sentinel check, timeout kill, and fabricated-claim detection passed on synthetic pure-function fixture (`EVO-T19..T24`). Live autonomous production source mutation remains intentionally disabled until E8. | Keep isolated & disabled for live production; expose audited status clearly in Evolution Center. |
| **E7** | Staged self-upgrade & rollback | **Verified only using synthetic fixtures** | `stage_and_activate_release`, encrypted pre-upgrade backup gate, power-loss recovery (`EVO-T29`), regression rollback (`EVO-T30`), and unsafe downgrade block (`EVO-T31`) verified in `tests/evolution_staged_upgrade_e7.rs`. | Keep staged behind owner authorization; link runbook and live Pi pre-deploy checklist. |
| **E8** | Production qualification (24h Pi soak + rollout) | **Blocked by hardware / time gate** | Live Pi soak is at `24+` samples (`cognitive-pi-soak.timer`), earliest 24h sign-off `2026-12-10 03:10 CST`. Schema v13 rollout awaits owner authorization after soak completion. | Enforce non-zero exit code on `just verify-release` until 7/7 gates pass. |
