# Hardware & Model Compatibility Matrix

- **Updated:** 2026-12-08
- **Scope:** Observed Acer Nitro ANV15-41 workstation (`RTX 4050 Mobile 6141 MiB @ 63W`, `Ryzen 5 7535HS`, `16 GB RAM`) and target Raspberry Pi 4B (`8 GB RAM`, pending probe).

---

## 1. Memory & Compute Envelope

| Node | Total Memory | Reserved Baseline | Available for CognitiveOS + Models | Constraint Notes |
|---|---|---|---|---|
| Workstation System RAM | 14.0 GiB OS-visible (16 GB physical, ~2 GiB iGPU carve-out) | 3.5 GiB (GNOME Wayland + Chromium/Firefox + OS buffers) | **~10.5 GiB** | Keep GPU concurrency = 1 and active large model count = 1. Avoid spilling active KV cache into `/swap.img`. |
| Workstation GPU VRAM | **6141 MiB** (RTX 4050 Mobile, 63 W cap) | ~600 MiB (CUDA runtime context, compute scratch buffers, minor display hooks) | **~5500 MiB** | AMD Radeon 680M handles Wayland desktop (`gnome-shell` uses only `1 MiB` on dGPU), maximizing usable RTX 4050 VRAM. |
| Pi 4B System RAM *(observed)* | **7.6 GiB** OS-visible (`273 MiB` used at idle, `7.4 GiB` available; `2.0 GiB zram0` swap) | 2.0 GiB (OS + `cognitive-controller` + SQLite page cache) | **~5.6 GiB** | Confirmed via `pi@raspberrypi` probe (`throttled=0x0`, `35.0°C`, `mmcblk0` `59.5 GiB` microSD with `51 GiB` free). Controller runs cleanly with System 1 disabled (`System 0` rules only) or bounded System 1 (`<= 2048` ctx). |

---

## 2. Model Candidate Compatibility & Fit Assessment

Sizes and SHA-256 digests below come from live HuggingFace LFS inspection (`2026-12-08`). File size is **packed disk size**, not total runtime memory.

| Tier | Candidate | Exact Artifact | Packed Size | Required Runtime | Fit on Target Hardware | Gate Status |
|---|---|---|---|---|---|---|
| System 1 (Pi) | Ternary Bonsai 2 2B | `Ternary-Bonsai-2-2B-Q2_0.gguf` / `PTQ1_0.gguf` | `546.7 MB` / `429.2 MB` | Mainline `llama.cpp >= b11556` (`Q2_0`) or PrismML fork (`PTQ1_0`) | Fits easily in 8 GB Pi RAM at `1024–2048` ctx | **Primary System 1 candidate** (test on Pi) |
| System 1 (Pi) | BitNet b1.58 2B4T | `ggml-model-i2_s.gguf` | `1187.8 MB` | `microsoft/BitNet` (`bitnet.cpp` ARM64 TL1) | Fits in 8 GB Pi RAM; verify TL1 conversion vs prebuilt `i2_s` | **Secondary System 1 candidate** |
| System 1/2 | Ternary Bonsai 2 4B | `Ternary-Bonsai-2-4B-Q2_0.gguf` / `PTQ1_0.gguf` | `1212.1 MB` / `949.5 MB` | Mainline `llama.cpp >= b11556` or PrismML fork | Fits completely in RTX 4050 VRAM (`< 2.2 GiB` w/ 4k–8k ctx) or Pi RAM | **Fast fallback / low-VRAM candidate** |
| System 2 (PC) | **Ternary Bonsai 2 9B** | `Ternary-Bonsai-2-9B-PTQ1_0.gguf` / `Q2_0.gguf` | `1997.5 MB` / `2556.6 MB` | PrismML `llama.cpp` (`prism-b12220+`, CUDA 13.x) or mainline `b11556+` (`Q2_0`) | **Full GPU fit** on 6141 MiB RTX 4050 with >2.5 GiB headroom for `4096–8192` ctx + buffers | **Primary System 2 candidate** |
| System 2 (PC) | Binary Bonsai 8B | `Bonsai-8B-Q1_0.gguf` | `1158.7 MB` | Mainline `llama.cpp` or PrismML fork (`Q1_0` CUDA) | **Full GPU fit** (~1.1 GiB weights); evaluate JSON/tool-call accuracy vs 9B ternary | **Challenger System 2 candidate** |
| System 2 (PC) | Conventional 4-bit 3B–8B Instruct GGUF | Standard `Q4_K_M` GGUF (2.0–4.9 GB) | `2.0–4.9 GB` | Mainline `llama.cpp` CUDA | Full GPU fit up to 7B/8B `Q4_K_M` at 4096 ctx | **Mandatory baseline & fallback** |
| System 2+ (PC) | Binary Bonsai 27B | `Bonsai-27B-Q1_0.gguf` | `3803.5 MB` | Mainline `llama.cpp` / PrismML fork (`Q1_0`) | Borderline full-GPU fit (`~3.54 GiB` weights + unquantized norms/head + KV cache ~5.0–5.8 GiB); test OOM carefully at 4096 ctx | **Advanced GPU candidate** |
| System 2+ (PC) | Ternary Bonsai 2.5 27B | `Ternary-Bonsai-2.5-27B-PTQ1_0.gguf` | `5993.8 MB` (`5.58 GiB`) | PrismML fork (`PTQ1_0` CUDA) | **Cannot fit 100% in 6141 MiB VRAM** with runtime buffers + KV cache; requires partial CPU/RAM offload (`-ngl`) | **Offload-only candidate** |
| System 3 (PC) | Qwen4 35B-A3B | Magnitude streamed package | Streamed | `magnitudedev/magnitude` | Requires secondary NVMe (`nvme0n1` Samsung 980 PRO if reformatted/mounted ext4, or `/` ext4) for expert streaming; watch SSD read amplification | **Optional Phase 11** |
| System 3 (PC) | Maple 20B-A1B (`maple-preview`) | 9x `.safetensors` | `~40.4 GB` | Unverified (no packed ternary GGUF published upstream) | **Incompatible out-of-the-box** with 16 GB RAM + 6 GB VRAM | **Disabled** |

