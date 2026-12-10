# CognitiveOS v3 — Agent Handoff (`HANDOFF.md`)

Shared state file for **Google Antigravity** and **OpenAI Codex** (§13.3). Read [`AGENTS.md`](AGENTS.md), [`docs/task-board.md`](docs/task-board.md), and [`CognitiveOS_v3_Coding_Agent_Master_Prompt (1).md`](CognitiveOS_v3_Coding_Agent_Master_Prompt%20(1).md) before editing. Enforce **one active writer at a time**.

---

## PrismDL appearance study (isolated design branch)

- Owner selected the public PrismDL homepage as the new appearance target; separately observed its desktop-only demo for application chrome. See the measured desktop/mobile/light comparisons and original assets in `docs/design/prism-visual-study.md`.
- The existing controller sign-in is the new landing, and authenticated views share the glass treatment. Shipping the publisher's software, identity, assets, benchmarks, or installing fonts is not part of this work. Reuse the actual login and workflow regressions on the pinned private candidate.
- The Rune branch and production deployment stay untouched. Any comparison image labels the external reference separately from the actual isolated app.

## Quiet Dock visual fidelity correction

- Keep this correction on the isolated Rune branch. The previous candidate borrowed the navigation shape but diverged from the reference's palette and hierarchy; it is not visual acceptance evidence. The task is to match the supplied Quiet Dock tokens, dimensions, empty state, conversation canvas and compact controls while retaining the existing controller actions.
- Reuse the existing synthetic browser/Rust regressions. Compare rendered desktop and mobile against the script-free reference with identical transcript content, assert measured desktop/mobile geometry and colors, and inspect the side-by-side captures. No prototype code runs and production stays untouched.

## Rune reference frontend (separate local implementation branch)

- The baseline is committed 1b55358; do not blend the original checkout's active edits into this branch. The owner-provided Quiet Intelligence and Rune Native Interface files informed the Rust-native, zero-script shell and mobile layout; no prototype script or sample state shipped. See `docs/design/rune-interface.md`.
- [Host: Ubuntu Workstation] [Fixture: Synthetic] Verification before completion exercised authentication, scope, real local CPU inference, browser history/branching, explicit-date commitment completion, memory correction, and verified workbook delivery under zero-LLM worker execution. QA is commit+digest scoped under the original repository's ignored `var/dot-qa/frontend-rune-*/qa-manifest.json`. Never qualify a changed HEAD or use a mutable target binary.
- Applied 100x by preserving browser/SQLite/OOXML acceptance, Napkin by reusing the isolated Chromium setup, Ponytail by preserving existing server-owned forms and CLI approval, Karpathy by separating render evidence from released capability, and systematic debugging by isolating CRLF replays, metadata projection, and equal-timestamp message order. The legacy failure-mode regressions are not deployment results.
- Next open gates include interrupted model-turn durability, richer advanced workflow acceptance, physical mobile keyboard/screen readers, and native Pi release qualification. No production state changed.

## Scrapling and adaptive research follow-up

- Owner authorized scoped development and verification in chat after the interruption, including inspection, local edits, reviewed and pinned project-local dependencies, public documentation research, isolated Bubblewrap and loopback tests, offline builds, disposable migrations, and staging/committing verified source on `main` where the sandbox permits. Release approval, production and Pi changes, privileged system changes, uploads and sensitive external effects remain outside this authorization.
- [Host: Ubuntu 26.04.1 Workstation] Reacquired the existing lock after the interruption. Verified the prior executable manifest with `sha256sum -c` (17/17 files match), empty staged diff and the same 24 tracked and four untracked files. Traced the ordinary research POST to a store lookup keyed only by URL. Karpathy acceptance: a second scope trying to write the same source must leave the owning scope's stored excerpt, revision and freshness intact. The 100x check exercises the controller, persistent state and citation after reopen. HTTP wire coverage is separate.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] `cargo test --locked --offline --test research_scope_containment` reproduced a scope-crossing excerpt replacement after controller reopen (exit 101). The existing HTTP handlers delegate to the exercised controller trait. Added a scope check before either refresh or replacement inside an immediate transaction. The test uses the controller boundary directly and opens no sockets. Preparing focused regression and compatibility tests.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Focused verification passed 13/13, covering the scope-negative case, existing same-scope refresh/revision, HTTPS policy checks, Chromium refusal and independent OOXML verification. Log `var/scrapling-review/research-scope-after.log`. `rustfmt` is absent from the available toolchain. Napkin lesson confirmed: both research refresh and replacement must check scope before changing records because schema v16 keys sources globally by URL.
- Scrapling `v0.5.3` resolves to `96d6aa5060e98cb1bebfceb96c95a7d947caebfa`. Applied the reviewed official skill workflow manually by selecting the parser-only surface, reviewing selector persistence, and treating page text as untrusted throughout. The stock MCP and fetchers lack independent containment evidence. Next Karpathy check: exercise the same existing extraction skill against original and differently structured offline inputs loaded through the scoped research store, with an independently asserted expected value and digest. Ponytail reuses the existing selector fallback implementation and the same SQLite store. No upstream install or execution is required for this check.
- Added an offline entry point for the existing selector engine. Preparing the exact-digest restart fixture, unsupported-layout and byte-limit negatives, and attempts at the original socket tests. Manual caller audit also found that `POST /v1/research` ingests supplied excerpts and never fetches, and the ordinary capability-gap handler returns after reporting a gap. Existing closure verdicts will be reconciled to those actual entry points.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] The two offline selector tests passed (`var/scrapling-review/adaptive-offline.log`). The original and revised data had independent expected values. The same fixture-verified digest was recovered from ASDA after SQLite reopen. Three fallbacks recovered both required fields; oversized and unsupported inputs were refused. Systematic debugging measured `EPERM` at socket creation and namespace denial from Bubblewrap. Preparing fresh workspace and exact-tree checks. The closure ledger preserves 197 IDs and regrades `RES-01`, `RES-02` and `RES-04` to partial after the runtime caller audit.
- [Host: Ubuntu 26.04.1 Workstation] `just check` passed (`var/harness/runs/check-20261210T004021Z-d2fa33.json`) and all 25 Python assurance tests passed. `cargo fmt` and `cargo clippy` subcommands are absent. The local package index HEAD request exited 6 (`Could not resolve host: pypi.org`). Preparing final offline Rust runs with temporary databases under ext4, plus an explicit wire test to record the current blocker.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Verification before completion reran the prior 36 tests plus three new regression cases. All 39 Rust tests passed in 16 test binaries. The adaptive run reopened both the source and the fixture's skill artifact and checked the exact digest against the active ASDA receipt. The six §13.1 workflows were applied across the milestones above. Evidence is in `var/scrapling-review/targeted-final.log` and `python.log`. [Fixture: Loopback HTTP Wire Test] The existing adaptive wire fixture exited 101 at listener creation (`EPERM`), and `just test-all` exited 1 at `cognitive-cli::engineering_cli` after an independent Bubblewrap namespace denial. Deterministic eval exited 0. Workspace receipt `var/harness/runs/test-all-20261210T004140Z-29d21a.json`.
- [Host: Ubuntu 26.04.1 Workstation] Git staging exited 128 because `.git/index.lock` is on a read-only mount. HEAD and index remain at the previous state. Reviewed worktree checkpoint evidence is `var/scrapling-review/worktree.sha256` and `worktree-status.txt`. The current milestone preserves all 197 closure IDs with 106 of 170 required rows PASS and 64 unresolved. The next unverified acceptance is ordinary capability gap to bounded authorized retrieval, independent verification and resumed reuse. The parser-only Scrapling proposal still needs a resolved advisory-checked wheel set and a working isolated runtime. Live services and Pi were outside this run. The writer lock is released at handoff.
- [Host: Ubuntu 26.04.1 Workstation] Reconciled `main` at `77e5a7be8338ca4caf0a5773c68e72ea1d13eb57`, with 24 modified tracked files, four untracked Rust tests and no staged changes. No previous writer or build process was visible. Acquired `var/agent-worktree.lock` and verified a competing nonblocking acquisition fails. Workspace is ext4.
- Napkin applied at startup by reading `.claude/napkin.md`. The §13.1 workflows are being applied manually where their entry points are unavailable. First slice is the pending Batch D research/containment acceptance. Ponytail starts with the existing pinned HTTPS boundary, research store, browser fallback engine and ASDA registry. Systematic debugging starts by tracing the call from ordinary dispatch to the first missing handoff. Next operations are read-only upstream source, license, skills and advisory review and local baseline evidence verification.

## Codex takeover in progress

- [Host: Ubuntu 26.04.1 Workstation] Baseline `77e5a7be8338ca4caf0a5773c68e72ea1d13eb57` on `main`. Tracked tree clean at takeover. Existing Python caches are owner files. No other writer or build child was visible in the sandbox process namespace. Codex used `var/agent-worktree.lock` and is releasing it at checkpoint.
- [Host: Ubuntu 26.04.1 Workstation] Reacquired the writer lock after the owner interruption. No surviving child was visible. Baseline `just check` persisted `status=pass` for `77e5a7b` in `var/harness/runs/check-20261209T235625Z-4dc5f3.json` with unchanged Rust, Python and matrix sources. Verification before completion was applied manually to recover that run record. Napkin was applied at takeover by reading `.claude/napkin.md`. No new reusable lesson has been confirmed.
- Systematic debugging is the primary workflow for the stranded classical dream. Source tracing found the first missing boundary: the controller daemon calls the consolidation-only scheduler and the classical queue consumer has only test callers. Karpathy assumption and check: an owner-configured scope with a separately authored evaluation corpus completes exactly one zero-token dream through the real controller timer, with a proposed candidate and a durable result after restart. Ponytail: reuse the controller timer, SQLite queue and candidate table. 100x: retain the synthetic input and persisted state via a process regression test.
- [Host: Ubuntu 26.04.1 Workstation] Baseline `just test-all` exited 1 for `77e5a7b` (`var/harness/runs/test-all-20261209T235808Z-c94657.json`). Rust stopped at `cognitive-cli::engineering_cli` (exit 101); deterministic eval exited 0. A standalone Bubblewrap 0.11.1 probe failed at namespace creation with a permission error in this execution environment. No isolation requirement was relaxed. [Fixture: Loopback HTTP Wire Test] The new controller process test reproduced the missing CLI boundary (exit 101, unknown `--classical-dream-eval`).
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] The controller's real offline one-shot entrypoint passed two process regressions. Separate controller invocations produced a zero-token receipt, preserved an out-of-scope pending run, honored global pause, left one durable proposed candidate, and rejected a contaminated evaluation fixture. Existing classical consumer and multi-Dream scheduler suites passed 5/5. [Fixture: Loopback HTTP Wire Test] The actual HTTP daemon test reached bind and failed with `EPERM` in this environment. The timer calls the same bounded store path, but daemon acceptance remains open.
- [Host: Ubuntu 26.04.1 Workstation] Git rejected staging with `index.lock: Read-only file system`. The verified changes and evidence remain in the worktree. For Batch C, Karpathy and 100x acceptance is a separate-process `cogctl memory record --replaces` followed by `cogctl search`: a two-hop conclusion must disappear after correction while an unrelated result remains. Ponytail reuses the existing derivation edges and universal-search query. Systematic debugging compares universal search to the existing scoped retrieval path, which already filters stale parents.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Batch C process regression reproduced 3 hits instead of 1 after correction, then passed with the recursive source check in the universal search path. The CLI receipt tied the new answer to the correction ID and a fresh process returned only the unrelated search hit. `cargo test --offline -p cognitive-cli --test belief_revision_cli` and the three adjacent Rust suites exited 0 (10 tests total). Applied Napkin to the confirmed stale-results lesson and reviewed the focused diff. The broader executive cycle and automatic reevaluation remain open.
- Batch F scoped verification applies 100x, Karpathy and Ponytail to the existing SQLite migration and backup paths. A populated synthetic schema-v13 backup must open at schema 16, pass independent SQLite integrity and FK checks, accept new writes, and preserve a post-upgrade deletion when the old backup is restored with retained tombstones. Live deployment and soak remain out of scope for this run.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] `cargo test --offline -p cognitive-memory --test v13_to_v16` exited 0. The isolated candidate and restored v13 clone both passed the raw SQLite integrity and FK oracle. The restored clone replayed the retained deletion while preserving the unaffected scope. Verification before completion applied to the working tree. Preparing offline native and ARM64 builds to record binary qualification separately from native Pi execution.
- [Host: Ubuntu 26.04.1 Workstation] Initial native/ARM64 release builds exited 0. The native controller and CLI started against a synthetic database. Systematic debugging found that the native `--no-llm` worker retried a policy denial and persisted a loop error on the single task. Source tracing found that the metacognition branch also bypasses a confident classical result. Karpathy and 100x check: a real worker process must persist a direct no-LLM refusal for an unsupported note and independently verify the artifact for a supported note, using the same local controller boundary. Ponytail reuses existing metacognitive dispatch and the classifier.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] `cargo test --offline -p cognitive-worker --test no_llm_process` reproduced the loop error before the fix and exited 0 after it. The metacognitive inference route now uses an available confident classifier after honoring explicit inhibition decisions, never retries a policy denial, and caps attempts at two. An independent artifact read matched the persisted digest and category. The three related suites passed 5/5. Rebuilding both architectures after this fix.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Independent assurance completed so far: 24 Python oracle tests, 7 deterministic evaluation records, 13 Rust migration/egress/OOXML tests and syntax checks of 13 shell scripts. Intel/AMD native and ARM64 cross-build evidence is tracked separately. The Chromium snap failed to launch. The restricted runner prohibits Bubblewrap namespaces and loopback socket bind.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Final executable worktree passed `just check` (`var/harness/runs/check-20261210T000913Z-4a5ba6.json`). `just test-all` again exited 1 at the Bubblewrap-dependent engineering test, with deterministic eval exit 0 (`var/harness/runs/test-all-20261210T000957Z-a2562b.json`). Both release builds exited 0. `var/codex-takeover-tmp/release-binary-digests.txt` records file types and checksums. `native-smoke-verified.json` records the x86-64 no-LLM refusal and verified deterministic reminder. ARM64 was cross-built on the workstation. It still needs native Pi evidence.
- Next Batch B boundary: the remote registration checks `model_ready` for all claims while `NoLlmInferenceBackend::health_check` returns a policy denial. The daemon reuses its capability snapshot while draining tasks and its prompt provenance can name a prompt that the adapter never received. Treat those observed call paths as unresolved until a scoped remote process test runs. The matrix has 197 unchanged row IDs, 170 required and 61 unresolved required after regrading `COG-06`, `DRM-04`, and `MA-03`.
- Batch D containment slice uses systematic debugging at the Chromium launch gate and the Karpathy assumption that a configuration string is insufficient evidence of containment. 100x acceptance is an isolated request refused before URL resolution or browser startup even with a configured proxy or direct-lab flag. Ponytail reuses the existing policy-denial boundary and leaves bounded HTTPS on its existing implementation.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] The Chromium regression first returned a URL-validation error, confirming that the configuration bypassed the containment gate. The browser now refuses both requests before URL handling. Public browser operation remains disabled pending independent network and filesystem qualification. The next Batch F oracle check reproduces an unversioned historical soak qualifying the current checkout. The acceptance is that exact-commit rollout evidence and matching running-controller SHA-256 samples after rollout are required for the postdeployment gate.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] The historical-soak negative reproduced an incorrect overall PASS. The revised oracle requires a clean full Git commit, a matching rollout receipt and running-controller SHA-256 samples at or after the recorded rollout time. Positive, historical, wrong-commit and wrong-binary cases passed. The collector syntax passed without contacting the Pi. Chromium fail-closed and bounded HTTPS/OOXML suites passed 9/9. Preparing final checks and binary rebuilds after the containment change.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Final working-tree milestone passed 36 Rust tests across 14 targeted suites, 25 Python tests, matrix validation, `git diff --check` and `just check`. `just test-all` exited 1 at the same denied-Bubblewrap engineering test. `verify-release` exited 2 with both current-release hardware checks open. Records: `var/harness/runs/check-20261210T001408Z-7da70e.json`, `test-all-20261210T001458Z-22aecb.json`, and `verify-release-20261210T001403Z-ede11e.json`. Its predeployment records include earlier evidence and do not qualify this working tree.
- [Host: Ubuntu 26.04.1 Workstation] Final x86-64 and ARM64 builds exited 0. Rebuilt x86-64 controller, CLI and worker ran in separate local processes after containment hardening. `var/codex-takeover-tmp/` contains the targeted log, binary and source hashes, and native smoke receipt. The source manifest SHA-256 is `15c1689960b5963fabb9b6f120b92cac35a0ecf5ebfc300d6e88c7c2f7b842e5`. ARM64 remains cross-build evidence only. Final Git staging still returned exit 128 because `.git/index.lock` resides on a read-only mount. HEAD stayed exact. No production or Pi operations ran.

## Mandatory Closure Correction — Batch A (136-ID Matrix) & Batch B (Daemon Sync, ASDA/GOAP Dispatch & Dream Consumer) — T-170..T-175 (2026-12-09)

- **Batch A (Authoritative 197-Row Closure Matrix & Adversarial Validator):**
  - Restored all **136/136 exact verbatim §21 requirement IDs** (`COG-01..15`, `MEM-01..13`, `AGT-01..12`, `AUT-01..10`, `PERS-01..13`, `INT-01..13`, `UI-01..12`, `MM-01..10`, `RES-01..06`, `JOB-01..10`, `SEC-01..14`, `LRN-01..08`) + **61** individual extended rows (`DRM-01..11`, `EVO`, `META`, `WM`, `DI`, `MA`, `ASDA`, `CLOSE-01..09`) in `docs/testing/closure-matrix.json` and `docs/testing/closure-report.md`.
  - **Honest §21 Denominators (`n=136`):** `62 PASS`, `33 PARTIAL`, `2 OPEN` (`SEC-09`, `SEC-10`), `1 BLOCKED` (`AGT-10`), `9 OPTIONAL_DISABLED`, `29 NOT_IMPLEMENTED` (`runtime_integrated=81`, `production_enabled=75`, `live_external_verified=0`).
  - **Strict Validator (`scripts/validate_closure_matrix.py`, `tests/test_closure_matrix.py` `9/9`):** Adversarially rejects 115-ID omission, reassigned wording, duplicate IDs, nonexistent evidence, disabled-as-production, test-only-as-integrated, and mock-as-live.
- **Batch B1 (Full Daemon Capability Sync + Ordinary ASDA/GOAP Task Dispatch):**
  - Extended `GET /v1/worker/capabilities` (`crates/api/src/workspace_api.rs`, `crates/controller/src/lib.rs`) with controller-authorized `active_prompts` and `active_skills`; wired all 5 capabilities (`with_active_prompt`, `with_active_skill`, `with_asda_registry`, `with_classical_classifier`, `with_metacognitive_control`) into `crates/worker/src/main.rs`.
  - Wired ordinary `WorkerRuntime::process_next_task_with_pre_dispatch_hook` (`crates/worker/src/lib.rs`) to automatically dispatch active ASDA offline skills (invoking `detect_capability_gap` when missing) and deterministic GOAP/symbolic plans with `0` LLM calls (`tests/batch_b_runtime_dispatch_and_sync.rs` `3/3`).
