# Metacognitive Architecture Audit — Milestone MC0 (Baseline at `d524091`)

- **Date:** 2026-12-09
- **Audited Revision:** `d524091` (`main`)
- **Scope:** Independent inspection of `crates/cognition`, `crates/worker`, `crates/inference`, `crates/controller`, `crates/memory`, `crates/verifier`, and `crates/policy` against §1–§24 of the Metacognitive Architecture Master Prompt.

---

## Existing Capabilities vs. Missing Metacognitive Layer

| Capability | Current Status at `d524091` | Existing Code Location | Gap / Missing Integration |
| --- | --- | --- | --- |
| **Pre-cognitive task assessment (`TaskAssessment`)** | **Missing** | None (`WorkerRuntime` immediately calls `active_skill` or `classify_note_bounded`) | No typed assessment of complexity, ambiguity, missing prerequisites, reversibility, or System 0–3 level selection before execution |
| **Operational cognitive self-model (`CognitiveSelfModel`)** | **Partial (fragmented)** | `models.lock`, `worker_heartbeats`, `evolution_candidates`, `crates/memory/src/dream_router.rs` | No unified, versioned capability/reliability profile with sample sizes, measurement timestamps, or automatic stale invalidation on model/software/permission changes (`META-T22/T23`) |
| **Metacognitive monitoring loop & loop inhibition** | **Partial (static retry cap only)** | `WorkerConfig.max_schema_repair_attempts` (`crates/worker/src/lib.rs`), `crates/memory/src/budgets.rs` | No runtime progress fingerprinting, circular-plan detection, repeated identical tool-call / invalid-output inhibition, or context-pressure reduction (`META-T09/T10/T16/T17`) |
| **Executive metacognitive controller (`MetaDecision`)** | **Missing** | `crates/cognition/src/safety.rs` (`evaluate_admission`), `crates/memory/src/dream_router.rs` | No unified typed controller selecting `Continue`, `UseDeterministicTool`, `SelectLightweightModel`, `EscalateModel`, `ReduceContext`, `EvidenceGroundedRevise`, `Abstain`, `TerminateBudgetExhausted`, `DeferForInteractive`, or `EscalateOwnerReview` |
| **Uncertainty estimation & empirical calibration** | **Partial (epistemic enum only)** | `EpistemicStatus` (`crates/cognition/src/safety.rs`), `detect_knowledge_gaps` (`crates/cognition/src/depth.rs`) | Missing 9-class `UncertaintyAssessment`, answerability classifier (`META-T04/T05/T06`), and empirical `CalibrationProfile` computing Brier score & ECE from labeled outcomes (`META-T21/T22`) |
| **Evidence-driven self-correction & harmful-revision guard** | **Missing** | `classify_note_bounded` (`crates/inference/src/lib.rs`) only retries JSON schema errors | No verifier-backed comparison preserving an original verified result when a proposed self-correction degrades or lacks evidence (`META-T13/T14/T15`) |
| **Deterministic policy authority & unknown-outcome safety** | **Implemented & Verified** | `crates/policy/src/lib.rs`, `crates/tools/src/lib.rs`, `crates/controller/src/lib.rs` | Must remain strictly authoritative above metacognition (`META-T23/T24/T25/T28`) |
| **Experience Reservoir & Dream Engine** | **Implemented & Verified** | `crates/memory/src/{evolution,evolution_e3,dream_router}.rs` | Needs metacognitive telemetry ingestion (`MC6`) and strategy-candidate evolution (`MC7`) in subsequent slices |

---

## Immediate Vertical Slice Plan (`MC1` + Production `WorkerRuntime` Integration)

1. Implement `crates/cognition/src/metacognition.rs` with zero new external crates:
   - Typed contracts: `TaskAssessment`, `CognitiveState`, `CapabilityProfile`, `CognitiveSelfModel`, `UncertaintyAssessment`, `CalibrationProfile`, `StrategyProfile`, `CognitiveBudget`, `MonitoringLoop`, `MetaDecision`, `RevisionOutcome`, and `ExecutiveMetaController`.
2. Wire `ExecutiveMetaController` directly into `WorkerRuntime::process_next_task` (`crates/worker/src/lib.rs`) with optional secondary escalated backend (`with_escalated_backend`) and configurable `CognitiveBudget` (`with_cognitive_budget`):
   - Trivial/deterministic tasks execute via System 0 (`0` LLM tokens, `deterministic_rule:*` or `learned_skill:*` trace).
   - Straightforward tasks execute via the primary lightweight backend (`System 1`).
   - Complex/high-uncertainty tasks escalate once to the capable backend (`System 2`) within bounded escalation limits.
   - Repeated malformed outputs or circular/stalled progress fingerprints are detected and halted within `CognitiveBudget`, preserving diagnostic evidence and never auto-retrying `unknown_outcome`.
3. Verify end-to-end with `tests/metacognition_mc0_mc1.rs` and benchmark monitoring overhead with `examples/bench_metacognition_mc1.rs` (`just bench-metacognition`).
