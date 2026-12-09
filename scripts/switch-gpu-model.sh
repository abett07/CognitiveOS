#!/bin/sh
# CognitiveOS v3 — Explicit GPU Model Switcher for Port 8080 (`27b` heavy CUDA vs `9b` Vulkan)
# Usage: sh scripts/switch-gpu-model.sh [9b|27b]
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
TARGET=${1:-}

case "$TARGET" in
    9b)
        MODEL_PATH="$ROOT/var/t007-cache/models/Ternary-Bonsai-2-9B-PTQ1_0.gguf"
        MODEL_SHA="3561df7ac7d26a71ffa991ac2db740b10841c3a350aa2676ccd3ff5d428b4e8b"
        LLAMA=$(find "$ROOT/var/t007-cache/prism-b12335-vulkan" -type f -name llama-server -print -quit)
        printf '%s  %s\n' "$MODEL_SHA" "$MODEL_PATH" | sha256sum -c --status
        test -x "$LLAMA"
        systemctl --user stop bonsai-llama-8080.service 2>/dev/null || true
        systemctl --user reset-failed bonsai-llama-8080.service 2>/dev/null || true
        systemd-run --user --unit=bonsai-llama-8080 \
            --working-directory="$ROOT" \
            --setenv="LD_LIBRARY_PATH=$(dirname "$LLAMA")" \
            "$LLAMA" \
            --host 127.0.0.1 --port 8080 --model "$MODEL_PATH" \
            --alias ternary-bonsai-2-9b-ptq1_0 --device Vulkan1 -ngl 99 -c 4096 -np 1
        ;;
    27b)
        systemctl --user stop bonsai-llama-8080.service 2>/dev/null || true
        systemctl --user reset-failed bonsai-llama-8080.service 2>/dev/null || true
        systemd-run --user --unit=bonsai-llama-8080 \
            --working-directory=/home/gypsy/Bonsai-demo \
            --setenv=LD_LIBRARY_PATH=/home/gypsy/Bonsai-demo/bin/cuda \
            /home/gypsy/Bonsai-demo/bin/cuda/llama-server \
            -m models/bonsai25-gguf/27B/Ternary-Bonsai-2.5-27B-PTQ1_0-mtp.gguf \
            --alias bonsai-2.5-27b -ngl 64 -fa on -np 1 -c 8192 \
            -ctk q4_0 -ctv q4_0 --jinja -t 12 -b 512 -ub 512 \
            -ot '^output.weight=CPU' --temp 1.0 --top-p 0.95 --top-k 20 --min-p 0 \
            --reasoning-budget 2048 --cache-ram 4096 --cache-reuse 256 --port 8080
        ;;
    *)
        echo "Usage: $0 [9b|27b]" >&2
        exit 2
        ;;
esac

i=0
until curl -fsS --noproxy '*' --max-time 2 http://127.0.0.1:8080/health >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -lt 90 ] || { echo "Port 8080 startup timed out for $TARGET" >&2; exit 1; }
    sleep 0.5
done

echo "Switched port 8080 to ${TARGET}:"
nvidia-smi --query-gpu=memory.used,memory.free,temperature.gpu --format=csv,noheader
