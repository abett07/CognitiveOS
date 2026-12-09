# CognitiveOS v3 — Observed Benchmarks & Hardware Limitations Report

- **Generated:** 2026-12-09 (§18, §19 Phase 12 Release Artifact)
- **Hardware under test:**
  - **Workstation (`Acer Nitro ANV15-41`):** AMD Ryzen 5 7535HS, 16 GB RAM, NVIDIA GeForce RTX 4050 Laptop GPU (`6141 MiB` VRAM), Ubuntu 26.04.1 LTS (`ext4` root SSD, `NTFS` secondary NVMe excluded from SQLite WAL).
  - **Persistent Controller (`Raspberry Pi 4B Rev 1.5`):** BCM2711 Cortex-A72 4C `aarch64`, 8 GB RAM (`2 GiB zram0`, zero SD swap), Debian GNU/Linux 13.6 (`trixie`), `glibc 2.41`, `59.5 GiB mmcblk0` `ext4`.

---

## 1. Inference Benchmarks (Real Model Weights, Observed Outputs)

### A. Workstation RTX 4050 — Light Executive (`Ternary-Bonsai-2-4B-PTQ1_0.gguf`, `T-007`)
- **Backend:** `PrismML-Eng/llama.cpp` `prism-b12335-2a9effa` (`Vulkan1`, strict production JSON schema + `enable_thinking=false`).
- **Observed VRAM:** `10 MiB` baseline -> `1181 MiB` resident -> `1235 MiB` peak (`4588 MiB` free).
- **Latency & Throughput:**
  - Cold end-to-end CognitiveOS pipeline: `537 ms` (`346.85 tok/s` prefill).
  - Warm runs: `223 ms` and `224 ms` (`74.75–77.04 tok/s` decode).
- **Verified Output:** `goal-43ffe8c5c5a826c2`, `category="project"`, `is_test_fake=false`.

### B. Workstation RTX 4050 — Heavy Executive (`Ternary-Bonsai-2.5-27B-PTQ1_0-mtp.gguf`, `port 8080`, A/B vs `#218`)
- **Config:** `-ngl 64 -fa on -np 1 -c 8192 -ctk q4_0 -ctv q4_0 -ot '^output.weight=CPU' --reasoning-budget 2048`.

| Binary | Decode Run 1 | Decode Run 2 | Decode Run 3 | Mean Decode | Prefill | Coding Quality | Outcome |
|---|---|---|---|---|---|---|---|
| `/home/gypsy/Bonsai-demo/bin/cuda/llama-server` | `15.03 tok/s` | `16.40 tok/s` | `16.48 tok/s` | **`15.97 tok/s`** | `89.38–97.41 tok/s` | **3/3 executable Python pass** + CognitiveOS JSON Pass | **Kept active on `8080`** |
| `#218` (`sudoingX/...-285542d`) | `3.91 tok/s` | `4.11 tok/s` | `4.33 tok/s` | `4.12 tok/s` | `25.68–30.55 tok/s` | `merge_intervals` passed (`4.34 tok/s`); stopped early | **Rejected (~3.9x slower)** |

- **Root Cause of `#218` Regression:** Logged `resolve_fused_ops: layer 0 is assigned to device CPU` on Bonsai 2.5's hybrid Gated Delta Net, pushing layer-0 computation onto CPU.
- **Live Two-Node Daemon E2E (`T-022`):** `bonsai-2.5-27b` on `8080` completed Tailscale-queued `goal-eaa979ff6c7496d2` in `attempt_count=1` (`category="project"`).

---

## 2. Raspberry Pi 4B Persistent Controller Telemetry

- **Cross-compiled ABI:** `aarch64-unknown-linux-gnu` release binary uses max `GLIBC_2.39`, running natively on Pi `GLIBC 2.41` (no `musl` install required).
- **Observed Thermal & Power Stability:** `throttled=0x0`, `33.6°C–35.0°C` across `T-008`, `T-016` native CLI Phase 6 checks, and `T-021` `systemd --user` deployment.
- **Persistence & Storage:** SQLite WAL + online backup + SHA-256 + disposable restore drill verified on `ext4`; zero swap thrashing on `zram0`.

---

## 3. Explicit Scope Boundaries & Current Limitations

1. **`Ternary-Bonsai-2-9B-PTQ1_0.gguf` Benchmark Deferred:** Weights are downloaded and SHA-256 verified in `var/t007-cache/models/`, but running the GPU benchmark is deferred until the active `27B` server (`5586 MiB` VRAM) is paused.
2. **24-Hour Continuous Soak:** Live `systemd --user` services on both nodes are active and `scripts/collect-pi-soak-sample.sh` records live samples; full 24-hour multi-sample soak duration remains time-bounded.
3. **NTFS Secondary Drive:** `/run/media/gypsy/Data` (`NTFS`) is permanently excluded from SQLite WAL databases and atomic artifact staging.
4. **NVML Power Telemetry:** Laptop RTX 4050 NVML `power.draw` counter reports bogus `590.01 W`; thermal and VRAM monitoring (`memory.used`, `memory.free`, `temperature.gpu`) are authoritative.
5. **Headless Chromium CDP:** Career ATS flow is verified over local HTML + RFC 7578 multipart HTTP (`T-014`); live `chromiumoxide` browser driving awaits optional `chromium-browser` package install.
