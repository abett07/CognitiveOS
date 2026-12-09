# Phase 0 Hardware & Software Inventory

- **Audit timestamp:** 2026-12-08T18:53-06:00
- **Mode:** Strictly read-only discovery (zero system files, packages, services, or kernel parameters modified)
- **Privacy handling:** Host serial numbers, MAC addresses, IP addresses, Tailnet peer identities, and tokens redacted per §3 and §15.

---

## 1. Workstation Node (Observed Directly — Development Host & Target Workstation)

| Property | Observed Value | Evidence Command |
|---|---|---|
| Role | Development host **and** target workstation | Local read-only probe |
| Chassis / Model | Acer Nitro ANV15-41 | `uname -a`, `lspci -nnk` subsystem `1025:1758` |
| OS | Ubuntu 26.04.1 LTS (Resolute Raccoon), `VERSION_ID="26.04"` | `cat /etc/os-release` |
| Kernel | Linux `7.0.0-48-generic` `#48-Ubuntu SMP PREEMPT_DYNAMIC` `x86_64` | `uname -a` |
| CPU | AMD Ryzen 5 7535HS with Radeon Graphics (Zen 3+ Rembrandt, 6C / 12T, 416 MHz – 4605 MHz, 16 MiB L3) | `lscpu` |
| ISA Extensions | `avx`, `avx2`, `fma`, `bmi1`, `bmi2`, `aes`, `vaes`, `sha_ni`, `f16c`, `rdseed` (no AVX-512) | `lscpu` |
| Discrete GPU | NVIDIA GeForce RTX 4050 Max-Q / Mobile (`10de:28a1`, PCI `01:00.0`) | `lspci -nnk`, `nvidia-smi` |
| Discrete GPU VRAM & Power | **6141 MiB total VRAM** (`8 MiB` used at idle; `gnome-shell` uses `1 MiB`); **63 W power cap** (`12 W` idle @ `32°C`, P3 state) | `nvidia-smi` |
| NVIDIA Driver / CUDA | `nvidia-driver-620-open` (`620.73.04-0ubuntu0.26.04.1`), CUDA UMD `13.5` | `nvidia-smi`, `dpkg -l` |
| Integrated GPU | AMD Radeon 680M (`1002:1681`, PCI `75:00.0`, `amdgpu` driver driving desktop session) | `lspci -nnk` |
| System RAM | 16 GB physical (~14 GiB OS-visible after iGPU carve-out; `3.2 GiB` used, `11 GiB` available at baseline) | `free -h` |
| Swap / ZRAM | `/swap.img` file `4.0 GiB` (`0 B` used, `swappiness=60`); no ZRAM device active | `swapon --show`, `/proc/sys/vm/swappiness` |
| Primary NVMe (`nvme1n1`) | SK hynix BC501 NVMe (`238.5 GiB`): `p1` `1.0G` vfat `/boot/efi` (1% used); `p2` `233G` ext4 `/` (`15G` used, `207G` available, 7% used) | `lsblk`, `df -h`, `lspci` |
| Secondary NVMe (`nvme0n1`) | Samsung SSD 980 PRO (`476.9 GiB`): `p1` `477G` `ntfs` `/run/media/gypsy/Data` (`278M` used, 1% used) | `lsblk`, `df -h`, `lspci` |
| Filesystem Encryption | None detected (`ext4` on `nvme1n1p2`, `ntfs` on `nvme0n1p1`, no `crypt`/`luks` mapper) | `lsblk` |
| Secure Boot | **Disabled** (`SecureBoot disabled`) | `mokutil --sb-state` |
| Desktop & Session | GNOME 46+ on **Wayland** (`XDG_SESSION_TYPE=wayland`, `DESKTOP_SESSION=ubuntu`) | Env & `snap list` |
| Audio Stack | PipeWire + WirePlumber user units enabled (`snd_hda_intel`, `snd_pci_acp6x`) | `systemctl --user`, `lspci` |
| Network Interfaces | Wi-Fi 6 MediaTek MT7921 (`wlp4s0`, `mt7921e`, `up`), Gigabit Ethernet Realtek RTL8111/8168 (`enp3s0`, `r8169`, `down`), Tailscale (`tailscale0`, package `1.106.4` installed) | `lspci`, `/sys/class/net/*`, `dpkg -l` |
| Power / CPU Governor | `powersave` governor, EPP `balance_performance`, `power-profiles-daemon` set to `balanced` | `/sys/devices/system/cpu`, `powerprofilesctl` |

### 1.1 Ubuntu 26.04.1 Rust Coreutils, Security & Toolchain Baseline

- **System utility providers (§4):**
  - `/usr/bin/ls` -> `../lib/cargo/bin/coreutils/ls` (`rust-coreutils 0.10.0-1ubuntu2~26.04.1` via `coreutils-from-uutils`), while `gnu-coreutils 9.7-3ubuntu2.1` is retained alongside (`gnufold`, etc.).
  - `/usr/bin/sudo` -> `/etc/alternatives/sudo` -> `/usr/lib/cargo/bin/sudo` (`sudo-rs 0.2.13-0ubuntu1.3`), with `sudo 1.9.17p2-1ubuntu3.2` also present.
  - `/bin/sh` -> `dash` (POSIX shell preserved).
- **Sandboxing & Security Baseline:**
  - `apparmor.service` enabled; `bubblewrap 0.11.1-1ubuntu0.3` **already installed**.
- **Installed Browsers:**
  - `firefox 154.0-1` (Snap `rev 8763`); no Chromium or Google Chrome currently installed.
