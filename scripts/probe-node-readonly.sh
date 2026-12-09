#!/bin/sh
# Read-only hardware, OS, thermal, and storage probe for CognitiveOS nodes.
# Safe to run unprivileged on Ubuntu 26.04 workstation or Raspberry Pi 4B.
# Redacts IP addresses, MAC addresses, and hardware serial numbers automatically.

set -eu

redact() {
  sed -E \
    -e 's/([0-9A-Fa-f]{2}:){5}[0-9A-Fa-f]{2}/[REDACTED_MAC]/g' \
    -e 's/([0-9]{1,3}\.){3}[0-9]{1,3}/[REDACTED_IPV4]/g' \
    -e 's/[Ss]erial[[:space:]]*:[[:space:]]*[0-9A-Za-z-]+/Serial: [REDACTED_SERIAL]/g'
}

section() {
  printf '\n=== %s ===\n' "$1"
}

section "TIMESTAMP_UTC"
date -u +"%Y-%m-%dT%H:%M:%SZ"

section "OS_RELEASE"
if [ -r /etc/os-release ]; then
  cat /etc/os-release
fi

section "KERNEL_AND_ARCH"
uname -srmo
if command -v ldd >/dev/null 2>&1; then
  ldd --version 2>&1 | head -n 1 || true
fi

section "CPU_AND_ISA"
if command -v lscpu >/dev/null 2>&1; then
  lscpu | redact
elif [ -r /proc/cpuinfo ]; then
  cat /proc/cpuinfo | redact
fi

section "MEMORY_AND_SWAP"
free -h || true
swapon --show 2>/dev/null || true
if [ -r /proc/sys/vm/swappiness ]; then
  printf 'vm.swappiness=%s\n' "$(cat /proc/sys/vm/swappiness)"
fi

section "BLOCK_STORAGE_AND_FILESYSTEMS"
if command -v lsblk >/dev/null 2>&1; then
  lsblk -o NAME,SIZE,TYPE,ROTA,TRAN,FSTYPE,MOUNTPOINTS 2>/dev/null | grep -v '^loop' || lsblk
fi
df -h -x squashfs -x tmpfs -x devtmpfs 2>/dev/null || df -h

section "CPU_GOVERNOR_AND_THERMALS"
for gov in /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor \
           /sys/devices/system/cpu/cpu0/cpufreq/energy_performance_preference; do
  if [ -r "$gov" ]; then
    printf '%s=%s\n' "$gov" "$(cat "$gov")"
  fi
done
for tz in /sys/class/thermal/thermal_zone*; do
  if [ -r "$tz/type" ] && [ -r "$tz/temp" ]; then
    printf '%s (%s): %s mC\n' "$(basename "$tz")" "$(cat "$tz/type")" "$(cat "$tz/temp")"
  fi
done

section "RASPBERRY_PI_CHECKS"
if [ -r /proc/device-tree/model ]; then
  printf 'device_tree_model='
  tr -d '\0' < /proc/device-tree/model
  printf '\n'
fi
if command -v vcgencmd >/dev/null 2>&1; then
  vcgencmd get_throttled 2>/dev/null || true
  vcgencmd measure_temp 2>/dev/null || true
  vcgencmd get_mem arm 2>/dev/null || true
  vcgencmd get_mem gpu 2>/dev/null || true
else
  echo "vcgencmd: not present (non-Pi or raspberrypi-utils not installed)"
fi

section "GPU_AND_SESSION"
printf 'XDG_SESSION_TYPE=%s\n' "${XDG_SESSION_TYPE:-unset}"
if command -v mokutil >/dev/null 2>&1; then
  mokutil --sb-state 2>&1 || true
fi
if command -v nvidia-smi >/dev/null 2>&1; then
  nvidia-smi --query-gpu=name,driver_version,memory.total,memory.used,power.draw,power.limit,temperature.gpu --format=csv
else
  echo "nvidia-smi: not present"
fi

section "NETWORK_LINK_STATES_REDACTED"
for iface in /sys/class/net/*; do
  [ -e "$iface" ] || continue
  printf '%s: operstate=%s\n' "$(basename "$iface")" "$(cat "$iface/operstate" 2>/dev/null || echo unknown)"
done

section "TOOLCHAIN_AVAILABILITY"
for tool in cc gcc clang rustc cargo git sqlite3 python3 bwrap tailscale wg llama-server llama-cli; do
  if command -v "$tool" >/dev/null 2>&1; then
    printf '%-14s : PRESENT (%s)\n' "$tool" "$(command -v "$tool")"
  else
    printf '%-14s : MISSING\n' "$tool"
  fi
done
