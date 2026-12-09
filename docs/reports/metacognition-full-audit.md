# Metacognitive Implementation & Evidence Audit (`META-T01`–`META-T36`, Baseline `97212d7`)

- **Date:** 2026-12-09
- **Audited Commit:** `97212d7` (`main`)
- **Legend:** `Prod-Integrated` (wired in `WorkerRuntime`/`ControllerService`/`API`), `Kernel-Only` (pure `crates/cognition` function), `Fixture-Verified`, `Live-4B-Verified` (`127.0.0.1:18083`), `Partial/Gap` (needs closure in MC2–MC5 or MC9).

| Case | Status at `97212d7` | Evidence & Honest Classification | Action in Current Slice (`T-101`–`T-104`) |
| --- | --- | --- | --- |
| `META-T01` Trivial task invokes no model | `Prod-Integrated` + `Live-4B-Verified` | `WorkerRuntime::process_next_task`, `metacognition_mc0_mc1`, `bench_metacognition_live` (`0` tokens, `1.88–2.16 ms`) | Verified across 100-task suite |
| `META-T02` Straightforward task uses light model | `Prod-Integrated` + `Live-4B-Verified` | `WorkerRuntime::process_next_task`, `bench_metacognition_live` (`llama_http:ternary-bonsai-2-4b-ptq1_0`) | Verified across 100-task suite |
| `META-T03` Difficult task escalates only when justified | `Prod-Integrated` + `Fixture-Verified` | `with_escalated_backend` in `WorkerRuntime`; lacked explicit EVC check | **Closed:** Added `evaluate_expected_value_of_computation` (`MC4`) |
| `META-T04`–`T06` Missing info / unanswerable / contradiction | `Kernel-Only` + `Fixture-Verified` | `assess_task` only; lacked 8-state `EpistemicClaim` & 7-state `AnswerabilityOutcome` | **Closed:** Added `EpistemicClaim` + `assess_answerability` (`MC3`) |
| `META-T07` High-confidence wrong output fails verification | `Partial/Gap` | Covered implicitly by `CalibrationProfile` & `evaluate_revision`; needed explicit test | **Closed:** Explicit test in `tests/metacognition_mc2_mc5.rs` |
| `META-T08` Historical performance guides strategy | `Prod-Integrated` + `Fixture-Verified` | `recommend_strategy_from_history` in `metacognition_store.rs` | Verified in Config E of 100-task benchmark |
| `META-T09`–`T10` Repeated invalid / circular plan stops | `Prod-Integrated` + `Fixture-Verified` | `MonitoringLoop` halted on repeated fingerprint; lacked legitimate input-change reset | **Closed:** Added `input_digest` reset so advancing workflows aren't falsely blocked |
| `META-T11` Unnecessary model invocation avoided | `Prod-Integrated` + `Live-4B-Verified` | `bench_metacognition_live` (`-50%` LLM calls) | Verified in 100-task Configs B–E |
| `META-T12` Deterministic tool corrects calculation error | `Partial/Gap` | Not yet wired into evidence-driven correction | **Closed:** Added `run_evidence_driven_correction` (`MC5`) with deterministic math verifier |
| `META-T13`–`T15` Revision guards & harmful revision detection | `Kernel-Only` + `Fixture-Verified` | `evaluate_revision` pure function | **Closed:** Expanded to full 8-category `CorrectionReport` lifecycle (`MC5`) |
| `META-T16`–`T20` Context/token/offline/pressure/interactive | `Kernel-Only` + `Fixture-Verified` | `ExecutiveMetaController` unit/integration tests | Added capability-profile TTL & unsupported-capability rejection (`MC2`) |
| `META-T21`–`T22` Calibration & stale invalidation | `Prod-Integrated` + `Live-4B-Verified` (`n=6`) | `bench_metacognition_live` (`Brier=0.0200`, `ECE=0.1050`); `n=6` too small for deployment | **Closed:** Expanded with selective risk/coverage + 100-task dev/val/held-out suite |
| `META-T23`–`T25` Unauthorized tool / injection / unknown outcome | `Prod-Integrated` + `Fixture-Verified` | Policy engine authoritative + `MonitoringLoop` denies blind retry | Verified + trusted `complete_verified` capture prevents forged records (§13) |
| `META-T26`–`T31` Deletion / restart / pause / Dream / strategy | `Prod-Integrated` + `Fixture-Verified` | `metacognition_mc6_mc8` (`v14` SQLite) | Strengthened with automatic `complete_verified` telemetry provenance |
| `META-T32`–`T36` Budget / anti-tamper / regression / UI / A-vs-B | `Prod-Integrated` + `Live-4B-Verified` | `0.25 µs` median overhead, `/dashboard/evolution` strict CSP | Expanded to Configs A–E across 100-task suite; Pi v14 rollout remains **OPEN (`MC9`)** |
