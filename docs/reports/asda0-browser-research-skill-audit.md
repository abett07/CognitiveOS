# ASDA0 — Autonomous Browser Research & Skill Acquisition Audit (`9cb234d`)

- **Date:** 2026-12-09
- **Audited Commit:** `9cb234d` (`main`)
- **Scope:** Honest baseline inventory of browser tooling, outbound connectors, sandboxing, skill registry, and capability/metacognition checks across **ASDA0–ASDA11**.

---

## 1. Existing Component Inspection (`9cb234d`)

| Subsystem | Inspected Path(s) | Current State in `9cb234d` | Limitations for Autonomous Research / Skill Acquisition |
| --- | --- | --- | --- |
| **Browser Extension** | `extension/` (`manifest.json`, `background.js`, `extractor.js`, `popup.js`) *(note: `extensions/chrome-ats/` does not exist)* | Manifest V3 "CognitiveOS Career Companion" scoped to `http://127.0.0.1/*` plus optional ATS job-board hosts (`greenhouse.io`, `lever.co`, `ashbyhq.com`). | Manual single-owner capture companion only. **Playwright / headless live public web browsing is NOT yet enabled for autonomous research.** |
| **Outbound Connectors** | `crates/connectors/src/lib.rs` (`caldav.rs`, `git_forge.rs`, `home_assistant.rs`, `rss.rs`) | Opt-in `reqwest::blocking` adapters with `allowed_hosts` check, `max_response_bytes`, timeout clamp, and default read-only posture (`allow_writes = false`). | Host check only validates scheme + `allowed_hosts`; lacks dedicated SSRF/RFC1918/Tailscale/link-local IP blocking, embedded-credential rejection, redirect caps, and untrusted prompt-injection scanning. |
| **Execution Sandbox** | `crates/engineering/src/self_rewrite.rs` | `bwrap --unshare-net --clearenv` isolated worktree runner with immutable protected-path denylist (`crates/policy/`, `tests/`, `Cargo.toml`, etc.) and independent evaluator oracle (`auto_activated = false`). | Scoped to Rust source self-rewrite proposals; not yet wired to multi-stage external skill artifact quarantine/verification. |
| **Skill & Prompt Registry** | `crates/memory/src/evolution_e3.rs` | SQLite-backed versioned `prompt`/`skill` candidates with SHA-256 digest binding, forbidden prompt markers, held-out evaluation, exact-digest promotion, and transactional rollback. | Assumes locally constructed candidates; lacks full ASDA lifecycle (`Discovered -> Researched -> Quarantined -> Constructed -> Tested -> Verified -> Authorized -> Installed -> Active -> RolledBack`) and LLM-independence/architecture compatibility metadata. |
| **Capability & Metacognition Checks** | `crates/cognition/src/metacognition.rs`, `crates/cognition/src/depth.rs` | Pre-cognitive `TaskAssessment`, `CognitiveSelfModel`, `CapabilityProfile`, and `detect_knowledge_gaps`. | Does not distinguish `Authorization` gaps from `Skill`/`Knowledge` gaps against a unified capability inventory (`active_skills`, `builtin_tools`, `classical_models`, `goap_actions`, `symbolic_predicates`) to prevent redundant research or security bypasses. |

---

## 2. ASDA0–ASDA11 Gap & Readiness Matrix

| Phase | Target Capability | Status in `9cb234d` | What Exists vs. What Is Missing |
| --- | --- | --- | --- |
| **ASDA0** | Baseline Browser, Connector, Sandbox & Skill Audit | **Completed (this report)** | Audited `extension/`, `crates/connectors/`, `crates/engineering/`, `crates/memory/src/evolution_e3.rs`, and `crates/cognition/src/metacognition.rs`. |
| **ASDA1** | Unified Capability-Gap Detection & Authorization-Gap Denial | **Implemented in `crates/cognition/src/skill_acquisition.rs`** | `CapabilityInventory`, `CapabilityGapRecord`, and `detect_capability_gap` prevent redundant research and fail-closed on missing permissions (`Authorization` gap) or global pause. |
| **ASDA2** | Bounded Allowlisted HTTP/API Research Policy | **Policy Core Implemented (No Live Browser)** | `ResearchPolicy::validate_url` enforces `http(s)`-only, no embedded credentials, strict SSRF/private/link-local/Tailscale denial, and explicit host allowlist. **Playwright / live public web browsing is NOT yet enabled**; ASDA2 begins strictly with bounded allowlisted HTTP/API retrieval. |
| **ASDA3** | Untrusted Content Scanning & Candidate Quarantine | **Implemented in `crates/cognition/src/skill_acquisition.rs`** | `scan_untrusted_research_content` detects prompt-injection and dangerous shell patterns; `SkillAcquisitionRegistry::quarantine_candidate` isolates or rejects candidates before any execution. |
| **ASDA4** | Independent Verification & Exact-Digest Authorization | **Implemented in `crates/cognition/src/skill_acquisition.rs`** | `record_independent_verification` and `authorize_and_activate` enforce independent eval pass, exact SHA-256 digest match, and global-pause override. |
| **ASDA5** | Non-Destructive Upgrade & Rollback | **Implemented in `crates/cognition/src/skill_acquisition.rs`** | Failed v2 activation never overwrites working v1; `rollback_skill` restores prior active version cleanly. |
| **ASDA6** | Persistent SQLite ASDA Ledger & CLI/API Wiring | **Missing (Next)** | Persist `CapabilityGapRecord` and `CandidateAssessment` transitions into `DurableStore` and expose owner-approved API/CLI controls. |
| **ASDA7** | Sandboxed Live Allowlisted HTTP Fetcher (`bwrap`/worker) | **Missing** | Execute bounded allowlisted HTTP/API fetches using `ResearchPolicy` limits (`max_response_bytes`, `max_redirects`, `max_requests_per_gap`, `timeout_ms`) with full provenance logging. |
| **ASDA8** | Isolated Skill Construction & Artifact Packaging | **Missing** | Build deterministic/procedural/classical skill artifacts in `bwrap --unshare-net` without runtime LLM dependency where possible. |
| **ASDA9** | Automated Independent Held-Out Eval Harness for Acquired Skills | **Missing** | Run immutable oracle test suites against quarantined skill artifacts across `x86_64` and `arm64` targets. |
| **ASDA10** | Optional Sandboxed Headless Browser Research (Playwright/CDP) | **Missing (Explicitly Disabled)** | Not enabled in `9cb234d`. Requires dedicated isolated browser sandbox, strict domain allowlist, DOM sanitization, and zero credential sharing before activation. |
| **ASDA11** | Continuous Skill Health Telemetry, Drift Detection & Auto-Suspension | **Missing** | Monitor active acquired skills for regression/drift and auto-suspend or roll back on verified failure thresholds. |