- **Batch B2 (Production Dream Engine Consumer):**
  - Implemented `DurableStore::consume_next_queued_classical_dream` (`crates/memory/src/classical_dream.rs`): atomic `queued -> running -> completed/failed` lease claim, `0`-token training, durable `evolution_candidates` registration, and `evolution_paused`/`global_pause` enforcement (`tests/batch_b_dream_consumer.rs` `2/2`).
- **Verification:** `validate_closure_matrix.py` + `24/24` Python tests + `just check` + `just test-all` PASS (`0` failures); all 4 live workstation services `active`. Next unblocked batches: **Batch C** (Unified Cognitive Kernel, working memory, belief revision) and **Batch D** (remaining required §21 capabilities & browser containment).

---

## Full-System Closure `CLOSE-01`..`CLOSE-09` & `F0`/`F1` Oracle Repair — T-161..T-169 (2026-12-09)

- **`CLOSE-01` & `CLOSE-02` (Real Daemon Wiring & Controller Capability Sync):** Mounted authenticated `GET /v1/worker/capabilities` (`crates/api/src/workspace_api.rs`, `crates/controller/src/lib.rs`) and wired `crates/worker/src/main.rs` (`--no-llm`/`COGOS_NO_LLM`, `.with_metacognitive_control(...)`, HTTP-synced `.with_asda_registry(...)`, `.with_classical_classifier(...)`, `global_paused` enforcement, zero remote SQLite access). Verified in `tests/close01_close02_daemon_wiring.rs` (`2/2`).
- **`CLOSE-03` (Fair Multi-Dream Scheduler & Durable Error Recording):** Replaced `LIMIT 8` scope cap in `crates/memory/src/evolution.rs` with fair least-recently-dreamed ordering across all scopes, multi-cycle System 0 dispatch (`consolidation`, `light`, `forgetting_compaction`, durable queued `classical_ml_learning` & `deep`), and durable `dream_runs` `status='failed'` error recording. Verified in `tests/close03_durable_multi_dream_scheduler.rs` (`3/3`).
- **`CLOSE-04` (Explicit Schema v16 Migration, CAS & Immutable Gap Identity):** Added `migrations/0016_asda_durable_state.sql` (`schema_version = 16`, migrating fresh, v15-no-ASDA, and v15-legacy-snapshots cleanly), `save_asda_registry_cas` rejecting stale writers, and immutable `(gap_id, originating_task_id, scope)` binding. Verified in `tests/close04_asda_v16_migration_and_cas.rs` (`5/5`).
- **`CLOSE-05` & `CLOSE-06` (Repaired Release Oracle):** Hardened `scripts/harness.py::verify_release` with strict 24h elapsed/continuity/thermal/corrupt-JSONL soak validation, content-verified ATS/failover/manifest gates, and `predeployment_readiness` (`6/6 PASS`) vs `postdeployment_acceptance` (`1/2 OPEN` at `60` soak samples / `14.82h`) separation. Verified in `tests/test_harness_oracle.py` (`15/15`).
- **`CLOSE-07` & `CLOSE-08` (HTTPS & Chromium Containment):** Cleared curl env + `--disable` + `--noproxy '*'` + observed peer IP verification + streaming byte cap, and fail-closed public Chromium containment + strict non-zero exit rejection in `crates/tools/src/public_research.rs`. Verified in `tests/close07_close08_network_hardening.rs` (`5/5`).
- **`CLOSE-09` & `F0` (Machine-Checked Closure Matrix):** Generated `docs/testing/closure-matrix.json` (`44` rows: `34` required, `10` optional, `40` implemented, `34` runtime-integrated, `38` independently verified, `20` real-hardware verified, `25` production-enabled, `2` open/blocked), `docs/testing/closure-report.md`, refreshed `docs/testing/defect-register.md` (`DEF-001..010` + `CLOSE-01..09`) and `docs/testing/feature-coverage.md`. Verified in `tests/test_closure_matrix.py` (`6/6`).
- **Verification:** `21/21` Python tests + `just check` + `just test-all` PASS (`0` failures); all 4 live workstation services `active`.

---

## Genuine Public-Internet HTTPS Research, Isolated Chromium, Durable SQLite ASDA & Adaptive `9B` Compiler-Guided Repair — T-156..T-160 (2026-12-09)

- **1. Honest Audit (`docs/reports/asda-runtime-integration-audit.md`):** Reevaluated `ASDA0`–`ASDA11` at `1f0ab43`, separating standalone/mock tests from live public HTTPS, durable SQLite, and `WorkerRuntime` integration.
- **2. Real Public HTTPS, Isolated Chromium & Independent Python OOXML Verifier (`crates/tools/src/public_research.rs`, `tests/asda_public_https_and_verifier.rs` `3/3`):**
  - `fetch_public_https_pinned`: enforces `https://` only, `--max-redirs 0`, DNS pre-resolution with `is_forbidden_ip` SSRF/Tailscale guard pinned via `--connect-to` (defeating DNS rebinding while preserving OpenSSL TLS validation), zero cookies/credentials.
  - `fetch_isolated_chromium_dom`: runs headless Chromium with ephemeral `--user-data-dir` (zero personal cookies/storage, auto-deleted on drop).
  - `verify_xlsx_independently_with_python`: independent Python stdlib `zipfile` + `xml.etree.ElementTree` OOXML `.xlsx` verifier (Unicode, numbers, provenance).
- **3. Live Public-Internet Discovery Experiment (`examples/bench_asda6_live_public_discovery.rs`, `docs/benchmarks/asda6-live-public-pdf-xlsx-discovery.md`, `var/audit-evolution/asda6-live-public-discovery.json`):**
  - Live HTTPS `crates.io` (`151.101.66.137`, `200`, `pdfsink-rs` etc.) + `api.github.com` (`140.82.113.5`, `200`) + isolated Chromium `example.com` (`172.66.147.243`, `isolated_profile_used=true`).
  - Built & independently verified 2-page PDF (`pdftotext`) -> XLSX via Python OOXML (`11` cells, both primary & unseen offline after SQLite restart, `0` LLM calls, `0 MiB` VRAM).
- **4. Durable SQLite ASDA & `WorkerRuntime` Reuse (`crates/memory/src/asda_store.rs`, `crates/worker/src/lib.rs`, `tests/asda_durable_sqlite_and_worker_reuse.rs` `1/1`):**
  - Persists `SkillAcquisitionRegistry` & `CapabilityGapRecord` in SQLite (keeping `schema_version = 15`), verified across real `drop` + `DurableStore::open` restart and `WorkerRuntime::execute_acquired_offline_skill` (`0` LLM calls, revocation blocks execution).
- **5. Adaptive `9B` Compiler-Guided Self-Rewrite (`crates/engineering/src/adaptive_repair.rs`, `tests/asda12_failure_classification.rs` `10/10`, `docs/benchmarks/asda12-adaptive-9b-compiler-guided-repair.md`, `var/audit-evolution/asda12-adaptive-9b-repair.json`):**
  - 3-attempt `1024`-token loop on isolated CPU-only `9B` (`18084`, `0 MiB` VRAM, cleanly stopped): eliminated `ASDA7` truncation (`finish_reason="stop"` on all 3 attempts), accurately classified `E0502`/`E0308` borrow-checker oscillation as `compilation_failure` (`fabricated_claim_detected=false`, `auto_activated=false`, main repo untouched).
- **Verification:** `just check && just test-all` PASS (`0` failures); all 4 live workstation services `active`.

---

## Parallel `ASDA9` Curriculum & Expanded Obsidian Export + `ASDA11` Security & Recovery Qualification — T-154..T-155 (2026-12-09)

- **1. `ASDA9` Bounded Self-Education Curriculum & Expanded Obsidian Export (`crates/cognition/src/curriculum.rs`, `crates/cli/src/main.rs`, `tests/asda9_curriculum_and_obsidian.rs` `3/3`):**
  - `plan_self_education_curriculum`: deterministically prioritizes authorized, goal-linked, feasible gaps by task demand, verified failures, and token savings penalized by risk & acquisition cost, enforcing `max_items`, `max_total_cost_ms`, `max_risk_score`, and `global_paused` (`0` selected).
  - Extended `cogctl obsidian export` to export `08-Skills/`, `12-Evolution/`, and `14-Models/model-capability-profiles.md` across both v13 and v15 SQLite DBs while preserving owner edits; refreshed `/home/gypsy/Documents/CognitiveOS-Vault` (`6` exported files, `sqlite_authoritative: true`).
- **2. `ASDA11` Security & Restart-Recovery Qualification (`crates/cognition/src/skill_acquisition.rs`, `tests/asda11_security_and_recovery.rs` `4/4`):**
  - Added `suspend_skill`, `revoke_skill` (clears active & rollback pointer, invalidates `independent_eval_passed`), and integrity-checked JSON checkpoint restart recovery (`to_checkpoint_json` / `from_checkpoint_json`).
  - Verified mid-acquisition restart recovery (zero duplicates, exact digest), mid-acquisition `GlobalPauseActive`, suspension/rollback/revocation lifecycle, and zero-network/zero-LLM offline durability (`NoLlmInferenceBackend`).
- **Verification:** `just check && just test-all` PASS (`0` failures); all 4 workstation services `active`. **All ASDA0–ASDA11 software phases are complete**; only the time-gated 24h Pi soak (`2026-12-10 03:10 CST`) and owner-authorized live `v13 -> v15` rollout remain.

---

## Parallel `ASDA10` Browser Skill, `ASDA8` Classical Regression/Anomaly & `ASDA7` Genuine `9B` Self-Rewrite Retry — T-151..T-153 (2026-12-09)

- **1. `ASDA10` Experiment 2 — Multi-Page Browser Workflow Acquisition (`crates/tools/src/browser_skill_acquisition.rs` `3/3`, `tests/asda10_browser_workflow_acquisition.rs` `2/2`):**
  - Implemented selector-resilient `BrowserWorkflowSkill` (`primary_class` -> `fallback_data_attr` -> `fallback_label_prefix`, `next_page` pagination with cycle detection, zero cookies/credentials, `requires_llm_at_runtime = false`).
  - Acquired & verified `mock_catalog_browser_skill:v1` on `v1` multi-page mock site (`4` items, `2` pages, `0` fallbacks), then reused on independently authored changed-layout `v2` (`4` items, `2` pages, `total_fallbacks_used > 0`, `missing_optional_fields = 1`, `0` LLM calls).
- **2. `ASDA8` Expanded Classical ML Beyond Classification (`crates/cognition/src/classical_regression.rs`, `tests/asda8_classical_regression_and_anomaly.rs` `1/1`):**
  - Pure-Rust zero-dep `LinearDurationRegressor` (OLS 4x4 Gaussian elimination, `mae_ms < 5.0`, calibrated OOD abstention), `ZScoreAnomalyDetector` (catches `450 ms` spike at `z > 3.0`), and `BayesianFailurePredictor` (Beta-Binomial 95% credible intervals, `sufficient_evidence = n >= 5`), 100% offline with `NoLlmInferenceBackend`.
- **3. `ASDA7` Genuine `9B` Self-Rewrite Retry (`examples/bench_asda7_9b_self_rewrite.rs`, `docs/benchmarks/asda7-9b-self-rewrite.md`, `var/audit-evolution/asda7-9b-self-rewrite.json`):**
  - Isolated CPU-only `9B` (`18084`, `0 MiB` VRAM, cleanly stopped) in detached `git worktree` + `bwrap --unshare-net --clearenv`: attempted a real char-scanning parser (`533290e2...`, `338` prompt / `420` completion tokens, `62.72 s`) unlike `4B`'s verbatim echo, hit `max_tokens = 420` with invalid Rust syntax + unclosed delimiter, and was deterministically `Rejected` (`exit_code = 1`, `fabricated_claim_detected = true`, `auto_activated = false`, main repo untouched).
- **Verification:** `just check && just test-all` PASS (`0` failures); all 4 workstation services `active`; `18084` stopped.

---

## `ASDA0`–`ASDA2`: Autonomous Capability-Gap Detection, Bounded Research & End-to-End Table-to-XLSX Vertical Slice — T-147..T-150 (2026-12-09)

- **`ASDA0` Audit (`docs/reports/asda0-browser-research-skill-audit.md`):** Independently audited `extension/`, `crates/connectors/`, `crates/engineering/src/self_rewrite.rs`, `crates/memory/src/evolution_e3.rs`, and `crates/cognition/src/metacognition.rs` at `9cb234d`, explicitly recording what is implemented vs. deferred (Playwright/live public web browsing remains disabled pending ASDA2 expansion).
- **`ASDA1`–`ASDA5` Core (`crates/cognition/src/skill_acquisition.rs`, `tests/asda1_asda5_core_policy.rs` `6/6`):**
  - `detect_capability_gap`: checks active skills/tools/classical models/GOAP actions first to prevent redundant research; denies `Authorization` gaps (`authorization_gap_cannot_trigger_research`) and `global_pause` (`global_pause_active`).
  - `ResearchPolicy::validate_url`: denies SSRF (`169.254.*`, `10.*`, `192.168.*`, `100.64.*`, loopback unless test-allowlisted), `file://`, embedded `@` credentials, and unlisted hosts.
  - `SkillAcquisitionRegistry`: enforces quarantine non-execution, immediate rejection of prompt-injected / shell-piping `SKILL.md` candidates, exact-digest activation, failed-update non-overwrite of working v1, and rollback.
  - Added strict-CSP (zero `<script>`) **Skill Acquisition Center (ASDA)** card to `/dashboard/evolution` (`crates/dashboard/src/views.rs`).
- **`ASDA2` Bounded HTTP, `bwrap` Lab Probe & End-to-End Vertical Slice (`crates/tools/src/asda_vertical_slice.rs` `6/6`, `tests/asda0_asda2_vertical_slice.rs` `1/1`):**
  - End-to-end test proves: unfamiliar task (`NoLlmInferenceBackend`) -> gap detection -> unauthenticated bounded HTTP fetch (`0` cookies/auth headers) -> malicious `SKILL.md` quarantined & rejected -> real `bwrap --unshare-net --clearenv` isolation probe -> pure-Rust table-to-XLSX synthesis verified independently via `DEF-004` (`parse_bounded_xlsx_bytes`) -> exact-digest promotion -> original task resumed -> second unseen CSV task reused **100% offline & LLM-free** without redundant research -> failed v2 update preserves v1.
- **Verification:** `just check && just test-all` PASS (`0` failures); all 4 live workstation services `active`.

---

## Non-LLM Dream + GOAP Runtime, Real `4B` vs `9B` Cross-Model Transfer & Live Obsidian Vault — T-144..T-146 (2026-12-09)

- **1. Non-LLM Dream Learning Loop & GOAP Runtime (`crates/memory/src/classical_dream.rs`, `crates/worker/src/lib.rs`, `tests/ma4_ma5_non_llm_dream_and_goap_runtime.rs` `2/2`):**
  - `DurableStore::run_classical_ml_learning_dream`: trains `NaiveBayesTextClassifier` strictly from verified, non-deleted `experience_episodes` (`llm_tokens_used = 0`), evaluates on independent held-out data, rejects under-sampled or sub-threshold candidates, and returns exact-digest promoted classifier for `WorkerRuntime::with_classical_classifier`.
  - `WorkerRuntime::execute_goap_symbolic_plan`: runs `SymbolicKnowledgeBase::derive_fixpoint` + `plan_goap_astar` + `validate_deterministic_plan` at `0` LLM calls (`goap_plan:<digest12>`), failing closed on missing permissions.
- **2. Real `4B` vs `9B` Cross-Model Benchmark (`examples/bench_ma2_cross_model_4b_9b.rs`, `docs/benchmarks/ma2-cross-model-4b-vs-9b.md`, `var/audit-evolution/ma2-cross-model-4b-9b.json`):**
  - Isolated CPU-only `9B` (`18084`, `0 MiB` VRAM, cleanly stopped after run) vs live `4B` (`18083`, `0 MiB` VRAM) on `n=12` balanced protected slice:
    - **#1 `Level4_4B_CPU_DI1`:** `100.0%` (`12/12`, `1.000` F1, `1,918` tok, `12.97 s`) — empirically outperformed `9B`, validating observed-performance routing over parameter count.
    - **#2 `Hybrid_NB_to_9B`:** `83.3%` (`10/12`, `0.804` F1, `1,100` tok **`-42.5%`**, `14.45 s` **`2.16×` faster** than `9B`-only).
    - **#3 `Level4_9B_CPU_Transfer_DI1`:** `83.3%` (`10/12`, `+16.6 pp` over `9B` baseline `66.7%`, `evaluate_cross_model_transfer` **`approved`**).
    - **#4 `Level3_NaiveBayes`:** `75.0%` (`9/12`, `0` tok, `0.12 ms` — beat `9B` baseline `66.7%`).
- **3. Live Local Obsidian Vault:** Exported read-only Pi snapshot (`pi-live-v13.db`) into `/home/gypsy/Documents/CognitiveOS-Vault` (`5` live goals in `02-Goals/`, `sqlite_authoritative: true`, clean `cogctl obsidian import` round-trip with `untrusted_instruction_count: 0`, `auto_applied: false`).
- **Verification:** `just check && just test-all` PASS (`0` failures); all 4 workstation services `active`; `18084` stopped.

---

## Parallel `MA7`–`MA8` Obsidian CLI/UI, `MA2`–`MA3` Model-Agnostic Eval & `MA5` Symbolic/GOAP Planner — T-141..T-143 (2026-12-09)

- **1. `MA7`–`MA8` Obsidian CLI & Strict-CSP UI (`crates/cli/src/main.rs`, `crates/dashboard/src/views.rs`, `tests/ma7_obsidian_cli_and_ui.rs` `2/2`):**
  - Added `cogctl obsidian export --db <path> --vault <dir> [--scope <scope>]` (exports SQLite `wm_observations` + `goals` into the 16-folder vault layout with `sqlite_authoritative: true`) and `cogctl obsidian import --vault <dir>` (returns reviewable proposals with `auto_applied: false` and prompt-injection detection).
  - Added strict-CSP (zero `<script>`) **Obsidian Knowledge Bridge** card to `/dashboard/evolution`.
- **2. `MA2`–`MA3` Model-Agnostic Eval Harness & Model-Specific Registry (`crates/cognition/src/model_agnostic_eval.rs`, `examples/bench_ma2_model_agnostic_eval.rs`, `tests/ma2_ma3_model_agnostic_eval.rs` `5/5`, `just bench-ma2-model-agnostic`):**
  - Implemented `ModelAgnosticRegistry` (strict `(model_id, backend_id, task_category)` candidate binding, exact-digest promotion, rollback, and fail-closed `evaluate_cross_model_transfer`).
  - Live benchmark (`var/audit-evolution/ma2-model-agnostic-eval.json`, `n=12` balanced slice, `127.0.0.1:18083`, `0 MiB` VRAM, real backend tokens): **#1 `Hybrid_NB_to_4B`** (`12/12`, `1,104` tok, `6.66 s`), **#2 `Level4_4B_CPU`** (`12/12`, `1,918` tok, `13.09 s`), **#3 `Level3_NaiveBayes`** (`9/12`, `0` tok, `0.08 ms`, LLM-independent), **#4 `NoLlm`** (`12/12` typed refusals, `0` crashes).
