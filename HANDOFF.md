# CognitiveOS v3 — Agent Handoff (`HANDOFF.md`)

Shared state file for Google Antigravity and OpenAI Codex (§13.3). Read [`AGENTS.md`](AGENTS.md), [`docs/task-board.md`](docs/task-board.md), and [`CognitiveOS_v3_Coding_Agent_Master_Prompt (1).md`](CognitiveOS_v3_Coding_Agent_Master_Prompt%20(1).md) before editing. Enforce **one active writer at a time**.

---

## Current task

- **Goal / acceptance case:** Relocate repository cleanly to `/home/gypsy/Documents/Projects/CognitiveOS` with `T-007` and `T-008` paused; resume development from `/home/gypsy/Documents/Projects/CognitiveOS` once reopened by owner.
- **Branch / last known commit:** `main` @ `f368877` (`Implement Phase 0 dual-node inventory, §8.1/§9.1 slice, and §10 authenticated HTTP RPC`)
- **Files touched, including new files (uncommitted in working tree):**
  - `?? "CognitiveOS_v3_Coding_Agent_Master_Prompt (1).md"` — expanded master prompt adding §10.1 (degraded health snapshot), §13.3 (Antigravity ↔ Codex handoff & optional failover), and §16.1–16.4 (Inbox/commitments, Today view, Needs Review queue, Interview brief).
  - `?? HANDOFF.md` — this handoff record.
- **Last command actually run and observed result:**
  - `cargo test --workspace` on Ubuntu 26.04.1 workstation (`rustc 1.93.1`, `gcc 15.2.0`) -> **exit 0 (`10 passed; 0 failed`, 0 warnings)** across `slice_note_classification` (7 tests), `authenticated_http_protocol` (2 tests), and `cognitive-memory` §9.1 suite (1 test).
- **Partial work or running jobs to inspect:** None (`0` background tasks, `0` running `cargo` / `cognitive-*` / `cogctl` processes).
- **Next command and expected observation:**
  - Reconcile checkout in `/home/gypsy/Documents/Projects/CognitiveOS`:
    `git status --short --branch && cargo test --workspace` -> expect `## main`, the two untracked files above, and `10 passed; 0 failed`.
- **Pending owner decision or external effect:**
  1. **Owner workspace switch:** Reopen `/home/gypsy/Documents/Projects/CognitiveOS` as the active workspace in Antigravity / Codex.
  2. **`T-007` (Paused — Local RTX 4050 Model Smoke Test):** Read-only host scan confirmed no `*.gguf` files, `llama-server`, `ollama`, `cmake`, or `nvcc` are currently installed (`nvidia-driver-620-open` `620.73.04` / CUDA UMD `13.5` *is* active on the 6141 MiB RTX 4050 Mobile). Running a real local inference smoke test against `LocalHttpLlamaBackend` (`crates/inference/src/lib.rs`) requires owner approval to:
     - Install build tools (either CPU/Vulkan via `cmake`, or CUDA toolkit / prebuilt verified `llama.cpp >= b11556` / PrismML `prism-b12220-41c86f7` binary), and
     - Download one SHA-256-verified GGUF from [`models.lock`](models.lock) (smallest Bonsai 2 candidate: `Ternary-Bonsai-2-4B-Q2_0.gguf`, `1,212,103,520` bytes, SHA-256 `64a5183b44921bdb5ac4a6f5f92007821d6ebe5c66997d3c147fd214ab9433d4`, or `Ternary-Bonsai-2-9B-Q2_0.gguf`, `2.56 GB`).
  3. **`T-008` (Paused — Two-Node Tailscale Pi Deployment):** Target Pi (`pi@raspberrypi`) was probed read-only (`Debian 13.6 trixie aarch64`, `glibc 2.41`, `7.4 GiB` free RAM, `59.5 GiB mmcblk0` microSD, `throttled=0x0`). Because the Ubuntu 26.04.1 workstation links against `glibc 2.43` and APT `rustc` lacks `aarch64` `rust-std`, deploying `cognitive-controller` to the Pi awaits owner approval to install `rustup` + `musl-tools` (`aarch64-unknown-linux-musl` static target, plus optional `rustfmt` and `rust-clippy`).

---

## Summary of Completed & Verified Work (`f368877`)

See full tracking in [`docs/task-board.md`](docs/task-board.md):

1. **Dual-Node Read-Only Inventory (`T-001`) & Upstream Audit (`T-002`, `T-003`):**
   - Documented in [`docs/hardware-inventory.md`](docs/hardware-inventory.md), [`docs/compatibility-matrix.md`](docs/compatibility-matrix.md), [`docs/research/upstream-verification.md`](docs/research/upstream-verification.md), [`docs/architecture.md`](docs/architecture.md), [`docs/threat-model.md`](docs/threat-model.md), and [`models.lock`](models.lock).
2. **Vertical Slice 1 (§8.1 / §8.2) & Memory Provenance/Deletion (§9.1) (`T-004`, `T-005`):**
   - Implemented across `crates/{contracts,policy,memory,inference,tools,controller,worker,cli}` and `migrations/0001_initial_durable_state.sql`.
   - Verified via `cargo test --test slice_note_classification` (all 6 §8.1 cases + `models.lock` test), `cargo test -p cognitive-memory` (§9.1 supersession, scope pre-filtering, cascade deletion, online backup restore + tombstone replay), `python3 scripts/verify-schema-sqlite.py`, and a 4-process CLI restart test (`cogctl` -> `cognitive-worker` -> `cognitive-controller` -> `cogctl`) using synthetic fixture backend `test_fake:deterministic_fixture_v1` (labeled separately from real model inference).
3. **Phase 4 Authenticated HTTP RPC (`T-006` — §10, §15):**
   - Implemented in `crates/api` (`axum` server + `RemoteControllerClient`) with constant-time `Bearer` token validation (`>= 24` bytes), loopback-by-default bind guard (`--allow-private-network` required for non-loopback), and inline frozen task payloads across disjoint filesystems. Verified via `cargo test --test authenticated_http_protocol`.

---

## Next Unblocked Local Tasks (Executable Without Package Installs or Model Downloads)

While `T-007` / `T-008` approvals are pending, an agent working in `/home/gypsy/Documents/Projects/CognitiveOS` can immediately implement and test locally with the existing `Cargo.lock` crate set:
1. **§10.1 Degraded-Operation Health Snapshot:** Read-only health view in `controller` / `api` / `cogctl` reporting node last contact, protocol version, queued tasks by required capability, free storage, most recent verified SQLite backup timestamp, and suspension/pause reasons.
2. **§16.1 Offline Inbox & Commitment Capture:** SQLite `inbox_items` + `commitments` migration and deterministic CLI/API workflow (capture `"Follow up about the interview next Friday"` while worker is offline, resolve timezone date, idempotent confirmation, survive controller restart, complete commitment).
3. **§16.2–16.3 Today View & Needs Review Queue / Local Askama-or-HTML Dashboard (`crates/dashboard`).**
