# CognitiveOS v3 — Defect & Closure Register (`docs/testing/defect-register.md`)

Tracks reproduced defects (`DEF-001`–`DEF-014`) and closure-program hardening items (`CLOSE-01`–`CLOSE-09`).

---

## 1. Defect Register (`DEF-001` – `DEF-014`)

| ID | Severity | Subsystem | Summary | Root Cause / Repro | Fix File(s) | Regression Test | Status |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `DEF-001` | High | Inference / 27B CUDA | `bonsai-llama-8080.service` hit `CUDA error: out of memory` in `cudaGraphInstantiate` during 20-call sustained schema batch | RTX 4050 Mobile has only 50–236 MiB free VRAM with 27B loaded (`5772 MiB` / `6141 MiB`) | `crates/inference/src/lib.rs` (`FailoverInferenceBackend` + `4B` 0-VRAM CPU fallback) | `tests/hybrid_and_chromium_e2e.rs`, `scripts/run-isolated-failover-audit.py` | **Mitigated / Documented** (`9B` Vulkan recommended for unattended daemon) |
| `DEF-002` | High | Approval & Permission Dispatch | Fallback provenance misattribution, pending approval consumption, and permission check at dispatch | Repro in isolated audit (`T-052`); fixed in `849b628` and deployed live in `T-065` | `crates/controller/src/lib.rs`, `crates/worker/src/lib.rs`, `crates/policy/src/lib.rs` | `tests/high_risk_daily_use_audit.rs` (`2/2` pass) | **Fixed & Live-Deployed** |
| `DEF-003` | Medium | Dashboard / Security | Cross-origin form POST hardening on `/dashboard/*` in Chromium | Repro in `T-052`; `dashboard_security_middleware` hardened and deployed live in `T-065` | `crates/api/src/lib.rs` (`dashboard_security_middleware`) | `tests/live_connectors_and_full_ui.rs`, `tests/next_level_ui_and_sse.rs` | **Fixed & Live-Deployed** |
| `DEF-004` | Medium | Documents (`MM-06`/`MM-08`) | Binary formats (`.pdf`, `.docx`, `.xlsx`, `.pptx`) initially unimplemented | Only text/Markdown/CSV parsers existed; commit `9da8459` added bounded pure-Rust `.pdf`/`.docx`/`.xlsx` parsing with magic-header, size, ZIP-traversal & ZIP-bomb guards; `.pptx` and scanned OCR remain unimplemented | `crates/tools/src/multimodal.rs`, `crates/cli/src/main.rs` (`cogctl doc-qa`) | `tests/def004_multimodal_docs.rs` | **Partially Fixed** (`.pdf`/`.docx`/`.xlsx` **Fixed**; `.pptx` & OCR **Open P1/P2 Backlog**) |
| `DEF-005` | High | Storage & Identity (`SEC-02/03/09`) | Encrypted backup with key recovery & bearer/session rotation; full SQLCipher live DB-at-rest distinct | Implemented ChaCha20-Poly1305 AEAD + PBKDF2-HMAC-SHA256 encrypted backup, atomic `POST /v1/auth/rotate`, and `admit_worker_schedule`; live SQLCipher page-level DB encryption remains intentionally unimplemented (`SEC-03`) | `crates/memory/src/encrypted_backup.rs`, `crates/api/src/lib.rs`, `crates/controller/src/lib.rs` | `tests/p0_security_and_admission.rs` (`3/3` pass) | **Fixed for Encrypted Backup & Rotation** (`SEC-03` SQLCipher DB-at-rest **Optional/Disabled**) |
| `DEF-006` | Medium | Agent Failover (`T-036`) | Live Antigravity <-> Codex CLI automatic failover untested on host | `agy` CLI binary is not installed on workstation (`just doctor` reports `agy: null`) | `crates/cognition/src/lib.rs` (deterministic launcher contract) | `tests/agent_failover_launcher.rs` (`2/2` pass offline) | **Blocked (Environment — `agy` binary absent)** |
| `DEF-007` | High | Distributed Ops / Pi Soak | 24-hour continuous Pi soak + owner-present live v13 -> v16 rollout & recovery drill not yet complete | Historical telemetry and recovery receipts lacked a release identity. The oracle now requires a matching clean commit, current rollout time, and running controller digest. | `scripts/harness.py` (`evaluate_pi_soak_gate`), `docs/runbooks/v15-production-rollout-plan.md` | `tests/test_harness_oracle.py`, `just verify-release` | **Open for actual target rollout and current-binary continuity. Synthetic historical-soak regression passed.** |
| `DEF-008` | High | Dashboard / Needs Review (`POST /dashboard/review/decide`) | Clicking `approve`/`reject` on a `pending_approval` row returned `422 unsupported dashboard review form action` | `handle_dashboard_review_decide` omitted `pending_approval` and `ReviewQueueItem` omitted `action_digest_sha256` | `crates/dashboard/src/lib.rs`, `crates/api/src/lib.rs` | `tests/harness_e2e_matrix.rs` | **Fixed & Live-Deployed** |
| `DEF-009` | High | Evaluation Integrity / Metacognition (`§8`, `§13`) | `POST /v1/evolution/metacognition/record` accepted forged `verified_correct: true` for nonexistent or queued tasks | Authenticated HTTP caller could inject fabricated verified outcomes into `metacognitive_records` without checking `tasks.status = 'completed'` | `crates/memory/src/metacognition_store.rs` (`record_metacognitive_outcome_checked`), `crates/api/src/workspace_api.rs` | `tests/adversarial_cognitive_eval.rs`, `tests/metacognition_mc6_mc8.rs` | **Fixed (Predeployment v16)** |
| `DEF-010` | High | Trusted Telemetry Binding (`WM2`, `§4`) | `DEF-009` checked only `tasks.status = 'completed'`, allowing cross-scope, stale-lease, wrong-worker, forged-digest, or duplicate verified telemetry on completed tasks | Needed cryptographic & execution binding (`TrustedTelemetryBinding`) across scope, `worker_id`, `lease_generation`, `model_id`, `artifact_digest_sha256`, non-negative counters, and idempotency | `crates/memory/src/metacognition_store.rs` (`record_verified_telemetry_bound`) | `tests/wm0_wm2_telemetry_and_4b_evolution.rs` | **Fixed (Predeployment v16)** |
| `DEF-011` | High | Dream scheduling | Classical and deep scheduled jobs lacked demonstrated runtime consumers | Daemon used the consolidation-only tick. Classical queue consumer had test callers. | `crates/controller/src/{main,lib}.rs`, `crates/memory/src/classical_dream.rs` | `crates/controller/tests/classical_dream_process.rs` | **Partial** [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Classical one-shot passed. HTTP timer bind was denied in the sandbox. Deep worker leases and authorized activation remain open. |
| `DEF-012` | High | Belief revision and retrieval | Universal search returned superseded transitive conclusions | Owner correction was persisted correctly. Universal search filtered the matching row and skipped its ancestors. | `crates/memory/src/ingestion.rs` | `crates/cli/tests/belief_revision_cli.rs` | **Fixed in working tree** [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] A fresh CLI process returned one unrelated result after correction. |
| `DEF-013` | High | Classical routing and no-LLM mode | No-LLM worker reported a metacognitive loop error and bypassed the configured classifier | Metacognitive model routing skipped the classical result and retried a policy denial. | `crates/worker/src/lib.rs` | `crates/worker/tests/no_llm_process.rs` | **Fixed for local process** [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Direct refusal and independently verified classical effect. Remote no-LLM admission is open. |
| `DEF-014` | High | Research scope and citation integrity | Reingesting a known URL from a different scope could refresh or replace the owning scope's source. | The globally unique URL lookup selected the original row and the ingest path updated it without checking its scope. | `crates/memory/src/research_and_projects.rs` | `tests/research_scope_containment.rs` | **Fixed in working tree** [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic] Controller denied both attempts and a reopened store cited the original data. Wire verification remains blocked. |

---

## 2. Closure Program Hardening Register (`CLOSE-01` – `CLOSE-09`)

| ID | Severity | Area | Summary | Root Cause / Gap Closed | Fix File(s) | Regression Test | Status |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `CLOSE-01` | High | Release Oracle / Pi Soak | Strict Pi 24h soak gate oracle | Previous check relied on weak existence/count heuristics rather than verifying monotonic UTC timestamps, `<=45m` continuity gaps, `throttled=0x0`, active services, and `>=24h` elapsed span | `scripts/harness.py` (`evaluate_pi_soak_gate`) | `tests/test_harness_oracle.py` (`TestPiSoakOracle`) | **Fixed (Oracle PASS; live Pi soak OPEN under `DEF-007`)** |
| `CLOSE-02` | High | Release Oracle / Artifact Verification | Content-verified release gates for manifest, mock ATS, failover & migrations | Mere file-existence checks could pass on corrupt, truncated, or semantically failed JSON artifacts | `scripts/harness.py` (`evaluate_feature_manifest_gate`, `evaluate_mock_ats_gate`, `evaluate_failover_gate`, `evaluate_migrations_gate`) | `tests/test_harness_oracle.py` (`TestContentVerifiedGates`) | **Fixed & Verified** |
| `CLOSE-03` | Medium | Release Oracle / Stage Separation | Separate predeployment software readiness from postdeployment hardware acceptance | Conflating open postdeployment hardware gates with broken predeployment software obscured release state; added explicit exit codes (`0` all pass, `2` predeployment ready / postdeployment open, `1` any failure) | `scripts/harness.py` (`evaluate_release_gates`, `cmd_verify_release`) | `tests/test_harness_oracle.py` (`TestReleasePrePostSeparation`) | **Fixed & Verified** |
| `CLOSE-04` | High | Persistence / Schema v16 | Explicit SQLite schema v16 migration & CAS revisioning for ASDA durable state | `asda_store.rs` previously used lazy DDL (`CREATE TABLE IF NOT EXISTS`) outside `schema_migrations`, lacked optimistic concurrency control, and allowed mutable gap identity | `migrations/0016_asda_durable_state.sql`, `crates/memory/src/asda_store.rs`, `crates/memory/src/lib.rs` | `tests/close04_asda_v16_migration_and_cas.rs` (`5/5` pass) | **Fixed & Verified** |
| `CLOSE-05` | Low | Test Compatibility / Schema v16 | Align SSE & cognitive integration suites with explicit schema v16 | Tests previously hardcoded `schema_version == 15` instead of `16` / `>= 14`/`15` | `tests/next_level_ui_and_sse.rs`, `tests/metacognition_mc6_mc8.rs`, `tests/wm3_wm5_world_model_and_causal.rs` | `tests/next_level_ui_and_sse.rs`, `tests/metacognition_mc6_mc8.rs`, `tests/wm3_wm5_world_model_and_causal.rs` | **Fixed & Verified** |
| `CLOSE-06` | High | Verification / Oracle Self-Tests | Adversarial & positive self-test suite for release-gate oracles | Release-gate logic in `scripts/harness.py` lacked dedicated adversarial tests proving corrupt/premature/throttled inputs fail closed | `tests/test_harness_oracle.py` | `python3 -m unittest -v tests/test_harness_oracle.py` | **Fixed & Verified** |
| `CLOSE-07` | High | Network Security / Public HTTPS | Streaming stdout byte cap, immediate child kill/reap, non-zero exit rejection & observed peer-IP pinning verification | Unbounded subprocess buffering could exhaust memory and partial stdout on non-zero exit or peer-IP mismatch could slip past callers | `crates/tools/src/public_research.rs` (`read_bounded_child_stdout`, `verify_observed_peer_ip`) | `tests/close07_close08_network_hardening.rs` | **Fixed & Verified** |
| `CLOSE-08` | High | Network Security / Headless Chromium | Fail-closed isolated headless Chromium egress containment | A proxy address or direct-lab flag could reach URL handling without network and filesystem containment evidence. | `crates/tools/src/public_research.rs` (`ChromiumNetworkContainment`, `fetch_isolated_chromium_dom`, `fetch_isolated_chromium_dom_strict`) | `tests/close07_close08_network_hardening.rs` | **Denial verified for both settings. Public browser qualification remains open under `ASDA-10`.** |
| `CLOSE-09` | Medium | Governance / Closure Traceability | Exhaustive closure matrix, closure report, refreshed defect register & v16 feature coverage | `feature-coverage.md` was stale at `62d5453` (v13) and no machine-checked closure matrix reconciled §21, cognitive/evolution, and `CLOSE-01..09` denominators | `docs/testing/closure-matrix.json`, `docs/testing/closure-report.md`, `docs/testing/defect-register.md`, `docs/testing/feature-coverage.md`, `tests/test_closure_matrix.py` | `python3 -m unittest -v tests/test_closure_matrix.py` | **Fixed & Verified** |

## Independent Dot audit

[Host: Ubuntu 26.04.1 Workstation] The independent ledger recorded 197 requirements with 41 partial, 6 observed failures, 4 blocked, and 146 untested. Its verdicts refer to its pinned runs. The candidate keeps the prior engineering matrix and requires an independent rerun.

| Audit ID | Finding | Requirements in Dot's record | Disposition |
|---|---|---|---|
| DOT-QA-001 | Browser sign-in | SEC-01, UI-09 | Verified fixed on Dot's earlier pinned build. |
| DOT-QA-002 | Default Inbox search scope | UI-03 | Verified fixed on Dot's earlier pinned build. |
| DOT-QA-003 | Inbox and Today commitment actions | REQ-16.1, REQ-16.2, SEC-14 | Confirmed by Dot. Engineering repair in the P0/P2 lineage. |
| DOT-QA-004 | Evolution denial recovery | DRM-03, EVO-02, UI-11 | Confirmed by Dot. Engineering repair in the P0/P2 lineage. |
| DOT-QA-005 | Assistant reply action | REQ-16, UI-01 | Confirmed on Dot's tested interface. Browser local reply and worker JSON reply are separate paths. |
| DOT-QA-006 | Memory inspection and correction | REQ-16, UI-10 | Confirmed on Dot's tested interface. Engineering repair in the P0/P2 lineage. |
| DOT-QA-007 | PDF physical page citations | MM-06 | Confirmed by Dot. Physical-page provenance regression in the P0/P2 lineage. |
| DOT-QA-008 | Flate-compressed PDF | MM-06 | Confirmed by Dot. Compressed-text regression in the P0/P2 lineage. |
| DOT-QA-009 | Artifact and conversation search | UI-03 | Schema 17 adds scoped FTS for artifacts, threads and message bodies, with workbook payloads excluded. Engineering API tests passed. Independent retest of the integrated build is open. |
| DOT-QA-010 | Browser conversation branch | UI-02 | Confirmed by Dot. Browser branching repair included. |
| DOT-QA-011 | Unedited Obsidian export | MA-06 | Confirmed by Dot. Synthetic Obsidian import repair included. |
| DOT-QA-012 | Downloadable XLSX | MM-08, MM-09, ASDA-02 | Confirmed by Dot. Verified workbook listing and download included in Prism. |
| DOT-QA-013 | Completed Dream cancellation | EVO-02, DRM-03 | Confirmed by Dot. Engineering cancellation repair included. |
| DOT-QA-014 | Tablet layout overflow | UI-08, UI-11 | Confirmed by Dot. Prism reflow requires a candidate browser run. |
| DOT-QA-015 | Conversation display order | UI-01, UI-02 | Confirmed by Dot on an earlier candidate. Prism preserves insertion order on ties. |


## Independent Muse evidence available on the workstation

| Finding | Engineering mapping | Disposition |
|---|---|---|
| Server-time auth/RPC | SEC-P2-01 | P0 source integrated through `47d4788` |
| Replayed completion | R3-01 | P0 source integrated through `47d4788` |
| Claims before admission | H-01 | P0 source integrated through `47d4788` |
| Poisoned controller lock | H-04 | P0 source integrated through `47d4788` and used by the incoming browser routes |
| 27B CUDA headroom | DEF-001 | [Host: Ubuntu 26.04.1 Workstation] Historical Muse P3 reruns did not reproduce the prior allocation failure. Remaining headroom was 84–97 MiB in the reported runs. Leave the defect open. |
| 9B Vulkan candidate and model identity | DEF-001, MA-02 | [Host: Ubuntu 26.04.1 Workstation] The P3 comparison qualified 9B for further evaluation. The measured 27B MTP file differs from the non-MTP lock entry. Keep the pinned routing policy until identity and qualification are reconciled. |

Original Dot captures and Muse P3 raw material are private. Original Muse VM records were unavailable during consolidation. See the [source dispositions](../consolidation/README.md).

### Consolidation carryovers

| Issue | Acceptance still required |
|---|---|
| Metacognition replay | Repeat the restart and lost-ack path against the current build and verify that outcome recording and adaptation do not duplicate or replay a completed effect. |
| Lease-state verification | Independently exercise the lease lifecycle and inspect persisted state across expiration, fencing, and restart on the consolidated build. |
| Remote no-LLM admission | Verify that a registered inference-disabled worker can claim an eligible deterministic task and that admission still rejects ineligible tasks. Local process evidence remains under DEF-013. |
