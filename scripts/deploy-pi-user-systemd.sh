#!/bin/sh
# CognitiveOS v3 — Phase 12 Persistent Pi 4B Deployment (systemd --user, zero sudo)
# Installs ARM64 cognitive-controller + cogctl + backup-and-verify.sh into ~/.local/bin,
# stores a generated bearer token in ~/.config/cognitive-os/controller.env (chmod 0600),
# enables cognitive-controller.service and cognitive-backup.timer under systemd --user
# (Linger=yes), triggers one verified backup, and verifies Tailscale RPC health & 401 gate.
set -eu
umask 077

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

PI_HOST=${PI_HOST:-pi@raspberrypi}
PI_PORT=${PI_PORT:-18788}
WORKER_ARTIFACTS=${WORKER_ARTIFACTS:-"$HOME/.local/share/cognitive-os-worker/artifacts"}
ARM="$ROOT/target/aarch64-unknown-linux-gnu/release"

test -x "$ARM/cognitive-controller" && test -x "$ARM/cogctl"
test -x "$ROOT/scripts/backup-and-verify.sh"

remote() {
    ssh -o BatchMode=yes -o ConnectTimeout=5 "$PI_HOST" "$@"
}

PI_ADDR=$(remote 'tailscale ip -4')
python3 - "$PI_ADDR" <<'PY'
from ipaddress import IPv4Address, IPv4Network
import sys
if IPv4Address(sys.argv[1]) not in IPv4Network("100.64.0.0/10"):
    raise SystemExit("Pi has no Tailscale IPv4 address")
PY
test "$(remote 'findmnt -T "$HOME" -no FSTYPE')" = ext4

remote 'mkdir -p "$HOME/.local/bin" "$HOME/.local/share/cognitive-os/artifacts" "$HOME/.local/share/cognitive-os/backups" "$HOME/.config/cognitive-os" "$HOME/.config/systemd/user" && chmod 700 "$HOME/.config/cognitive-os"'

# Stage binaries atomically so running service is never overwritten in place.
scp -q -o BatchMode=yes \
    "$ARM/cognitive-controller" \
    "$ARM/cogctl" \
    "$ROOT/scripts/backup-and-verify.sh" \
    "$PI_HOST:.local/bin/.stage-tmp/" 2>/dev/null || {
    remote 'mkdir -p "$HOME/.local/bin/.stage-tmp"'
    scp -q -o BatchMode=yes \
        "$ARM/cognitive-controller" \
        "$ARM/cogctl" \
        "$ROOT/scripts/backup-and-verify.sh" \
        "$PI_HOST:.local/bin/.stage-tmp/"
}

remote '
set -eu
mv "$HOME/.local/bin/.stage-tmp/cognitive-controller" "$HOME/.local/bin/cognitive-controller"
mv "$HOME/.local/bin/.stage-tmp/cogctl" "$HOME/.local/bin/cogctl"
mv "$HOME/.local/bin/.stage-tmp/backup-and-verify.sh" "$HOME/.local/bin/cognitive-backup-and-verify.sh"
rmdir "$HOME/.local/bin/.stage-tmp"
chmod 755 "$HOME/.local/bin/cognitive-controller" "$HOME/.local/bin/cogctl" "$HOME/.local/bin/cognitive-backup-and-verify.sh"
'

# Preserve existing controller token if already provisioned; otherwise generate a 256-bit secret.
ENV_EXISTS=$(remote 'test -f "$HOME/.config/cognitive-os/controller.env" && echo yes || echo no')
if [ "$ENV_EXISTS" = "no" ]; then
    TOKEN=$(python3 -c 'import secrets; print(secrets.token_hex(32))')
    printf 'COGNITIVE_AUTH_TOKEN=%s\nCOGNITIVE_BIND_ADDR=%s:%s\nCOGNITIVE_WORKER_SANDBOX_ROOT=%s\n' \
        "$TOKEN" "$PI_ADDR" "$PI_PORT" "$WORKER_ARTIFACTS" |
        remote 'umask 077 && cat > "$HOME/.config/cognitive-os/controller.env" && chmod 600 "$HOME/.config/cognitive-os/controller.env"'
else
    # Refresh bind address & worker sandbox root while keeping existing token intact.
    remote "python3 - '$PI_ADDR:$PI_PORT' '$WORKER_ARTIFACTS'" <<'PY'
from pathlib import Path
import os, sys

env_path = Path.home() / ".config/cognitive-os/controller.env"
lines = env_path.read_text().splitlines()
kv = {}
for line in lines:
    if "=" in line and not line.lstrip().startswith("#"):
        k, v = line.split("=", 1)
        kv[k.strip()] = v.strip()
