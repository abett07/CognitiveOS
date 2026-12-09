# ASDA Runtime Integration Audit (`1f0ab43`)

- **Date:** 2026-12-09
- **Audited Commit:** `1f0ab43` (`main`)
- **Scope:** Independent, honest reevaluation of `ASDA0`–`ASDA11` at commit `1f0ab43`, explicitly separating standalone library prototypes, synthetic fixtures, mock HTTP/browser harnesses, live public internet paths, durable SQLite persistence, `WorkerRuntime` integration, and production activation.

---

## 1. Executive Summary — What Was Real vs. Still Mock / In-Memory at `1f0ab43`

Commit `1f0ab43` (building on `52031d3` and `458fc9f`) established strong deterministic policy, quarantine, curriculum, classical ML, and local vertical-slice primitives with passing offline unit/integration tests. However, an independent audit of the actual runtime wiring at `1f0ab43` reveals **five major gaps** that must not be overstated as production-complete:

1. **HTTP Research Was Local Mock HTTP Only:** `crates/tools/src/asda_vertical_slice.rs::fetch_bounded_http_text` opened a plain HTTP/1.1 `TcpStream` tested exclusively against local loopback fixtures (`tests/asda0_asda2_vertical_slice.rs`). There was **no TLS**, **no DNS-rebinding-safe pinned IP connection**, and **no live public HTTPS retrieval** wired into runtime research.
2. **Browser Workflow Acquisition Was Mock HTTP DOM Only:** `crates/tools/src/browser_skill_acquisition.rs::execute_browser_workflow_skill` (`ASDA10`) fetched static HTML from local loopback mock HTTP servers via `fetch_bounded_http_text`. No isolated headless Chromium profile (`--user-data-dir=<temp>`) or real browser DOM extraction was executed.
3. **`SkillAcquisitionRegistry` Was In-Memory + JSON Checkpoint Only:** `crates/cognition/src/skill_acquisition.rs` persisted state only via flat JSON checkpoint files (`save_checkpoint_json` / `load_checkpoint_json`). It was **not persisted in `DurableStore` (SQLite)** alongside `evolution_e3` or `WorkerRuntime` state.
4. **`WorkerRuntime` Did Not Auto-Dispatch Acquired ASDA Skills:** `crates/worker/src/lib.rs` contained **zero references** to `SkillAcquisitionRegistry`, `CapabilityGapRecord`, or acquired ASDA skill artifacts. End-to-end flows existed only in standalone integration tests, not in the live worker execution loop.
5. **9B Self-Rewrite (`ASDA7`) Was Single-Shot 420-Token Truncation (`Rejected`) & XLSX Verification Was Self-Checked:**
   - In `docs/benchmarks/asda7-9b-self-rewrite.md` (`examples/bench_asda7_9b_self_rewrite.rs`), `Ternary-Bonsai-2-9B-PTQ1_0` ran inside real `git worktree` + `bwrap --unshare-net --clearenv`, but hit `max_tokens = 420` mid-statement (`let b`) with Rust syntax errors (`!chars[i] == '+'`, `let mut op_idx += 1;`) and was cleanly `Rejected` (`auto_activated = false`), with no multi-turn compiler-feedback repair loop yet.
   - In `crates/tools/src/asda_vertical_slice.rs`, generated `.xlsx` artifacts were verified using our own internal Rust reader (`parse_bounded_xlsx_bytes`) rather than an independent external OOXML engine (e.g., Python stdlib `zipfile` + `xml.etree.ElementTree`).

---

## 2. Requirement-to-Evidence Matrix (`ASDA0`–`ASDA11` at Commit `1f0ab43`)

Legend: **Yes** = verified present in `1f0ab43`; **Partial** = limited/scaffolding only; **No** = absent at `1f0ab43`.