- **3. `MA5` Deterministic Symbolic Rule Engine & GOAP/A* Planner (`crates/cognition/src/symbolic_planner.rs`, `tests/ma5_symbolic_and_goap_planner.rs` `5/5`):**
  - Implemented bounded forward-chaining Datalog-style `SymbolicKnowledgeBase` (`?var` unification, scope isolation, `rule:<id>` provenance, cycle/fact bounds, and fail-closed `PolicyDenied` on policy-overriding rules) and deterministic `plan_goap_astar` + independent `validate_deterministic_plan` (permission filtering, admissible heuristic, SHA-256 plan digest).
- **Verification:** `just check && just test-all` PASS (`0` failures); all 4 live workstation services `active`.

---

## `MA10`: Production Hybrid Classical ML -> LLM Fast-Path & Real-Hardware Benchmark — T-139..T-140 (2026-12-09)

- **Production Runtime Integration (`crates/worker/src/lib.rs`, `tests/ma10_hybrid_classical_llm_runtime.rs`):**
  - Added `WorkerRuntime::with_classical_classifier(NaiveBayesTextClassifier)` into `process_next_task_with_pre_dispatch_hook`: high-confidence notes (`>= 0.78`) complete in microseconds with `0` LLM calls and `0` tokens (`backend_id = classical_nb:<name>:v<ver>:<digest12>`), while uncertain/ambiguous notes seamlessly escalate to the configured LLM backend (or `NoLlmInferenceBackend`).
- **Real-Hardware Hybrid Benchmark (`just bench-ma10-hybrid`, `docs/benchmarks/ma10-hybrid-classical-llm.md`, `var/audit-evolution/ma10-hybrid-classical-4b.json`):**
  - Dataset: `evals/classification_di1_protected_40.json` (`n = 40`), target: live `127.0.0.1:18083` (`ternary-bonsai-2-4b-ptq1_0`, CPU-only, `0 MiB` VRAM, real backend token counters, `DI1` `model_generated_v1` `dd381111...`).
  - Result: **`36/40` (`90.0%`, `0.896` macro-F1 — identical accuracy to 4B-only)**, **`19/40` (`47.5%`) handled without LLM** (`100.0%` precision on covered notes), **`3,309` vs `6,379` real tokens (`-48.1%`)**, **`20.38 s` vs `45.39 s` (`2.23×` real-hardware speedup)**.

---

## `MA0`, `MA4`, `MA6`, `MA7`–`MA8`: Classical ML, Explicit `NoLlm` Mode & Obsidian Bridge — T-135..T-138 (2026-12-09)

- **`MA0` Audit (`docs/reports/ma0-model-dependency-and-inventory.md`):** Mapped every CognitiveOS capability by LLM dependency and inventoried all locked/installed models (`4B`, `9B`, `27B`, `2B`, `Qwen4-35B` blocked).
- **`MA4` Classical ML (`crates/cognition/src/classical_ml.rs`, `just bench-ma4-classical`, `docs/benchmarks/ma4-classical-ml-vs-llm.md`):** Zero-dep pure-Rust Multinomial Naive Bayes (`unigram+bigram`, Laplace smoothing, confidence+margin abstention, exact SHA-256 digest). Trained in `493 µs` on `n=60` (`13.9 KB` serialized): on `classification_di1_protected_40.json` (`n=40`) achieved **`29/40` (`72.5%`) overall**, **`100.0%` precision (`0.0` selective risk) on `47.5%` covered notes (`19/19`)**, **`5.86 µs`/note**, **`0` tokens**, **`0 MiB` VRAM**.
- **`MA6` Explicit `NoLlm` Mode (`crates/inference/src/lib.rs`):** Added `NoLlmInferenceBackend` returning typed `no_llm_mode_active` refusal while deterministic tasks, classical ML, symbolic math, world model, PDF/DOCX/XLSX parsing, and Obsidian bridge remain 100% operational (`tests/ma4_ma8_classical_nollm_obsidian.rs`).
- **`MA7`–`MA8` Optional Obsidian Bridge (`crates/tools/src/obsidian_bridge.rs`):** SQLite remains authoritative; pure-Rust 16-folder Markdown + YAML frontmatter export with wikilinks, atomic writes, scope filtering, secret scrubbing, owner-edit conflict preservation, deletion propagation, symlink denial, and reviewable import proposals flagging embedded prompt injections.

---

## Isolated `MC9` / `DI9` Live Pi `v13 -> v15` Dry-Run Migration & Rollback Drill — T-133..T-134 (2026-12-09)

- **Dry-Run Drill (`examples/drill_v13_to_v15_migration.rs`, `just drill-v15-migration`, `var/audit-daily/v13-to-v15-dry-run-drill.json`):**
  - Pulled read-only snapshot of live Pi backup `cognitive-backup-20261209T143243Z-6067.db` (`696,320 B`, SHA-256 `f9f73dbca1d53169...`, `live_pi_modified = false`).
  - Verified ChaCha20-Poly1305 AEAD encrypted pre-upgrade backup (`696,372 B`) + isolated restore (`restore_integrity_ok = true`, exact SHA-256 match).
  - Verified atomic `v13 -> v14 -> v15` migration (`post_schema_version = 15`, `post_evolution_paused = true`, all new `v14`/`v15` tables queryable) and `EVO-T31` fail-closed guard blocking blind `v15 -> v13` downgrade.
- **Controlled Rollout Runbook:** `docs/runbooks/v15-production-rollout-plan.md` ready for owner authorization once the 24h Pi soak window completes (`2026-12-10 03:10 CST`).

---

## `DI2`+`DI5`, `DI8` Self-Rewrite & `DEF-004` Multimodal Docs — T-126..T-132 (2026-12-09)

- **Slice 1 (`829b1d0`, `DI2` + `DI5`):** Wired `ActiveLearnedPrompt` into `WorkerRuntime::process_next_task` & `LocalHttpLlamaBackend::with_system_prompt`, added SQLite concept persistence (`persist_discovered_concept` / `promote_validated_concept` with source-deletion cascade), and added real 2-step sandboxed durable composed execution (`execute_durable_composed_note_pipeline` with idempotent restart recovery). Verified in `tests/di2_di5_runtime_prompt_concepts_composition.rs`.
- **Slice 2 (`94a1736`, `DI8`):** Executed real `git worktree` + `bwrap --unshare-net` self-rewrite experiment (`just bench-di8-self-rewrite`, `docs/benchmarks/di8-real-self-rewrite.md`, `var/audit-evolution/di8-self-rewrite.json`) on `evaluate_deterministic_arithmetic("17*24")`. Recorded honest negative result: `4B` CPU echoed the original function (`e3b0c442...`), and `SelfRewritePolicy` returned `verdict = Rejected`, `fabricated_claim_detected = true`, `auto_activated = false` (main repo untouched).
- **Slice 3 (`DEF-004`):** Implemented pure-Rust, zero-new-dependency bounded PDF (`%PDF-`, `BT..ET` `page N`), DOCX (`word/document.xml`), and XLSX (`xl/sharedStrings.xml` + `sheet*.xml`) extractors in `crates/tools/src/multimodal.rs` with pre-read `max_bytes` checks, ZIP path-traversal denial, and anti-zip-bomb uncompressed limits; wired directly into `cogctl doc-qa` (`crates/cli/src/main.rs`). Verified in `tests/def004_multimodal_docs.rs`.
- **Live Pi Soak & Services:** `var/pi-soak.jsonl` at **`52` samples** (`12h 49m` elapsed, `33.1°C`, `throttled=0x0`, `7,539 MiB` free RAM, all services `active`), `~11h 11m` remaining to `2026-12-10 03:10 CST`. All 4 workstation services `active`.

---

## `DI0`–`DI1`: Unified Call-Site Audit & Genuine Model-Generated Prompt Optimization (`27.5% -> 90.0%`) — T-122..T-125 (2026-12-09)

- **`DI0` Audit (`docs/reports/di0-unified-evidence-matrix.md`):** Reconciled all subsystems honestly, separating production-wired runtime paths from test-only kernel functions (`execute_composed_workflow`, `extract_concept_from_experiences`, `evaluate_analogical_transfer`, `predict_task_outcome`).
- **`DI1` Autonomous Model-Generated Prompt Experiment (`evals/classification_di1_protected_40.json`, `just bench-di1-auto-prompt`, `docs/benchmarks/di1-autonomous-prompt-opt.md`, `var/audit-evolution/di1-autonomous-prompt-opt.json`):**
  - Fresh protected 40-note set (`10 project`, `10 reminder`, `10 other`, `10 abstain`, typos, negation, embedded prompt injection), **0 overlap** with prior sets, live `127.0.0.1:18083` (`4B` CPU, `0 MiB` VRAM, real backend token counters).
  - From 5 dev-probe failures (`1,081` total learning tokens), `4B` itself authored **`model_generated_v1`** (`dd381111...`): **`36/40` (`90.0%`, `0.896` macro-F1, `100%` project/reminder/other recall, `60%` abstain, `45.39 s`)**, beating Baseline `11/40` (`27.5%`), `model_generated_v2` `32/40` (`80.0%`), and reference human-designed B `33/40` (`82.5%`).
- **Verification:** `just test-metacognition` (`18/18` pass including `tests/di1_autonomous_prompt_lifecycle.rs`), `just check && just test-all` PASS. All 4 live workstation services remain `active` and untouched; Pi 4B remains on schema v13 collecting 24h soak toward `2026-12-10 03:10 CST`.

---

## `WM4`, `WM7`, Actual `WM8` Compositional Execution & Fresh Protected `4B` Generalization — T-118..T-121 (2026-12-09)

- **Kernel (`crates/cognition/src/conceptual_intelligence.rs`):**
  - **WM4:** `plan_lowest_cost_observation` (active perception selecting lowest-cost fresh authorized source, falling back to `OwnerClarification`) & `validate_neuro_symbolic_proposal` (policy + symbolic arithmetic/constraint gate).
  - **Concept Formation & WM7:** `extract_concept_from_experiences` (hypothesis-by-default preserving prerequisites), `evaluate_analogical_transfer` (structural overlap over superficial keywords, rejecting misleading traps & negative transfer), and `detect_novelty_or_ood` (safe fallback on unsupported formats/zero evidence).
  - **Actual WM8 Executor:** `execute_composed_workflow` runs validated multi-skill DAGs step-by-step in topological order, enforcing per-step permission & `global_pause` checks, parent token/wall budgets, failure propagation, and exact input/output SHA-256 traces.
- **Fresh Protected `4B` Generalization (`evals/classification_fresh_30.json`, `just bench-ci-fresh-4b`, `docs/benchmarks/ci-fresh-4b-and-wm4-wm7-wm8.md`, `var/audit-evolution/ci-fresh-4b-eval.json`):**
  - Zero overlap with `classification_100.json`, real `4B` CPU inference (`127.0.0.1:18083`, `0 MiB` VRAM, real backend token counters): **A** `11/30` (`36.7%`, `0.177` F1) -> **B (`human_designed_prompt`)** **`30/30` (`100.0%`, `1.000` F1)** -> **B+F (`human_designed_hybrid`)** **`30/30` (`100.0%`, `1.000` F1, `3,740` vs `3,990` real tokens, `2.05 s` faster)**.
- **Verification:** `just test-metacognition` (`17/17` pass including `tests/ci_wm4_wm7_wm8_integration.rs` `3/3`), `just check && just test-all` PASS. All 4 live workstation services remain `active` and untouched; Pi 4B remains on schema v13 collecting 24h soak toward `2026-12-10 03:10 CST`.

---

## `WM6` + `WM8`: Empirical Prediction, Counterfactual Replay & Compositional Intelligence — T-115..T-117 (2026-12-09)

- **Kernel (`crates/cognition/src/world_intelligence.rs`):**
  - **WM6 Predictive & Counterfactual:** `predict_task_outcome` refuses to fabricate probabilities for `n < 3`, reports empirical rate + 95% uncertainty half-width for `n >= 3`, and enforces `authorizes_action = false`. `evaluate_predictions_against_outcomes` computes Brier score & latency MAE. `evaluate_counterfactual_replay` evaluates alternative strategies on recorded traces with `simulated_only = true` and `0` external side effects.
  - **WM8 Compositional Intelligence:** `validate_and_compose_skills` validates typed I/O edges (`up.output_type == down.input_type`), enforces permission ceilings, rejects cycles via Kahn's topological sort, enforces parent-child token & wall-clock budgets, and computes an exact SHA-256 composition digest; `simulate_composed_workflow` performs zero-side-effect dry-run feasibility checks.
- **Verification:** `just test-metacognition` (`14/14` pass including `tests/wm6_wm8_predictive_counterfactual_composition.rs` `2/2`), `just check && just test-all` PASS. Live Pi 4B (schema v13) and all workstation services remain `active` and untouched pending 24h soak completion (`2026-12-10 03:10 CST`).

---

## `WM3` + `WM5`: Dynamic Temporal World Model, Cognitive Grounding & Bounded Causal Reasoning — T-111..T-114 (2026-12-09)

- **Schema v15 & Store (`migrations/0015_world_model_and_causal.sql`, `crates/memory/src/world_model_wm3.rs`):**
  - `wm_observations` & `wm_causal_hypotheses` with full provenance, temporal separation (`event_time_ms` vs `observed_at_ms`), `valid_from_ms`/`valid_until_ms` windows, and `deleted_at_ms` tombstones.
  - `record_world_observation` & `query_world_state_as_of`: distinguishes yesterday's model, today's active model, and a `planned_change` (never returned as active reality); downgrades empty-source `observed_fact` fail-closed to `hypothesis`; blocks non-owner contradictions from silently overwriting `owner_confirmed` facts (`evidence_state='contradicted'`).
  - `invalidate_world_records_by_source`: cascades source deletion to both dependent `wm_observations` and `wm_causal_hypotheses`.
  - `record_causal_hypothesis`: enforces temporal ordering (`cause < effect`), distinguishes `correlation_only` vs `temporal_association` vs `intervention_supported`, and keeps claims with uncontrolled confounders or missing intervention evidence strictly as `hypothesis`.
- **API & UI (`crates/api/src/workspace_api.rs`, `crates/dashboard/src/views.rs`):** Mounted `GET /v1/evolution/world-model` and added strict-CSP (`default-src 'none'`, zero `<script>`) **Dynamic World Model & Causal Hypotheses** panel to `/dashboard/evolution`.
- **Verification:** `just test-metacognition` (`12/12` pass including `tests/wm3_wm5_world_model_and_causal.rs` `3/3`), `just check && just test-all` PASS. Live Pi 4B (schema v13) and all workstation services remain `active` and untouched pending 24h soak completion (`2026-12-10 03:10 CST`).

---

## `WM0`–`WM2`: Genuine `4B` Classification Recovery (`35.0% -> 92.5%`) & Bound Telemetry (`DEF-010`) — T-108..T-110 (2026-12-09)

- **`WM0` Audit (`docs/reports/wm0-4b-failure-and-grounding-audit.md`):** Diagnosed the `T-107` `4B` `"reminder"` collapse and identified `DEF-010` (telemetry forgery on genuinely completed tasks).
- **`WM2` Bound Trusted Telemetry (`crates/memory/src/metacognition_store.rs`):** Added `TrustedTelemetryBinding` + `record_verified_telemetry_bound` verifying `status='completed'`, exact `scope`, exact `lease_generation`, exact `worker_id`, exact `backend_id`, exact `result_digest_sha256`, non-negative resource counters, and duplicate prevention against SQLite `tasks`. Covered by `tests/wm0_wm2_telemetry_and_4b_evolution.rs` (`9/9` in `just test-metacognition`).
- **`WM1` Real `4B` Held-Out Experiment (`evals/classification_100.json`, `just bench-wm1-4b`, `docs/benchmarks/wm1-4b-classification-experiment.md`, `var/audit-evolution/wm1-4b-classification-experiment.json`):**
  - Target: live `127.0.0.1:18083` (`ternary-bonsai-2-4b-ptq1_0`, CPU-only, `0 MiB` VRAM, real backend token counters) on independent 40-example `held_out` partition (`12 project`, `12 reminder`, `12 other`, `4 abstain`).
  - Real `4B` `DRM-04` Deep Dream over 4 `Config A` failures diagnosed the `"reminder"` bias citing all 4 episode IDs (`270` prompt / `154` completion tokens).
  - **Config A (Terse Baseline):** `14/40` (`35.0%`, `0.192` macro-F1; `project` `16.7%`, `other` `0.0%`).
  - **Config B (Explicit Class Defs + Strict JSON):** **`37/40` (`92.5%`, `0.877` macro-F1, `+57.5 pp`)** — `project` **`100%`**, `reminder` **`100%`**, `other` **`91.7%`**, `abstain` `50.0%` (`pass`, `becda28b...`).
  - **Config C (Few-Shot without Defs):** `28/40` (`70.0%`, `0.557` macro-F1); **Config F (Hybrid Abstain + C):** `32/40` (`80.0%`, `0.838` macro-F1, `abstain` **`100%`**).
- **Live Services Untouched:** All 4 workstation services remain `active`; Pi 4B remains on schema v13 collecting 24h soak toward `2026-12-10 03:10 CST`.

---

## Independent Benchmark Audit, `DEF-009` Forged-Telemetry Fix & Genuine `4B` Ablation — T-105..T-107 (2026-12-09)

- **Honest Audit (`docs/reports/benchmark-100-and-architecture-audit.md`):** Documented that `bench_intelligence_100.rs` is a deterministic control-flow regression check (not proof of general intelligence) due to simulated outcomes, circular prompt prefixes, and estimated tokens.
- **Security Fix (`DEF-009`, `crates/memory/src/metacognition_store.rs`):** Added `record_metacognitive_outcome_checked` so `POST /v1/evolution/metacognition/record` rejects (`403 PolicyDenied: forged_verified_outcome_denied`) any claim of `verified_correct: true` unless `task_id` is genuinely `status = 'completed'` in SQLite `tasks`. Covered by `tests/adversarial_cognitive_eval.rs` (`8/8` tests in `just test-metacognition`).
- **Genuine Local-Model `4B` Ablation (`just bench-cognitive-e2e`, `docs/benchmarks/real-cognitive-e2e-ablation.md`, `var/audit-evolution/real-cognitive-e2e-ablation.json`):**
  - Target: live `127.0.0.1:18083` (`ternary-bonsai-2-4b-ptq1_0`, CPU-only, `0 MiB` VRAM, **100% real backend `usage` token counters**), 10 unseen non-leaked tasks.
  - **Baseline (All-LLM `4B`):** `5/10` (`50.0%`), `10` LLM calls, `532` real tokens (`432` prompt + `100` completion), `17,264.1 ms` (`17.4` verified tasks/min).
  - **Unified Cognitive Executive (`MC3` + `MC5` + Real `4B`):** **`7/10` (`70.0%`)**, **`5` LLM calls (`-50%`)**, **`264` real tokens (`-50.4%`, `-90.0%` completion)**, **`1,285.1 ms` (`13.4×` faster, `326.8` verified tasks/min)**. Honestly observed `4B` collapsing to `"reminder"` on `3/5` unseen natural-language notes, confirming `9B`/skills are needed for routine classification.