- **Missing Build & VCS Toolchain (Current Blocker for Local Compilation):**
  - `cc`, `gcc`, `clang`, `make`, `cmake`, `git`, `rustc`, `cargo`, `rustup`, `sqlite3`, `libsqlite3-dev`, `node`, `npm` are **not yet installed** on this fresh OS installation.
  - `/usr/bin/python3` (with stdlib `sqlite3` linked to SQLite `3.46.1`), `binutils` (`ld 2.46`), `libc6-dev` (`2.43`), `pkg-config`, `curl`, and `wget` **are** installed.

### 1.2 Installed Optional Services & Apps Audited (§4.1)

- **Absent already (lean install):** `libreoffice*`, `thunderbird*`, `rhythmbox`, `totem`, `shotwell`, `cheese`, `remmina`, `transmission*`, GNOME games, and `flatpak` are **not installed**.
- **Enabled services flagged for owner review (do not blind-purge):**
  - `ModemManager.service` (cellular modem daemon; unnecessary unless USB/WWAN modem is used)
  - `cups.service` / `cups-browsed.service` (network printer discovery & printing; keep if printing is used, otherwise disable units rather than purging `cups`, which APT simulates replacing with `legacy-printer-app`)
  - `avahi-daemon.service` (mDNS `.local` discovery; note: useful if discovering the Raspberry Pi via `<hostname>.local`, disable only if static WireGuard/Tailscale IPs are used)
  - `kdump-tools.service` (kernel crash dump reservation; **warning:** simulated `apt-get -s remove kdump-tools` marks `initramfs-tools-core` and `busybox-initramfs` auto-removable — never purge without `apt-mark manual initramfs-tools-core busybox-initramfs`)
  - `cloud-init*.service` (5 units enabled on desktop install)
  - `openvpn.service`, `rustdesk.service`, `sssd.service` (present and enabled; retain unless owner explicitly requests disabling; verify whether owner uses RustDesk or OpenVPN for remote access!)

---

## 2. Persistent Controller Node — Raspberry Pi 4B 8 GB (Observed Directly via Read-Only Tailscale SSH Probe)

- **Probe timestamp:** `2026-12-09T01:15:39Z` (`2026-12-08T19:15:39-06:00`)
- **Command:** `ssh pi@raspberrypi 'sh -s' < scripts/probe-node-readonly.sh` (strictly read-only, zero files written on Pi)
- **Tailscale RTT:** `32 ms` (verified via `tailscale ping -c 1 raspberrypi`)

| Property | Observed Value | Operational Implication |
|---|---|---|
| Hardware Model | **Raspberry Pi 4 Model B Rev 1.5** | Verified 8 GB variant (`arm=948M` low-mem report / `7.6 GiB` total OS RAM, `gpu=76M` split) |
| OS | **Debian GNU/Linux 13.6 (trixie)** (`ID=debian`, `VERSION_ID="13"`) | Official supported 64-bit Debian ARM64 distribution |
| Kernel & C Library | Linux `6.18.39+rpt-rpi-v8` `aarch64`; **Debian GLIBC `2.41`** (`2.41-12+rpt1+deb13u3`) | **Cross-link rule:** Workstation uses `glibc 2.43` (Ubuntu 26.04.1). Cross-compiled ARM64 binaries must link statically (`musl`) or target `<= glibc 2.41` (or compile natively/in a Debian 13 sysroot) to prevent `GLIBC_2.42/2.43 not found` errors. |
| CPU & ISA | ARM **Cortex-A72** (`r0p3`), 4 cores (`0-3`), `600 MHz – 1800 MHz`, flags: `fp asimd evtstrm crc32 cpuid` | 64-bit ARMv8-A + NEON (`asimd`) verified; no `dotprod`/`i8mm` on Cortex-A72 (select ARMv8.0-A + NEON kernels for `llama.cpp` / `bitnet.cpp`). |
| System RAM | **`7.6 GiB` total, `273 MiB` used, `7.4 GiB` available** (`363 MiB` buff/cache) | Exceptionally lean idle footprint (`< 300 MiB`); leaves `> 5.5 GiB` usable even with 2 GiB OS/controller headroom. |
| Swap / ZRAM | **`zram0` `2.0 GiB`** (`0 B` used, `vm.swappiness=60`); **zero SD card swap** | Ideal for SD longevity — do not enable file/partition swap on `mmcblk0`. |
| Storage Medium | **`mmcblk0` (`59.5 GiB` MMC / microSD card)**: `p1` `512M` vfat `/boot/firmware` (14% used); `p2` `59G` `ext4` `/` (`5.0G` used, **`51G` available**, 9% used) | **Confirmed microSD (`mmc`), not SSD:** enforce bounded SQLite WAL checkpoint cadence, bounded journald/log size, and scheduled online SQLite backups to workstation `ext4` NVMe. |
| Power & Thermals | **`throttled=0x0`** (zero under-voltage, zero current or historical thermal/power throttling); **`35.0°C`** (`34563 mC`); `ondemand` governor | Clean power delivery and cool idle baseline. Re-check `vcgencmd get_throttled` under sustained System 1 CPU inference load. |
| Network | `wlan0` (`up`), `eth0` (`down`), `tailscale0` (`tailscale` installed & connected), `docker0` (`down`) | Private WireGuard/Tailscale path active; bind CognitiveOS controller API only to `127.0.0.1` and authenticated private interface. |
| Installed Tools on Pi | `cc`/`gcc` (`/usr/bin/gcc`), `git`, `python3`, `tailscale` **present**; `rustc`, `cargo`, `sqlite3`, `bwrap`, `llama-server` **missing** | Controller binary can be deployed directly without installing a heavy Rust toolchain on the microSD card (or built cleanly via matching ABI). |
