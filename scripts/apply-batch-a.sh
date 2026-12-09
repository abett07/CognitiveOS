#!/bin/sh
# CognitiveOS Phase 1 — Owner-Approved Batch A Toolchain Installer
# Installs official Ubuntu 26.04.1 (resolute) build, SQLite, cross-compile, and core CLI packages.
# Zero third-party repositories, zero package removals.

set -eu

echo "[Batch A] Updating Ubuntu resolute package lists..."
sudo apt-get update

echo "[Batch A] Installing approved Rust, C/SQLite build, aarch64 cross-linker, and core tools..."
sudo apt-get install -y \
  build-essential \
  git \
  rustc \
  cargo \
  sqlite3 \
  libsqlite3-dev \
  libssl-dev \
  pkg-config \
  gcc-aarch64-linux-gnu \
  ripgrep \
  fd-find \
  just \
  hyperfine

echo "[Batch A] Verifying installed versions:"
rustc --version
cargo --version
gcc --version | head -n 1
aarch64-linux-gnu-gcc --version | head -n 1
sqlite3 --version
git --version
echo "[Batch A] Complete."