| Phase | Capability & Primary Implementation (`1f0ab43`) | Standalone | Synthetic Fixture | Mock HTTP | Mock Browser | Live Public Internet | Durable SQLite | WorkerRuntime Integrated | Production Activated | Honest Assessment at `1f0ab43` |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **ASDA0** | Baseline Audit (`docs/reports/asda0-browser-research-skill-audit.md`) | Yes | N/A | N/A | N/A | No | No | No | No | Accurate baseline inventory at `9cb234d`; predated `52031d3`–`1f0ab43` additions. |
| **ASDA1** | Capability-Gap Detection & Authorization-Gap Denial (`crates/cognition/src/skill_acquisition.rs`, `tests/asda1_asda5_core_policy.rs`) | Yes | Yes | No | No | No | No | No | No | Deterministic `CapabilityInventory` & `detect_capability_gap` work cleanly in-memory; not wired into `WorkerRuntime` or SQLite. |
| **ASDA2** | Bounded Research Policy & Table-to-XLSX Vertical Slice (`crates/tools/src/asda_vertical_slice.rs`, `tests/asda0_asda2_vertical_slice.rs`) | Yes | Yes | Yes | No | No | No | No | No | Plain HTTP/1.1 loopback fetcher (`fetch_bounded_http_text`) + Rust XLSX writer verified only by internal Rust reader (`parse_bounded_xlsx_bytes`). No real HTTPS/TLS or independent OOXML verifier. |
| **ASDA3** | Untrusted Content Scanning & Candidate Quarantine (`crates/cognition/src/skill_acquisition.rs`, `tests/asda1_asda5_core_policy.rs`) | Yes | Yes | No | No | No | No | No | No | Prompt-injection & shell-payload scanner + quarantine state machine verified on synthetic inputs; in-memory only. |
| **ASDA4** | Independent Verification & Exact-Digest Authorization (`crates/cognition/src/skill_acquisition.rs`, `tests/asda1_asda5_core_policy.rs`) | Yes | Yes | No | No | No | No | No | No | SHA-256 digest binding and global-pause gate enforced in `SkillAcquisitionRegistry`; no SQLite persistence or live worker enforcement. |
| **ASDA5** | Non-Destructive Skill Upgrade & Rollback (`crates/cognition/src/skill_acquisition.rs`, `tests/asda1_asda5_core_policy.rs`) | Yes | Yes | No | No | No | No | No | No | Failed v2 never clobbers v1; `rollback_skill` verified in unit/integration tests only. |
| **ASDA6** | Isolated Lab Probe / Acquisition Ledger (`crates/tools/src/asda_vertical_slice.rs`, `crates/dashboard/src/views.rs`) | Yes | Yes | Yes | No | No | No | No | No | Lab probe tested locally; dashboard added static view helpers (`12` lines), but no `DurableStore` SQLite ASDA ledger table existed at `1f0ab43`. |
| **ASDA7** | 9B Source-Code Self-Rewrite Benchmark (`examples/bench_asda7_9b_self_rewrite.rs`, `docs/benchmarks/asda7-9b-self-rewrite.md`) | Yes | Yes | No | No | No | No | No | No | Real `git worktree` + `bwrap --unshare-net` + real `Ternary-Bonsai-2-9B-PTQ1_0` run; single-shot `420`-token cap caused truncation & syntax errors (`Rejected`, `auto_activated = false`). |
| **ASDA8** | Classical Regression & Anomaly ML (`crates/cognition/src/classical_regression.rs`, `tests/asda8_classical_regression_and_anomaly.rs`) | Yes | Yes | No | No | No | No | No | No | Pure-Rust OLS/ridge/anomaly models work deterministically with zero LLM; standalone library, not wired into `WorkerRuntime`. |
| **ASDA9** | Self-Education Curriculum & Expanded Obsidian Export (`crates/cognition/src/curriculum.rs`, `crates/cli/src/main.rs`, `tests/asda9_curriculum_and_obsidian.rs`) | Yes | Yes | No | No | No | No | No | Partial | CLI export commands added (`crates/cli/src/main.rs`), curriculum generator & Obsidian markdown export verified on fixtures; not scheduled in daemon/worker loop. |
| **ASDA10** | Multi-Page Browser Workflow Skill Acquisition (`crates/tools/src/browser_skill_acquisition.rs`, `tests/asda10_browser_workflow_acquisition.rs`) | Yes | Yes | Yes | Yes | No | No | No | No | Declarative selector-fallback engine ran strictly against local mock HTTP HTML pages (`fetch_bounded_http_text`), NOT a real isolated Chromium browser. |
| **ASDA11** | Acquisition Checkpoint, Revocation & Recovery (`crates/cognition/src/skill_acquisition.rs`, `tests/asda11_security_and_recovery.rs`) | Yes | Yes | No | No | No | No | No | No | JSON file checkpointing (`save_checkpoint_json`/`load_checkpoint_json`) and revocation tested standalone; no SQLite transactional store or live worker recovery. |

---

## 3. Concrete Remediation Targets Closed Next

To move ASDA from standalone/mock verification to real, auditable runtime integration without relaxing any security invariant:

1. **Real Public HTTPS with DNS-Rebinding Defense (`crates/tools/src/public_research.rs`):** Enforce `https://`-only, reject embedded `@` credentials and private/loopback/RFC1918/link-local/Tailscale/ULA IP addresses across *all* resolved DNS records, and pin the validated public IP via `/usr/bin/curl --connect-to` with TLS verification preserved, zero cookies/credentials, and hard byte/time caps.
2. **Isolated Headless Chromium DOM Extraction (`crates/tools/src/public_research.rs`):** Validate target URL/IP through the same public HTTPS policy and launch headless Chromium with an ephemeral `--user-data-dir` (zero shared personal browser profiles, cookies, or extensions) bounded by wall-clock timeout and max bytes.
3. **Independent Python OOXML Verifier (`crates/tools/src/public_research.rs`):** Independently validate generated `.xlsx` artifacts using `/usr/bin/python3` stdlib `zipfile` (including CRC-32 `testzip()`) and `xml.etree.ElementTree` instead of relying solely on our own Rust XLSX reader.
4. **Durable SQLite Persistence & `WorkerRuntime` Auto-Dispatch:** Persist ASDA skill records/gaps in `DurableStore` SQLite and wire `WorkerRuntime` to dispatch verified active skills under policy & global-pause controls.
5. **Multi-Turn Compiler-Feedback Repair for `ASDA7`:** Replace single-shot 420-token truncation with bounded multi-turn `rustc` diagnostic feedback inside `bwrap --unshare-net` while keeping `auto_activated = false` and immutable evaluator oracles.
