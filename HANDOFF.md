# CognitiveOS v3 — Agent Handoff (`HANDOFF.md`)

Shared state file for **Google Antigravity** and **OpenAI Codex** (§13.3). Read [`AGENTS.md`](AGENTS.md), [`docs/task-board.md`](docs/task-board.md), and [`CognitiveOS_v3_Coding_Agent_Master_Prompt (1).md`](CognitiveOS_v3_Coding_Agent_Master_Prompt%20(1).md) before editing. Enforce **one active writer at a time**.

---

## Current task

- **Goal / acceptance case:**
  1. **If owner approves `T-007` download:** Execute live RTX 4050 Mobile smoke test via `sh scripts/run-t007-rtx4050-smoke.sh` (`LocalHttpLlamaBackend` against real `Ternary-Bonsai-2-4B-PTQ1_0.gguf` on CUDA 13.3 `llama-server`).
  2. **Next unblocked local slice (no downloads or packages needed):** Implement Phase 8 / §12 / §16.4 Career Mock ATS Engine & Interview Brief workflow (`crates/career`, `extension/`, `fixtures/ats/`).
- **Branch / last known commit:** `main` @ `39bf277` (plus this `HANDOFF.md` refresh commit) in `/home/gypsy/Documents/Projects/CognitiveOS`.
- **Files touched in latest verified milestone:**
  - `AGENTS.md`, `models.lock`, `migrations/0002_health_inbox_today_review.sql`, `scripts/run-t007-rtx4050-smoke.sh`
  - `crates/contracts/src/{lib.rs,ops.rs}`, `crates/memory/src/{lib.rs,health_ops.rs,inbox_today.rs,review_ops.rs}`
  - `crates/dashboard/{Cargo.toml,src/lib.rs}`, `crates/controller/src/lib.rs`, `crates/api/{Cargo.toml,src/lib.rs}`, `crates/cli/src/main.rs`
  - `tests/{local_http_llama_adapter.rs,degraded_health_and_upgrade.rs,inbox_and_today_workflow.rs,review_queue_and_dashboard.rs}`, `docs/task-board.md`
- **Last commands actually run and observed results (`[Host: Ubuntu 26.04.1 Workstation]`):**
  1. `cargo test --workspace` -> **exit 0 (`18 passed; 0 failed`, 0 warnings)**:
     - `slice_note_classification` (`7 passed`, `[Fixture: Synthetic]`)
     - `authenticated_http_protocol` (`2 passed`, `[Fixture: Synthetic]`)
     - `local_http_llama_adapter` (`2 passed`, `[Fixture: Loopback HTTP Wire Test — production policy allow_labeled_test_fake=false, no model weights]`)
     - `degraded_health_and_upgrade` (`3 passed`, §10.1 asleep worker, protocol mismatch, storage reserve/floor retry, `v1 -> v2` upgrade, failed-`v3` snapshot retention)
     - `inbox_and_today_workflow` (`2 passed`, §16.1 offline `"next Friday"` capture/confirm/restart/complete + §16.2 US DST skipped/repeated local hours, snooze, quiet hours, 2-day outage catch-up digest)
     - `review_queue_and_dashboard` (`1 passed`, §16.3 all 4 review situations, 2-tab optimistic version lock, live `/dashboard` HTML parity)
     - `cognitive-memory` unit suite (`1 passed`, §9.1 scoped FTS5, supersession, cascade delete, backup tombstone replay)
  2. `./target/debug/cogctl` separate-process CLI verification (`inbox-capture`, `inbox-confirm`, `today`, `health`, `needs-review`) -> **exit 0**.
- **Partial work or running jobs to inspect:** None (`0` background tasks, clean `git status --short --branch`).
- **Next command and expected observation:**
  - Verify clean baseline on takeover:
    `cd /home/gypsy/Documents/Projects/CognitiveOS && git status --short --branch && cargo test --workspace` -> expect clean `## main` and `18 passed; 0 failed`.
  - Once owner approves `T-007` download:
    `cd /home/gypsy/Documents/Projects/CognitiveOS && sh scripts/run-t007-rtx4050-smoke.sh` -> downloads & SHA-256-verifies PrismML `prism-b12335-2a9effa` CUDA 13.3 runtime + `Ternary-Bonsai-2-4B-PTQ1_0.gguf`, logs `nvidia-smi` VRAM before/during load, and executes cold + warm `cogctl` / `cognitive-worker` runs with `allow_labeled_test_fake=false`.
- **Pending owner decision or external effect:**
  1. **`T-007` User-Space Download Approval (No `sudo` / No APT Packages Required):**
     - Runtime archive: `llama-prism-b12335-2a9effa-bin-linux-cuda-13.3-x64.tar.gz` (`230,546,672` bytes, SHA-256 `d036d094772a0e9c43b8c83781363b656a527f02e79b61a698482bf33dbe9782`) from official `PrismML-Eng/llama.cpp`.
     - Model weights: `Ternary-Bonsai-2-4B-PTQ1_0.gguf` (`949,549,920` bytes, SHA-256 `56711263ec9a9ffeaa74a3a0e58dece8127cf9268404746c721113ca76994d60`) from `prism-ml/Ternary-Bonsai-2-4B-gguf` (locked in [`models.lock`](models.lock)).
  2. **`T-008` Cross-Stdlib Package Approval (For Live Pi Deployment):**
     - `sudo apt-get install -y rustup musl-tools rustfmt rust-clippy` followed by `rustup target add aarch64-unknown-linux-musl` so `cognitive-controller` links statically without hitting `pi@raspberrypi`'s `Debian GLIBC 2.41` vs Ubuntu `2.43` mismatch.
