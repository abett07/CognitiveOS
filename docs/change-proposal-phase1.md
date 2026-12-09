# Phase 1 System Change Proposal (Awaiting Owner Authorization)

Per §3, §4, and §20.4, **zero privileged system changes or package installations/removals have been executed**. Review and authorize the batches below individually.

---

## Batch A — Development & Cross-Compilation Toolchain (Required to Build & Execute Rust Slice)

### Purpose
The fresh Ubuntu 26.04.1 LTS workstation currently lacks a C compiler/linker (`gcc`/`cc`), `rustc`, `cargo`, `git`, and SQLite CLI/development headers (`libsqlite3-dev`), blocking `cargo test` for the §8.1 vertical slice and `aarch64` cross-compilation checks.

### Exact Command (Ubuntu Official `resolute` Repositories Only)
```sh
sudo apt-get update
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
```

### Simulated APT Effect (`apt-get -s install` verified on `2026-12-08`)
- **Source:** Official Ubuntu `26.04 / resolute`, `resolute-updates`, and `resolute-security` archives (zero third-party PPAs or remote `curl | sh` scripts).
- **Key Versions:** `rustc 1.93.1ubuntu1`, `cargo 1.93.1ubuntu1`, `git 1:2.53.0-1ubuntu1.2`, `sqlite3 / libsqlite3-dev 3.46.1-9ubuntu0.5`, `gcc-aarch64-linux-gnu 4:15.2.0-5ubuntu1`, `ripgrep 15.1.0-1ubuntu1`, `fd-find 10.3.0-2ubuntu1`, `just 1.45.0-1`, `hyperfine 1.19.0-2ubuntu1`.
- **Removals / Downgrades:** **0 packages removed, 0 essential packages altered.**
- **Note on `aarch64` Rust `std`:** Ubuntu's `rustc` package provides the host `x86_64-unknown-linux-gnu` standard library. If `aarch64-unknown-linux-gnu` cross-compilation also needs the Rust target `std` library, we can optionally add `rustup` (`1.27.1-8` from `resolute/universe`) in a second step.

### Rollback Command
```sh
sudo apt-get remove -y \
  build-essential git rustc cargo sqlite3 libsqlite3-dev libssl-dev \
  gcc-aarch64-linux-gnu ripgrep fd-find just hyperfine
```

---

## Batch B — Optional Service Slimming (§4.1 Audit Findings — Service Disable Only, NO Package Purges)

### Critical Safety Finding from `apt-get -s remove` Simulation
During Phase 0 read-only simulation on this machine:
1. `apt-get -s remove --purge kdump-tools` caused APT to mark **`initramfs-tools-core`, `initramfs-tools-bin`, `busybox-initramfs`, and `klibc-utils`** as *"automatically installed and no longer required"* — meaning a subsequent `apt autoremove` would **break boot initramfs generation**.
2. `apt-get -s remove --purge cups cups-daemon` caused APT to **install 3 replacement packages** (`legacy-printer-app`, `libpappl1t64`, `libpappl-retrofit1`).

### Proposed Safe Action (Optional, Only If Owner Confirms Hardware Is Unused)
**Reject package purges** for system daemons; disable only unneeded background systemd units so 100% of packages and initramfs dependencies remain intact and instantly reversible:

| Candidate Unit | Current State | Disable Only If... | Proposed Command | Instant Rollback |
|---|---|---|---|---|
| `ModemManager.service` | `enabled` | You do not use a cellular WWAN / USB SIM modem | `sudo systemctl disable --now ModemManager.service` | `sudo systemctl enable --now ModemManager.service` |
| `cups-browsed.service` | `enabled` | You do not rely on automatic LAN printer discovery | `sudo systemctl disable --now cups-browsed.service` | `sudo systemctl enable --now cups-browsed.service` |
| `cloud-init.service` `cloud-init-local.service` `cloud-init-main.service` `cloud-init-network.service` `cloud-config.service` `cloud-final.service` | `enabled` | Workstation is bare-metal (Acer Nitro ANV15-41), not a cloud VM | `sudo touch /etc/cloud/cloud-init.disabled` | `sudo rm -f /etc/cloud/cloud-init.disabled` |

**Explicitly preserved untouched:** GNOME/Wayland/Mutter, `nvidia-*`, `NetworkManager`, `tailscaled`, `apparmor`, `pipewire`/`wireplumber`, `bluetooth` (commonly needed for headsets/peripherals), `avahi-daemon` (helpful for initial `<pi>.local` discovery), `rustdesk` / `openvpn` / `sssd` (left untouched until owner confirms whether they are actively used).