kv["COGNITIVE_BIND_ADDR"] = sys.argv[1]
kv["COGNITIVE_WORKER_SANDBOX_ROOT"] = sys.argv[2]
os.umask(0o077)
env_path.write_text("".join(f"{k}={v}\n" for k, v in kv.items()))
os.chmod(env_path, 0o600)
PY
fi

# Install hardened systemd --user units.
remote 'cat > "$HOME/.config/systemd/user/cognitive-controller.service"' <<'UNIT'
[Unit]
Description=CognitiveOS v3 Persistent Controller (Tailscale RPC, User Service)
After=network-online.target

[Service]
Type=simple
UMask=0077
EnvironmentFile=%h/.config/cognitive-os/controller.env
WorkingDirectory=%h/.local/share/cognitive-os
ExecStart=%h/.local/bin/cognitive-controller \
    --database %h/.local/share/cognitive-os/controller.db \
    --sandbox-root %h/.local/share/cognitive-os/artifacts \
    --worker-sandbox-root ${COGNITIVE_WORKER_SANDBOX_ROOT} \
    --expire-stale-now \
    --standing-tick-seconds 30 \
    --serve ${COGNITIVE_BIND_ADDR} \
    --allow-private-network
Restart=on-failure
RestartSec=5
TimeoutStopSec=30
NoNewPrivileges=yes
MemoryMax=1G

[Install]
WantedBy=default.target
UNIT

remote 'cat > "$HOME/.config/systemd/user/cognitive-backup.service"' <<'UNIT'
[Unit]
Description=CognitiveOS v3 Online SQLite Backup, Integrity Check & Retention Prune

[Service]
Type=oneshot
UMask=0077
ExecStart=%h/.local/bin/cognitive-backup-and-verify.sh \
    --source %h/.local/share/cognitive-os/controller.db \
    --backup-dir %h/.local/share/cognitive-os/backups \
    --keep 7
NoNewPrivileges=yes
MemoryMax=256M
UNIT

remote 'cat > "$HOME/.config/systemd/user/cognitive-backup.timer"' <<'UNIT'
[Unit]
Description=Daily CognitiveOS v3 Online SQLite Backup & Retention Verification

[Timer]
OnCalendar=*-*-* 03:15:00
RandomizedDelaySec=10m
Persistent=true
Unit=cognitive-backup.service

[Install]
WantedBy=timers.target
UNIT

remote '
set -eu
systemctl --user daemon-reload
systemctl --user enable --now cognitive-controller.service
systemctl --user restart cognitive-controller.service
systemctl --user enable --now cognitive-backup.timer
'

# Verify live Tailscale health (200) and anonymous rejection (401) using the Pi's stored token
# without ever printing the token to stdout/logs.
COGNITIVE_AUTH_TOKEN=$(remote 'grep "^COGNITIVE_AUTH_TOKEN=" "$HOME/.config/cognitive-os/controller.env" | cut -d= -f2-')
CONTROLLER_URL="http://$PI_ADDR:$PI_PORT"
export COGNITIVE_AUTH_TOKEN CONTROLLER_URL
python3 - <<'PY'
import os, time
from urllib.error import HTTPError, URLError
from urllib.request import build_opener, ProxyHandler, Request

token = os.environ["COGNITIVE_AUTH_TOKEN"].strip()
opener = build_opener(ProxyHandler({}))
url = os.environ["CONTROLLER_URL"] + "/v1/health"
req = Request(url, headers={"Authorization": "Bearer " + token})

for _ in range(30):
    try:
        with opener.open(req, timeout=2) as resp:
            if resp.status == 200:
                break
    except (URLError, TimeoutError):
        time.sleep(0.5)
else:
    raise SystemExit("Pi persistent controller health check timed out")

try:
    opener.open(url, timeout=2)
except HTTPError as err:
    if err.code != 401:
        raise
else:
    raise SystemExit("Pi controller unexpectedly accepted anonymous request")
print("Pi persistent controller verified over Tailscale: authenticated 200 OK, anonymous 401 rejected.")
PY
unset COGNITIVE_AUTH_TOKEN

# Trigger one immediate verified backup via systemd --user.
remote 'systemctl --user start cognitive-backup.service'
remote 'systemctl --user is-active cognitive-controller.service cognitive-backup.timer && ls -1 "$HOME/.local/share/cognitive-os/backups" | tail -n 4 && vcgencmd get_throttled && vcgencmd measure_temp'
