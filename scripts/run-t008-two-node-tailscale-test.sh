#!/bin/sh
# Disposable T-008 smoke run. Requires a trusted SSH hostname and cached T-007 assets.
set -eu
umask 077

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
PI_HOST=${PI_HOST:-pi@raspberrypi}
PI_PORT=18787
MODEL_PORT=18081
ARM="$ROOT/target/aarch64-unknown-linux-gnu/release"
MODEL="$ROOT/var/t007-cache/models/Ternary-Bonsai-2-4B-PTQ1_0.gguf"
RUNTIME="$ROOT/var/t007-cache/prism-b12335-vulkan"
LLAMA=$(find "$RUNTIME" -type f -name llama-server -print -quit)
test -x "$ARM/cognitive-controller" && test -x "$ARM/cogctl" && test -x "$LLAMA" && test -f "$MODEL"
printf '%s  %s\n' 56711263ec9a9ffeaa74a3a0e58dece8127cf9268404746c721113ca76994d60 "$MODEL" |
    sha256sum -c --status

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
test "$(findmnt -T "$ROOT" -no FSTYPE)" = ext4
test -z "$(ss -H -ltn "sport = :$MODEL_PORT")"
test -z "$(remote "ss -H -ltn 'sport = :$PI_PORT'")"

cargo build --release --offline --locked -p cognitive-worker -p cognitive-cli
WS_RUN=$(mktemp -d "$ROOT/var/t008-ws-run-XXXXXXXX")
mkdir "$WS_RUN/artifacts"
echo "Workstation evidence directory: ${WS_RUN#"$ROOT"/}"

PI_STAGE=$(remote 'cd "$HOME" && mktemp -d cognitive-t008.XXXXXXXX')
case "$PI_STAGE" in
    cognitive-t008.*) ;;
    *) echo "Unexpected Pi staging directory" >&2; exit 1 ;;
esac
case "$PI_STAGE" in
    *[!a-zA-Z0-9.-]*) echo "Invalid Pi staging directory" >&2; exit 1 ;;
esac

cleanup() {
    if [ -n "${LLAMA_PID:-}" ]; then
        kill "$LLAMA_PID" 2>/dev/null || true
        wait "$LLAMA_PID" 2>/dev/null || true
    fi
    if [ "${PI_HELPER_READY:-}" = yes ]; then
        remote "cd '$PI_STAGE' && sh manage.sh stop" >/dev/null 2>&1 || true
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

cat > "$WS_RUN/manage.sh" <<'REMOTE'
#!/bin/sh
set -eu
umask 077
case "$1" in
start)
    IFS= read -r COGNITIVE_AUTH_TOKEN
    IFS= read -r WORKER_ARTIFACTS
    export COGNITIVE_AUTH_TOKEN
    nohup ./cognitive-controller --database controller.db --sandbox-root "$PWD/artifacts" \
        --worker-sandbox-root "$WORKER_ARTIFACTS" --expire-stale-now --serve "$2" \
        --allow-private-network </dev/null >>controller.log 2>&1 &
    printf '%s\n' "$!" > controller.pid
    ;;
stop)
    if [ ! -f controller.pid ]; then exit 0; fi
    pid=$(cat controller.pid)
    case "$pid" in ''|*[!0-9]*) exit 1 ;; esac
    if [ "$(readlink "/proc/$pid/exe" 2>/dev/null || true)" = "$PWD/cognitive-controller" ]; then
        kill "$pid"
        i=0
        while [ "$(readlink "/proc/$pid/exe" 2>/dev/null || true)" = "$PWD/cognitive-controller" ]; do
            i=$((i + 1))
            [ "$i" -lt 50 ] || exit 1
            sleep .1
        done
    fi
    rm -f controller.pid
    ;;
*) exit 2 ;;
esac
REMOTE
scp -q -o BatchMode=yes "$ARM/cognitive-controller" "$ARM/cogctl" "$WS_RUN/manage.sh" "$PI_HOST:$PI_STAGE/"
PI_HELPER_READY=yes
remote "cd '$PI_STAGE' && ./cognitive-controller --version" >/dev/null 2>&1 ||
    remote "cd '$PI_STAGE' && ./cognitive-controller --help" >/dev/null

COGNITIVE_AUTH_TOKEN=$(python3 -c 'import secrets; print(secrets.token_hex(32))')
CONTROLLER_URL="http://$PI_ADDR:$PI_PORT"
export COGNITIVE_AUTH_TOKEN CONTROLLER_URL

wait_controller() {
    python3 - <<'PY'
import os
import time
from urllib.error import HTTPError, URLError
from urllib.request import build_opener, ProxyHandler, Request

opener = build_opener(ProxyHandler({}))
url = os.environ["CONTROLLER_URL"] + "/v1/health"
req = Request(url, headers={"Authorization": "Bearer " + os.environ["COGNITIVE_AUTH_TOKEN"]})
for _ in range(30):
    try:
        with opener.open(req, timeout=2) as response:
            if response.status == 200:
                break
    except (URLError, TimeoutError):
        time.sleep(.5)
else:
    raise SystemExit("Pi controller health did not become ready")
try:
    opener.open(url, timeout=2)
except HTTPError as error:
    if error.code == 401:
        raise SystemExit(0)
    raise
raise SystemExit("Controller unexpectedly accepted an anonymous request")
PY
}

