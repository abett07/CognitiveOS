#!/bin/sh
# CognitiveOS T-007 — Auditable User-Space RTX 4050 Smoke Test Runner
# Requires NO root/sudo or APT changes: uses official PrismML CUDA 13.3 x64 release binary
# compatible with the workstation's NVIDIA 620.73.04 (CUDA UMD 13.5) driver, and verifies
# SHA-256 digests of both the runtime archive and the GGUF weight file before execution.
#
# DO NOT RUN UNATTENDED WITHOUT OWNER DOWNLOAD APPROVAL (§6, §20).

set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
CACHE_DIR="${REPO_ROOT}/var/t007-cache"
RUNTIME_DIR="${CACHE_DIR}/prism-b12335-cuda13"
MODELS_DIR="${CACHE_DIR}/models"

PRISM_TAG="prism-b12335-2a9effa"
PRISM_TARBALL="llama-prism-b12335-2a9effa-bin-linux-cuda-13.3-x64.tar.gz"
PRISM_URL="https://github.com/PrismML-Eng/llama.cpp/releases/download/${PRISM_TAG}/${PRISM_TARBALL}"
PRISM_SHA256="d036d094772a0e9c43b8c83781363b656a527f02e79b61a698482bf33dbe9782"

MODEL_ID="ternary-bonsai-2-4b-ptq1_0"
MODEL_REV="50ebba61be85e5be07e8083db468ace0fc1bac43"
MODEL_FILE="Ternary-Bonsai-2-4B-PTQ1_0.gguf"
MODEL_URL="https://huggingface.co/prism-ml/Ternary-Bonsai-2-4B-gguf/resolve/${MODEL_REV}/${MODEL_FILE}"
MODEL_SHA256="56711263ec9a9ffeaa74a3a0e58dece8127cf9268404746c721113ca76994d60"

mkdir -p "$RUNTIME_DIR" "$MODELS_DIR"

verify_sha256() {
  file_path=$1
  expected=$2
  actual=$(sha256sum "$file_path" | awk '{print $1}')
  if [ "$actual" != "$expected" ]; then
    echo "FATAL: SHA-256 mismatch for $file_path (expected $expected, got $actual)" >&2
    exit 1
  fi
  echo "SHA-256 OK: $file_path ($actual)"
}

if [ ! -f "${CACHE_DIR}/${PRISM_TARBALL}" ]; then
  echo "[T-007] Downloading PrismML CUDA 13.3 runtime (${PRISM_TARBALL}, ~230.5 MB)..."
  curl -fL --retry 3 -o "${CACHE_DIR}/${PRISM_TARBALL}.part" "$PRISM_URL"
  mv "${CACHE_DIR}/${PRISM_TARBALL}.part" "${CACHE_DIR}/${PRISM_TARBALL}"
fi
verify_sha256 "${CACHE_DIR}/${PRISM_TARBALL}" "$PRISM_SHA256"

if [ ! -f "${MODELS_DIR}/${MODEL_FILE}" ]; then
  echo "[T-007] Downloading ${MODEL_FILE} (~949.5 MB)..."
  curl -fL --retry 3 -o "${MODELS_DIR}/${MODEL_FILE}.part" "$MODEL_URL"
  mv "${MODELS_DIR}/${MODEL_FILE}.part" "${MODELS_DIR}/${MODEL_FILE}"
fi
verify_sha256 "${MODELS_DIR}/${MODEL_FILE}" "$MODEL_SHA256"

tar -xzf "${CACHE_DIR}/${PRISM_TARBALL}" -C "$RUNTIME_DIR"
LLAMA_SERVER=$(find "$RUNTIME_DIR" -type f -name 'llama-server' | head -n 1)
if [ -z "$LLAMA_SERVER" ]; then
  echo "FATAL: llama-server binary not found inside extracted archive" >&2
  exit 1
fi
chmod +x "$LLAMA_SERVER"
LLAMA_LIB_DIR=$(dirname "$LLAMA_SERVER")

echo "[T-007] GPU baseline before model load:"
nvidia-smi --query-gpu=name,memory.used,memory.free,power.draw,temperature.gpu --format=csv

PORT=18081
LD_LIBRARY_PATH="${LLAMA_LIB_DIR}:${LD_LIBRARY_PATH:-}" \
  "$LLAMA_SERVER" \
  --host 127.0.0.1 \
  --port "$PORT" \
  --model "${MODELS_DIR}/${MODEL_FILE}" \
  -ngl 99 \
  -c 4096 \
  -np 1 >"${CACHE_DIR}/llama-server.log" 2>&1 &
SERVER_PID=$!
trap 'kill "$SERVER_PID" 2>/dev/null || true' EXIT

echo "[T-007] Waiting for loopback llama-server health on 127.0.0.1:${PORT}..."
i=0
until curl -fsS "http://127.0.0.1:${PORT}/health" >/dev/null 2>&1; do
  i=$((i + 1))
  if [ "$i" -ge 60 ]; then
    echo "FATAL: llama-server did not become healthy within 60s" >&2
    tail -n 40 "${CACHE_DIR}/llama-server.log" >&2 || true
    exit 1
  fi
  sleep 1
done

echo "[T-007] GPU VRAM while model is resident:"
nvidia-smi --query-gpu=name,memory.used,memory.free,power.draw,temperature.gpu --format=csv

SMOKE_DIR=$(mktemp -d "${CACHE_DIR}/smoke-run-XXXXXX")
cd "$REPO_ROOT"
cargo build --workspace --bins

echo "[T-007] Running cold + warm real end-to-end slice (production policy: allow_labeled_test_fake=false)..."
for pass in cold warm; do
  START_NS=$(date +%s%N)
  SUB=$(./target/debug/cogctl \
    --database "${SMOKE_DIR}/controller.db" \
    --sandbox-root "${SMOKE_DIR}/artifacts" \
    submit-note --request-id "t007-${pass}" --note fixtures/project-note.txt)
  GID=$(python3 -c 'import json,sys; print(json.loads(sys.stdin.read())["goal_id"])' <<EOF
$SUB
EOF
)
  ./target/debug/cognitive-worker \
    --database "${SMOKE_DIR}/controller.db" \
    --sandbox-root "${SMOKE_DIR}/artifacts" \
    --inference-endpoint "http://127.0.0.1:${PORT}/v1/chat/completions" \
    --model-id "$MODEL_ID"
  END_NS=$(date +%s%N)
  ELAPSED_MS=$(( (END_NS - START_NS) / 1000000 ))
  echo "[T-007] Pass=${pass} elapsed_ms=${ELAPSED_MS}"
  ./target/debug/cogctl \
    --database "${SMOKE_DIR}/controller.db" \
    --sandbox-root "${SMOKE_DIR}/artifacts" \
    goal-status --goal-id "$GID"
done
