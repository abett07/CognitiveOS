#!/bin/sh
# CognitiveOS v3 — Start 0-VRAM CPU Resident Fallback (Ternary-Bonsai-2-4B-PTQ1_0 on 127.0.0.1:18083)
# Uses `--device none -ngl 0` so it never touches the RTX 4050 VRAM (keeping 27B undisturbed on 8080).
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

MODEL_PATH="$ROOT/var/t007-cache/models/Ternary-Bonsai-2-4B-PTQ1_0.gguf"
MODEL_SHA="56711263ec9a9ffeaa74a3a0e58dece8127cf9268404746c721113ca76994d60"
RUNTIME="$ROOT/var/t007-cache/prism-b12335-vulkan"
LLAMA=$(find "$RUNTIME" -type f -name llama-server -print -quit)
PORT=${FALLBACK_PORT:-18083}
UNIT="bonsai-llama-fallback-${PORT}"

test -f "$MODEL_PATH" || { echo "Missing 4B model at $MODEL_PATH" >&2; exit 1; }
printf '%s  %s\n' "$MODEL_SHA" "$MODEL_PATH" | sha256sum -c --status
test -x "$LLAMA" || { echo "Missing PrismML llama-server in $RUNTIME" >&2; exit 1; }

VRAM_BEFORE=$(nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits | head -n 1 | tr -d ' ')

if curl -fsS --noproxy '*' --max-time 2 "http://127.0.0.1:${PORT}/health" >/dev/null 2>&1; then
    echo "Fallback 4B CPU server already healthy on 127.0.0.1:${PORT}"
    exit 0
fi

systemctl --user stop "${UNIT}.service" 2>/dev/null || true
systemctl --user reset-failed "${UNIT}.service" 2>/dev/null || true

systemd-run --user --unit="${UNIT}" \
    --working-directory="$ROOT" \
    --setenv="LD_LIBRARY_PATH=$(dirname "$LLAMA")" \
    "$LLAMA" \
    --host 127.0.0.1 --port "$PORT" --model "$MODEL_PATH" \
    --device none -ngl 0 -c 2048 -np 1 -t 6

i=0
until curl -fsS --noproxy '*' --max-time 2 "http://127.0.0.1:${PORT}/health" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -lt 60 ] || { echo "4B CPU fallback startup timed out" >&2; exit 1; }
    sleep 0.5
done

VRAM_AFTER=$(nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits | head -n 1 | tr -d ' ')
echo "Fallback 4B CPU server active on 127.0.0.1:${PORT} (GPU VRAM before=${VRAM_BEFORE} MiB, after=${VRAM_AFTER} MiB)"
