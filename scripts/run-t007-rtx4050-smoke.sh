#!/bin/sh
# CognitiveOS T-007 — Auditable User-Space RTX 4050 Smoke Test Runner
# Auto-selects CUDA 13.3 (if libcudart.so.13 present), CUDA 12.4 (if libcudart.so.12 present),
# or Vulkan (using installed libvulkan1 + libnvidia-gl-620 Vulkan ICD on RTX 4050),
# verifying exact SHA-256 digests of both runtime tarball and GGUF weights before execution.

set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
CACHE_DIR="${REPO_ROOT}/var/t007-cache"
MODELS_DIR="${CACHE_DIR}/models"

PRISM_TAG="prism-b12335-2a9effa"
if ldconfig -p 2>/dev/null | grep -q 'libcudart\.so\.13'; then
  BACKEND_KIND="cuda13"
  PRISM_TARBALL="llama-prism-b12335-2a9effa-bin-linux-cuda-13.3-x64.tar.gz"
  PRISM_SHA256="d036d094772a0e9c43b8c83781363b656a527f02e79b61a698482bf33dbe9782"
elif ldconfig -p 2>/dev/null | grep -q 'libcudart\.so\.12'; then
  BACKEND_KIND="cuda12"
  PRISM_TARBALL="llama-prism-b12335-2a9effa-bin-linux-cuda-12.4-x64.tar.gz"
  PRISM_SHA256="18a43206c3b5eeb1424530402eb99a208488fd9620190a51064c77f0415b9725"
else
  BACKEND_KIND="vulkan"
  PRISM_TARBALL="llama-prism-b12335-2a9effa-bin-ubuntu-vulkan-x64.tar.gz"
  PRISM_SHA256="d541a4f4657e4a75e55186400448ac1f69d2a0b653e2bf1ef13cd411fa1abb4b"
fi

RUNTIME_DIR="${CACHE_DIR}/prism-b12335-${BACKEND_KIND}"
PRISM_URL="https://github.com/PrismML-Eng/llama.cpp/releases/download/${PRISM_TAG}/${PRISM_TARBALL}"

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

echo "[T-007] Selected GPU backend: ${BACKEND_KIND} (${PRISM_TARBALL})"
if [ ! -f "${CACHE_DIR}/${PRISM_TARBALL}" ]; then
  curl -fL --retry 3 -o "${CACHE_DIR}/${PRISM_TARBALL}.part" "$PRISM_URL"
  mv "${CACHE_DIR}/${PRISM_TARBALL}.part" "${CACHE_DIR}/${PRISM_TARBALL}"
fi
verify_sha256 "${CACHE_DIR}/${PRISM_TARBALL}" "$PRISM_SHA256"

if [ ! -f "${MODELS_DIR}/${MODEL_FILE}" ]; then
  curl -fL --retry 3 -o "${MODELS_DIR}/${MODEL_FILE}.part" "$MODEL_URL"
  mv "${MODELS_DIR}/${MODEL_FILE}.part" "${MODELS_DIR}/${MODEL_FILE}"
fi
verify_sha256 "${MODELS_DIR}/${MODEL_FILE}" "$MODEL_SHA256"

tar -xzf "${CACHE_DIR}/${PRISM_TARBALL}" -C "$RUNTIME_DIR"
LLAMA_SERVER=$(find "$RUNTIME_DIR" -type f -name 'llama-server' | head -n 1)
chmod +x "$LLAMA_SERVER"
LLAMA_LIB_DIR=$(dirname "$LLAMA_SERVER")

echo "[T-007] Enumerating compute devices:"
DEVICES_OUT=$(LD_LIBRARY_PATH="${LLAMA_LIB_DIR}:${LD_LIBRARY_PATH:-}" "$LLAMA_SERVER" --list-devices 2>&1 || true)
echo "$DEVICES_OUT"

DEVICE_ARG=""
RTX_DEV=$(printf '%s\n' "$DEVICES_OUT" | awk -F: '/RTX 4050/ {gsub(/^[ \t]+/, "", $1); print $1; exit}')
if [ -n "$RTX_DEV" ]; then
  echo "[T-007] Pinning inference explicitly to RTX 4050 device: ${RTX_DEV}"
  DEVICE_ARG="--device ${RTX_DEV}"
fi

echo "[T-007] GPU baseline before model load (note: mobile NVML power.draw counter may report bogus value; verify memory.used):"
nvidia-smi --query-gpu=name,memory.used,memory.free,temperature.gpu --format=csv

PORT=18081
# shellcheck disable=SC2086
LD_LIBRARY_PATH="${LLAMA_LIB_DIR}:${LD_LIBRARY_PATH:-}" \
  "$LLAMA_SERVER" \
  --host 127.0.0.1 \
  --port "$PORT" \
  --model "${MODELS_DIR}/${MODEL_FILE}" \
  $DEVICE_ARG \
  -ngl 99 \
  -c 4096 \
  -np 1 >"${CACHE_DIR}/llama-server.log" 2>&1 &
SERVER_PID=$!
trap 'kill "$SERVER_PID" 2>/dev/null || true' EXIT

echo "[T-007] Waiting for loopback llama-server health on 127.0.0.1:${PORT}..."
i=0
until curl -fsS "http://127.0.0.1:${PORT}/health" >/dev/null 2>&1; do
  if ! kill -0 "$SERVER_PID" 2>/dev/null; then
    echo "FATAL: llama-server exited during startup:" >&2
    cat "${CACHE_DIR}/llama-server.log" >&2
    exit 1
  fi
  i=$((i + 1))
  if [ "$i" -ge 60 ]; then
    echo "FATAL: llama-server did not become healthy within 60s" >&2
    tail -n 40 "${CACHE_DIR}/llama-server.log" >&2 || true
    exit 1
  fi
  sleep 1
done

echo "[T-007] GPU VRAM while model is resident on RTX 4050:"
nvidia-smi --query-gpu=name,memory.used,memory.free,temperature.gpu --format=csv

SMOKE_DIR=$(mktemp -d "${CACHE_DIR}/smoke-run-XXXXXX")
cd "$REPO_ROOT"
cargo build --workspace --bins

echo "[T-007] Running cold + 2 warm real end-to-end slices (production policy: allow_labeled_test_fake=false)..."
for pass in cold warm1 warm2; do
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

echo "[T-007] GPU VRAM after 3 verified completions:"
nvidia-smi --query-gpu=name,memory.used,memory.free,temperature.gpu --format=csv