- **Live Services Untouched:** All 4 workstation services remain `active`; Pi 4B remains on schema v13 collecting 24h soak toward `2026-12-10 03:10 CST` (`MC9`).

---

## Closing `MC2`–`MC5`, Trusted Provenance & 100-Task Intelligence Benchmark — T-101..T-104 (2026-12-09)

- **Full `META-T01..T36` Audit:** `docs/reports/metacognition-full-audit.md`.
- **MC2–MC5 Kernel Closure (`crates/cognition/src/metacognition.rs`):**
  - **MC2:** `select_capable_backend` enforces policy tool authorization, context bounds, profile freshness TTL, and live hardware fallback (ranks by observed reliability, not parameter count).
  - **MC3:** 8-state `EpistemicClaim::validated` (downgrades unsupported facts & expired claims fail-closed), 7-state `assess_answerability`, and `CalibrationProfile::selective_risk_and_coverage`.
  - **MC4:** `evaluate_expected_value_of_computation` (cost-aware escalation gate) and `MonitoringLoop::record_event_with_input_digest` (legitimate advancing inputs reset repeat counters instead of false loop termination).
  - **MC5:** `run_evidence_driven_correction` (8 error categories) + `evaluate_deterministic_arithmetic` (`META-T12`).
- **§13 Trusted Execution Provenance (`crates/controller/src/lib.rs`):** `ControllerService::complete_verified` automatically persists verified `metacognitive_records` directly from trusted controller completion.
- **100-Task Intelligence Benchmark (`evals/metacognition_100.json`, `just bench-intelligence-100`, `docs/benchmarks/intelligence-100-mc2-mc5.md`):**
  - 20 distinct categories (`40 dev / 20 val / 40 held_out`), **Configs A–E**: `Config A` (`60/100`, `100` calls, `180.0` est. tok, risk@0.8 `0.400`) -> `Config C` (`90/100`, `65` calls, `109.5` tok, risk@0.8 `0.000`) -> `Config D` (`100/100`, `60` calls, `103.5` tok, `10` beneficial / `5` harmful blocked) -> `Config E` (`100/100`, **`55` calls `-45%`**, **`97.5` est. tok `-45.8%`**).
- **Verification:** `just test-metacognition` (`6/6` pass across `mc0_mc1`, `mc2_mc5`, `mc6_mc8`), `just check && just test-all` PASS. Live services remain `active` and untouched pending 24h Pi soak completion (`2026-12-10 03:10 CST`) and `MC9` owner authorization.

---

## Metacognitive Memory, Strategy Evolution, Meta-Audit & UI (`MC6`–`MC8`) — T-097..T-100 (2026-12-09)

- **Schema v14 & Store (`migrations/0014_metacognition_memory.sql`, `crates/memory/src/metacognition_store.rs`):**
  - Durable `metacognitive_records` & `metacognitive_strategy_evals` tables with restart persistence (`META-T27`), task deletion propagation into both `metacognitive_records` and `experience_episodes` (`META-T26`), and automatic forwarding of verified cognitive lessons to the Dream Engine when evolution is opted in (`META-T29`).
  - Empirical calibration (`compute_empirical_calibration`: Brier score & 5-bin ECE, `META-T21`) and historical strategy recommendation (`recommend_strategy_from_history`, `META-T08`/`META-T30`).
  - Independent baseline-vs-candidate strategy evaluation (`evaluate_strategy_candidate_independently`) enforcing immutable `trusted_evaluator_criteria_sha256()` (`META-T33`), rejecting inferior candidates (`META-T31`), requiring exact SHA-256 digest on promotion (`META-T30`), and bounded offline meta-metacognitive audit (`run_meta_metacognitive_audit`, `MC8`).
- **API & Metacognition Center UI (`crates/api/src/workspace_api.rs`, `crates/dashboard/src/views.rs`):**
  - Mounted `GET /v1/evolution/metacognition` and `POST /v1/evolution/metacognition/record`; extended `/dashboard/evolution` with strict-CSP, zero-`<script>` **Metacognition Center** displaying real empirical accuracy, Brier score, mean tokens/task, harmful revisions blocked, evaluated strategies, and recent records (`META-T35`).
- **Verification & Real-Hardware Live Benchmark:**
  - `just test-metacognition` -> **PASS** (`4/4` across `metacognition_mc0_mc1` + `metacognition_mc6_mc8`).
  - `just bench-metacognition-live` (`docs/benchmarks/metacognition-mc6-mc8.md`, `var/audit-evolution/metacognition-mc6-mc8-live.json`) against live `127.0.0.1:18083` (`4B` CPU, `0 MiB` VRAM): **`100%` accuracy (`6/6`)**, **`2.50×` speedup (`1,340.24 ms -> 536.00 ms`)**, **`-50%` tokens**, **Brier `0.0200`**, **ECE `0.1050`**, independent strategy eval **`pass`** (`meval-2ea0357185993ecf`).
  - Live Pi 4B (schema v13) and all workstation services remain `active` and untouched pending 24h soak completion (`2026-12-10 03:10 CST`) and owner authorization (`MC9`).

---

## Metacognitive Architecture & Executive Control (`MC0`–`MC1`) — T-095..T-096 (2026-12-09)

- **MC0 Audit (`docs/reports/metacognition-mc0-audit.md`):** Audited `d524091` across `cognition`, `worker`, `inference`, `controller`, `memory`, `verifier`, and `policy`.
- **MC1 Kernel (`crates/cognition/src/metacognition.rs`):** Zero-new-dependency typed contracts for `TaskAssessment`, `CognitiveSelfModel` / `CapabilityProfile` (stale invalidation on model/software/permission change), `CalibrationProfile` (empirical Brier score & ECE), `CognitiveBudget`, `MonitoringLoop` (progress fingerprinting, circular `A -> B -> A -> B` plan detection, context-pressure reduction), `ExecutiveMetaController` (`MetaDecision` with `policy_authoritative = true`, denying blind retries on `unknown_external_outcome`), and `evaluate_revision` (harmful/unsupported revision guard).
- **Production `WorkerRuntime` Integration (`crates/worker/src/lib.rs`):** Wired `with_escalated_backend` and `with_metacognitive_control` directly into `WorkerRuntime::process_next_task`. Same production execution engine now runs trivial tasks via System 0 (`deterministic_rule:tag_prefix` or `learned_skill:*`, `0` LLM calls), straightforward tasks on System 1, complex tasks on System 2, and halts repeated malformed outputs within `CognitiveBudget`.
- **Verification & Overhead:**
  - `just test-metacognition` -> **PASS** (`2/2` covering `META-T01..T06`, `T09..T11`, `T13..T25`, `T28`).
  - `just bench-metacognition` (`docs/benchmarks/metacognition-mc1.md`, `var/audit-evolution/metacognition-mc1-bench.json`) -> **`0.25 µs` median / `0.36 µs` p99** across `10,000` cycles (`0` LLM tokens, `0 MiB` VRAM).
  - **Next Slice (`MC6`–`MC8`):** Persistent SQLite metacognitive memory + live `4B`/`9B` calibration dataset, Evolution Center Metacognition panel (`META-T35`), and meta-metacognitive evaluator (`META-T33/T36`).

---

## Real-Hardware `DRM-04` Deep Dream & Autonomous Skill-Acquisition Speedup Benchmark — T-094 (2026-12-09)

- **Executable Benchmark:** `examples/bench_dream_and_skill.rs` (`just bench-skill-speedup`), report at `docs/benchmarks/skill-acquisition-speedup.md`, raw JSON at `var/audit-evolution/real-dream-and-skill-speedup.json`.
- **Target Hardware:** Live local `127.0.0.1:18083` (`ternary-bonsai-2-4b-ptq1_0`, CPU-only, **`0 MiB` VRAM overhead**, zero impact on live `8080` 27B server or Pi 4B).
- **Measured Results:**
  - **Phase A (Baseline 3 real LLM tasks via `WorkerRuntime`):** `2211.89 ms`, `1236.35 ms`, `1233.79 ms` -> **`1,560.68 ms` mean** (`llama_http:ternary-bonsai-2-4b-ptq1_0`), `3` auto-captured episodes.
  - **Phase B (Real-Model `DRM-04` Deep Dream):** `15,069.39 ms` (`240` prompt / `123` completion tokens), `model_cited_valid_snapshot_ids=true`, persisted `prop-14d87cdfc46c3d87` (`requires_review`).
  - **Phase C (`DRM-10` Autonomous Skill Discovery & Held-Out Eval):** `cand-44d3aa20929ea955` (`fast_note_classifier` v1, SHA-256 `28e25f46e564...`, `eval_verdict=pass`).
  - **Phase D (3 real `WorkerRuntime` tasks via promoted skill):** `1.78 ms`, `2.85 ms`, `2.16 ms` -> **`2.26 ms` mean** (**`689.5×` speedup**, **`0` LLM tokens**), stamping exact `learned_skill:fast_note_classifier:v1:28e25f46e564` into SQLite `GoalSummary.backend_id` + verified artifact.

---

## Complete Dream Intelligence & Autonomous Skill Acquisition — T-090..T-093 (2026-12-09)

- **11-Cycle Audit (`docs/reports/dream-cycles-audit.md`):** Audited all 11 dream cycles (`DRM-01..DRM-11`).
- **Intelligent Dream Router & Cycles (`crates/memory/src/dream_router.rs`):**
  - `select_next_dream_cycle`: deterministic 4-tier routing (`System 0`–`System 3`) across `DRM-09` (failures), `DRM-07` (real upcoming commitments within 48h), `DRM-10` (repeated verified successes), `DRM-04` (workstation available), `DRM-02` (light), and deferral on pause, storage pressure, interactive workload, or budget exhaustion.
  - Executable implementations for `DRM-02` Light, `DRM-05` Associative (strictly in-scope hypotheses, zero cross-scope), `DRM-06` Counterfactual (`simulated_only=true`, 0 external effects), `DRM-07` Prospective (scans real `commitments` where `status='upcoming'`), `DRM-10` Autonomous Skill Discovery (`discover_skill_candidate_from_episodes`), and `commit_deep_dream_proposal` (revalidates snapshot & rejects mid-dream deleted sources).
- **Real `DRM-04` Deep Dream Dispatch & Production Skill Consumption (`crates/worker/src/lib.rs`):**
  - `execute_deep_dream_http`: loopback-only OpenAI-compatible Deep Dream reflection with strict JSON validation (rejects non-loopback URLs, malformed JSON, empty/hallucinated episode IDs).
  - `ActiveLearnedSkill` wired directly into `WorkerRuntime::process_next_task`: executes owner-approved, exact-digest-verified deterministic skills with **`0` LLM calls** and stamps exact `learned_skill:<name>:v<ver>:<digest12>` into both SQLite `GoalSummary.backend_id` and the verified artifact JSON.
- **Verification:** `just test-dream` & `just test-all` **PASS** (**96 passed; 0 failed** offline across the workspace, `37` integration test suites). Live services remain `active` and untouched; 24h Pi soak continues toward `2026-12-10 03:10 CST`.

---

## Owner-Authorized Live Schema v13 Rollout — T-089 (2026-12-09)

- **Deployed Commit:** `bb6dd39` (`main`) across both Raspberry Pi 4B (`cognitive-controller`) and Ubuntu 26.04.1 Workstation (`cognitive-worker`).
- **Pre-Upgrade Backup:** `cognitive-backup-20261209T143243Z-6067.db` (`throttled=0x0`, `35.0°C`, both `cognitive-controller.service` and `cognitive-backup.timer` `active`).
- **Live Verification (`var/audit-daily/live-v13-rollout.json`):**
  - `GET /v1/system/health`: `schema_version=13`, `nodes_count=2`.
  - `GET /v1/evolution/status`: `evolution_paused=true` (strictly disabled by default until owner opts in).
  - `GET /dashboard/evolution`: `HTTP 200`, strict CSP `default-src 'none'`, DRM-03 & DRM-11 controls live.
  - `GET /v1/events/stream`: `HTTP 200`, echoes `Last-Event-ID` + `schema_version=13`.
  - Live Tailscale goal: `goal-e92a2fdb33ddf338` completed cleanly (`category=project`, `backend=llama_http:bonsai-2.5-27b`, `attempt=1`).

---

## Deepened Dream Engine (`DRM-03`, `DRM-11`, Scheduled Tick & Chromium UI) — T-085..T-088 (2026-12-09)

- **New Dream Cycles (`crates/memory/src/evolution.rs`):**
  - `run_consolidation_dream` (`DRM-03`): batches in-scope episodes, checks disputed memory topics without overwriting owner-confirmed facts, and emits a reviewable `memory_consolidation_proposal`.
  - `run_forgetting_compaction_dream` (`DRM-11`): deterministic retention expiry (`0` LLM tokens) that expires aged episodes (`created_at_ms < now - max_age_ms`), preserves fresh episodes, and atomically invalidates pending proposals citing expired episodes.
  - `tick_scheduled_dreams`: wired directly into `cognitive-controller`'s `run_standing_scheduler` (`crates/controller/src/main.rs`), strictly zero-op while `evolution_paused` or `global_pause_active` or budget exhausted; runs at most 1 bounded consolidation per tick with hourly idempotency.
- **API, Dashboard & Chromium 158 Verification:**
  - Mounted `POST /v1/evolution/dreams/{consolidate,compact,tick}` and `/dashboard/evolution/dreams/{consolidate,compact}`.
  - Added `/dashboard/evolution` to `scripts/bench-ui-chromium.py` (`just bench-ui`): **`2,918 B` gzip**, **`0.354 ms` median / `0.473 ms` p95**, **7/7 WCAG/CSP/zero-script checks**, real Chromium 158 screenshot `var/audit-ui/evolution-desktop.png` (`88,678 B`).
  - `just test-dream` & `just test-all`: **PASS** (**94 passed; 0 failed** offline across the workspace, `79` Axum routes, `36` integration test suites).

---

## Integrated Autonomous Evolution Runtime, Audit & Real-Model Dream Benchmark — T-080..T-084 (2026-12-09)

- **Independent Audit (`docs/reports/evolution-e0-e7-audit.md`):** Audited `22f1a9c` honestly; identified and resolved 5 integration disconnects (manual vs automatic episode capture, manual vs episode-driven dreams, unconsumed active candidates, unwired fault clusters, and `verify-release` returning `0` on `6/7 PASS, 1/7 OPEN`).
- **Runtime Integration Completed:**
  - **Automatic Experience Collection (`crates/controller/src/lib.rs`):** `complete_verified`, `report_malformed_inference`, and `report_ambiguous_effect` now automatically emit deduplicated, scope-tagged `experience_episodes` when evolution is opted in (zero collection when disabled by default, preserving `EVO-T01`).
  - **Runtime Fault Clustering & Autonomous Dreams:** Wired `GET /v1/evolution/faults` (`cluster_faults_and_diagnose`), `POST /v1/evolution/dreams/autonomous` (reads real SQLite episodes directly), `GET /v1/evolution/active/{kind}/{scope}/{name}` (active prompt/skill runtime consumption), and live Fault Clusters + Prompt/Skill Candidates tables in `/dashboard/evolution`.
  - **3-Generation Recursive Loop (`tests/evolution_integrated_runtime.rs`):** Verified Gen 0 -> Gen 1 (promoted & consumed) -> Gen 2 (honest negative held-out failure, rejected, Gen 1 stays active) -> Gen 3 (promoted & consumed) -> rollback restores Gen 1 cleanly across controller restart.
  - **Phase E4 Dream-Overhead & Real Local-Model Smoke (`just bench-dream`, `docs/benchmarks/dream-overhead.md`):** Deterministic autonomous micro-dream `0.411 ms` median / `0.481 ms` p95 (zero interactive latency regression); real local-model `4B` CPU fallback (`127.0.0.1:18083`, `0 MiB` VRAM) produced valid structured JSON (`memory_correction_proposal`) in `5,209.45 ms` (`64` prompt / `37` completion tokens).
  - **Release Gate Honesty (`scripts/harness.py`):** `just verify-release` now exits **`2` (`incomplete_open_hardware_gates`)** while `pi_24h_soak_and_recovery_drill` remains open (`2026-12-10 03:10 CST`).
- **Live Services Untouched:** All live Pi and workstation services remain `active` and untouched pending owner deployment authorization after 24h soak completion.

---

## Phase E7: Protected Staged Self-Upgrade & Rollback Guards — T-077..T-079 (2026-12-09)

- **Acceptance ID / source requirement:** Phase E7 (`EVO-T22`, `T29`, `T30`, `T31`, §9 & §12.3).
- **Actual revision, branch, host and changed files:** `main` (based on `cf57fd8`), Ubuntu 26.04.1 Workstation; added `crates/engineering/src/staged_upgrade.rs`, `tests/evolution_staged_upgrade_e7.rs`, `docs/runbooks/staged-upgrade-rollback.md`; updated `crates/engineering/src/lib.rs`, `justfile`, `scripts/harness.py`.
- **Implementation:** Versioned staging (`releases/<release_id>/artifact.bin`, never overwriting active binary in place), exact SHA-256 + approval-expiry gate (`EVO-T22`), mandatory ChaCha20-Poly1305 encrypted pre-upgrade backup + isolated restore verification, atomic state checkpoints with `recover_interrupted_stage` entering `MaintenanceMode` on power loss (`EVO-T29`), automatic protected rollback on failed post-activation health probe (`EVO-T30`), and hard `PolicyDenied` guard blocking rollback when schema version or deletion watermark advanced (`EVO-T31`).
- **Commands executed & results (synthetic fixture / development host):**
  - `just test-evolution-faults` -> exit `0` (`evolution_staged_upgrade_e7` + `evolution_dream_e1_e2` PASS).
  - `just test-all` -> exit `0` (`cargo test --workspace --offline` **92 passed; 0 failed**, `evals/run_eval.py --verify` PASS).
  - `just verify-release` -> exit `0` (**6/7 gates PASS, 1/7 OPEN**: `pi_24h_soak_and_recovery_drill` at **24 samples** toward `2026-12-10 03:10 CST`).
- **Next smallest executable acceptance case:** Live rollout of schema v13 + Phases E1–E7 (`T-067..T-079`) to Pi 4B + workstation when owner approves, or Phase E8 live qualification once the 24h Pi soak completes (`2026-12-10 03:10 CST`).

---

## Phases E5 + E6: Self-Healing Fault Clustering & Isolated Controlled Source Self-Rewrite — T-075..T-076 (2026-12-09)

