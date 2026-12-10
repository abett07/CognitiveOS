#!/bin/sh
# Non-invasive Phase 12 Pi 4B soak telemetry collector.
# Appends one JSONL observation line to var/pi-soak.jsonl without restarting services.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
PI_HOST=${PI_HOST:-pi@raspberrypi}
OUT=${1:-"$ROOT/var/pi-soak.jsonl"}
mkdir -p "$(dirname "$OUT")"

TELEMETRY=$(ssh -o BatchMode=yes -o ConnectTimeout=5 "$PI_HOST" '
set -eu
ts=$(date -u +%Y-%m-%dT%H:%M:%SZ)
throttled=$(vcgencmd get_throttled 2>/dev/null || echo "throttled=unknown")
temp=$(vcgencmd measure_temp 2>/dev/null || echo "temp=unknown")
mem_avail=$(awk "/MemAvailable:/ {print int(\$2/1024)}" /proc/meminfo)
ctl=$(systemctl --user is-active cognitive-controller.service 2>/dev/null || echo inactive)
tmr=$(systemctl --user is-active cognitive-backup.timer 2>/dev/null || echo inactive)
ctl_pid=$(systemctl --user show --property=MainPID --value cognitive-controller.service 2>/dev/null || echo 0)
ctl_sha256=unknown
case "$ctl_pid" in
    ""|0|*[!0-9]*) ;;
    *) ctl_sha256=$(sha256sum "/proc/$ctl_pid/exe" 2>/dev/null | cut -d " " -f 1) ;;
esac
db_dir="$HOME/.local/share/cognitive-os"
db_bytes=$(stat -c %s "$db_dir/controller.db" 2>/dev/null || echo 0)
wal_bytes=$(stat -c %s "$db_dir/controller.db-wal" 2>/dev/null || echo 0)
printf "%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n" "$ts" "$throttled" "$temp" "$mem_avail" "$ctl" "$tmr" "$db_bytes" "$wal_bytes" "$ctl_sha256"
')

python3 - "$OUT" "$TELEMETRY" <<'PY'
import json
import sys
from pathlib import Path

out_path = Path(sys.argv[1])
ts, throttled, temp, mem_avail, ctl, tmr, db_bytes, wal_bytes, ctl_sha256 = sys.argv[2].split("\t")
record = {
    "ts_utc": ts,
    "throttled": throttled,
    "temp": temp,
    "mem_avail_mib": int(mem_avail),
    "controller_service": ctl,
    "controller_binary_sha256": ctl_sha256 or None,
    "backup_timer": tmr,
    "db_bytes": int(db_bytes),
    "wal_bytes": int(wal_bytes),
}
with out_path.open("a", encoding="utf-8") as fh:
    fh.write(json.dumps(record, sort_keys=True) + "\n")
print(json.dumps(record, sort_keys=True))
PY