---

## 3. Subsystem & Platform Compatibility Notes

1. **Secondary SSD (`nvme0n1p1` Samsung 980 PRO 477 GiB) is currently `ntfs` (`/run/media/gypsy/Data`):**
   - **Rule:** Never place SQLite databases, Unix domain sockets, or executable sandboxes on `ntfs` (lacks POSIX permissions, atomic link semantics, and reliable `fsync`/WAL locking). Keep all CognitiveOS databases, staging directories, and runtime binaries on ext4 (`/` on `nvme1n1p2`, `207 GiB` free). Only read-only model blobs or explicitly approved ext4 partitions may use `nvme0n1`.
2. **Wayland Desktop Interaction (Ubuntu 26.04 GNOME):**
   - `XDG_SESSION_TYPE=wayland` enforces client isolation. Global input synthesis and arbitrary window capture require user-consented `xdg-desktop-portal` (`ashpd` ScreenCast / RemoteDesktop) and AT-SPI (`atspi-rs`). Never downgrade the user to Xorg.
3. **Browser Automation Packaging:**
   - Default Firefox and Ubuntu's `chromium-browser` package are **Snaps** (`snapd` AppArmor confinement restricts `/tmp` and arbitrary dotfile paths). Browser profiles managed by `chromiumoxide` should live under an allowed user directory (e.g., `$HOME/.local/share/cognitive-os/browser-profiles/`) or use an officially packaged non-conflicting Chromium/Chrome `.deb` if Snap CDP socket restrictions block local automation in Phase 7.
4. **Cross-Compilation & ABI Compatibility (`x86_64` Workstation -> `aarch64` Pi 4B):**
   - **Live finding (`2026-12-08`):** Workstation Ubuntu 26.04.1 ships `glibc 2.43` and `rustc 1.93.1ubuntu1` (`x86_64` host `libstd` only; no `libstd-rust-dev:arm64` in default `amd64` APT index), whereas the Raspberry Pi 4B runs **Debian 13.6 (`trixie`) `aarch64` with `Debian GLIBC 2.41`** (`gcc` and `git` preinstalled on Pi).
   - **Deployment rule:** To deploy `cognitive-controller` onto the Pi without `GLIBC_2.42/2.43` runtime link failures and without installing heavy toolchains on the Pi's microSD card, install `rustup` (`apt install rustup` or user toolchain) with static target **`aarch64-unknown-linux-musl`** (`musl-tools`) — since our stack uses `rusqlite` (`bundled`) and `rustls` (zero OpenSSL C dependency), a static `musl` ARM64 binary links cleanly and runs portably on Debian 13 `aarch64`.
5. **Pi 4B Storage Endurance (`mmcblk0` microSD confirmed):**
   - `lsblk` on `pi@raspberrypi` confirmed `mmcblk0` (`59.5 GiB` microSD, `ext4` `/`, `51 GiB` free) with `zram0` (`2 GiB`) swap and zero SD swap. Minimize SD write amplification: keep bounded `wal_autocheckpoint`, cap journald logs, and stream periodic `DurableStore::backup_to_file` snapshots over Tailscale to the workstation's `ext4` NVMe.
