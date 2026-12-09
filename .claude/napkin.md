# CognitiveOS Repository Napkin (Verified Local Lessons)

Keep concise, empirically verified repository lessons here (§13.1). Retire stale entries.

1. **Ubuntu 26.04.1 `kdump-tools` / `cups` Purge Hazard (`2026-12-08`):**
   - *Symptom:* Running `apt-get -s remove --purge kdump-tools` on Ubuntu 26.04.1 LTS marks `initramfs-tools-core`, `initramfs-tools-bin`, `busybox-initramfs`, and `klibc-utils` as auto-removable; purging `cups` installs `legacy-printer-app`.
   - *Rule:* Never blind-purge system daemon packages during debloating. Disable unneeded units via `systemctl disable --now` (or `apt-mark manual initramfs-tools-core busybox-initramfs` first) and simulate `apt-get -s autoremove` separately.

2. **Secondary NVMe (`nvme0n1p1` `/run/media/gypsy/Data`) Is `ntfs` (`2026-12-08`):**
   - *Symptom:* Samsung 980 PRO 477 GiB partition is formatted `ntfs`, whereas `/` (`nvme1n1p2`, 207 GiB free) is `ext4`.
   - *Rule:* Never place SQLite WAL databases, tool sandboxes, or atomic hardlink/rename staging directories on `ntfs`. Enforce POSIX filesystem / same-mount staging under ext4 paths.

3. **PrismML Bonsai 2 Format Matrix (`2026-12-08`):**
   - *Rule:* Official group-64 `Q2_0` (type 42) + Hadamard transforms work in mainline `llama.cpp >= b11556`; `PTQ1_0` and `PQ2_0` (type 142) require `PrismML-Eng/llama.cpp` (`prism-b12220-41c86f7+`). `Ternary-Bonsai-2.5-27B-PTQ1_0.gguf` (`5.58 GiB` packed) exceeds 100% GPU residency on the 6141 MiB RTX 4050 Mobile once CUDA context and KV cache are allocated; use `Ternary-Bonsai-2-9B` (`1.86 GiB` `PTQ1_0` / `2.38 GiB` `Q2_0`) or `Bonsai-8B-Q1_0` (`1.08 GiB`) as primary full-GPU System 2 candidates.

4. **Pi 4B Confirmed `Debian 13.6 (glibc 2.41)` + `mmcblk0` MicroSD + Cortex-A72 ARMv8.0-A (`2026-12-08`):**
   - *Observed:* Target Pi (`pi@raspberrypi`) runs Debian 13.6 (`glibc 2.41`, kernel `6.18.39+rpt-rpi-v8`), Cortex-A72 (`fp asimd crc32` — NO `dotprod`/`i8mm`), `7.4 GiB` free RAM, `2G zram0`, and `59.5G mmcblk0` microSD (`throttled=0x0`, `35.0°C`).
   - *Rules:* (a) Ubuntu 26.04.1 workstation has `glibc 2.43`, so cross-compiled Pi binaries must either link statically (`aarch64-unknown-linux-musl`) or avoid `>2.41` glibc symbols; (b) when compiling native ARM inference kernels (`llama.cpp`/`bitnet.cpp`) for Pi 4B, target `-mcpu=cortex-a72` (do not emit ARMv8.2 `dotprod` instructions); (c) minimize microSD write amplification.
