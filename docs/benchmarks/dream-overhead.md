# CognitiveOS v3 — Phase E4 Dream-Overhead & Real Local-Model Dream Benchmark (`docs/benchmarks/dream-overhead.md`)

**Date:** `2026-12-09` | **Command:** `just bench-dream` (`scripts/bench-dream-overhead.py`) | **Raw Evidence:** `var/audit-evolution/dream-overhead.json`.

## Measured Results (Isolated Release Controller + Real Local `4B` CPU Fallback)

| Workload | Backend / Hardware | Samples | Median Latency | p95 Latency | Notes |
| --- | --- | ---: | ---: | ---: | --- |
| Baseline `/v1/health` (evolution paused) | Release `cognitive-controller` (SQLite WAL) | 20 | `0.240 ms` | `0.468 ms` | Reference interactive baseline |
| Deterministic autonomous micro-dream (`POST /v1/evolution/dreams/autonomous`) | Release `cognitive-controller` (SQLite WAL, 4 episodes) | 10 | **`0.411 ms`** | **`0.481 ms`** | Zero LLM calls; reads real episodes, persists reviewable proposal |
| Post-dream `/v1/health` | Release `cognitive-controller` | 20 | `0.217 ms` | `0.419 ms` | Zero measurable interactive latency regression |
| Real local-model structured dream proposal | `ternary-bonsai-2-4b-ptq1_0` (`127.0.0.1:18083`, CPU-only, **`0 MiB` VRAM**) | 1 | `5,209.45 ms` | `n/a` | `64` prompt tokens, `37` completion tokens, **`schema_valid_json: true`**: `{"kind":"memory_correction_proposal","claim":"The deadline is Friday, not Thursday.","confidence":"medium"}` |

## Engineering Conclusion
- Deterministic micro-dreams add **`< 0.5 ms` p95** controller overhead with zero GPU VRAM impact.
- Real local-model dream synthesis on the always-on `4B` CPU fallback (`0 MiB` VRAM) produces valid structured JSON proposals in `~5.2 s` without disturbing port `8080` or desktop GPU responsiveness.
- Expensive LLM dream runs remain strictly gated behind owner opt-in, token budgets, and idle/pause checks.
