#!/bin/sh
# CognitiveOS v3 — Phase 11 Benchmark Runner: Ternary-Bonsai-2-9B-PTQ1_0 on RTX 4050
# Verifies SHA-256 against models.lock before loading, checks free VRAM (>= 2800 MiB)
# so it never collides with an active GPU server, and runs cold + warm production-policy
# classification measurements.
set -eu
umask 077

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

MODEL_DIR="$ROOT/var/t007-cache/models"
MODEL_NAME="Ternary-Bonsai-2-9B-PTQ1_0.gguf"
MODEL_PATH="$MODEL_DIR/$MODEL_NAME"
MODEL_SHA="3561df7ac7d26a71ffa991ac2db740b10841c3a350aa2676ccd3ff5d428b4e8b"
MODEL_URL="https://huggingface.co/prism-ml/Ternary-Bonsai-2-9B-gguf/resolve/82265ccc78ddaac4700286a35e9badcc32376dd9/Ternary-Bonsai-2-9B-PTQ1_0.gguf"
RUNTIME="$ROOT/var/t007-cache/prism-b12335-vulkan"
LLAMA=$(find "$RUNTIME" -type f -name llama-server -print -quit)
MODEL_PORT=${MODEL_PORT:-18082}
DOWNLOAD_ONLY=0

if [ "${1:-}" = "--download-only" ]; then
    DOWNLOAD_ONLY=1
fi

mkdir -p "$MODEL_DIR"

if [ ! -f "$MODEL_PATH" ]; then
    echo "Downloading $MODEL_NAME (~1.99 GB) from pinned HuggingFace revision..."
    curl -fL --retry 3 --continue-at - -o "${MODEL_PATH}.part" "$MODEL_URL"
    mv "${MODEL_PATH}.part" "$MODEL_PATH"
fi

printf '%s  %s\n' "$MODEL_SHA" "$MODEL_PATH" | sha256sum -c --status
echo "Verified SHA-256 for $MODEL_NAME ($MODEL_SHA)."

if [ "$DOWNLOAD_ONLY" -eq 1 ]; then
    exit 0
fi

test -x "$LLAMA" || { echo "Missing cached PrismML Vulkan llama-server in $RUNTIME" >&2; exit 1; }

FREE_MIB=$(nvidia-smi --query-gpu=memory.free --format=csv,noheader,nounits | head -n 1 | tr -d ' ')
if [ "${FREE_MIB:-0}" -lt 2800 ]; then
    echo "VRAM_BUSY: RTX 4050 currently has only ${FREE_MIB:-0} MiB free (< 2800 MiB required for 9B)." >&2
    echo "Stop other GPU workloads (e.g., port 8080 llama-server) and re-run: sh scripts/run-phase11-9b-benchmark.sh" >&2
    exit 75
fi

RUN_DIR=$(mktemp -d "$ROOT/var/phase11-9b-run-XXXXXXXX")
cleanup() {
    if [ -n "${LLAMA_PID:-}" ]; then
        kill "$LLAMA_PID" 2>/dev/null || true
        wait "$LLAMA_PID" 2>/dev/null || true
    fi
}
trap cleanup EXIT

LD_LIBRARY_PATH="$(dirname "$LLAMA"):${LD_LIBRARY_PATH:-}" \
    "$LLAMA" --host 127.0.0.1 --port "$MODEL_PORT" --model "$MODEL_PATH" \
    --device Vulkan1 -ngl 99 -c 4096 -np 1 >"$RUN_DIR/llama-server.log" 2>&1 &
LLAMA_PID=$!

i=0
until curl -fsS --noproxy '*' --max-time 2 "http://127.0.0.1:$MODEL_PORT/health" >/dev/null 2>&1; do
    kill -0 "$LLAMA_PID"
    i=$((i + 1))
    [ "$i" -lt 90 ] || { echo "9B llama-server startup timed out" >&2; exit 1; }
    sleep 0.5
done

echo "9B server ready. GPU VRAM:"
nvidia-smi --query-gpu=memory.used,memory.free,temperature.gpu --format=csv,noheader

cargo build --release --offline --locked -p cognitive-cli
for run in 1 2 3; do
    t0=$(date +%s%3N)
    ./target/release/cogctl \
        --database "$RUN_DIR/bench.db" \
        --sandbox-root "$RUN_DIR/artifacts" \
        submit-note --request-id "p11-9b-$run" --note fixtures/project-note.txt >/dev/null
    ./target/release/cogctl \
        --database "$RUN_DIR/bench.db" \
        --sandbox-root "$RUN_DIR/artifacts" \
        run-worker-once \
        --worker-id p11-rtx4050-9b \
        --inference-endpoint "http://127.0.0.1:$MODEL_PORT/v1/chat/completions" \
        --model-id ternary-bonsai-2-9b-ptq1_0 >"$RUN_DIR/run-$run.json"
    t1=$(date +%s%3N)
    echo "Run $run: $((t1 - t0)) ms"
done
echo "Peak VRAM / temp:"
nvidia-smi --query-gpu=memory.used,memory.free,temperature.gpu --format=csv,noheader
echo "Evidence directory: ${RUN_DIR#"$ROOT"/}"
