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

## Local-process acceptance

- Run `cargo test --offline -p cognitive-controller --test classical_dream_process` for the classical Dream receipt and database oracle. The fixture uses a separate test controller on local ext4. To run one owner-authorized tick against an isolated fixture, use `cognitive-controller --database <fixture-db> --sandbox-root <fixture-artifacts> --classical-dream-once --classical-dream-eval <fixture-eval.json>`. The evaluation file is a JSON object with `scope` and `examples` (pairs of note text and expected category). Author the corpus independently, using all three closed categories. Both pause controls still apply. The resulting candidate requires separate review and activation.
- Run `cargo test --offline -p cognitive-cli --test belief_revision_cli` for owner correction followed by fresh-process lookup and universal search.
- Run `cargo test --offline -p cognitive-worker --test no_llm_process` for direct no-LLM refusal and independent verification of a classical worker effect.
- Run `cargo test --offline -p cognitive-memory --test v13_to_v16` against an isolated, populated v13 fixture. The test uses the SQLite backup API, opens the candidate at v16, checks integrity and foreign keys, performs postmigration writes, and replays retained deletion onto the v13 rollback copy before using it.
- [Host: Ubuntu 26.04.1 Workstation] The takeover baseline `just check` passed at `77e5a7b`. `just test-all` stopped in the Bubblewrap-dependent engineering CLI test, and a direct Bubblewrap 0.11.1 probe failed to create a namespace. The independent deterministic evaluation exited 0. The HTTP timer bind returned `EPERM`. These observations apply to the sandbox used for this session.

## Complementary tool evidence

| Run or tool | Observed result or blocker |
| --- | --- |
| Python 3.14.4 oracle and evaluation | Matrix validator and 25 oracle tests passed. `python3 evals/run_eval.py --verify` passed with seven deterministic records. |
| Python 3.14.4 ZIP/XML OOXML verifier | Validated synthetic workbook text, numeric cells and provenance. Rejected one corrupt workbook and one valid workbook missing an expected value. |
| Shell syntax checks | `sh -n` / `bash -n` passed for 13 scripts, selected by shebang. |
| rustfmt, Clippy | Cargo reported no such commands. |
| nextest, llvm-cov, mutants, fuzz, Miri, Kani | The corresponding CLI programs were not available on PATH. Coverage and mutation goals are unmeasured. |
| proptest, Loom, Shuttle | No dedicated authorized cached run was identified. Property and scheduler exploration remain open. |
| Chromium, Playwright, axe, ZAP | The Chromium snap failed at process startup. Playwright, axe and ZAP executables were unavailable. Browser containment beyond the fail-closed fixture remains unverified. |
| Wiremock, Toxiproxy, k6, Locust | No executable identified. Controller loopback bind failed with `EPERM` in the runner. |
| cargo-audit, cargo-deny, cargo-vet, OSV-Scanner, Gitleaks | No CLI on PATH. Independent vulnerability, dependency-policy and secret scans remain open. |
| llama-bench | No CLI on PATH. Existing inference was left running without using it for these checks. |
| ShellCheck, Bats | No CLI on PATH. Syntax checks above exercise parsing only. |

## Release fixture evidence

- The predeployment oracle requires a fresh `var/audit-daily/release-structured-schema.json` from the documented release evaluation. Record the full clean `release_commit` and a `models` object keyed by `ternary-bonsai-2-4b-ptq1_0` and `ternary-bonsai-2-9b-ptq1_0`. Each entry records integer `passed` and `total` first-pass counts. Retain the underlying release artifacts and model/runtime identities with the receipt. The tracked December 9 baseline remains available through `just eval` for historical replay.
- Fresh Chromium mock ATS output includes the observed `unauthorized_submissions` count and a confirmed reconciliation. The isolated failover audit now writes `var/audit-daily/release-failover-audit.json` with an explicit `duplicate_effects` count. Preserve the original `var/audit-daily/failover-audit.json` for historical benchmark replay.
- The migration gate replays the SQL in order using host Python 3.12+ and an in-memory SQLite transaction per migration with foreign keys enabled. It checks database integrity and foreign keys after each script. Native exact-binary migration of a populated Pi backup remains a separate release requirement.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] The x86-64 controller, worker and CLI ran in separate processes from the release build. The controller opened an isolated database. The worker persisted a direct no-LLM refusal with zero artifacts, then completed a tagged reminder and produced an independently verified artifact. Raw SQLite reported integrity OK and zero foreign-key violations. Evidence is in `var/codex-takeover-tmp/native-smoke-verified.json`.
- [Host: Ubuntu 26.04.1 Workstation] Both `cargo build --release --locked --offline` builds exited 0 for the three binaries. ARM64 was cross-built with the existing local Rust 1.93.1 toolchain and GNU GCC 15.2.0. ELF headers and SHA-256 values are recorded in `var/codex-takeover-tmp/release-binary-digests.txt`. Native Pi execution, actual elapsed soak, and qualification of a clean committed release remain open.
- The combined postdeployment gate requires a clean checkout and an owner-present recovery receipt with full `release_commit`, running Pi `controller_binary_sha256`, and `rollout_started_at_utc`. Only samples at or after that rollout count. Each sample must attest the same running controller digest. The collector derives the digest from the executable of the service's `MainPID`. Historical unscoped samples remain available as telemetry.
