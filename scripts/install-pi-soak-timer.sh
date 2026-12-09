#!/bin/sh
# Installs a reversible workstation `systemd --user` timer (`cognitive-pi-soak.timer`)
# that runs `scripts/collect-pi-soak-sample.sh` every 15 minutes without touching any
# live controller or worker services, preserving existing `var/pi-soak.jsonl` rows.
#
# Rollback:
#   systemctl --user disable --now cognitive-pi-soak.timer && \
#   rm -f ~/.config/systemd/user/cognitive-pi-soak.{service,timer} && \
#   systemctl --user daemon-reload
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
UNIT_DIR="$HOME/.config/systemd/user"
mkdir -p "$UNIT_DIR"

cat > "$UNIT_DIR/cognitive-pi-soak.service" <<UNIT
[Unit]
Description=CognitiveOS v3 Non-Invasive Pi 4B Soak Telemetry Sample
After=network-online.target

[Service]
Type=oneshot
ExecStart=/bin/sh ${ROOT}/scripts/collect-pi-soak-sample.sh ${ROOT}/var/pi-soak.jsonl
NoNewPrivileges=yes
UNIT

cat > "$UNIT_DIR/cognitive-pi-soak.timer" <<UNIT
[Unit]
Description=CognitiveOS v3 Periodic Pi 4B 24-Hour Soak Sampler (15m cadence)

[Timer]
OnActiveSec=12s
OnUnitActiveSec=15m
AccuracySec=5s
Persistent=false
Unit=cognitive-pi-soak.service

[Install]
WantedBy=timers.target
UNIT

systemctl --user daemon-reload
systemctl --user enable --now cognitive-pi-soak.timer
systemctl --user list-timers cognitive-pi-soak.timer --all --no-pager
