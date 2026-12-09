# CognitiveOS v3 — Agent Harness Runbook (`docs/testing/harness-runbook.md`)

Concise operating guide for **Antigravity**, **Codex**, or any local coding agent executing verification and repair loops against CognitiveOS v3 (Section 0.1–0.7).

## 1. Golden Rules
- **Single active writer:** Check `HANDOFF.md` and `git status` before editing.
- **Never touch live services or owner state:** All harness runs use isolated ephemeral directories under `var/harness/env/` (gitignored), ephemeral `127.0.0.1` ports, temporary SQLite databases, and synthetic credentials.
- **Zero fake passes:** Target-hardware gates (24h Pi soak, owner-present live recovery drill) must remain `open` until real evidence exists.

## 2. Command Surface (`justfile` -> `scripts/harness.py`)

| Command | Purpose | Output / Evidence |
| --- | --- | --- |
| `just doctor` | Read-only check of toolchain, Chromium, `bwrap`, live services, Pi soak samples, free disk | `var/harness/runs/doctor-*.json` |
| `just harness-up` | Start isolated `cognitive-controller` on ephemeral localhost port + temp SQLite DB | `var/harness/active.json` |
| `just harness-reset` | Wipe & restart **only** the active isolated harness DB/sandbox | `var/harness/runs/harness-reset-*.json` |
| `just harness-down` | Terminate active isolated controller and delete its temp directory | `var/harness/runs/harness-down-*.json` |
| `just inventory` | Scan routes, CLI subcommands, migrations, connectors, and tests -> manifest + report | `docs/testing/feature-manifest.json`, `docs/testing/feature-coverage.md` |
| `just check` | Whitespace check, `cargo check --workspace --all-targets --offline`, and 4 architecture invariants | `var/harness/runs/check-*.json` |
| `just test-unit` | Workspace unit tests (`--lib --offline`) | `var/harness/runs/test-unit-*.json` |
| `just test-integration` | Real SQLite & HTTP contract integration tests | `var/harness/runs/test-integration-*.json` |
| `just test-e2e` | UI, SSE, two-tab race, controller restart, connectors, and mock ATS suites | `var/harness/runs/test-e2e-*.json` |
| `just test-security` | Auth, CSRF/CSP, approval mutation, revocation, bwrap sandbox, and policy denial suites | `var/harness/runs/test-security-*.json` |
| `just test-faults` | Crash, failover, resource exhaustion, restart, and concurrent race suites | `var/harness/runs/test-faults-*.json` |
| `just test-ai` | Deterministic fixture AI adapter tests + Section-9 JSONL verification | `var/harness/runs/test-ai-*.json` |
| `just bench` | Hardware inference table (`just bench-inference`) + real Chromium 158 UI benchmark (`just bench-ui`) | `evals/results/*`, `var/audit-ui/*` |
| `just test-all` | Full `just check` + full offline workspace tests + eval verify + explicit skip ledger | `var/harness/runs/test-all-*.json` |
| `just verify-release` | Evaluate all Section 0.7 / Section 10 gates honestly (`pass` / `open` / `fail`) | `var/harness/runs/verify-release-*.json` |

## 3. Repair Loop (Section 0.5)
1. Reproduce defect via `just harness-up` or a targeted `cargo test --offline --test <suite>`.
2. Add a failing regression test asserting the original contract oracle (SQLite state, HTTP status, receipt).
3. Apply the smallest responsible fix.
4. Run the focused test, then `just check`, `just test-all`, and `just verify-release`.
5. Update `docs/testing/defect-register.md`, `docs/testing/feature-coverage.md` (`just inventory`), and `HANDOFF.md`.