start_controller() {
    printf '%s\n%s\n' "$COGNITIVE_AUTH_TOKEN" "$WS_RUN/artifacts" |
        remote "cd '$PI_STAGE' && sh manage.sh start '$PI_ADDR:$PI_PORT'"
    wait_controller
}

start_controller
echo "Pi controller started on Tailscale and rejected anonymous RPC (401)."

LD_LIBRARY_PATH="$(dirname "$LLAMA"):${LD_LIBRARY_PATH:-}" \
    "$LLAMA" --host 127.0.0.1 --port "$MODEL_PORT" --model "$MODEL" \
    --device Vulkan1 -ngl 99 -c 4096 -np 1 >"$WS_RUN/llama-server.log" 2>&1 &
LLAMA_PID=$!
i=0
until curl -fsS --noproxy '*' --max-time 2 "http://127.0.0.1:$MODEL_PORT/health" >/dev/null 2>&1; do
    kill -0 "$LLAMA_PID"
    i=$((i + 1))
    [ "$i" -lt 60 ] || exit 1
    sleep .5
done

cog() {
    ./target/release/cogctl --controller-url "$CONTROLLER_URL" "$@"
}

cog inbox-capture --request-id t008-inbox --text "Verify the Pi restore drill tomorrow" >"$WS_RUN/inbox.json"
cog submit-note --request-id t008-note --note fixtures/project-note.txt >"$WS_RUN/queued.json"
GOAL_ID=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["goal_id"])' <"$WS_RUN/queued.json")
case "$GOAL_ID" in ''|*[!a-z0-9-]*) exit 1 ;; esac

./target/release/cognitive-worker --controller-url "$CONTROLLER_URL" \
    --sandbox-root "$WS_RUN/artifacts" --worker-id t008-workstation \
    --inference-endpoint "http://127.0.0.1:$MODEL_PORT/v1/chat/completions" \
    --model-id ternary-bonsai-2-4b-ptq1_0 >"$WS_RUN/worker.json"
cog goal-status --goal-id "$GOAL_ID" >"$WS_RUN/before.json"

remote "cd '$PI_STAGE' && sh manage.sh stop"
test -z "$(remote "ss -H -ltn 'sport = :$PI_PORT'")"
start_controller
cog goal-status --goal-id "$GOAL_ID" >"$WS_RUN/after.json"

remote "cd '$PI_STAGE' && python3 -" <<'PY'
import sqlite3
with sqlite3.connect("file:controller.db?mode=ro", uri=True) as source:
    with sqlite3.connect("backup.db") as backup:
        source.backup(backup)
        assert backup.execute("PRAGMA integrity_check").fetchone() == ("ok",)
PY
remote "cd '$PI_STAGE' && cp backup.db restored.db && ./cogctl --database restored.db --sandbox-root restored-artifacts goal-status --goal-id '$GOAL_ID'" >"$WS_RUN/restored.json"
scp -q -o BatchMode=yes "$PI_HOST:$PI_STAGE/backup.db" "$WS_RUN/backup.db"
REMOTE_SHA=$(remote "cd '$PI_STAGE' && sha256sum backup.db" | awk '{print $1}')
printf '%s  %s\n' "$REMOTE_SHA" "$WS_RUN/backup.db" | sha256sum -c --status

python3 - "$WS_RUN" <<'PY'
import hashlib
import json
from pathlib import Path
import sqlite3
import sys

root = Path(sys.argv[1])
load = lambda name: json.loads((root / name).read_text())
before = load("before.json")
assert before == load("after.json") == load("restored.json")
assert before["goal_status"] == before["task_status"] == "completed"
assert before["category"] == "project"
assert before["attempt_count"] == 1
assert before["backend_id"] == "llama_http:ternary-bonsai-2-4b-ptq1_0"
artifact = Path(before["result_artifact_ref"])
assert artifact.resolve().is_relative_to(root / "artifacts")
assert hashlib.sha256(artifact.read_bytes()).hexdigest() == before["result_digest_sha256"]
assert json.loads(artifact.read_text())["is_test_fake"] is False
with sqlite3.connect(f"{(root / 'backup.db').as_uri()}?mode=ro", uri=True) as backup:
    assert backup.execute("PRAGMA integrity_check").fetchone() == ("ok",)
    assert backup.execute("SELECT count(*) FROM inbox_items").fetchone() == (1,)
print("Restart and native restore verified. Backup integrity, Inbox record and workstation artifact SHA-256 all matched.")
PY
remote 'vcgencmd get_throttled; vcgencmd measure_temp' >"$WS_RUN/pi-thermal.log"
echo "T-008 two-node smoke passed. Pi evidence directory: $PI_STAGE"
