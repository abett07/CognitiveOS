# Controlled Production Rollout Runbook: Schema `v13 -> v15` (`MC9` / `DI9`)

- **Prepared:** 2026-12-09 (at `9da8459`, `main`)
- **Live Pi Status:** Running `bb6dd39` (schema **v13**), `evolution_paused = true`, `52` soak samples (`33.1°C`, `throttled=0x0`, `7,539 MiB` free RAM)
- **Prerequisite Gate (OPEN):** Wait for the full 24-hour Pi soak window (`earliest 2026-12-10 03:10 CST`) + owner-present restart/recovery drill + explicit owner deployment authorization. **Do not deploy before the gate closes.**

---

## 1. Pre-Verified Dry-Run Drill Evidence (`just drill-v15-migration`)

Executed against a read-only copy of the real live Pi v13 backup (`var/audit-daily/v13-to-v15-dry-run-drill.json`, `live_pi_modified = false`):

- **Source Backup:** `cognitive-backup-20261209T143243Z-6067.db` (`696,320` bytes, SHA-256 `f9f73dbca1d53169ea5e20c82d077327e2ae8abd1d25e2211519e93c511dd875`).
- **Encrypted Pre-Upgrade Backup (`SEC-02`):** ChaCha20-Poly1305 + PBKDF2-HMAC-SHA256 (`696,372` ciphertext bytes); isolated restore passed `PRAGMA integrity_check` (`restore_integrity_ok = true`, exact SHA-256 match).
- **Atomic Migration (`v13 -> v14 -> v15`):** Succeeded cleanly (`post_schema_version = 15`), preserving `100%` of pre-existing state and keeping `evolution_paused = true` (disabled by default). New `v14` (`metacognitive_records`, `metacognitive_strategy_evals`) and `v15` (`wm_observations`, `wm_causal_hypotheses`) tables verified live and queryable.
- **Rollback Safety Guard (`EVO-T31`):** Confirmed blind downgrade from schema `v15` back to a `v13` binary is blocked fail-closed (`unsafe_schema_downgrade_blocked: lkg_schema=v13 < current=v15`).

---

## 2. Authorized Deployment Procedure (After 24h Soak Sign-Off)

1. **Verify Release Gate & Soak Continuity:**
   - Run `just verify-release` and confirm `7/7 PASS` (`exit 0`, zero missed soak windows, `throttled=0x0`).
2. **Capture Fresh Online & Encrypted Backup on Pi:**
   - Trigger `cognitive-backup.service` on Pi and verify `.sha256`.
   - Export a ChaCha20-Poly1305 encrypted pre-upgrade backup off-device before upgrading binaries.
3. **Cross-Compile ARM64 Pi Binary & Deploy:**
   - `cargo build --release --offline --target aarch64-unknown-linux-gnu -p cognitive-controller -p cognitive-cli`
   - Run `sh scripts/deploy-pi-user-systemd.sh` and `sh scripts/deploy-workstation-worker-systemd.sh`.
4. **Post-Deployment Health Checks:**
   - `GET /v1/system/health` -> `schema_version = 15`, `nodes_count = 2`.
   - `GET /v1/evolution/status` -> `evolution_paused = true` (Stage A observation-only).
   - `GET /v1/evolution/metacognition` & `GET /v1/evolution/world-model` -> `HTTP 200`.
   - `GET /dashboard/evolution` -> `HTTP 200`, `Content-Security-Policy: default-src 'none'`.
   - Submit one synthetic note through `cogctl` and verify end-to-end `Pi -> Workstation -> Pi` completion + artifact digest.
5. **Progressive Activation (Owner Opt-In Only):**
   - **Stage A:** Observation-only telemetry (`evolution_paused = true`, automatic `complete_verified` metacognitive records).
   - **Stage B:** Deterministic monitoring & loop prevention.
   - **Stage C:** Adaptive routing on bounded low-risk tasks.
   - **Stage D–G:** Evidence-driven correction -> scheduled dreaming -> owner-approved `DI1` model-generated prompt (`dd381111...`) & verified learned skills.

---

## 3. Rollback & Maintenance-Mode Recovery

- Because schema `v13 -> v15` adds new tables (`metacognitive_*`, `wm_*`), **`EVO-T31` intentionally blocks blind binary downgrade** to `v13`.
- To roll back cleanly:
  1. Stop `cognitive-controller.service` on Pi.
  2. Restore the verified pre-upgrade `v13` SQLite backup (`cognitive-backup-*.db` or decrypted ChaCha20-Poly1305 archive).
  3. Restore the previous `v13` binary (`bb6dd39`), start `cognitive-controller.service`, and verify `GET /v1/system/health` returns `schema_version = 13`.
