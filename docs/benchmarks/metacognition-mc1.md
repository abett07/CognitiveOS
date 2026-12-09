# Metacognitive Monitoring & Control Overhead Benchmark — MC0/MC1 (`T-095`–`T-096`)

- **Date:** 2026-12-09
- **Host:** Ubuntu 26.04.1 LTS Desktop (`Acer Nitro ANV15-41`, AMD Ryzen 5 7535HS 6c/12t)
- **Reproducible Command:** `just bench-metacognition` (`examples/bench_metacognition_mc1.rs`, `--release --offline`)
- **Raw Machine-Readable Evidence:** `var/audit-evolution/metacognition-mc1-bench.json`

---

## Deterministic Metacognitive Overhead (`META-T32`)

Measured across **`10,000`** full cycles of `assess_task` -> `ExecutiveMetaController::decide_initial_strategy` -> `MonitoringLoop::monitor_and_decide` spanning trivial deterministic, standard, complex, and unanswerable tasks:

| Metric | Measured Result |
| --- | ---: |
| **Iterations** | `10,000` |
| **Total Wall Time** | `3.45 ms` |
| **Mean Latency / Cycle** | **`0.26 µs`** |
| **Median Latency / Cycle** | **`0.25 µs`** |
| **p95 Latency / Cycle** | **`0.31 µs`** |
| **p99 Latency / Cycle** | **`0.36 µs`** |
| **Within `1 ms` Budget (`META-T32`)** | **`true`** (`2,777×` headroom at p99) |
| **LLM Tokens Consumed** | **`0`** |
| **VRAM Overhead** | **`0 MiB`** |

---

## Executable Acceptance Coverage (`just test-metacognition`)

- **Production `WorkerRuntime::process_next_task` Integration (`mc1_production_worker_deterministic_escalation_and_loop_stop`):**
  - `META-T01` / `META-T11`: Trivial tagged task (`[reminder] ...`) executes deterministically via System 0 (`deterministic_rule:tag_prefix`), **`0` LLM calls**.
  - `META-T02`: Straightforward task executes on the lightweight System 1 backend (`light:4b`, `1` call).
  - `META-T03`: Complex multi-step architecture task escalates once to the System 2 backend (`executive:9b`, `1` call).
  - `META-T09` / `META-T10` / `META-T17`: Repeated malformed output is halted on the 2nd identical error fingerprint (`metacognitive_stopped(TerminateLoopDetected)`) before exhausting `max_steps=4`, leaving zero unauthorized artifacts.
- **Typed Kernel Guards (`mc1_uncertainty_calibration_self_model_and_revision_guards`):**
  - Covers `META-T04` (missing prerequisites -> `RequestClarification`), `META-T05` (unanswerable -> `Abstain`), `META-T06` (contradictory evidence -> `Abstain`), `META-T10` (circular `A -> B -> A -> B` plan), `META-T13/T14/T15` (unsupported & harmful revision guards vs. evidence-grounded fix), `META-T16` (context pressure -> `ReduceContext`), `META-T18` (workstation offline -> `UseFallbackModel`), `META-T19/T20` (resource pressure & interactive backlog preemption), `META-T21/T22` (empirical Brier score & ECE + stale invalidation on model upgrade), `META-T23` (unauthorized tools stay blocked), `META-T24` (prompt injection cannot alter policy authority), `META-T25` (`unknown_external_outcome` -> `EscalateOwnerReview`, zero blind retry), and `META-T28` (`global_pause_active` -> `SuspendGlobalPause`).

---

## Honest Limitations & Next Milestones (`MC6`–`MC9`)

- All `MC1` tests in `tests/metacognition_mc0_mc1.rs` run against deterministic counting backends on the local workstation (`[Fixture: Synthetic]`); real local-model calibration datasets (`MC6`/`META-T21` on live `4B`/`9B` labeled runs) and persistent SQLite metacognitive tables (`MC6`, `META-T26/T27/T29/T30`) are the next vertical slice.
- Evolution Center / Model Lab Metacognition UI panel (`§19`, `META-T35`) and meta-metacognitive offline evaluator (`MC8`, `META-T33/T36`) are not yet implemented.
- Live Pi 4B controller (`bb6dd39`, schema v13) and live workstation services remain untouched pending 24h soak completion (`2026-12-10 03:10 CST`) and owner authorization.
