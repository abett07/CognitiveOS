# CognitiveOS v3

Sovereign, single-owner, Rust-first distributed personal intelligence across two local devices:
- **Persistent Controller (`cognitive-controller`):** Raspberry Pi 4B (8 GB ARM64) — single-writer SQLite WAL memory, System 0 deterministic policy & approvals, durable lease-fenced task queue, optional System 1 low-bit CPU inference.
- **Executive Worker (`cognitive-worker`):** Ubuntu 26.04.1 LTS Workstation (Ryzen 5 7535HS + RTX 4050 Mobile 6 GB VRAM) — System 2 local inference, sandboxed deterministic tools, browser/ATS automation, and engineering sandboxes.
- **Operator CLI (`cogctl`):** Submit goals, inspect verified artifacts and digests, manage approvals, and trigger emergency `global_pause`.

## Current Status (`2026-12-08`)

- **Phase 0 & Batch A Complete (Both Nodes Probed Read-Only):**
  - Workstation (`Ubuntu 26.04.1`, `Ryzen 5 7535HS`, `RTX 4050 6141 MiB CUDA 13.5`) & Raspberry Pi 4B (`Debian 13.6 aarch64`, `glibc 2.41`, `7.4 GiB` free RAM, `59.5 GiB mmcblk0`, `throttled=0x0`) recorded in [`docs/hardware-inventory.md`](docs/hardware-inventory.md)
  - Upstream model/package audit: [`docs/research/upstream-verification.md`](docs/research/upstream-verification.md) & [`models.lock`](models.lock)
  - Architecture, compatibility & threat model: [`docs/architecture.md`](docs/architecture.md), [`docs/compatibility-matrix.md`](docs/compatibility-matrix.md), [`docs/threat-model.md`](docs/threat-model.md)
- **Vertical Slice 1 (§8.1 / §8.2 / §9.1) + Phase 4 Authenticated HTTP RPC (§10) Verified on Workstation:**
  - Workspace crates: `contracts`, `policy`, `memory`, `inference`, `tools`, `api`, `controller`, `worker`, `cli`
  - `cargo test --workspace`: **10/10 passing** (`slice_note_classification` 7 tests, `authenticated_http_protocol` 2 tests, `cognitive-memory` §9.1 retrieval/correction/deletion/backup-tombstone suite 1 test)
  - Multi-process CLI & restart persistence verified (`cogctl` -> `cognitive-worker` -> `cognitive-controller` -> `cogctl`)
  - Track next milestones in [`docs/task-board.md`](docs/task-board.md)

## Quick Commands

```sh
# 1. Run read-only node probe (safe on workstation or Raspberry Pi)
sh scripts/probe-node-readonly.sh

# 2. Run all §8.1, §8.2, §9.1, and §10 authenticated HTTP acceptance tests
cargo test --workspace

# 3. Run multi-process authenticated HTTP slice locally
export COGNITIVE_AUTH_TOKEN="replace-with-at-least-24-random-bytes-secret"
cargo run -p cognitive-controller -- --allow-labeled-test-fake --serve 127.0.0.1:8787
# In a second terminal:
cargo run -p cognitive-cli -- --controller-url http://127.0.0.1:8787 submit-note --request-id demo-1 --note fixtures/project-note.txt
cargo run -p cognitive-worker -- --controller-url http://127.0.0.1:8787 --allow-labeled-test-fake
```