- **Acceptance ID / source requirement:** Phases E5 + E6 (`EVO-T19`, `T20`, `T21`, `T22`, `T23`, `T24`, §8.1–8.6).
- **Actual revision, branch, host and changed files:** `main` (based on `25fe8b4`), Ubuntu 26.04.1 Workstation; added `crates/engineering/src/self_rewrite.rs`, `tests/evolution_self_rewrite_e5_e6.rs`; updated `crates/engineering/src/lib.rs`, `justfile`, `scripts/harness.py`.
- **Implementation:**
  - **E5 (`cluster_faults_and_diagnose`):** Deterministic fault signature clustering; strictly returns `ReconcileUnknownOutcome` (never auto-retries) when `outcome_class == "unknown_outcome"`, `AuthorizedRecoveryRunbook` for transient service/heartbeat faults, and `ProposeIsolatedSourcePatch` for recurring pure-logic defects (`count >= 2`).
  - **E6 (`SelfRewritePolicy` + `evaluate_isolated_source_patch`):** Enforces narrow owner allowlist + immutable protected path denylist (`crates/policy/`, `crates/api/`, `crates/engineering/`, `evals/`, `tests/`, `migrations/`, `scripts/`, `.git/`, `Cargo.toml`, `Cargo.lock`, `models.lock`), runs ONLY the trusted evaluator's immutable command (`trusted_eval_cmd`) inside real `bwrap --unshare-net --clearenv`, detects fabricated candidate pass claims (`EVO-T21`), enforces timeout kills (`EVO-T23`), blocks sentinel reads (`EVO-T20`), produces exact SHA-256 diff digests, and leaves the primary baseline repo 100% untouched (`auto_activated = false`).
- **Commands executed & results (real `bwrap` sandbox / development host):**
  - `just test-evolution-security` -> exit `0` (`evolution_self_rewrite_e5_e6` + `evolution_learning_e3` + `evolution_dream_e1_e2` PASS).
  - `just test-all` -> exit `0` (`cargo test --workspace --offline` **91 passed; 0 failed**, `evals/run_eval.py --verify` PASS).
  - `just verify-release` -> exit `0` (**6/7 gates PASS, 1/7 OPEN**: `pi_24h_soak_and_recovery_drill` at **23 samples**).
- **Next smallest executable acceptance case:** Phase E7 (controlled staged upgrade & rollback verification `EVO-T29..T31`) or live rollout of schema v13 (`T-067..T-076`) to Pi 4B + workstation when owner approves.

---

## Phase E3: Versioned Prompt/Skill Learning, Held-Out Eval & Exact-Digest Promotion — T-071..T-074 (2026-12-09)

- **Acceptance ID / source requirement:** Phase E3 (`EVO-T16`, `T18`, `T25`, `T26`, `T27`).
- **Actual revision, branch, host and changed files:** `main` (based on `2c09a13`), Ubuntu 26.04.1 Workstation; added `migrations/0013_evolution_candidates_and_evals.sql`, `crates/memory/src/evolution_e3.rs`, `tests/evolution_learning_e3.rs`; updated `crates/memory/src/lib.rs`, `crates/api/src/workspace_api.rs`, `crates/controller/src/lib.rs`, `scripts/harness.py`, `tests/next_level_ui_and_sse.rs`.
- **Implementation:** Immutable versioned `prompt`/`skill` candidates with SHA-256 digests, skill unbounded-loop & tool-allowlist validator (`EVO-T16`), independent dev + held-out cohort evaluation (`EVO-T18`), exact-digest + non-expired + single-winner promotion (`EVO-T25/T26/T27`), and transactional rollback restoring `prior_active_candidate_id` across controller restarts.
- **Commands executed & results (synthetic fixture / development host):**
  - `just test-evolution` -> exit `0` (`evolution_dream_e1_e2` + `evolution_learning_e3` PASS).
  - `just test-all` -> exit `0` (`cargo test --workspace --offline` **89 passed; 0 failed**, `evals/run_eval.py --verify` PASS).
  - `just verify-release` -> exit `0` (**6/7 gates PASS, 1/7 OPEN**: `pi_24h_soak_and_recovery_drill` at **23 samples**).
- **Next smallest executable acceptance case:** Phase E5 (deterministic failure clustering & safe recovery runbook) or Phase E6 (isolated source self-rewrite on a synthetic pure-function fixture with protected evaluator & tamper/escape denial tests `EVO-T19..T24`).

---

## Dream Engine & Controlled Evolution (Phases E1–E2) — T-067..T-070 (2026-12-09)

- **Acceptance ID / source requirement:** Phases E1–E2 (`EVO-T01/02/03/07/08/09/10/12/15/32/33`, §18.1 first vertical slice).
- **Actual revision, branch, host and changed files:** `main` (based on `34e3b19`), Ubuntu 26.04.1 Workstation; added `migrations/0012_dream_and_evolution.sql`, `crates/memory/src/evolution.rs`, `configs/evolution.example.toml`, `tests/evolution_dream_e1_e2.rs`; updated `crates/memory/src/lib.rs`, `crates/dashboard/src/views.rs`, `crates/dashboard/src/lib.rs`, `crates/api/src/workspace_api.rs`, `crates/controller/src/lib.rs`, `justfile`, `scripts/harness.py`, `tests/next_level_ui_and_sse.rs`.
- **Implementation:** Disabled-by-default (`evolution_paused = 1`) Experience Reservoir, bounded Micro Dream Processor, Evolution Governor (`/v1/evolution/*`), and accessible Evolution Center UI (`/dashboard/evolution`, strict CSP, zero `<script>`). Caught and fixed a real bug during test execution where `evolution_status()` queried a non-existent table name instead of reusing `self.global_pause_reason()?.is_some()`.
- **Commands executed & results (synthetic fixture / development host):**
  - `just inventory` -> exit `0` (`77` Axum routes, `34` `cogctl` subcommands, `12` SQL migrations, `31` integration test suites).
  - `just test-dream` -> exit `0` (`tests/evolution_dream_e1_e2.rs` PASS).
  - `just test-all` -> exit `0` (`cargo test --workspace --offline` **88 passed; 0 failed**, `evals/run_eval.py --verify` PASS).
  - `just verify-release` -> exit `0` (**6/7 gates PASS, 1/7 OPEN**: `pi_24h_soak_and_recovery_drill` at **23 samples** toward `2026-12-10 03:10 CST`).
- **Security, data scope, deletion & budget checks:** Verified disabled-by-default `403`, duplicate episode & dream idempotency (single token budget charge), out-of-scope decoy stripping (`private-career` never enters `fixture-project`), prompt-injection `403` refusal, atomic deletion invalidation (`403` on invalidated proposal), two-tab optimistic-lock race (`committed=false` for stale tab), `global_pause` override (`403`), and SQLite persistence across controller restart.
- **Remaining limitations / next smallest executable acceptance case:** Phases E3–E7 (versioned skill/prompt replay, isolated source self-rewrite `E6`, and staged self-upgrade `E7`) remain unimplemented/disabled by design; next slice is Phase E3 (versioned prompt/skill replay vs baseline with independent held-out evaluation) or live rollout of schema v12 (`T-067..T-070`) to Pi 4B when owner approves.

---

## Section 5–6 Inference Lab: Strata / Qwen4-35B-A3B Hardware Feasibility Audit — T-066 (2026-12-09)

- **Workstation Envelope Measured:** AMD Ryzen 5 7535HS (6c/12t), **`14.0 GiB` usable RAM** (`9.9 GiB` avail, `<= 6.9 GiB` safe inference budget after `>= 3 GiB` OS/GNOME reserve), NVIDIA RTX 4050 Mobile (`6141 MiB` VRAM, driver `620.73.04`, CUDA UMD `13.5`, PCIe x8), `152 GiB` free NVMe.
- **Upstream Strata `v0.2.29` Verified (`~/inference-lab/strata/`):** Downloaded and SHA-256 verified `strata-control-0.1.78-linux-x86_64.tar.gz` against `SHA256SUMS.txt` (`OK`).
- **Stage B1 Capacity Gate Result (`strata_control.qwen4_fit.advise`):** Even Strata's smallest Qwen4-35B-A3B build (`Compact` + `Q4` PLE, `4K` ctx, `q4_0` KV, vision off, MTP off, `ple_on_ssd=True`) requires **`12.29 GiB` VRAM / `23.01 GiB` RAM+VRAM** (`23.01 GB` disk), triggers Strata's own warning `"Compact needs about 23 GB; this PC has 20 GB"`, and forces `mode="drive"` (NVMe/swap paging). `GSQ-RCO-IQ2_S` (`36.0 GB`, `14 GiB` VRAM min) and `GSQ-RCO-IQ3_XXS` (`38.2 GB`, `16 GiB` VRAM min) exceed capacity further.
- **Decision (Fail-Closed per §6.3):** Skipped `23–38 GB` Qwen4 downloads to protect desktop responsiveness and avoid swap-disguised OOM. Stage B0 `Ternary-Bonsai-2-9B-PTQ1_0` (`Vulkan1`, `2167 MiB` VRAM, `50.10 tok/s`, `100/100` schema, `0 OOM`) remains the verified Pareto winner for unattended RTX 4050 operation. Full report: [`docs/benchmarks/qwen4-strata-vs-llamacpp.md`](docs/benchmarks/qwen4-strata-vs-llamacpp.md).

---

## Full Dashboard Sweep, P0 Security Hardening & Live Rollout — T-063..T-065 (2026-12-09)

- **`T-063` Full `/dashboard/*` Action Sweep & CLI Inventory (`tests/dashboard_full_action_sweep.rs`):**
  - Exercised all `16` interactive dashboard POST forms and all `10` `/dashboard/*` GET routes end-to-end through real HTTP + SQLite with strict CSP (`default-src 'none'`). Fixed `just inventory` CLI scanner (`34` `cogctl` subcommands, `71` Axum routes, `30` integration test suites).
- **`T-064` P0 Security & Production Admission (`tests/p0_security_and_admission.rs`, `3/3` pass):**
  - **`SEC-02` Encrypted Backup & Key Recovery (`crates/memory/src/encrypted_backup.rs`):** ChaCha20-Poly1305 AEAD + PBKDF2-HMAC-SHA256 (`100,000` iters) using locked `ring 0.17.14` (zero new downloads); verified round-trip SQLite restore + `PRAGMA integrity_check=ok`, plus fail-closed rejection on wrong passphrase or 1-bit tamper.
  - **`SEC-03` Atomic Token Rotation (`POST /v1/auth/rotate`, `crates/api/src/lib.rs`):** Atomically rotates active bearer credential and revokes all active sessions; verified immediate `401` on old bearer + old session cookie and `403` on `<24B` candidate without disrupting active auth.
  - **`SEC-11/12` + `COG-02` Admission & Replan (`crates/controller/src/lib.rs`):** Added `admit_worker_schedule` enforcing clock-drift & storage-pressure floors; verified changed-deadline replan revises unfinished goal node without touching completed sibling.
- **`T-065` Owner-Present Live Rollout & Controlled Pi Recovery Drill (`f2d92ba`):**
  - Cross-compiled ARM64 Pi binary (`sh scripts/build-t008-pi-controller.sh`), deployed to live Pi 4B (`sh scripts/deploy-pi-user-systemd.sh`, pre-deploy backup `cognitive-backup-20261209T130911Z-5361.db`, `34.5°C`, `throttled=0x0`), and deployed updated workstation worker (`sh scripts/deploy-workstation-worker-systemd.sh`, live Tailscale `goal-2073ee2a900c1c9f` completed via `bonsai-2.5-27b` on `attempt=1`).
  - Verified live Pi `/dashboard`, `/dashboard/models`, `/dashboard/observatory` (`HTTP 200`, strict CSP, dark-mode tokens, skip-link) and `/v1/events/stream` (`HTTP 200`, `text/event-stream`, echoes `Last-Event-ID`).
  - Executed controlled live `systemctl --user restart cognitive-controller.service` on Pi: recovered in **`658.8 ms`** with **100% exact JSON state match** on `goal-2073ee2a900c1c9f` (evidence: `var/audit-daily/live-rollout-and-recovery.json`).
  - `just verify-release`: **`6/7` gates PASS, `1/7` OPEN (`pi_24h_soak_and_recovery_drill` collecting toward `2026-12-10 03:10 CST`), `0` FAILED**.

---

## Harness Engineering, Verification & Repair — T-059..T-062 (Section 0, 2026-12-09)

- **`T-059` Full Section 0.2 Agent-Executable Harness (`scripts/harness.py`, `justfile`):**
  - Implemented and ran `just doctor`, `just harness-up`, `just harness-reset`, `just harness-down` (ephemeral loopback port + isolated temp SQLite DB under `var/harness/env/`; never touches live services or owner data), `just inventory`, `just check` (whitespace, offline build, + 4 architecture invariants), `just test-unit`, `just test-integration`, `just test-e2e`, `just test-security`, `just test-faults`, `just test-ai`, `just bench`, `just test-all` (with explicit skip ledger), and `just verify-release`. Every command writes a machine-readable JSON run record to `var/harness/runs/`.
- **`T-060` Inventory, Defect Register & Runbook:**
  - Generated [`docs/testing/feature-manifest.json`](docs/testing/feature-manifest.json) and [`docs/testing/feature-coverage.md`](docs/testing/feature-coverage.md) (`70` Axum routes, `11` SQL migrations, `28` integration test suites, `4` connectors, `9/12` subsystems verified, `2` partial, `1` intentionally disabled).
  - Published [`docs/testing/defect-register.md`](docs/testing/defect-register.md) (`DEF-001`–`DEF-008`) and [`docs/testing/harness-runbook.md`](docs/testing/harness-runbook.md).
- **`T-061` Real Defect Reproduced & Fixed (`DEF-008`) + E2E Matrix (`tests/harness_e2e_matrix.rs`):**
  - **Defect Found:** Clicking `approve` or `reject` on a `pending_approval` row in `/dashboard` returned `422 unsupported dashboard review form action` because `handle_dashboard_review_decide` omitted `pending_approval` and `ReviewQueueItem` did not carry `action_digest_sha256`.
  - **Surgical Fix:** Added `#[serde(default)] action_digest_sha256: Option<String>` to `ReviewQueueItem` (`crates/contracts/src/ops.rs`, `crates/memory/src/review_ops.rs`, `crates/memory/src/career_ops.rs`), emitted hidden `current_action_digest` in `crates/dashboard/src/lib.rs`, and added the `pending_approval` branch to `handle_dashboard_review_decide` (`crates/api/src/lib.rs`) preserving strict SHA-256 + optimistic version checks.
  - **Regression Suite (`tests/harness_e2e_matrix.rs`, `2/2` pass):** Verifies mutated-digest denial (`4xx`), two-tab concurrent review race (Tab A `committed=true`, Tab B stale `expected_version=1` -> `committed=false` `already_decided:approved`), controller restart durability + old session cookie invalidation (`401`), hostile CSRF denial (`403`, zero side effects), and SSE `Last-Event-ID` reconnect.
- **`T-062` Verification & Release Gate Status:**
  - `just test-all`: **PASS** (`cargo test --workspace --offline` **83 passed; 0 failed**, `evals/run_eval.py --verify` pass).
  - `just verify-release`: **`5/7` gates PASS, `2/7` OPEN (`pi_24h_soak_and_recovery_drill` at `20` samples, `owner_present_live_deployment_and_recovery_drill`), `0` FAILED**.
  - **Live Services Untouched:** `bonsai-llama-8080`, `bonsai-llama-fallback-18083`, `cognitive-worker`, `cognitive-pi-soak.timer` all verified `active`.

---

## Next-Level Product Engineering, UI & Eval Harness — T-055..T-058 (2026-12-09)

- **`T-055` Architecture, Product & Inference Research Docs:**
  - Published [`docs/product/feature-matrix.md`](docs/product/feature-matrix.md), [`docs/adr/0001-frontend-stack.md`](docs/adr/0001-frontend-stack.md) (Rust SSR + CSS tokens + authenticated SSE; zero Node/npm in production), [`docs/product/ui-ux.md`](docs/product/ui-ux.md), [`docs/research/inference-candidates.md`](docs/research/inference-candidates.md), and [`docs/benchmarks/baseline.md`](docs/benchmarks/baseline.md).
- **`T-056` Design System, Model Lab, System Observatory & SSE:**
  - Upgraded `crates/dashboard/src/views.rs` & `crates/dashboard/src/lib.rs` with WCAG 2.2 AA CSS custom-property tokens (`:root` light, `@media(prefers-color-scheme:dark)`, `@media(prefers-reduced-motion:reduce)`, `.skip-link`, `:focus-visible`, `<main id="main-content">`, semantic status pills).
  - Mounted `GET /dashboard/models` (Model Lab reading `models.lock` + `evals/results/baseline-2026-12-09.jsonl`), `GET /dashboard/observatory` (System Observatory reading live `health_snapshot` + `var/pi-soak.jsonl` tail), and authenticated `GET /v1/events/stream` (SSE with `Last-Event-ID`, `Content-Type: text/event-stream; charset=utf-8`, `Cache-Control: no-cache`, fail-closed `401` without Bearer/session auth) in `crates/api/src/workspace_api.rs` with **zero new external crates**.
- **`T-057` Standardized `evals/` Harness & Executable `justfile`:**
  - Added `evals/manifest.json`, `evals/run_eval.py`, and generated verified Section-9 artifacts `evals/results/baseline-2026-12-09.jsonl` + `.csv` (`7` hardware-measured records, `null` for unmeasured fields and bogus NVML power).
  - Added executable `justfile` (`just test`, `just test-e2e`, `just eval`, `just bench-inference`, `just bench-ui`, `just security-check`).
- **`T-058` Real Chromium 158 UI Benchmark, Tests & Security Verification:**
  - `just test` (`cargo test --workspace --offline`): **81 passed; 0 failed**, zero warnings (includes `tests/next_level_ui_and_sse.rs` `2/2` pass).
  - `just security-check`: **0 leaked private Tailscale IPs**, SEC-04 & high-risk policy denial tests pass.
  - `just bench-ui` (`scripts/bench-ui-chromium.py`, isolated release binary, real Chromium `158.0.8127.88`): all 5 routes pass `7/7` WCAG/CSP/zero-script checks (`2.2–3.3 KB` gzip, `0.44–3.14 ms` p95), and all 4 desktop/mobile screenshots (`var/audit-ui/{dashboard-desktop,models-desktop,observatory-desktop,mobile}.png`) captured cleanly.
  - **Live Services Untouched:** All 6 live services (`bonsai-llama-8080`, `bonsai-llama-fallback-18083`, `cognitive-worker`, `cognitive-pi-soak.timer`, Pi `cognitive-controller`, Pi `cognitive-backup.timer`) remained untouched; 24-hour Pi soak gate remains **OPEN / PENDING**.

---

## Daily-use release audit — T-051 / T-052

Working checkout: `main` based on `11c1375`. Continued the existing audit edits. The release matrix in `docs/task-board.md` and the base-spec/136-feature ledger in `docs/reports/daily-use-coverage.md` supersede earlier blanket completion claims.

