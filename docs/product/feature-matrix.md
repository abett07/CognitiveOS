# CognitiveOS — Prioritized Product & Implementation Feature Matrix

- **Last updated:** 2026-12-09
- **Companion ledger:** [daily-use-coverage.md](../reports/daily-use-coverage.md) (136-row acceptance ledger) and [daily-use-release-audit.md](../reports/daily-use-release-audit.md).
- **Priority rubric:** **P0** = reliability & security foundations; **P1** = daily usefulness; **P2** = differentiated intelligence & workspace depth; **P3** = research & opt-in experiments.

## 1. Competitive Product Patterns (Independent Local-First Adaptation)

| Reference Pattern | Public UX Strength Adopted Independently | CognitiveOS Local-First Equivalent |
|---|---|---|
| **Linear** | Crisp keyboard-first triage, dense low-noise tables, explicit status pills, instant lane moves | `/dashboard`, `/dashboard/projects` Kanban, semantic status pills (`queued`..`unknown_outcome`), skip-link + focus rings |
| **Raycast** | Sub-second universal capture & scoped search bar | `cogctl inbox-capture`, `/dashboard/search` scoped universal search, `/dashboard/mobile` quick capture |
| **Notion / Obsidian** | Local Markdown ownership, editable versioned artifacts, backlinks & provenance | `workspace_artifacts` draft/verified workspace, local `.md`/`.txt` ingestion, `cogctl doc-qa`/`doc-generate` |
| **Perplexity** | Source-grounded synthesis with explicit citations and freshness | `CitedResearchReport` (`/dashboard/intelligence`, `/v1/research`) with 30-day staleness warning & abstention |
| **n8n** | Versioned trigger-condition-action graphs, fixture dry-run before activation, webhook dedup | `/dashboard/workflows`, `render_workflow_graph_html`, `/v1/webhooks/{source}` replay dedup |
| **Grafana** | Live system telemetry, heartbeats, queue/storage health with explicit timestamps (never fake bars) | `/dashboard/observatory`, `/dashboard/models`, `/v1/events/stream` SSE cursor updates |

---

## 2. Prioritized Feature Matrix (P0–P3)

| Feature ID | Capability | Priority | Current Status | Evidence Path | Resource Cost | Risk | Next Executable Action |
|---|---|---|---|---|---|---|---|
| `§8.1/8.2` | Durable leases, idempotency, verifier, restart recovery | **P0** | `live` | `tests/slice_note_classification.rs`, live `goal-90c176c5b3862db8` | Pi `<15 MiB` RSS | Low | Owner-present rollout of `849b628` fixes |
| `§10/15`, `SEC-01..04` | Bearer/session auth, lockout `429`, CSP/CSRF `403`, device revocation | **P0** | `live` + `isolated-integration` | `tests/security_and_admission.rs`, `tests/high_risk_daily_use_audit.rs` | Negligible | Low | Keep external bind strictly on Tailscale |
| `§19` | Online SQLite backup, restore anti-replay & 24h Pi soak | **P0** | `live` (backup) / `pending` (24h soak) | `tests/high_risk_daily_use_audit.rs`, `var/pi-soak.jsonl` (`18` rows, `4h 25m` / `24h`) | Pi `<50 MiB` spike | Medium | Complete 24h timer (`2026-12-10T09:10:46Z`) + owner-present Pi restart drill |
| `COG-01/02`, `AGT-01/08` | Goal DAG, cycle rejection, dry-run preview, dynamic replanning | **P0** | `isolated-integration` (`plan-*`) / `fixture-only` (replan) | `tests/goal_dag_and_replan.rs` | Negligible | Medium | Expose `cogctl plan-replan` and wire multi-stage worker execution |
| `§6/18` | Hybrid inference failover (`27B` GPU + `4B` CPU) & 3-model selection | **P1** | `live` + `isolated-integration` | `var/phase11-results/{4b,9b,27b}.json`, `var/audit-daily/failover-audit.json` | `2.1–5.7 GiB` VRAM / `1.4 GiB` RAM | Medium | Switch unattended GPU default to `9B` (`scripts/switch-gpu-model.sh 9b`) |
| `§16.1–16.3`, `UI-01..11` | Today, Inbox, Needs Review, Search, Threads, Artifacts, Model Lab, Observatory, SSE | **P1** | `live` + `isolated-integration` | `tests/live_connectors_and_full_ui.rs`, `tests/next_level_ui_and_sse.rs`, `var/audit-ui/` | `<8 KiB` gzip HTML | Low | Deploy updated Pi controller binary with owner present |
| `§12`, `JOB-01..10` | Career profile, frozen snapshots, briefs, Mock ATS + Chromium 158 MV3 extension | **P1** | `isolated-integration` | `var/audit-daily/chromium-extension-ats.json`, `tests/mock_ats_benchmark.rs` (`8/8`) | Chromium transient | Low | Never auto-submit live ATS forms (by policy) |
| `MM-06`, `MM-08`, `MM-09` | Bounded doc QA with section provenance, `.md`/`.csv` generation & stats | **P1** | `isolated-integration` (`.md`/`.csv`) / `unimplemented` (PDF/Office) | `var/audit-mm/`, `tests/increment_e_optional_expansions.rs` | `<5 MiB` | Low | Document `.md`/`.csv` scope; add PDF/DOCX only if requested |
| `AUT-01..07`, `PERS-08/11/13`, `RES-01..04` | Versioned workflows, visual graph, webhooks, Kanban projects, research citations, decisions | **P1** | `live` (UI routes) + `fixture-only` | `tests/increment_c_automation_and_skills.rs`, `tests/increment_d_intelligence_depth.rs`, `tests/live_connectors_and_full_ui.rs` | Negligible | Low | Wire delegation/compensation/skills into `/dashboard` when needed |
| `INT-01/04/05/07/12` | Opt-in read-only RSS, GitHub/Gitea, Home Assistant, CalDAV/ICS connectors | **P2** | `isolated-integration` (`owner-deferred` live) | `tests/live_connectors_and_full_ui.rs`, `tests/hybrid_and_chromium_e2e.rs` | Bounded `512 KiB` HTTP | Low | Keep disabled until owner configures allowlisted host + token |
| `MEM-01/05/06/10/13` | Temporal entity graph, alias merge/undo, memory timeline, portable JSON export | **P2** | `fixture-only` | `tests/increment_d_intelligence_depth.rs` | Negligible | Low | Add `/dashboard/memory` & `cogctl memory-export` entry points |
| `§13.3` | Automatic Antigravity↔Codex CLI quota failover launcher | **P2** | `fixture-only` (live unverified: `agy` absent on `PATH`) | `tests/agent_failover_launcher.rs` | Negligible | Low | Install `agy` on `PATH` and run owner-present disposable smoke |
| `§6` (Next-Level) | Qwen4-35B-A3B (`Strata` GSQ-RCO IQ2_S/IQ3_XXS vs `llama.cpp` lazy PLE) | **P3** | `unverified_external_lead` (`owner-deferred`) | `docs/research/inference-candidates.md` | High (`>12 GiB` combined) | High (OOM/swap) | Wait for explicit owner download/install authorization; start at stage `B1` (`2K–4K` context) |
| `MM-01..05` | Opt-in local voice, wake-word, screen capture runtimes | **P3** | `owner-deferred` (consent guard only) | `crates/tools/src/multimodal.rs` | High | Medium (privacy) | Keep disabled by default until owner opts in |
