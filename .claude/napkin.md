# CognitiveOS v3 Repository Napkin (§13.1)

Reusable, confirmed repository lessons across **Antigravity** and **Codex**. Update only after reproducing and verifying a fix; retire entries once superseded.

1. **Bonsai-2 / Qwen Reasoning Template (`crates/inference/src/lib.rs`)**
   - *Symptom:* `llama-server` returns empty `/choices/0/message/content` while spending all `max_tokens` in `reasoning_content` (`EOF while parsing JSON`).
   - *Cause:* Default chat template enters `<think>` mode unless explicitly suppressed.
   - *Check & Scope:* Keep `"chat_template_kwargs": { "enable_thinking": false }` and strict `"response_format": { "type": "json_schema", ... }` in `LocalHttpLlamaBackend`.

2. **Bonsai 2.5 Hybrid Gated Delta Net vs `#218` CUDA Binary (`docs/reports/benchmarks-and-limitations.md`)**
   - *Symptom:* `sudoingX` `bonsai2-small-gpu-...-285542d` ran `Ternary-Bonsai-2.5-27B-PTQ1_0-mtp.gguf` at `4.12 tok/s` (vs `15.97 tok/s` baseline on `/home/gypsy/Bonsai-demo/bin/cuda/llama-server`).
   - *Cause:* `resolve_fused_ops: layer 0 is assigned to device CPU` for Gated Delta Net on that build.
   - *Check & Scope:* Always inspect `journalctl` for CPU layer fallbacks before switching `llama-server` binaries.

3. **POSIX `sh` Heredoc + Pipe Collision (`scripts/*.sh`)**
   - *Symptom:* `printf '%s\n' "$SECRET" | python3 - <<'PY'` feeds empty `sys.stdin` to Python.
   - *Cause:* `<<'PY'` overrides `stdin`, discarding the left side of the pipe.
   - *Check & Scope:* Pass secrets via `export` environment variables into `python3 - <<'PY'`, never print secrets to stdout/logs.

4. **Remote `ssh` + `pkill -f` Self-Termination (`scripts/*.sh`)**
   - *Symptom:* `ssh pi@raspberrypi "pkill -f '/path/cognitive-controller'"` exits with `255` immediately.
   - *Cause:* `pkill -f` matches its own `sh -c` SSH shell command line.
   - *Check & Scope:* Use exact PID files verified via `/proc/$pid/exe` or `systemctl --user` units instead of `pkill -f`.

5. **Secondary NVMe Filesystem Hazard (`docs/hardware-inventory.md`)**
   - *Symptom:* SQLite WAL `-wal`/`-shm` and atomic durability invariants fail or risk corruption if placed on `/run/media/gypsy/Data`.
   - *Cause:* Secondary NVMe is formatted `NTFS`.
   - *Check & Scope:* Keep all controller DBs, backups, and worker artifact staging strictly on `ext4` (`findmnt -T ... -no FSTYPE == ext4`).

6. **Offline `cargo metadata` Platform Cache (`scripts/generate-sbom.py`)**
   - *Symptom:* `cargo metadata --offline` errors trying to resolve Windows crates (`anstyle-wincon`).
   - *Cause:* Local Cargo cache only contains Linux target dependencies.
   - *Check & Scope:* Pass `--filter-platform x86_64-unknown-linux-gnu` for offline SBOM generation.

7. **Schema Upgrade Test Guard (`crates/memory/src/dag.rs`)**
   - *Symptom:* Older upgrade tests (`DurableStore::open_up_to_version(&db, 2)`) fail if `claim_next_task` unconditionally queries newer migration tables (e.g. `revoked_workers` from v7).
   - *Cause:* Partial-version stores do not yet contain later tables.
   - *Check & Scope:* Guard newer-table lookups inside `claim_next_task` with `SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=...)`.

8. **Stale Derived Results in Universal Search (`crates/memory/src/ingestion.rs`)**
   - *Symptom:* After `cogctl memory record --replaces`, `cogctl memory lookup` showed the correction while `cogctl search` still returned two generations of conclusions based on the old source.
   - *Cause:* Universal search filtered supersession only on the matching row. The scoped FTS query already walks sources.
   - *Check & Scope:* Match a two-hop derivation before correction, then repeat both entrypoints in fresh processes. Universal search must omit the dependent hits and retain an unrelated hit. Use the same ancestor checks when adding another memory search surface.

9. **Research refresh scope (`crates/memory/src/research_and_projects.rs`)**
   - *Symptom:* An ingest from a second scope changed the excerpt cited in the first scope.
   - *Cause:* Schema v16 globally keys research sources by URL. The ingest lookup did not check the row's owning scope before changing it.
   - *Check & Scope:* Try the same URL from a second scope with an identical excerpt and then a different excerpt. Both paths must deny the write before changing freshness, publication time, digest, revision or cited text. Reopen the controller before reading the evidence.

- Direct Chromium Snap launch can fail at `snap-confine` in the command runner even when the ordinary desktop user can run Chromium. Reproduce with the exact binary and a throwaway profile. The same headless browser passed from a temporary user-manager unit, with its sandbox active and its DevTools socket on loopback. Keep this distinction in browser test receipts.

- A table skill report used to mark an eligible missing capability as malformed inference. The regression test now exercises the worker's normal dispatch and store reopen. Persist the ASDA gap and outbox intent in the same transaction as the parent suspension and generation fence. A returned worker error alone cannot resume the parent or distinguish a retransmission from a new acquisition.

- Clean worktrees omit the raw December 9 benchmark inputs under ignored `var/`. Replay them with `python3 evals/run_eval.py --verify --evidence-root <historical-var-directory>` or set `COGOS_EVAL_EVIDENCE_ROOT` for the harness. All four pinned originals are required. The verifier compares both tracked tables without writing them.

- The release verifier requires current receipts with explicit typed safety counters. Historical benchmark replay uses the preserved December 9 inputs. Keep new failover evidence at `var/audit-daily/release-failover-audit.json` and use the synthetic release-oracle suite to check that missing counters and stale schema receipts block readiness.
