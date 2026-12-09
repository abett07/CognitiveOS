#!/bin/sh
# CognitiveOS T-008 — Reproducible User-Space ARM64 Cross-Build for Raspberry Pi 4B
# Uses official SHA-256-verified Rust 1.93.1 (`rustc` + `rust-std-x86_64` + `rust-std-aarch64`)
# isolated inside `var/t008-toolchain/` with `aarch64-linux-gnu-gcc` (zero sudo, zero APT conflict).

set -eu

REPO_ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
CACHE_DIR="${REPO_ROOT}/var/t008-cache"
TOOLCHAIN_DIR="${REPO_ROOT}/var/t008-toolchain"

mkdir -p "$CACHE_DIR" "$TOOLCHAIN_DIR"

fetch_and_verify() {
  tarball=$1
  expected_sha=$2
  url="https://static.rust-lang.org/dist/${tarball}"
  dest="${CACHE_DIR}/${tarball}"
  if [ ! -f "$dest" ]; then
    echo "[T-008] Downloading ${tarball}..."
    curl -fL --retry 3 -o "${dest}.part" "$url"
    mv "${dest}.part" "$dest"
  fi
  actual_sha=$(sha256sum "$dest" | awk '{print $1}')
  if [ "$actual_sha" != "$expected_sha" ]; then
    echo "FATAL: SHA-256 mismatch for ${tarball} (expected ${expected_sha}, got ${actual_sha})" >&2
    exit 1
  fi
  echo "SHA-256 OK: ${dest} (${actual_sha})"
}

fetch_and_verify "rustc-1.93.1-x86_64-unknown-linux-gnu.tar.xz" \
  "b9db2636f5a101c4cdaf46a26f8a0c8e4b5767ecdb02ae9c7ccc3ead577732bc"
fetch_and_verify "rust-std-1.93.1-x86_64-unknown-linux-gnu.tar.xz" \
  "82c4e41268f1741e4eb68796aeb6ca5042406ae858dd56144155c4ef8d87d8b6"
fetch_and_verify "rust-std-1.93.1-aarch64-unknown-linux-gnu.tar.xz" \
  "56f2cd66ad7167dd6924ff095063ffddfe731812a1909b9200bb0ee21982fc47"

if [ ! -x "${TOOLCHAIN_DIR}/bin/rustc" ]; then
  TMP_EX=$(mktemp -d "${CACHE_DIR}/ex-XXXXXX")
  tar -xJf "${CACHE_DIR}/rustc-1.93.1-x86_64-unknown-linux-gnu.tar.xz" -C "$TMP_EX"
  tar -xJf "${CACHE_DIR}/rust-std-1.93.1-x86_64-unknown-linux-gnu.tar.xz" -C "$TMP_EX"
  tar -xJf "${CACHE_DIR}/rust-std-1.93.1-aarch64-unknown-linux-gnu.tar.xz" -C "$TMP_EX"

  cp -a "${TMP_EX}/rustc-1.93.1-x86_64-unknown-linux-gnu/rustc/." "$TOOLCHAIN_DIR/"
  cp -a "${TMP_EX}/rust-std-1.93.1-x86_64-unknown-linux-gnu/rust-std-x86_64-unknown-linux-gnu/lib/." "${TOOLCHAIN_DIR}/lib/"
  cp -a "${TMP_EX}/rust-std-1.93.1-aarch64-unknown-linux-gnu/rust-std-aarch64-unknown-linux-gnu/lib/." "${TOOLCHAIN_DIR}/lib/"
  rm -rf "$TMP_EX"
fi

cd "$REPO_ROOT"
echo "[T-008] Cross-compiling cognitive-controller and cogctl for aarch64-unknown-linux-gnu..."
RUSTC="${TOOLCHAIN_DIR}/bin/rustc" \
LD_LIBRARY_PATH="${TOOLCHAIN_DIR}/lib:${LD_LIBRARY_PATH:-}" \
CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc \
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
  cargo build --release --offline --target aarch64-unknown-linux-gnu -p cognitive-controller -p cognitive-cli

BIN_CTL="${REPO_ROOT}/target/aarch64-unknown-linux-gnu/release/cognitive-controller"
BIN_CLI="${REPO_ROOT}/target/aarch64-unknown-linux-gnu/release/cogctl"

file "$BIN_CTL" "$BIN_CLI"
echo "[T-008] Max GLIBC symbol versions in ARM64 cognitive-controller:"
aarch64-linux-gnu-objdump -T "$BIN_CTL" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -n 8
