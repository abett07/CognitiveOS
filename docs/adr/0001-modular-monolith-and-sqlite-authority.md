# ADR 0001: Rust Modular Monolith with Single-Writer SQLite WAL Authority on Controller

- **Date:** 2026-12-08
- **Status:** Accepted

## Context
CognitiveOS targets one owner across two modest consumer devices: an always-on Raspberry Pi 4B (8 GB RAM, 64 GB storage) and an Ubuntu 26.04.1 LTS laptop workstation (Ryzen 5 7535HS, 16 GB RAM, RTX 4050 Mobile 6 GB VRAM) that may sleep or power off. Heavy distributed infrastructure (PostgreSQL, Redis, Kafka, Kubernetes, standalone vector DBs) wastes scarce RAM and introduces operational failure modes.

## Decision
1. Implement CognitiveOS as a single Cargo workspace producing two deployment binaries (`cognitive-controller` and `cognitive-worker`) plus `cogctl` operator CLI, sharing typed contracts (`crates/contracts`).
2. Keep **one authoritative SQLite database** in WAL mode (`synchronous = FULL`, `foreign_keys = ON`, local ext4 filesystem only) owned exclusively by `cognitive-controller`.
3. Commit goal creation, initial queued task, task history, and transactional outbox entries atomically in one SQLite transaction (§8.2).
4. Use SQLite FTS5 as the primary lexical memory retrieval engine, keeping vector extensions (`sqlite-vec`) optional until recall benchmarks prove a documented miss rate (§18.1).

## Consequences
- Zero external broker or database daemon dependencies; idle footprint stays well within the Pi's 2 GB OS+controller budget.
- Cross-filesystem hazards (such as mounting SQLite over NFS/SMB or placing WAL files on the workstation's secondary `ntfs` partition `/run/media/gypsy/Data`) are prohibited by startup checks.
- Worker nodes never touch the SQLite file directly; they interact strictly over authenticated, lease-fenced RPC (or an in-process transport harness during local single-host integration tests).
