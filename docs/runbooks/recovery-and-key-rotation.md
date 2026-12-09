# CognitiveOS v3 — Operational Recovery, Key Rotation & Lost-Controller Runbook

- **Applies to:** Increment A (`SEC-03`, `SEC-09`) & Phase 12 Operations (§10, §15, §19)
- **Last verified:** 2026-12-09 on `[Target: Pi 4B Debian 13.6]` + `[Host: Ubuntu 26.04.1 Workstation]`

---

## 1. Security Invariants (Non-Negotiable)

1. **Single Controller Authority (`SEC-09`):** Never run two active `cognitive-controller` instances against the same worker pool or backup lineage simultaneously. Automatic dual-authority failover is forbidden.
2. **Local POSIX `ext4` Only:** Never store `controller.db`, `-wal`, `-shm`, backups, or atomic staging directories on `NTFS`, `vfat`, or network mounts.
3. **Secret Isolation (`SEC-03`):** Never commit tokens, SSH private keys, or Tailscale IPs to Git or print them to logs. Store `COGNITIVE_AUTH_TOKEN` only in mode-`0600` environment files (`~/.config/cognitive-os/{controller,worker}.env`).

---

## 2. Bearer Secret & Key Rotation (`SEC-03`)

Rotate credentials without downtime to durable state or leaked secrets:

1. **Generate a fresh 256-bit bearer secret (workstation or Pi):**
   ```sh
   python3 -c 'import secrets; print(secrets.token_hex(32))'
   ```
2. **Update Pi controller env file (`~/.config/cognitive-os/controller.env`, `chmod 0600`)** with the new `COGNITIVE_AUTH_TOKEN` and restart:
   ```sh
   ssh pi@raspberrypi 'systemctl --user restart cognitive-controller.service'
   ```
3. **Revoke any retired or compromised worker device IDs (`SEC-02`) before allowing reconnects:**
   ```sh
   ssh pi@raspberrypi '~/.local/bin/cogctl --database ~/.local/share/cognitive-os/controller.db worker-revoke --worker-id <old-worker-id> --reason "key rotation"'
   ```
4. **Update workstation worker env (`~/.config/cognitive-os/worker.env`, `chmod 0600`)** and restart:
   ```sh
   systemctl --user restart cognitive-worker.service
   ```
5. **Verify Tailscale RPC health (`200 OK`) and anonymous rejection (`401`):**
   ```sh
   curl -fsS -o /dev/null -w '%{http_code}\n' "http://<pi-tailscale-ip>:18788/v1/health" # expect 401
   ```

---

## 3. Online Backup & Restore Drill (`T-021`)

Daily timer `cognitive-backup.timer` (`03:15 UTC` + jitter, `--keep 7`) runs `scripts/backup-and-verify.sh` using SQLite's online `sqlite3.backup()` API on `ext4`:

```sh
~/.local/bin/cognitive-backup-and-verify.sh \
  --source ~/.local/share/cognitive-os/controller.db \
  --backup-dir ~/.local/share/cognitive-os/backups \
  --keep 7
```

Every backup automatically verifies:
- Source and destination filesystems are `ext4` (`findmnt`).
- `PRAGMA integrity_check == ('ok',)` on the snapshot.
- `sha256sum -c` manifest matches the written `.db`.
- A disposable restore drill opens the copied snapshot cleanly before pruning backups beyond `--keep`.

---

## 4. Lost-Controller Recovery Procedure (`SEC-09`)

- **RPO:** <= 24 hours (daily automated backup timer; lower manually before risky maintenance by running `systemctl --user start cognitive-backup.service`).
- **RTO:** <= 15 minutes from a replacement ARM64/x86_64 host on `ext4`.

Steps:
1. **Confirm old controller is stopped / decommissioned** so split-brain cannot happen.
2. **Provision clean target directory on `ext4`** and copy the latest verified `cognitive-backup-*.db` + `.sha256`.
3. **Verify SHA-256 and SQLite integrity:**
   ```sh
   sha256sum -c cognitive-backup-<timestamp>.db.sha256
   sqlite3 restored.db 'PRAGMA integrity_check;'
   ```
4. **Temporarily pause automatic dispatch before starting network listeners:**
   ```sh
   cogctl --database restored.db pause --reason "post-recovery reconciliation"
   ```
5. Keep workers disconnected and run `cogctl --database restored.db needs-review`. Replay separately retained deletion records before serving reads. Reconcile every externally visible effect since the backup cutoff against independent receipts, including effects the snapshot still shows as queued or approved. A restored database alone cannot establish their outcome. Keep ambiguous work paused and retain the original receipt. Resume only after the old controller is fenced and reconciliation is complete.
6. **Deploy via `scripts/deploy-pi-user-systemd.sh` or `deploy/systemd/*`** and verify `/v1/system/health` shows `schema_version >= 7`, valid `nodes`, and active worker connectivity.