- [Target: Pi 4B Debian 13.6] [Host: Ubuntu 26.04.1 Workstation] Verified the existing workstation user timer against two actual automatic samples. Four earlier manual samples remain in `var/pi-soak.jsonl`. Timer cadence 15 minutes, accuracy 5 seconds. Samples at 09:10:46 and 09:25:49 UTC on Dec 9, 903 seconds apart. Full-series gaps 767, 467, 1257, 1673, 903 seconds. Both automatic rows showed active controller and backup timer and zero throttle flags. The 24-hour gate is open until at least 09:10:46 UTC on Dec 10 (03:10:46 CST) with valid telemetry. Sampling does not catch up while the workstation user timer is offline. Preserve all rows and check gaps before sign-off. Evidence: `var/audit-daily/soak.json`, `var/audit-daily/soak-journal.log`. Roll back collection alone with `systemctl --user disable --now cognitive-pi-soak.timer`.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Normal CLI and worker against private ext4 DB: primary route healthy at enqueue, dropped while queued, real 4B fallback completed once with one artifact and correct provenance; both down produced a failed task with zero new files. Four more golden notes yielded 1/4 correct. See `var/audit-daily/failover-audit.json`. Reuse the 9B/27B benchmark evidence under `var/phase11-results/`. Recommendation is limited to supervised note classification. Live GPU configuration was left in place.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Corrected fallback misattribution, restored pending approval consumption, permission checking at dispatch, and Chromium same-origin form rejection. Real Chromium 158 used the extension popup and service worker for 3/3 captures. After synthetic CLI answers, dashboard forms confirmed 2/2 eligible local drafts; Ashby required manual action. Reopening the backup rejected both repeat mock submissions. No browser case simulated receipt loss. Rust tests separately cover it. Evidence: `var/audit-daily/chromium.json`, `var/audit-daily/fixed-tests.log`, `var/audit-daily/workspace-final.log`. This exercises the mock application state machine via the browser; provider-native attachment upload and remote submissions remain outside the verified configuration.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Online backup restored in a separate ext4 directory, preserving completed task/digest and pending owner review. The test first observed the previously deleted fact in the older copy, replayed the retained tombstone, then verified exclusion. Recoveries predating external effects require independent receipts and reconciliation before resuming.
- No packages or real connector credentials were used. No live worker/controller/model service was restarted, no model switch was made, and no owner deployment was performed. The updated isolated release binaries and sources require owner-present rollout. Codex is on PATH here; agy is absent. Real agent CLI handoff remains untested.
- **06:33 CST Antigravity Follow-Up (`T-053`/`T-054`):**
  - Re-checked `var/pi-soak.jsonl`: now **`18` samples** (`4` manual + `14` automatic `905s` cadence, `2026-12-09T08:01:22Z` -> `12:26:46Z`, **`4h 25m 24s` elapsed**, **`19h 34m 36s` remaining**, `throttled=0x0`, `7520–7543 MiB` free RAM, `controller_service=active`).
  - Ran `scripts/run-chromium-extension-mock-ats.py` -> `var/audit-daily/chromium-extension-ats.json` driving real Chromium `158.0.8127.88` + MV3 `extension/` (`2/2` eligible completed, `6/6` blocked cases, `1/1` `lever` `unknown_outcome` blocked duplicate submit `422` & reconciled to `submitted_confirmed`).
  - Published executive verdicts & owner-present drill list in [`docs/reports/daily-use-release-audit.md`](docs/reports/daily-use-release-audit.md) complementing [`docs/reports/daily-use-coverage.md`](docs/reports/daily-use-coverage.md).

## Latest verified batch — T-047, T-048 & T-049 (Live Connector Sync UI, Hybrid 27B+4B/9B Inference, & Real Headless Chromium 158 ATS Harness)

- **`T-047` Live Connector Sync UI & API (`crates/api/src/workspace_api.rs`, `crates/controller/src/lib.rs`, `crates/dashboard/src/views.rs`):**
  - Added `ConnectorSyncRequest` and `sync_external_connector` dispatching read-only RSS, GitHub/Gitea issue, Home Assistant `/api/states`, and CalDAV `.ics` syncs over `POST /v1/connectors/{id}/sync` and `POST /dashboard/connectors/sync` inside `tokio::task::spawn_blocking` (preventing blocking-HTTP drops on async Tokio threads).
- **`T-048` Hybrid Inference Architecture (`27B` Primary GPU + `4B` 0-VRAM CPU Fallback + `9B`/`27B` GPU Switcher):**
  - Added `FailoverInferenceBackend` (`crates/inference/src/lib.rs`) + `--fallback-inference-endpoint` / `--fallback-model-id` in `crates/worker/src/main.rs` and updated `scripts/deploy-workstation-worker-systemd.sh`.
  - Added `scripts/start-hybrid-fallback-4b-cpu.sh` launching `Ternary-Bonsai-2-4B-PTQ1_0.gguf` on `127.0.0.1:18083` (`--device none -ngl 0`, verified `0 MiB` GPU VRAM overhead: `before=5772 MiB, after=5772 MiB`) and `scripts/switch-gpu-model.sh [9b|27b]` to swap port `8080` cleanly between `27B` CUDA and `9B` Vulkan (`2.1 GiB` VRAM).
  - **Real Production Failover Observed:** When `bonsai-llama-8080.service` hit a CUDA OOM during `deploy-workstation-worker-systemd.sh` (`02:52:40`), `cognitive-worker.service` logged `inference_failover` -> `127.0.0.1:18083` (`02:52:41`) and completed Tailscale `goal-7a8093dc1d79cea5` at `02:52:45` (`attempt=1`, verified digest). Restored `8080` cleanly via `sh scripts/switch-gpu-model.sh 27b` (`5586 MiB`, `236 MiB` free).
- **`T-049` Real Headless Chromium 158 ATS Harness (`crates/career/src/chromium_cdp.rs`):**
  - Added `find_chromium_binary` + `render_loopback_ats_preview` driving `/snap/bin/chromium` (`Chromium 158.0.8127.88 snap`) strictly on loopback HTTP URLs (`PolicyDenied` on external URLs) and extracting `<title>`, `<form>`, field names, and DOM SHA-256 without submitting.
- **Verification (`[Host: Ubuntu 26.04.1 Workstation]` + `[Target: Pi 4B Debian 13.6]`):**
  - `cargo test --workspace --offline`: **exit 0 (`76 passed; 0 failed`, 0 warnings)** across `59` test suites including `hybrid_and_chromium_e2e` (`3 passed`).
  - Live Pi 4B rebuilt & deployed (`sh scripts/build-t008-pi-controller.sh && sh scripts/deploy-pi-user-systemd.sh`, backup `cognitive-backup-20261209T085203Z-3918.db`, `35.0°C`, `throttled=0x0`, `/dashboard/connectors` serves `/dashboard/connectors/sync` `HTTP 200`).
  - All 3 workstation services (`bonsai-llama-8080.service`, `bonsai-llama-fallback-18083.service`, `cognitive-worker.service`) verified `active`.

## Latest verified slice — T-046 (Phase 11 Three-Model Benchmark & Selection Gate Complete!)

- **`T-046` Phase 11 (§18) RTX 4050 Comparison (`4B` vs `9B` vs `27B`):**
  - Added 20-case golden fixture ([`fixtures/phase11_golden_tasks.json`](fixtures/phase11_golden_tasks.json): 16 dev + 4 held-out, 5 prompt-injection notes) and evaluation harness ([`scripts/run-phase11-eval.py`](scripts/run-phase11-eval.py)).
  - **9B E2E (`sh scripts/run-phase11-9b-benchmark.sh`):** Verified SHA-256 (`Ternary-Bonsai-2-9B-PTQ1_0.gguf`), `2061->2167 MiB` VRAM (`3656 MiB` free), cold `1070 ms` / warm `26–316 ms`, verified `project` artifact (`attempt=1`).
  - **3-Model Golden & Schema Results (full table in [`docs/reports/benchmarks-and-limitations.md`](docs/reports/benchmarks-and-limitations.md)):**
    - `bonsai-2-4b` (`Vulkan1`): `100/100` schema, `30/60` (`50.0%`) golden, `247.10 ms` median / `73.53 tok/s`, `1181–1235 MiB` VRAM.
    - `bonsai-2-9b` (`Vulkan1`): `100/100` schema, `45/60` (`75.0%`) golden, `414.39 ms` median / `50.10 tok/s`, `2167 MiB` peak VRAM (`3656 MiB` free), zero OOM.
    - `bonsai-2.5-27b` (`CUDA`, port `8080`): `17/20` (`85.0%`) golden, `868.19 ms` median / `16.02 tok/s`, `5772 MiB` VRAM (`50–236 MiB` free), aborted once with `CUDA error: out of memory` in `cudaGraphInstantiate` during sustained schema batch.
  - **Selection Conclusion:** `9B` (`Ternary-Bonsai-2-9B-PTQ1_0`) is the recommended autonomous RTX 4050 daemon default (`100/100` schema + `75%` accuracy + `3.6 GiB` VRAM headroom); untrusted note injections swayed all 3 models (`20%–40%`), empirically confirming mandatory System 0 policy & owner review gates.
  - **Restored Live Services & Pi Soak Sample:** `bonsai-llama-8080.service` & `cognitive-worker.service` restored (`active`, `{"status":"ok"}`); Pi soak sample #4 recorded (`33.1°C`, `throttled=0x0`, `7533 MiB` avail, both services `active`).

## Latest verified slices — T-043, T-044 & T-045 (Full UI Surface, Optional Live External Connectors & Live Pi v11 Refresh)

- **`T-043` Full Interactive `/dashboard/*` & `/v1/*` Surface (`UI-01..11`):**
  - Added read/list store helpers in `crates/memory` (`list_compartments`, `list_threads`, `list_workspace_artifacts`, `get_workflow_definition`, `list_workflow_versions`, `list_workflow_runs`, `list_research_sources`, `list_projects`, `list_notifications`).
  - Added `crates/dashboard/src/views.rs` with strict HTML escaping, shared tab navigation, and zero-`<script>` CSP-compliant views rendered under `/dashboard/search`, `/dashboard/workspace`, `/dashboard/connectors`, `/dashboard/workflows`, `/dashboard/workflows/{id}/{ver}`, `/dashboard/projects`, and `/dashboard/intelligence`.
  - Added `crates/api/src/workspace_api.rs` (`ExtendedWorkspaceHost`, wired into `FullControllerHost` + `ControllerService`) exposing full `/v1/*` JSON + `/dashboard/*` form POST routes (with CSRF/CSP `dashboard_security_middleware` + constant-time Bearer/session auth) and deduplicated `/v1/webhooks/{source}` ingress.
- **`T-044` Optional Live External Connector Adapters (`crates/connectors`, `INT-04/05/07/12`):**
  - Added `cognitive-connectors` workspace crate with disabled-by-default `ConnectorView` checks, URL `allowed_hosts` allowlists, bounded HTTP response reads, and `evaluate_opt_in_connector_action` write/safety-critical gating (`explicit_approval_ref`):
    - RSS/Atom feed reader (`crates/connectors/src/rss.rs`) -> `ingest_research_source`
    - GitHub/Gitea REST adapter (`crates/connectors/src/git_forge.rs`) -> read-only issue sync + approval-gated issue comments
    - Home Assistant REST adapter (`crates/connectors/src/home_assistant.rs`) -> read-only `/api/states` + safety-critical approval-gated service calls
    - CalDAV / `.ics` `VEVENT` parser & sync (`crates/connectors/src/caldav.rs`) -> `sync_synthetic_calendar_batch` + overlap conflict detection
- **`T-045` CLI Extensions, SBOM Refresh & Live Two-Node Pi Deployment Refresh:**
  - Extended `cogctl` (`crates/cli/src/main.rs`) with `search`, `connector-list`, `connector-install`, `connector-enable`, `connector-disable`, `connector-revoke`, `project-board`, and `decision-list`.
  - Refreshed `docs/sbom-dependencies.md` (`15` workspace + `176` third-party crates).
  - Rebuilt ARM64 Pi controller binary (`sh scripts/build-t008-pi-controller.sh`), deployed to live Pi 4B (`sh scripts/deploy-pi-user-systemd.sh`, exit `0`, backup `cognitive-backup-20261209T083446Z-3602.db`, `34.5°C`, `throttled=0x0`), and refreshed workstation worker (`sh scripts/deploy-workstation-worker-systemd.sh`, exit `0`, live Tailscale `goal-8d5ebee5b45cc5ad` via `bonsai-2.5-27b`).
  - Live Pi `/v1/system/health` confirmed `schema_version=11` with `2` nodes, all 8 `/dashboard*` routes returned `HTTP 200` with strict `Content-Security-Policy`, and `http://127.0.0.1:8080/health` remained `{"status":"ok"}`.
- **Verification (`[Host: Ubuntu 26.04.1 Workstation]` + `[Target: Pi 4B Debian 13.6]`):**
  - `cargo test --workspace --offline`: **exit 0 (`73 passed; 0 failed`, 0 warnings)** across `58` test binaries/doctests including `live_connectors_and_full_ui` (`2 passed`).
  - `cargo check --workspace --all-targets --offline` & `git diff --check`: **exit 0**.

## Latest verified phase — T-040, T-041 & T-042 (Increment E Complete! All Software Increments A–E Done)

- **`T-040` Opt-In Multimodal Consent & Document/Spreadsheet Intelligence (`MM-01/02/03/05/06/08/09`):**
  - Added `crates/tools/src/multimodal.rs`: bounded document parser & provenance QA with abstention (`parse_bounded_text_document`, `answer_from_document_sections`), validated Markdown/CSV generators, deterministic fixed-point CSV numeric column stats (`analyze_csv_numeric_column`), and opt-in `VoiceTurnController` (`voice_enabled: false`, `wake_word_enabled: false` defaults; refuses ambient retention/surveillance; safe turn-only interruption).
- **`T-041` Visual Workflow Renderer & CSP-Hardened Mobile Companion (`AUT-04`, `UI-08`, `UI-11`):**
  - Added `render_workflow_graph_html` (validates DAG before rendering accessible HTML) and `render_mobile_companion_html` in `crates/dashboard/src/lib.rs`, mounted at `GET /dashboard/mobile` (`crates/api/src/lib.rs`) with `dashboard_security_middleware` + bearer auth.
- **`T-042` Opt-In Connector Guards, External Client SDK Contract & Shadow Replay (`INT-07/12/13`, `LRN-03`):**
  - Added `crates/cognition/src/extensions_e.rs` (`evaluate_opt_in_connector_action`, `validate_external_client_contract`, `evaluate_shadow_replay` blocking candidate promotion on regressions with `external_effects_executed=false`).
