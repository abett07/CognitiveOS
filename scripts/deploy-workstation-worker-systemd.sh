#!/bin/sh
# CognitiveOS v3 — Phase 12 Persistent Workstation Worker Deployment (systemd --user, zero sudo)
# Connects the workstation RTX 4050 daemon (`bonsai-2.5-27b` on 127.0.0.1:8080) to the live
# Pi 4B persistent controller over Tailscale, verifies worker heartbeat visibility, submits one
# synthetic note to the Pi without manual worker invocation, and confirms automatic completion +
# local artifact SHA-256 verification.
set -eu
umask 077

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

PI_HOST=${PI_HOST:-pi@raspberrypi}
PI_PORT=${PI_PORT:-18788}
WORKER_ID=${WORKER_ID:-workstation-nitro-anv15}
INFERENCE_ENDPOINT=${INFERENCE_ENDPOINT:-http://127.0.0.1:8080/v1/chat/completions}
MODEL_ID=${MODEL_ID:-bonsai-2.5-27b}
FALLBACK_INFERENCE_ENDPOINT=${FALLBACK_INFERENCE_ENDPOINT:-}
FALLBACK_MODEL_ID=${FALLBACK_MODEL_ID:-ternary-bonsai-2-4b-ptq1_0}
SANDBOX_ROOT="$HOME/.local/share/cognitive-os-worker/artifacts"

if [ -z "$FALLBACK_INFERENCE_ENDPOINT" ] && curl -fsS --noproxy '*' --max-time 2 http://127.0.0.1:18083/health >/dev/null 2>&1; then
    FALLBACK_INFERENCE_ENDPOINT="http://127.0.0.1:18083/v1/chat/completions"
fi

EXTRA_FALLBACK=""
if [ -n "$FALLBACK_INFERENCE_ENDPOINT" ]; then
    EXTRA_FALLBACK="--fallback-inference-endpoint ${FALLBACK_INFERENCE_ENDPOINT} --fallback-model-id ${FALLBACK_MODEL_ID}"
fi

test "$(findmnt -T "$HOME" -no FSTYPE)" = ext4
curl -fsS --noproxy '*' http://127.0.0.1:8080/health >/dev/null

remote() {
    ssh -o BatchMode=yes -o ConnectTimeout=5 "$PI_HOST" "$@"
}

PI_ADDR=$(remote 'tailscale ip -4')
CONTROLLER_URL="http://$PI_ADDR:$PI_PORT"

cargo build --release --offline --locked -p cognitive-worker -p cognitive-cli

mkdir -p "$HOME/.local/bin" "$SANDBOX_ROOT" "$HOME/.config/cognitive-os" "$HOME/.config/systemd/user"
chmod 700 "$HOME/.config/cognitive-os"

STAGE="$HOME/.local/bin/.worker-stage-$$"
mkdir -p "$STAGE"
cp "$ROOT/target/release/cognitive-worker" "$STAGE/cognitive-worker"
cp "$ROOT/target/release/cogctl" "$STAGE/cogctl"
chmod 755 "$STAGE/cognitive-worker" "$STAGE/cogctl"
mv "$STAGE/cognitive-worker" "$HOME/.local/bin/cognitive-worker"
mv "$STAGE/cogctl" "$HOME/.local/bin/cogctl"
rmdir "$STAGE"

# Sync worker-sandbox-root on Pi to this workstation's SANDBOX_ROOT without printing the token.
PI_ENV=$(remote 'cat "$HOME/.config/cognitive-os/controller.env"')
COGNITIVE_AUTH_TOKEN=$(printf '%s\n' "$PI_ENV" | grep '^COGNITIVE_AUTH_TOKEN=' | cut -d= -f2-)
test -n "$COGNITIVE_AUTH_TOKEN"

printf 'COGNITIVE_AUTH_TOKEN=%s\nCOGNITIVE_CONTROLLER_URL=%s\n' \
    "$COGNITIVE_AUTH_TOKEN" "$CONTROLLER_URL" > "$HOME/.config/cognitive-os/worker.env"
chmod 600 "$HOME/.config/cognitive-os/worker.env"

cat > "$HOME/.config/systemd/user/cognitive-worker.service" <<UNIT
[Unit]
Description=CognitiveOS v3 Executive Worker Daemon (Port 8080 -> Pi Tailscale Controller)
After=network-online.target

[Service]
Type=simple
UMask=0077
EnvironmentFile=%h/.config/cognitive-os/worker.env
WorkingDirectory=%h/.local/share/cognitive-os-worker
ExecStart=%h/.local/bin/cognitive-worker --controller-url \${COGNITIVE_CONTROLLER_URL} --sandbox-root %h/.local/share/cognitive-os-worker/artifacts --worker-id ${WORKER_ID} --inference-endpoint ${INFERENCE_ENDPOINT} --model-id ${MODEL_ID} ${EXTRA_FALLBACK} --poll-seconds 5
Restart=on-failure
RestartSec=5
TimeoutStopSec=30
NoNewPrivileges=yes

[Install]
WantedBy=default.target
UNIT

systemctl --user daemon-reload
systemctl --user enable --now cognitive-worker.service
systemctl --user restart cognitive-worker.service

export COGNITIVE_AUTH_TOKEN CONTROLLER_URL WORKER_ID SANDBOX_ROOT

# Verify Pi sees live worker heartbeat, then submit a synthetic note and await daemon completion.
python3 - <<'PY'
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

cogctl = str(Path.home() / ".local/bin/cogctl")
url = os.environ["CONTROLLER_URL"]
worker_id = os.environ["WORKER_ID"]
sandbox_root = Path(os.environ["SANDBOX_ROOT"]).resolve()

# 1. Wait up to 20s for worker heartbeat registration on the Pi controller.
for _ in range(40):
    out = subprocess.check_output(
        [cogctl, "--controller-url", url, "health"],
        text=True,
    )
    health = json.loads(out)
    workers = [w for w in health.get("nodes", []) if w.get("node_id") == worker_id]
    if workers and workers[0].get("reachable") and workers[0].get("model_ready"):
        break
    time.sleep(0.5)
else:
    raise SystemExit("Pi controller did not report reachable worker heartbeat")

print(f"Pi controller sees live worker '{worker_id}' reachable + model_ready=True.")

# 2. Submit synthetic note to Pi and let the workstation daemon pick it up automatically.
req_id = f"live-daemon-t022-{int(time.time())}"
queued_raw = subprocess.check_output(
    [
        cogctl,
        "--controller-url",
        url,
        "submit-note",
        "--request-id",
        req_id,
        "--note",
        "fixtures/project-note.txt",
    ],
    text=True,
)
goal_id = json.loads(queued_raw)["goal_id"]

for _ in range(60):
    status_raw = subprocess.check_output(
        [cogctl, "--controller-url", url, "goal-status", "--goal-id", goal_id],
        text=True,
    )
    status = json.loads(status_raw)
    if status.get("task_status") == "completed":
        break
    if status.get("task_status") in {"failed", "blocked", "unknown_outcome"}:
        raise SystemExit(f"Worker daemon stopped goal cleanly in non-completed state: {status}")
    time.sleep(0.5)
else:
    raise SystemExit("Timed out waiting for workstation worker daemon to complete goal")

assert status["category"] == "project", status
assert status["backend_id"] == f"llama_http:{os.environ.get('MODEL_ID', 'bonsai-2.5-27b')}", status
artifact = Path(status["result_artifact_ref"]).resolve()
assert artifact.is_relative_to(sandbox_root), artifact
assert hashlib.sha256(artifact.read_bytes()).hexdigest() == status["result_digest_sha256"]
assert json.loads(artifact.read_text())["is_test_fake"] is False

print(
    f"Live daemon end-to-end verified over Tailscale: goal={goal_id}, "
    f"category={status['category']}, backend={status['backend_id']}, "
    f"attempt={status['attempt_count']}"
)
PY
unset COGNITIVE_AUTH_TOKEN
systemctl --user is-active cognitive-worker.service
