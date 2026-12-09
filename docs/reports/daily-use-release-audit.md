# CognitiveOS v3 — Dependable Daily-Use Release Audit Matrix

- **Audit Date:** 2026-12-09
- **Repository Root:** `/home/gypsy/Documents/Projects/CognitiveOS`
- **Classification Legend:**
  - `live` — Verified against running Pi 4B + Workstation daemons over Tailscale or real workstation hardware.
  - `isolated-integration` — Verified end-to-end through normal binary/CLI/HTTP/browser entry points on isolated temporary state.
  - `fixture-only` — Verified by deterministic Rust/Python unit or integration tests on synthetic fixtures (or library-only without a dedicated CLI/UI screen).
  - `unimplemented` — Not built.
  - `owner-deferred` — Intentionally disabled by default pending explicit owner opt-in, credentials, or external packages.

---

## 1. Critical Workflow Verdicts (Daily-Use Readiness)

| Critical Workflow | Verdict | Exact Evidence Path | Next Action / Blocker |
|---|---|---|---|
| **Pi 4B Controller + Tailscale RPC + Daily Backup** | **Limited to stated configuration (24h soak gate OPEN)** | `var/pi-soak.jsonl` (`18` samples, `4h 25m 24s` elapsed, `throttled=0x0`, `7520–7543 MiB` free), `scripts/install-pi-soak-timer.sh` (`15m` cadence), `tests/high_risk_daily_use_audit.rs` | Keep `cognitive-pi-soak.timer` running until earliest 24h completion (`2026-12-10T08:01:22Z` from sample #1; `2026-12-10T09:10:46Z` continuous scheduled) and run owner-present Pi restart/recovery drill. |
| **Note Classification & Hybrid Inference (`Pi -> Workstation -> Pi`)** | **Limited to stated configuration** | `var/phase11-results/{4b,9b,27b}.json`, `var/audit-daily/failover-audit.json` (`639.8 ms` failover, `1` output, `0` outputs when both down), `goal-90c176c5b3862db8`, `goal-7a8093dc1d79cea5` | For unattended daily daemon reliability, switch GPU port `8080` to `9B` (`sh scripts/switch-gpu-model.sh 9b`: `100/100` schema, `75%` golden, `3.6 GiB` free VRAM, zero OOM) instead of `27B` (`50–236 MiB` free VRAM, CUDA graph OOM on sustained bursts). Keep `4B` CPU (`18083`) as availability-only fallback (`1407–1562 MiB` RSS, `0 MiB` VRAM). |
| **System 0 Policy, Approvals, Pause & Backup Restore Anti-Replay** | **Ready for daily use** | `tests/high_risk_daily_use_audit.rs` (`2/2` pass), `tests/slice_note_classification.rs` (`7/7`), `tests/security_and_admission.rs` (`3/3`) | None (malformed outputs, stale approvals, revoked permissions, global pause, deleted-record resurrection, and completed-effect replay all deterministically denied with zero side effects). |
| **Inbox, Today View, Needs Review & Full `/dashboard*` UI** | **Ready for daily use** | `tests/inbox_and_today_workflow.rs`, `tests/review_queue_and_dashboard.rs`, `tests/live_connectors_and_full_ui.rs`, live Pi `HTTP 200` + CSP on all 8 `/dashboard*` routes | None. |
| **Career Pipeline + MV3 Extension in Real Chromium 158 (Mock ATS)** | **Limited to local/owner-approved review** | `var/audit-daily/chromium-extension-ats.json` (Chromium `158.0.8127.88` + `extension/`: `2/2` eligible completed, `6/6` blocked cases, `1/1` `UnknownOutcome` reconciled), `tests/mock_ats_benchmark.rs` (`8/8`) | Ready for local preparation, DOM capture, and owner-reviewed mock flows; never auto-submits live external ATS forms (by design). |
| **Document QA & Editable Output Generation (`MM-06`, `MM-08`)** | **Limited to `.md`/text and `.csv`** | `var/audit-mm/` (`cogctl doc-qa`, `cogctl doc-generate` reopened `.md` & `.csv`), `tests/increment_e_optional_expansions.rs` | Binary `.pdf`, `.docx`, `.xlsx`, `.pptx` are **unimplemented**; add parser/exporter crates only if owner needs binary Office/PDF support. |
| **Sandboxed Engineering Patch Evaluation (`bwrap`)** | **Ready for local CLI use** | `tests/engineering_sandbox.rs` (`3/3`), `crates/cli/tests/engineering_cli.rs` (`1/1`) | Real `git worktree` + `bwrap --unshare-net` verified; dashboard trigger form is optional future enhancement. |
| **External Connectors (`rss`, `git_forge`, `home_assistant`, `ics`)** | **Owner-deferred (disabled by default)** | `tests/live_connectors_and_full_ui.rs`, `tests/hybrid_and_chromium_e2e.rs`, live `/dashboard/connectors/sync` form | Remains disabled until owner explicitly installs, enables, and supplies allowlisted hosts/tokens. |
| **Automatic Antigravity↔Codex CLI Failover (`agent-failover-launcher.py`)** | **Blocked for live CLI failover** (shared `HANDOFF.md` workflow is **ready**) | `tests/agent_failover_launcher.rs` (`2/2` fixture-only); `which agy codex` empty | Install `agy` and `codex` CLIs on `PATH` and run a live owner-present failover smoke test. |

---

## 2. Full Feature-by-Feature Release Audit Matrix (§1–§21)

| Spec Domain / ID | Feature | Owner Entry Point | Supported Inputs / Formats | Implementation | Test / Evidence | Status |
|---|---|---|---|---|---|---|
| §8.1, §8.2 | Durable goal/task leases, idempotency, verifier, restart recovery | `cogctl submit-note`, `goal-status`, `/v1/goals*` | UTF-8 text notes | `crates/memory/src/lib.rs`, `crates/controller/src/lib.rs`, `crates/worker/src/lib.rs` | `tests/slice_note_classification.rs`, live `goal-90c176c5b3862db8` | `live` |
| §6, §18 | Local HTTP inference + Hybrid failover + 3-model selection | `cognitive-worker --inference-endpoint --fallback-inference-endpoint`, `scripts/switch-gpu-model.sh` | OpenAI-compatible JSON schema (`enable_thinking=false`) | `crates/inference/src/lib.rs`, `crates/worker/src/main.rs` | `var/phase11-results/{4b,9b,27b}.json`, `var/audit-daily/failover-audit.json` | `live` + `isolated-integration` |
| §9.1 | Scoped FTS5 memory, correction supersession, cascade delete, tombstones | `cogctl memory *`, `/v1/search`, `/dashboard/search` | UTF-8 statements, scope strings | `crates/memory/src/lib.rs`, `crates/memory/src/world.rs` | `crates/memory/src/lib.rs` tests, Pi native CLI `T-016`, `tests/high_risk_daily_use_audit.rs` | `live` |
| §10, §10.1, §15 | Tailscale Bearer auth, session cookies, CSP/CSRF, degraded health | `/v1/auth/session`, `/v1/system/health`, `/dashboard*`, `cogctl health` | Bearer >=24B, JSON, HTML forms | `crates/api/src/lib.rs`, `crates/memory/src/health_ops.rs` | `tests/authenticated_http_protocol.rs`, `tests/security_and_admission.rs`, live Pi `HTTP 200`/401 | `live` |
| §11 | Sandboxed engineering patch & test evaluation (`git worktree` + `bwrap`) | `cogctl engineering-eval --repo --proposal` | JSON patch proposal + Git repo | `crates/engineering/src/lib.rs` | `tests/engineering_sandbox.rs`, `crates/cli/tests/engineering_cli.rs` | `isolated-integration` |
| §12, §16.4 | Career profiles, frozen snapshots, interview briefs, mock ATS, MV3 extension | `cogctl career-*`, `/v1/career/*`, `/dashboard`, `extension/` | Synthetic JSON profiles/jobs, HTML forms, multipart `.txt` | `crates/career/src/*.rs`, `extension/*` | `var/audit-daily/chromium-extension-ats.json`, `tests/mock_ats_benchmark.rs` (`8/8`), `tests/career_browser_and_dashboard.rs` | `isolated-integration` |
| §13.1, §13.3 | Repository napkin (`.claude/napkin.md`), shared `HANDOFF.md`, failover launcher | `.claude/napkin.md`, `HANDOFF.md`, `scripts/agent-failover-launcher.py` | Markdown, CLI exit codes | `scripts/agent-failover-launcher.py` | `HANDOFF.md` (`live`), `tests/agent_failover_launcher.rs` (`fixture-only`; `agy`/`codex` missing) | `live` (handoff) / `fixture-only` (launcher) |
| §16.1–16.3 | Offline Inbox, Today view, DST/quiet hours, actionable Needs Review | `cogctl inbox-*`, `today`, `needs-review`, `/dashboard` | UTF-8 text, ISO dates, TZ | `crates/memory/src/inbox_today.rs`, `review_ops.rs`, `crates/dashboard/src/lib.rs` | `tests/inbox_and_today_workflow.rs`, `tests/review_queue_and_dashboard.rs` | `live` |
| §19 | Online SQLite backup/restore + 24h Pi soak | `scripts/backup-and-verify.sh`, `cognitive-backup.timer`, `cognitive-pi-soak.timer` | SQLite WAL on `ext4` | `scripts/backup-and-verify.sh`, `scripts/install-pi-soak-timer.sh` | `tests/high_risk_daily_use_audit.rs`, `var/pi-soak.jsonl` (`18` samples, `4h 25m` / `24h`) | `live` (backup) / `pending` (24h soak) |
| Inc-A (`COG-01/02/14`, `AGT-01/08/11`, `SEC-01/02/04/11/12`) | Goal DAG + replan, dry-run preview, worker revocation, clock/admission/epistemic gates | `cogctl plan-{preview,create,status}`, `worker-revoke`, `/v1/auth/session` | JSON DAG specs, Bearer/cookie | `crates/cognition/src/{dag,safety}.rs`, `crates/memory/src/dag.rs` | `tests/goal_dag_and_replan.rs`, `tests/security_and_admission.rs` | `fixture-only` + `isolated-integration` |
| Inc-B (`MEM-08/12`, `INT-01/02`, `UI-01/03/04`, `PERS-01/02/12`, `JOB-01..03`) | Compartments, connector lifecycle, local ingestion, universal search, threads, artifacts, notifications | `/dashboard/{search,workspace,connectors}`, `/v1/*`, `cogctl search`, `connector-*` | `.md`/`.txt`, JSON, HTML forms | `crates/memory/src/{compartments,ingestion,sync_assistant,workspace_ui}.rs`, `crates/dashboard/src/views.rs` | `tests/compartments_and_connectors.rs`, `tests/ingestion_and_universal_search.rs`, `tests/live_connectors_and_full_ui.rs` | `live` (UI routes) + `fixture-only` |
| Inc-C (`AUT-01..07`, `AGT-02/04/09/10`, `JOB-05/06`, `LRN-02/04`) | Versioned workflows + visual graph + webhook dedup; delegation, compensation, skill gates | `/dashboard/workflows*`, `/v1/workflows/*`, `/v1/webhooks/{source}` (delegation/compensation/skills: library-only) | JSON workflow definitions | `crates/cognition/src/workflow.rs`, `crates/memory/src/automation.rs` | `tests/increment_c_automation_and_skills.rs`, `tests/live_connectors_and_full_ui.rs` | `live` (workflows UI) / `fixture-only` (delegation/skills) |
| Inc-D (`COG-03..15`, `MEM-01..13`, `RES-01..04`, `PERS-08/11/13`, `JOB-07/09/10`) | Cited research, project Kanban, decision journal, period review; temporal facts/graph/export | `/dashboard/{projects,intelligence}`, `/v1/{projects,research,decisions,review/period}`, `cogctl project-board`, `decision-list` (temporal graph/export: library-only) | JSON, HTML forms | `crates/memory/src/{intelligence_d,research_and_projects}.rs` | `tests/increment_d_intelligence_depth.rs`, `tests/live_connectors_and_full_ui.rs` | `live` (projects/intel UI) / `fixture-only` (graph/export) |
| Inc-E (`MM-06/08/09`, `UI-08`, `INT-04/05/07/12/13`, `LRN-03`) | Bounded doc QA, `.md`/`.csv` generation, mobile UI, opt-in live connectors | `cogctl doc-qa`, `doc-generate`, `/dashboard/mobile`, `/dashboard/connectors/sync`, `/v1/connectors/{id}/sync` | `.md`, UTF-8 text, `.csv`, loopback HTTP | `crates/tools/src/multimodal.rs`, `crates/connectors/src/*.rs` | `var/audit-mm/`, `tests/increment_e_optional_expansions.rs`, `tests/hybrid_and_chromium_e2e.rs` | `isolated-integration` + `owner-deferred` |
| Inc-E (`MM-01..05`, Office/PDF) | Voice/wake-word/screen capture runtimes; `.pdf`/`.docx`/`.xlsx`/`.pptx` I/O | `MediaConsentConfig` guard only (no STT/TTS/OCR or binary doc CLI) | N/A | `crates/tools/src/multimodal.rs` (consent guard only) | `tests/increment_e_optional_expansions.rs` (consent denial only) | `owner-deferred` (voice) / `unimplemented` (Office/PDF) |

---

## 3. Prioritized Gaps (P0 / P1)

- **P0 — 24-Hour Pi Soak Gate (OPEN):** `cognitive-pi-soak.timer` is now active at 15-minute cadence (`18` samples, `4h 25m 24s` elapsed, `19h 34m 36s` remaining). Keep gate open until `2026-12-10T09:10:46Z` + owner-present controller restart/recovery drill.
- **P1 — Unattended Workstation GPU Default:** `27B` on `8080` has only `50–236 MiB` free VRAM and OOM'd CUDA graphs under sustained batches; switching GPU port `8080` to `9B` (`sh scripts/switch-gpu-model.sh 9b`) is recommended for dependable unattended daemon operation.
- **P1 — Library-Only Increment C/D Entry Points:** Temporal entity graph queries, portable JSON knowledge export/import, subtask delegation, compensation undo, and skill registry promotion are verified in Rust integration tests but lack dedicated `cogctl` / `/dashboard` screens.
- **P1 — Explicit Scope Limits:** Binary document formats (`.pdf`/`.docx`/`.xlsx`/`.pptx`) are unimplemented; live `agy`/`codex` CLI failover is unverified because binaries are not on `PATH`.

---

## 4. Live Drills Requiring Owner Present (NOT Executed While Away)
1. **Live Pi Controller Restart & Recovery Drill:** Controlled `systemctl --user restart cognitive-controller.service` during the 24-hour soak window while verifying an in-flight/queued synthetic task recovers cleanly without duplicates.
2. **Live GPU Model Switch to `9B` (Optional):** Running `sh scripts/switch-gpu-model.sh 9b` if the owner chooses `9B` as the permanent unattended GPU default on port `8080`.
3. **Live `agy`/`codex` Failover Smoke:** Installing `agy` and `codex` on `PATH` and running `scripts/agent-failover-launcher.py`.
4. **Live External Connector Opt-In:** Enabling any real external RSS/GitHub/Home Assistant/CalDAV endpoint with owner-supplied allowlist & credentials.