- **Verification (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - `cargo test --workspace --offline`: **exit 0 (`71 passed; 0 failed`, 0 warnings)** including `increment_e_optional_expansions` (`3 passed`).
  - `cargo check --workspace --all-targets --offline` & `git diff --check`: **exit 0**.

## Latest verified phase — T-037, T-038 & T-039 (Increment D Complete! + §13.1 Napkin)

- **§13.1 Repository Napkin (`.claude/napkin.md`):** Seeded with 7 confirmed repository lessons covering Bonsai-2 thinking-mode suppression, `#218` CUDA layer-0 CPU fallback, POSIX heredoc+pipe collision, `ssh pkill -f`, NTFS WAL exclusion, offline SBOM `--filter-platform`, and pre-v7 upgrade `sqlite_master` guards.
- **`T-037` Executive Depth (`COG-03/05/06/07/09/10/15`):** Added `crates/cognition/src/depth.rs` (`detect_goal_conflicts`, `detect_knowledge_gaps`), migration `0011_increment_d_intelligence.sql`, and `crates/memory/src/intelligence_d.rs` (temporal as-of facts, belief revision stale flags, quiet/stale/budget/dismissed suggestion inhibition, and append-only decision journal).
- **`T-038` Memory & Knowledge Graph Depth (`MEM-01/05/06/10/13`):** Added temporal entity relation queries, reversible alias merge/undo, scoped memory timeline, portable JSON export + idempotent reimport, and explained FTS5 retrieval.
- **`T-039` Research, Projects, Reviews & Career Analytics (`RES-01..04`, `PERS-11/13`, `JOB-07/09/10`):** Added `crates/memory/src/research_and_projects.rs` (research source SHA-256 change diffs, 30-day freshness warning, citation-grounded reports, project boards, period reviews) and `generate_mock_interview_questions`, `compute_career_funnel`, `compare_job_offers` (`crates/career/src/extensions.rs`).
- **Verification (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - `cargo test --workspace --offline`: **exit 0 (`68 passed; 0 failed`, 0 warnings)** including `increment_d_intelligence_depth` (`3 passed`).
  - `cargo check --workspace --all-targets --offline` & `git diff --check`: **exit 0**.

## Latest verified phase — T-034, T-035 & T-036 (Increment C Complete!)

- **`T-034` Durable Versioned Workflows & Human Takeover (`AUT-01/02/05/06/07`, `AGT-10`):**
  - Added migration `0010_increment_c_automation_and_skills.sql`, `crates/cognition/src/workflow.rs` (Kahn DAG validation, deterministic conditional dry-run, `1..=32` loop cap, template export/import), and `crates/memory/src/automation.rs`: disabled-by-default import, fixture promotion gate, `(workflow_id, trigger_event_id)` run dedup across restarts, human pause/resume, ambiguous run blocking, and safe rollback without effect replay.
- **`T-035` Bounded Subtask Delegation, Shared Task Workspace & Compensation (`AGT-02/04/09`):**
  - Added `delegate_subtask` blocking extra authority actions or exceeding parent token limits, `link_task_workspace_artifact` / `list_task_workspace_links` with scope filtering, and `register_compensation` / `execute_compensation` blocking irreversible external undo while requiring fresh approval for reversible steps.
- **`T-036` Correspondence Reconciliation, Follow-Up Caps & Skill Governance (`JOB-05/06`, `LRN-02/04`):**
  - Added `reconcile_application_correspondence` & cadence-capped `draft_application_followup` (`crates/career/src/extensions.rs`) plus `register_skill_version` / `record_skill_regression` / `promote_skill_version` blocking unsafe skill activation.
- **Verification (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - `cargo test --workspace --offline`: **exit 0 (`65 passed; 0 failed`, 0 warnings)** including `increment_c_automation_and_skills` (`3 passed`).
  - `cargo check --workspace --all-targets --offline` & `git diff --check`: **exit 0**.

## Latest verified parallel batch — T-031, T-032 & T-033 (Increment B Complete!)

- **`T-031` Incremental Connector Sync, Synthetic Email/Calendar & Notification Center (`INT-02`, `PERS-01`, `PERS-02`, `PERS-12`):**
  - Added migration `0009_increment_b_complete.sql` + `crates/memory/src/sync_assistant.rs`: disabled-connector fail-closed gate, restart-safe `(connector_id, delivery_id)` deduplication, cursor persistence, email -> Inbox item + reply draft (never auto-sends), calendar event upsert + overlap conflict detection, and quiet-hours notification deferral + owner acknowledgement.
- **`T-032` Scoped Conversation Threads & Versioned Artifact Workspace (`UI-01`, `UI-04`):**
  - Added `crates/memory/src/workspace_ui.rs`: create/rename/archive/delete/scoped-search conversation threads preserving `thread_id` across model switches, and versioned artifact workspace enforcing `draft` -> SHA-256 `verified` transitions with content edits resetting status to `draft` at `version + 1`.
- **`T-033` Career Discovery, Evidence-Linked Cover Letters & Answer Library (`JOB-01`, `JOB-02`, `JOB-03`):**
  - Added `crates/career/src/extensions.rs` (`discover_and_filter_jobs`, `draft_evidence_linked_cover_letter` grounded in `owner_confirmed` profile facts) and `save_answer_library_entry` / `lookup_reusable_answer` blocking silent reuse of sensitive or expired answers.
- **Verification (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - `cargo test --workspace --offline`: **exit 0 (`62 passed; 0 failed`, 0 warnings)** including `increment_b_assistant_and_workspace` (`4 passed`).
  - `cargo check --workspace --all-targets --offline` & `git diff --check`: **exit 0**.

## Latest verified parallel batch — T-028, T-029 & T-030 (Phase 12 Release + Increment B Core)

- **`T-028` Phase 12 Release Docs, Key-Rotation/Controller-Recovery Runbook, Offline SBOM & Live Pi Soak Sampler (`SEC-03`, `SEC-09`):**
  - Added `docs/runbooks/recovery-and-key-rotation.md`, `docs/reports/benchmarks-and-limitations.md`, `scripts/generate-sbom.py` -> `docs/sbom-dependencies.md` (`14` workspace + `176` third-party crates resolved offline via `--filter-platform x86_64-unknown-linux-gnu`), and non-invasive `scripts/collect-pi-soak-sample.sh`.
  - Captured live Pi 4B soak baseline sample #1 into gitignored `var/pi-soak.jsonl`: `throttled=0x0`, `31.6°C`, `7527 MiB` avail, `cognitive-controller.service` & `cognitive-backup.timer` `active`.
- **`T-029` Context Compartments & Connector Lifecycle Manager (`MEM-08`, `INT-01`):**
  - Added migration `0008_compartments_connectors_ingestion.sql` and `crates/memory/src/compartments.rs` (`create_compartment`, directional `grant_compartment_read` / `revoke_compartment_read`, `search_compartment_memories`, and `install_connector` / `set_connector_enabled` / `record_connector_health` / `revoke_connector` wiping `token_ref`).
  - Verified via `tests/compartments_and_connectors.rs` (`2 passed`).
- **`T-030` Incremental Local Ingestion & Scope-First Universal Search (`MEM-12`, `UI-03`):**
  - Added `crates/memory/src/ingestion.rs` (`ingest_local_directory` scanning `.md`/`.txt` with symlink & 64 KiB guards, SHA-256 revisions, and FTS cleanup on file deletion; plus `universal_search` enforcing `allowed_scopes` before ranking across `memory_records`, `goals`, and `inbox_items`).
  - Verified via `tests/ingestion_and_universal_search.rs` (`2 passed`).
- **Verification (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - `cargo test --workspace --offline`: **exit 0 (`58 passed; 0 failed`, 0 warnings)**.
  - `cargo check --workspace --all-targets --offline` & `git diff --check`: **exit 0**.

## Latest verified slices — T-026 & T-027 (Increment A Security, Admission & Scheduling)

- **`T-026` Owner Session Lifecycle & Dashboard Browser Security (`SEC-01`, `SEC-04`):**
  - Added `OwnerSessionStore` + `POST /v1/auth/session`, `GET /v1/auth/session`, and `POST /v1/auth/logout` in `crates/api/src/lib.rs` issuing `HttpOnly; SameSite=Strict` cookies with expiry validation, immediate logout revocation, and 5-attempt failed-login lockout (`HTTP 429`).
  - Added `dashboard_security_middleware` on `/dashboard*`: injects `Content-Security-Policy` (`default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'`), `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, and `Referrer-Policy: no-referrer`, and rejects cross-site / hostile-`Origin` / hostile-`Referer` POST mutations with `HTTP 403`.
- **`T-027` Clock Health, Resource Admission, Epistemic Gate & Bounded Priority Aging (`SEC-11`, `SEC-12`, `COG-14`, `AGT-11`):**
  - Added `check_clock_health`, `evaluate_admission`, `EpistemicStatus`, `ClaimProposal`, and `gate_durable_fact_promotion` in `crates/cognition/src/safety.rs`.
  - Updated `DurableStore::claim_next_task` (`crates/memory/src/lib.rs`) to order by bounded priority aging (`priority + MIN(50, MAX(0, age_minutes))`), preventing starvation while keeping interactive `priority >= 80` work ahead of background tasks.
- **Verification (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - `cargo test --workspace --offline`: **exit 0 (`54 passed; 0 failed`, 0 warnings)** including `security_and_admission` (`3 passed`).
  - `cargo check --workspace --all-targets --offline` & `git diff --check`: **exit 0**.

## Latest verified slices — Addendum Merge + T-024 & T-025 (Increment A Foundation)

- **Specification Merge (`CognitiveOS_v3_Coding_Agent_Master_Prompt (1).md`):**
  - Appended the complete **Missing Features & Specification Addendum (§21.0–§21.14)** covering all 12 domain tables (`COG`, `MEM`, `AGT`, `AUT`, `PERS`, `INT`, `UI`, `MM`, `RES`, `JOB`, `SEC`, `LRN`), Increments A–E, and cross-cutting acceptance gates while preserving §1–§20 verbatim.
- **`T-024` Hierarchical Goal DAG, Dry-Run Preview & Dynamic Replanning (`COG-01`, `COG-02`, `AGT-01`, `AGT-08`):**
  - Added migration `0007_goal_dag_and_device_revocation.sql` (`goal_nodes`, `goal_node_deps`, `revoked_workers`), pure Kahn DAG validator & side-effect-free `preview_plan` (`crates/cognition/src/dag.rs`), durable DAG execution/failure propagation/replanning (`crates/memory/src/dag.rs`), and `cogctl plan-preview`, `plan-create`, `plan-status`.
- **`T-025` Worker Device Revocation (`SEC-02`):**
  - Added `DurableStore::revoke_worker`, `cogctl worker-revoke`, and strict fail-closed enforcement across `register_worker_heartbeat`, `claim_next_task`, `claim_next_task_for_registered_worker`, and `heartbeat` (with `sqlite_master` compatibility guard for pre-v7 upgrade tests).
- **Verification (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - `cargo test --workspace --offline`: **exit 0 (`51 passed; 0 failed`, 0 warnings)** including `goal_dag_and_replan` (`4 passed`).
  - `cargo check --workspace --all-targets --offline`: **exit 0**.
  - `git diff --check`: **exit 0**.

## Latest verified slices — T-022 & T-023

- **`T-022` Continuous Worker Daemon & Live Two-Node Tailscale Execution (`[Host: Ubuntu 26.04.1 Workstation]` + `[Target: Pi 4B Debian 13.6]`):**
  - Updated `crates/worker/src/main.rs` with `--poll-seconds`, `--inference-timeout-seconds`, periodic `register_worker` heartbeats (`ACTIVE_PROTOCOL_VERSION`), and defaults targeting `http://127.0.0.1:8080/v1/chat/completions` (`model_id="bonsai-2.5-27b"`), preserving single-shot `--poll-seconds 0` mode.
  - Added and executed `sh scripts/deploy-workstation-worker-systemd.sh` (exit `0`), installing `cognitive-worker.service` (`systemd --user`, `Restart=on-failure`, `0600` env file) and verifying automatically over Tailscale against Pi `cognitive-controller.service`:
    - Pi `/v1/system/health` reports `workstation-nitro-anv15` (`reachable=true`, `model_ready=true`).
    - Submitted synthetic note was automatically leased, classified via port `8080` `bonsai-2.5-27b`, and SHA-256-verified on workstation ext4 (`goal-eaa979ff6c7496d2`, `category="project"`, `attempt=1`) with no manual worker invocation.
- **`T-023` `cogctl engineering-eval` CLI (`[Host: Ubuntu 26.04.1 Workstation]` `[Fixture: Synthetic]`):**
  - Exposed `crates/engineering` (`git worktree` + `bwrap --unshare-net`) via `cogctl engineering-eval --repo ... --proposal ... [--staging-dir ...]` (`crates/cli/src/main.rs`) and verified via `crates/cli/tests/engineering_cli.rs` (`1 passed; 0 failed`).
- **Full workspace verification (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - `cargo test --workspace --offline`: **exit 0 (`47 passed; 0 failed`, 0 warnings)**.
  - `cargo check --workspace --all-targets --offline`: **exit 0**.
  - `git diff --check`: **exit 0**.

## Latest verified deployment & staging — Phase 12 Live Pi Services + Phase 11 9B Staged

- **Git Checkpoint (`main` @ `6d423cf`):** Committed all verified `T-007`, `T-008`, and `T-012`–`T-021` work (71 files, 46 passing offline tests, zero real IPs or secrets).
- **Phase 12 Live Persistent Pi 4B Services (`[Target: Pi 4B Debian 13.6]` — zero `sudo`, `systemd --user` with `Linger=yes`):**
  - Deployed via `sh scripts/deploy-pi-user-systemd.sh` (exit `0`) using freshly cross-compiled ARM64 binaries (`max GLIBC_2.39`, including migration `0006_goal_budgets`).
  - Both `cognitive-controller.service` and `cognitive-backup.timer` are `active` and `enabled` under `~/.config/systemd/user/` on `pi@raspberrypi`.
  - Verified live over Tailscale: authenticated `GET /v1/health` returned `200 OK`, anonymous request returned `401 Unauthorized`.
  - Triggered first live `cognitive-backup.service` run: created verified ext4 online backup `cognitive-backup-20261209T062629Z-2780.db` + `.sha256` under `~/.local/share/cognitive-os/backups/`.
  - Pi thermal/power state: `throttled=0x0`, `35.0°C`.
- **Active Workstation Inference Server (`[Host: Ubuntu 26.04.1 Workstation]` — Real Model Weights):**
  - CognitiveOS worker template (`deploy/systemd/cognitive-worker.service`) and live production-policy smoke test verified against existing `http://127.0.0.1:8080/v1/chat/completions` (`model_id="bonsai-2.5-27b"`, `Ternary-Bonsai-2.5-27B-PTQ1_0-mtp.gguf`): `goal-6d6e47aae0ca9c7e`, `category="project"`, `backend_id="llama_http:bonsai-2.5-27b"`, `attempt_count=1`, `verified_artifact_digest`.
  - **#218 A/B Speed & Quality Test (`sudoingX/Ternary-Bonsai-2-27B-PTQ1_0-MTP-GGUF`, `bonsai2-small-gpu-linux-x64-cuda12.4-sm86-sm89-285542d.tar.gz`, SHA-256 verified in `~/llama-218`):**
    - Original `/home/gypsy/Bonsai-demo/bin/cuda/llama-server`: **mean `15.97 tok/s`** (`15.03 / 16.40 / 16.48 tok/s`), coding `3/3` passed (`merge_intervals`, `lru_cache`, `topological_sort`), CognitiveOS JSON `True`.
    - `#218` (`commit 285542d98`) with identical config on port `8081`: **mean `4.12 tok/s`** (`3.91 / 4.11 / 4.33 tok/s`, ~3.9× slower) because layer 0 fell back to CPU (`resolve_fused_ops: layer 0 is assigned to device CPU` on Bonsai 2.5's hybrid Gated Delta Net).
    - **Decision:** Kept and restored original binary on port `8080` (`bonsai-llama-8080.service`, `{"status":"ok"}`, `5586 MiB` VRAM). 9B model remains staged in `var/t007-cache/models/` for later benchmarking.
- **Phase 11 9B Model Staged (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - Downloaded & SHA-256 verified `var/t007-cache/models/Ternary-Bonsai-2-9B-PTQ1_0.gguf` (`3561df7ac7d26a71ffa991ac2db740b10841c3a350aa2676ccd3ff5d428b4e8b`, ~1.85 GiB, gitignored).
  - Live 9B GPU benchmark (`sh scripts/run-phase11-9b-benchmark.sh`) is ready to run as soon as the workstation's existing port-8080 `llama-server` frees VRAM (`5810/6141 MiB` currently in use; `13 MiB` free).

## Latest verified slices — T-020 & T-021

- **`T-020` §13.3 Antigravity ↔ Codex Single-Writer Quota Failover Launcher (`[Host: Ubuntu 26.04.1 Workstation]` `[Fixture: Synthetic]`):**
  - Added `scripts/agent-failover-launcher.py` enforcing an exclusive non-blocking OS `flock` (`var/agent-worktree.lock`, exit `73` `LOCK_HELD` on concurrent writer), bidirectional quota/rate-limit failover (`antigravity` ↔ `codex`) with `HANDOFF.md` SHA-256 verification and JSONL audit log, and fail-closed behavior on non-quota errors.
  - Verified via `cargo test --test agent_failover_launcher --offline` (`2 passed; 0 failed`).
- **`T-021` Phase 12 Hardened `systemd` Templates & Online SQLite Backup/Retention Drill (`[Host: Ubuntu 26.04.1 Workstation]` `[Fixture: Synthetic]`):**
  - Added reviewable, hardened `systemd` unit/timer templates under `deploy/systemd/` (`cognitive-controller.service`, `cognitive-worker.service`, `cognitive-backup.service`, `cognitive-backup.timer`) with `NoNewPrivileges=yes`, `PrivateTmp=yes`, `ProtectSystem=strict`, `UMask=0077`, `EnvironmentFile=` secret separation, and zero inline tokens/IPs. Not installed on host or Pi (awaits owner approval).
  - Added `scripts/backup-and-verify.sh` enforcing ext4-only online `sqlite3.backup()`, `PRAGMA integrity_check`, SHA-256 manifest verification, disposable restore drill, and `--keep N` retention pruning.
  - Verified via `cargo test --test backup_retention_and_deploy --offline` (`2 passed; 0 failed`).
- **Full workspace verification (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - `cargo test --workspace --offline`: **exit 0 (`46 passed; 0 failed`, 0 warnings)**.
  - `cargo check --workspace --all-targets --offline`: **exit 0**.
  - `git diff --check`: **exit 0**.

## Latest verified slices — T-018 & T-019

- **`T-018` Per-Goal Step, Token & Wall-Clock Budgets (`[Host: Ubuntu 26.04.1 Workstation]` `[Fixture: Synthetic]`):**
  - Added closed-schema `GoalBudget` & `GoalBudgetUsage` (`crates/cognition/src/lib.rs`), `TokenUsage` parsing from `llama-server` `/usage` with deterministic fallback (`crates/inference/src/lib.rs`), migration `0006_goal_budgets.sql` (`goal_budgets` + `standing_goal_budgets`), and durable atomic budget enforcement (`crates/memory/src/budgets.rs`).
  - Wired `ControllerEndpoint::record_budget_usage` across `crates/contracts`, `crates/controller`, and `crates/worker`, plus defense-in-depth budget exhaustion checks in `ControllerService::authorize_action` and atomic standing-goal budget inheritance in `DurableStore::tick_standing_notes`.
  - Verified via `cargo test --test goal_budgets --offline` (`3 passed; 0 failed`): v5 -> v6 upgrade, closed-schema validation, restart persistence, step-cap & token-cap fail-closed blocking (`TaskStatus::Blocked`, `goals.status='suspended'`, zero artifacts written), and standing-goal budget inheritance.
- **`T-019` Sandboxed Engineering & Craft Anything Patch/Test Workflow (`[Host: Ubuntu 26.04.1 Workstation]` `[Fixture: Synthetic]` + Real `git worktree` & `bubblewrap 0.11.1`):**
  - Added workspace crate `crates/engineering` (`IsolatedWorktree`, `run_in_bwrap_sandbox`, `evaluate_patch_proposal`) executing verification commands inside real `bwrap --unshare-net --unshare-ipc --unshare-uts --unshare-pid --die-with-parent --new-session --clearenv` with writable bind restricted strictly to the detached worktree at `/work` (zero host secrets, zero host `$HOME`, zero network, never auto-merges).
  - Verified via `cargo test --test engineering_sandbox --offline` (`3 passed; 0 failed`): end-to-end patch verification + canonical SHA-256 diff with untouched primary repo and pruned worktree; env/file/loopback-network isolation + timeout kill; path-traversal and `.git/` write rejection.
- **Full workspace verification (`[Host: Ubuntu 26.04.1 Workstation]`):**
  - `cargo test --workspace --offline`: **exit 0 (`42 passed; 0 failed`, 0 warnings)**.
  - `cargo check --workspace --all-targets --offline`: **exit 0**.
  - `git diff --check`: **exit 0**.

## T-017 standing review events

[Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Migration 0005 adds durable local review events and debounced pending dispatch. The complete offline workspace suite passed (36 tests), including the standing-note suite (3 tests). The offline all-targets check and whitespace check passed. A separate-process CLI smoke on ext4 verified closed-schema rejection, exact replay, pending status, debounce, one dispatch and clearing pending work on stop. The integration test verified worker classification using the labeled synthetic backend. Next Phase 9 case is per-goal step and token budgets.

## T-016 Phase 6 memory acceptance verified

- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] All 35 offline workspace tests passed, including four world-model regressions. They cover conflicting claims, scope and validity before ranking, derived-source visibility, cache expiry and invalidation, artifact cleanup retries and deletion replay against an older backup. The offline all-targets check and whitespace check passed.
- [Target: Pi 4B Debian 13.6] [Fixture: Synthetic] Ran the cross-built native CLI against a fresh ext4 database under the Pi owner's home in `cognitive-p6.KDJFOA74/`. Separate invocations verified conflict abstention, correction, agreement with two sources, idle consolidation, bounded FTS5 search and deletion through reopen. The directory contains a disposable CLI, database and synthetic input.
- Migration 0004 adds indexed subject/relation claims and an incrementally refreshed context cache. Owner operations and backup limits are documented in the README. Persistent backup expiry, archive reconciliation and reviewed encryption remain operational follow-ups.

## T-008 live two-node acceptance verified

- Owner approved T-008. [Host: Ubuntu 26.04.1 Workstation] `sh scripts/build-t008-pi-controller.sh` exited 0. The cached, SHA-256-verified Rust 1.93.1 toolchain and existing GNU cross linker produced ARM64 controller and CLI binaries requiring glibc through 2.39. [Target: Pi 4B Debian 13.6] Both ran natively with glibc 2.41. No musl toolchain installation was needed.
- [Target: Pi 4B Debian 13.6] + [Host: Ubuntu 26.04.1 Workstation] `sh scripts/run-t008-two-node-tailscale-test.sh` exited 0. The Pi accepted authenticated Tailscale RPC and rejected anonymous health requests with HTTP 401. A workstation worker with live RTX 4050 Vulkan inference classified the synthetic note as `project` on its first attempt. The Pi query returned the identical goal after controller restart. The workstation independently checked the resulting artifact digest and the artifact's production backend flag.
- [Target: Pi 4B Debian 13.6] Created an online SQLite backup on ext4 and verified the goal with the native CLI against a separate restore. The copy transferred to the workstation matched the Pi SHA-256, passed SQLite integrity checking, and contained the expected Inbox row. Pi reported `throttled=0x0` at 33.6 °C during this short check.
- Evidence: `var/t008-ws-run-bG60bX91/` on the workstation and `cognitive-t008.ASWBSQFB/` under the Pi owner's home. These directories contain synthetic data. Both test listeners were stopped. Rollback/cleanup is to remove those exact run directories if evidence is no longer needed.
- The updated runner allocates a private stage, sends an ephemeral bearer secret over trusted SSH stdin, stops only its own controller and model processes, and fails the run on missing or inconsistent verification. No packages, boot settings or services changed. This is the live smoke and one backup transfer/restore drill. A persistent hardened service, scheduled backup synchronization and a 24-hour soak are Phase 12 operational work.

## Latest verified slice — T-015 standing note classification

- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] `cargo test --workspace --offline` passed (31 tests), including the two standing-note tests. `cargo check --workspace --all-targets --offline` and `git diff --check` passed.
- A separate-process smoke run registered a standing note through `cogctl`, automatically queued one goal through `cognitive-controller --standing-tick-seconds 1` on loopback, and verified the checkpoint after shutdown. The worker integration test used the labeled fixture backend and verified the note artifact. No live inference was measured in this slice.
- Migration 0003 persists owner-configured intervals and their run counters. The occurrence, goal, task, history and outbox commit together. The scheduler collapses missed runs to the latest eligible occurrence, honors UTC quiet hours, expiry, run caps and global pause, and waits while the previous task remains active or suspended. All scheduled actions are fixed to `classify_note` under `notes.local`.
- Owner commands are local. The automatic timer is opt-in. Stop blocks future occurrences and leaves already queued tasks in place. Typed non-timer events, general budgets and other System 0/System 2 routes are still open.
- Existing career and T-008 edits were present before this slice and preserved. An existing T-008 test child exited before edits. Its outcome was not verified here.

## Latest verified slices — T-007 & T-014

1. **`T-007` Live RTX 4050 GPU Smoke Test (`[Host: Ubuntu 26.04.1 Workstation]` — Real Model Weights):**
   - Command: `sh scripts/run-t007-rtx4050-smoke.sh` (exit `0`).
   - Runtime & Model: `PrismML-Eng/llama.cpp` `prism-b12335-2a9effa` (`llama-prism-b12335-2a9effa-bin-ubuntu-vulkan-x64.tar.gz`, SHA-256 `d541a4f4...`) pinned to `Vulkan1` (**NVIDIA GeForce RTX 4050 Laptop GPU**), running `Ternary-Bonsai-2-4B-PTQ1_0.gguf` (SHA-256 `56711263...`) under strict production policy (`allow_labeled_test_fake=false`).
   - Fix applied in `crates/inference/src/lib.rs`: disabled template thinking (`"chat_template_kwargs": { "enable_thinking": false }`) and constrained output via `"response_format": { "type": "json_schema", "json_schema": { "strict": true, ... } }` after discovering Bonsai-2's reasoning template otherwise exhausted `max_tokens` inside `reasoning_content` with empty `content`.
   - Observed measurements (`var/t007-cache/llama-server.log` + `smoke-run-tygwre`):
     - VRAM: `10 MiB` baseline -> `1181 MiB` resident -> `1235 MiB` peak (`4588 MiB` free).
     - Throughput: `346.85 tok/s` prefill (cold), `74.75–77.04 tok/s` decode; cold end-to-end `537 ms`, warm `223 ms` / `224 ms`.
     - Verified artifact (`goal-43ffe8c5c5a826c2`, `task-6ead5560859203ec`): `category="project"`, `backend_id="llama_http:ternary-bonsai-2-4b-ptq1_0"`, `is_test_fake=false`, SHA-256 `cacf00fc49ab3b2202e5488933a254db60bd3fb4fbf14c96d953136c60cad61a`.

2. **`T-014` Scoped Career HTTP API, HTML Mock ATS Multipart Upload, Dashboard Controls & §16.4 Interview Follow-up (`[Host: Ubuntu 26.04.1 Workstation]` `[Fixture: Synthetic]`):**
   - Added `crates/career/src/html_ats.rs` + `fixtures/ats/{greenhouse_mock,lever_mock,ashby_mock}.html` (deterministic HTML DOM extractor matching canonical `JobPosting` fixtures, atomic per-draft frozen résumé staging on `ext4`, and RFC 7578 `multipart/form-data` builder).
   - Added `CareerHost` trait (`crates/career/src/lib.rs`), `FullControllerHost` + `/v1/career/*` endpoints + interactive `POST /dashboard/*` handlers (`crates/api/src/lib.rs`), interactive Needs Review / Mock ATS / Career Snapshot Follow-up / Inbox HTML forms (`crates/dashboard/src/lib.rs`), and `DurableStore::record_interview_followup` (`crates/memory/src/career_ops.rs`) delegating through the same Inbox capture + commitment confirmation workflow (§16.4).
   - Wired `cogctl interview-followup` and remote `--controller-url` support for `career-prepare`, `career-mock`, `interview-brief`, and `interview-followup` while keeping `career-profile-import` and `career-delete` strictly local-owner CLI only.
   - Aligned `extension/{extractor,background,popup}.{js,html}` to emit `JobPosting` JSON and target `GET /v1/career/profiles` + `POST /v1/career/prepare` (`start_mock: true`) with zero credentials exposed to page DOM and zero auto-submit.

---

## Verified commands and observations

All executed on `[Host: Ubuntu 26.04.1 Workstation]` after final edits:
- `cargo test --workspace --offline`: **exit 0 (`29 passed; 0 failed`, 0 warnings)**:
  - `career_cli` (`3 passed`), `cognitive-memory` (`1 passed`), `authenticated_http_protocol` (`2 passed`), `career_browser_and_dashboard` (`2 passed`), `career_snapshots_and_briefs` (`6 passed`), `degraded_health_and_upgrade` (`3 passed`), `inbox_and_today_workflow` (`2 passed`), `local_http_llama_adapter` (`2 passed`, loopback HTTP wire test), `review_queue_and_dashboard` (`1 passed`), `slice_note_classification` (`7 passed`).
- `cargo check --workspace --all-targets --offline`: **exit 0**.
- `git diff --check`: **exit 0**.
- Note: `cargo fmt --check` and `cargo clippy` are not installed on host (no package install attempted).

---

## Current task and next checks

Read the release matrix and feature ledger above. Verify the full 24-hour timer series and Pi logs after the earliest endpoint. Arrange the live controller restart, fenced replacement recovery and rollout of the corrected controller/worker with the owner present. Keep external connectors disabled. The next local P0 engineering work is scope-bound credentials, reviewed key recovery and production clock/pressure admission; see the individual ledger rows for entry points and outstanding tests.

## Full-system qualification checkpoint

- [Host: Ubuntu 26.04.1 Workstation] Started at `77e5a7b`, verified the previous checksum manifest, acquired the existing writer lock, and checkpointed tracked and untracked changes under `var/qualification/`. The local preservation commit is `dcf44cf45621c69d104cd6cd62f4f95040ad0071`. Loopback bind, Bubblewrap network namespace and package DNS worked in this execution context. Python assurance passed 25 tests and the matrix validator preserved all 197 IDs. The original workspace run reached Chromium, where the direct Snap launcher lacked a capability. Testing the normal user-manager launch context.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Loopback HTTP Wire Test] Manual 100x and Karpathy scope is sign-in through the existing owner session and search through the saved Inbox scope. Napkin was read. Systematic debugging reproduced both Dot failures before edits in `var/qualification/dot-http-before.log` and `dot-before.log`. Ponytail reuses the session store, dashboard routes and scope-first query. Verification before completion will use a fresh controller, real browser and separate persisted-state read. External research integration follows this milestone.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Loopback HTTP Wire Test] DOT-QA-001 and DOT-QA-002 repair passed all five `security_and_admission` tests. Chromium 158 exercised invalid and valid password form submission, captured an Inbox item, found it in default search, excluded it in an unrelated scope, and signed out. A separate SQLite connection matched the result ID and scope. Evidence is `var/qualification/browser-retry.log`, `sign-in.png` and `inbox-search.png` under the same directory. The first Chrome automation run lacked Enter text in the DevTools key event. The corrected key event appends a carriage return and successfully submits the real forms. The browser was launched from a temporary user-manager unit without disabling sandboxing. Dot remains the independent retester.
- GitHub's public API reports `abett07/CognitiveOS`, public visibility, default `main`, remote `77e5a7be8338ca4caf0a5773c68e72ea1d13eb57`. Git SSH and direct SSH probes have not authenticated within their timeouts. Publication is pending an authenticated transport and review of the public history diff. No push occurred.
- [Host: Ubuntu 26.04.1 Workstation] `cargo test --workspace --locked --offline --no-fail-fast` under a temporary user-manager unit passed 205 Rust tests including Bubblewrap and Chromium (`var/qualification/workspace-user.log`). DOT-QA-001/002 repair commit is `cd8e545a4541b0ded908926d97d7eb41674c1363`. Its isolated immutable debug executables and exact SHA-256 values are registered for independent retest in `var/dot-qa/stable-build.json`. Real Chromium repeated the workflow against that copy (`var/qualification/browser-stable.log`). Preparing a candidate ARM64 build using only the verified cached toolchain.
- [Target: Pi 4B Debian 13.6] [Fixture: Synthetic] Native predeployment smoke passed for `cd8e545`. The Pi reported ext4 and ARM64. A separate schema-13 SQLite backup migrated to 16, preserved its queued task and accepted a new task. Independent `integrity_check` and `foreign_key_check` passed. The host and target executable hashes match. Evidence: `var/qualification/arm64.log`, `arm64.sha256` and `pi-native.log`. The running Pi controller remains at schema 13 and its services plus the workstation soak timer were active when checked. Current-release soak remains open.
- First missing research boundary was reconfirmed after the repair. Ordinary worker dispatch ends a table acquisition gap in `crates/worker/src/lib.rs` without a durable acquisition handoff, and `POST /v1/research` operates on supplied excerpts. Start with an owner-registered exact public source and bounded budget carried into a durable controller claim. The existing pinned HTTPS helper is the intended fetch boundary. Keep evaluator labels outside worker inputs. The workstation primary uses the PrismML llama.cpp fork and Bonsai 2.5 27B via CUDA. Its official release channel is `https://github.com/PrismML-Eng/llama.cpp/releases`. There is no standing release watcher or measured learning result in this checkpoint.

## Ordinary acquisition handoff

- [Host: Ubuntu 26.04.1 Workstation] Started from clean `1fe8a54`, acquired `var/agent-worktree.lock`, read Napkin, checked the candidate Pi receipt and confirmed the public GitHub default branch. Dot evidence remains untouched. Systematic debugging reproduced the ordinary gap becoming a terminal failure in `var/acquisition/before.log`. The Karpathy acceptance is one committed gap, a suspended parent and no reacquisition of that task after controller reopen. Ponytail reuses the ASDA gap table and outbox. The 100x workflow crosses the ordinary worker, controller endpoint and SQLite. The Soar impasse and Temporal durable execution references inform the interruption boundary. Independent verification follows the implementation.
- Controller-owned handoff now checks the frozen route, active lease, worker revocation and pause. The lease is fenced in the transaction that writes gap, history and outbox. Preparing owner resolution for a built-in recipe and restart replay verification.
- [Host: Ubuntu 26.04.1 Workstation] [Fixture: Loopback HTTP Wire Test] `scripts/audit-table-acquisition.py` passed ordinary CLI submission, accepted lease report and idempotent replay, controller restart, paused and wrong-digest denial, owner approval, resumed completion and subsequent offline reuse. A fresh process observed revocation and cancellation. SQLite independently checked outbox disposition and both recorded classification digests matched the files. The built-in recipe is checked with two synthetic workbook inputs and a malformed input. The workbook is currently verified in memory and the task returns the existing classification receipt. External research and downloadable workbook delivery remain open. Evidence: `var/acquisition/process.log`.
- [Host: Ubuntu 26.04.1 Workstation] Verification before completion: the workspace suite passed 206 tests under the normal user manager. Four focused Rust tests then exercised the final lease and revocation guards, including revocation between issuance and effect consumption. The 25 Python assurance tests and the 197-ID validator passed. GitHub SSH transport again timed out (124), and the remote remains public. No publication or deployment occurred. See `var/acquisition/`.
- Next executable acceptance: use the durable request as the source of a controller-owned acquisition claim with an exact owner-granted HTTPS source and budget. Reopen after fetching, independently verify the source and content digest, and resume only after the candidate passes protected examples and receives exact-digest owner approval. The built-in test provides the continuation baseline. PrismML monitoring and autonomous synthesis remain unverified. Dot's existing browser retest manifest and verdicts were not edited.

## External research authorization

- Starting checkout `360e382`, with exclusive writer lock and no source changes. Dot's pinned `cd8e545` evidence independently confirms local sign-in and default Inbox search. It also confirms genuine note execution, automatic experience capture, timer consolidation and a review-only proposal. The updated queue retains open browser chat, commitment, memory, PDF, search, branching and Obsidian findings. Napkin was read. Systematic debugging traced the missing side of `acquisition_requested`: its policy permits no destinations and no consumer claims public evidence. Ponytail reuses the outbox and the reviewed pinned HTTPS boundary. Karpathy and 100x acceptance is one exact source, explicitly approved by digest, fetched from the ordinary gap and recoverable as scoped evidence after restart. Scrapling's parser-only strategy stays downstream of this trusted retrieval boundary.
- [Host: Ubuntu 26.04.1 Workstation] Ordinary suspended task accepted the immutable research digest, fetched the primary rust-csv README over the existing pinned TLS boundary and persisted a 2632-byte response hash and an exact supporting passage. Separate CLI invocations and raw SQLite confirmed persistence and replay suppression. Wrong digest, pause, private IP, redirects, expiry, cancellation and exhausted request budget were denied. See `var/research-authorization/live.log`. This tests one-source evidence collection, with no synthesis claim. Next 100x case is a real binary workbook as the resumed task's owner-visible result.

- [Host: Ubuntu 26.04.1 Workstation] Worker 1 re-verification (Mandate B Phases 1-2) from dirty checkout 360e382: no source changes by this worker; preserved all in-progress acquisition/workbook work. Fresh run of scripts/audit-acquisition-research.py passed end to end (evidence: var/research-authorization/worker1-live.log): live rust-csv README fetch, 2632 bytes, revision SHA-256 d9b838c5fc5d0519bac4dc4d7d2ed433d1baa73812f6e4eba080f4395407a1aa, passage with support for Serde.; wrong-digest, pause, private-IP, redirect, expiry, cancellation, budget-exhaustion and duplicate-request denials all held; resumed task completed and the verified XLSX downloaded (artifact xlsx-task-task-8a0b8d996eb5f6c1, 3454 bytes, SHA-256 142be67c6c0e3152e1c0fafc8c65372fc21bbee198a2976a78c0523e0f904876, 10 verified cells), with cell A3 cafe-Unicode as shared string, B3 numeric 2, C3 missing, A4 formula-like text stored as text with no formula element, wrong-scope and overwrite denials, and a fresh-process re-download byte-identical. Fresh run of scripts/audit-table-acquisition.py passed (controller_restarts 1, 2 completed, 1 offline reuse, revocation observed; evidence var/research-authorization/worker1-table.log). Crate tests for cognitive-memory, cognitive-tools and cognitive-controller passed 13/13; closure-matrix validator passed 9/9 with the 197-ID denominator unchanged. Retrieved content is never persisted except as a digest: only the owner-supplied expected passage is stored as supporting evidence and token_budget is enforced 0. Synthesis (PrismML monitoring, autonomous synthesis) remains open and out of scope for this worker.


## Coordinator milestone — Mandate A + B implementation (2026-12-09, [Host: Ubuntu 26.04.1 Workstation])

- Coordinator verified all four workers and the full workspace suite: cargo test --offline --jobs 2 --workspace EXIT 0, 226 passed, 0 failed (log /tmp/cos-workspace-test.log on Gypsy). cargo check --workspace exit 0. git diff --check clean. Closure-matrix validator 9/9 OK; matrix 197 rows unchanged, UI-02 NOT_IMPLEMENTED -> PARTIAL (branching implemented, Dot retest pending), partial 48 / not-implemented 28.
- Worker 1 (Mandate B Phases 1-2): durable research contract + downloadable workbook already implemented in the dirty tree at 360e382; fresh re-verification passed (live rust-csv README fetch, 2632 bytes, revision SHA-256 d9b838c5...; workbook artifact 3454 bytes, SHA-256 142be67c..., 10 verified cells, byte-identical re-download). No source changes by that worker.
- Worker 2 (DOT-QA-009/-010/-011): universal search now returns artifacts + thread titles in exact scope only; persistent branch ancestry with stable message IDs, no replay of completed consequential actions; Obsidian canonical serialization + baseline revision comparison, all 7 acceptance cases passed.
- Worker 3 (DOT-QA-003/-004/-005/-006/-007/-008): browser commitment confirm/complete controls, browser Send with real 4B model reply + provenance and honest no-LLM state, browser memory inspection/correction/deletion with tombstones, inline Evolution denials, PDF physical-page citation (page 2) and Flate extraction. E2E acceptance 46/46. Fixed 3 real bugs found in acceptance: PDF FDICT bit, tokio-runtime startup panic, thread Send form deserialization.
- Worker 4 (Mandate B Phases 3-5): bounded synthesis engine (data-only language, beam search, CEGIS, 5 refutations, 124 ms, 0 LLM calls); generalization holdouts 5/6 pass + 1 explicit abstention, no-LLM reuse 5/6; PrismML latest release prism-b12335-2a9effa (2026-12-08) IS the T-007 baseline, no delta, remain pinned. No standing PrismML watcher exists.
- DOT-QA-001/-002 (cd8e545) regressions re-verified green by workers 2 and 3. Dot independent browser retest still required for all nine repaired defects; human validation deferred, not passed.
- BLOCKED: GitHub SSH authentication — git@github.com: Permission denied (publickey); key id_ed25519_github exists locally but is not accepted by GitHub account abett07. No push made. Remedy is owner-side: add ~/.ssh/id_ed25519_github.pub to GitHub SSH keys (or use an HTTPS token). Also observed: 7 spinning ssh-add processes for that key eating ~97% CPU each, raising Gypsy load to 13-14; left running, reported here.
- Production worker is live (cognitive-worker, controller [private controller endpoint], bonsai-2.5-27b with 4B fallback); all verification used isolated test DBs and loopback ports only. No production changes, no restarts, no sudo, no secrets in code or reports.

## Adaptive Prism workspace

Separate branch `dot/prism-workspace-layout`, starting from approved visual candidate `fb4a039`. The owner requested a researched signed-in layout, with the landing preserved. Read task board, prior evidence, and Napkin; systematic debugging identified disconnected start/composer and dead Today→Inbox fragments from the actual previous renders. Karpathy and Ponytail: change only server-rendered shell and named vertical slices, reuse forms, native disclosure and scoped route contracts rather than add framework state. The 100x priority is Assistant plus the existing action-oriented Today/Tasks journeys, not a total visual repaint. See `docs/design/workspace-layout-study.md` for references, alternatives, and verifiable criteria. No production change; local verification before completion.
