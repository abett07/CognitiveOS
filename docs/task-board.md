# CognitiveOS v3 Authoritative Task Board

- **Last updated:** 2026-12-08
- **Environment legend:** `[Host: Ubuntu 26.04.1 Workstation]`, `[Target: Pi 4B Debian 13.6]`, `[Fixture: Synthetic]`

---

## Active & Completed Slices

| ID | Phase / Section | Item | Status | Environment & Observed Evidence | Next Unresolved Dependency |
|---|---|---|---|---|---|
| T-001 | Phase 0 (§3, §20.3) | Read-only hardware, kernel, GPU, storage & thermal audit on **both** nodes | **Done** | `[Host: Ubuntu 26.04.1 Workstation]` + `[Target: Pi 4B Debian 13.6]` Recorded in `docs/hardware-inventory.md` (`RTX 4050 6141 MiB CUDA 13.5`; Pi 4B Rev 1.5 `Debian 13.6 aarch64`, `glibc 2.41`, `7.4 GiB` avail RAM, `59.5 GiB mmcblk0`, `throttled=0x0`, `35.0°C`) | None |
| T-002 | Phase 0 (§20.2) | Upstream model cards, SHA-256 LFS digests, format matrix & APT availability audit | **Done** | `[Host: Ubuntu 26.04.1 Workstation]` Recorded in `docs/research/upstream-verification.md` and `models.lock` (verified via `models_lock_parses_and_enforces_integrity_fields`) | None |
| T-003 | Phase 1 (§4) | Batch A Ubuntu `resolute` toolchain install (`rustc 1.93.1`, `cargo`, `gcc 15.2`, `sqlite3 3.46.1`, `git 2.53`, `aarch64-linux-gnu-gcc`, `rg`, `fdfind`, `just`, `hyperfine`) | **Done** | `[Host: Ubuntu 26.04.1 Workstation]` Authorized & verified; zero system packages removed | Optional `rustfmt` + `rust-clippy` + `rustup` (`aarch64-unknown-linux-musl` target) |
| T-004 | Phase 3/6 (§8.2, §9.1) | SQLite WAL schema (`0001_initial_durable_state.sql`), scoped FTS5 retrieval, owner correction supersession, derivation cascade delete & backup tombstone replay | **Done (Workstation Verified)** | `[Host: Ubuntu 26.04.1 Workstation]` + `[Fixture: Synthetic]` `cargo test -p cognitive-memory` (`1 passed`) & `python3 scripts/verify-schema-sqlite.py` | Execute controller DB soak & backup sync from `pi@raspberrypi` |
| T-005 | Phase 2–5 (§8.1, §8.2) | Vertical Slice 1: Goal -> Leased Worker -> Closed-Enum Inference -> Deterministic System 0 Approval -> Atomic Sandboxed Write -> Verifier -> Controller Restart + 6 Fault/Acceptance Cases | **Done (Workstation Verified)** | `[Host: Ubuntu 26.04.1 Workstation]` + `[Fixture: Synthetic]` `cargo test --test slice_note_classification` (`7 passed`) + 4-process CLI E2E (`cogctl` -> `cognitive-worker` -> `cognitive-controller` restart -> `cogctl`) | Repeat on real local GGUF adapter (T-007) and deployed Pi controller (T-008) |
| T-006 | Phase 4 (§10, §15) | Authenticated HTTP controller ↔ worker RPC (`crates/api`: constant-time Bearer auth, loopback-default bind guard, inline payload transport across disjoint filesystems) | **Done (Workstation Loopback Verified)** | `[Host: Ubuntu 26.04.1 Workstation]` + `[Fixture: Synthetic]` `cargo test --test authenticated_http_protocol` (`2 passed`: `401` rejection, bind guard, disjoint-dir worker completion + SQLite restart persistence) | Live two-node Tailscale test between `pi@raspberrypi` and workstation (T-008) |
| T-007 | Phase 2 (§6, §8.1) | Real local inference smoke test (`LocalHttpLlamaBackend` against `llama-server` on RTX 4050 Mobile) | **Pending Build/Download** | `[Host: Ubuntu 26.04.1 Workstation]` Adapter implemented; CUDA 13.5 driver active; no weights downloaded yet | Owner approval to build `llama.cpp` / PrismML fork (`cmake`, CUDA) and download one verified GGUF (`Ternary-Bonsai-2-4B/9B-Q2_0` or baseline) |
| T-008 | Phase 4/10 (§10, §19) | Portable `aarch64-unknown-linux-musl` cross-build & live Tailscale two-node run (`pi@raspberrypi` controller + workstation worker) | **Pending Cross-Stdlib** | `[Target: Pi 4B Debian 13.6]` Pi `glibc 2.41` < Workstation `glibc 2.43`; Ubuntu APT `rustc` lacks `aarch64` `rust-std` | Install `rustup` + `musl-tools` (`rustup target add aarch64-unknown-linux-musl`) or build in Debian 13 `arm64` sysroot, deploy `cognitive-controller` to Pi |

---

## Prioritized Backlog (Next Sessions)

1. **Close T-008 (Two-Node Pi Deployment):** Add `rustup` (`aarch64-unknown-linux-musl`) + `musl-tools` (plus `rustfmt` and `rust-clippy`), cross-compile a static `cognitive-controller` binary for `pi@raspberrypi` (avoiding the `glibc 2.43` vs `2.41` mismatch), and run the §8.1 slice across the two real physical nodes over Tailscale.
2. **Close T-007 (Real Local Model Smoke Test on RTX 4050):** Build isolated `llama-server` (mainline `b11556+` or PrismML `prism-b12220-41c86f7`), verify SHA-256 against `models.lock` for `Ternary-Bonsai-2-4B-Q2_0.gguf` / `Ternary-Bonsai-2-9B-Q2_0.gguf`, and record cold/warm latency, VRAM high-water mark, and first-pass schema validity (§18).
3. **Proactive Goal Scheduler & Local Askama Web Dashboard (Phase 9 — `crates/cognition`, `crates/dashboard`):** Loopback web UI showing tasks, approvals, memory provenance/deletion controls, audit trail, and emergency global pause.
4. **Sandboxed Browser & Mock ATS Pipeline (Phases 7–8 — `crates/browser`, `crates/career`, `extension/`):** Local mock Greenhouse/Lever/Ashby multi-step fixtures, Manifest V3 extension, deterministic field mapping, unknown-sensitive-answer pause gate, and `unknown_outcome` receipt reconciliation.
5. **Craft Anything & Sandboxed Engineering Workflow (Phase 10 — `crates/engineering`):** Isolated Git worktree + `bubblewrap --unshare-net` patch/test runner.
6. **Hardened Non-Root systemd Units & 24-Hour Pi Soak (Phase 12 — `infra/systemd/`, `crates/evals`):** Measured cgroup v2 `MemoryHigh`/`MemoryMax`, SD write-amplification monitoring on `mmcblk0`, and automated workstation SQLite backup/restore verification.
