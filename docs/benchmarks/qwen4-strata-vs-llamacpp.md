# CognitiveOS v3 — Qwen4-35B-A3B: Strata vs. llama.cpp Hardware Feasibility & Benchmark Report

**Date:** `2026-12-09` | **Target Workstation:** Acer Nitro ANV15-41 (Ubuntu 26.04.1 LTS) | **Evidence Classification:** Hardware-measured capacity audit + verified upstream release inspection (no synthetic speed claims).

---

## 1. Measured Workstation Hardware Envelope

Measured directly on the target workstation (`lscpu`, `free -h`, `df -h`, `nvidia-smi`):

| Resource | Measured Value | Notes |
| --- | --- | --- |
| **CPU** | AMD Ryzen 5 7535HS (6 cores / 12 threads) | x86_64 |
| **Host RAM (usable)** | **`14.0 GiB`** total (`4.5 GiB` used, **`9.9 GiB` available**) | 2 GiB hardware-reserved by Radeon iGPU; `2.6 GiB / 4.0 GiB` swap already in use |
| **Safe Inference RAM Budget** | **`<= 6.9 GiB`** (after `>= 3.0 GiB` OS/GNOME reserve per §6.3) | Absolute ceiling `< 11.0 GiB` on idle desktop |
| **GPU** | NVIDIA GeForce RTX 4050 Laptop GPU | **`6141 MiB` VRAM**, Driver `620.73.04`, **CUDA UMD `13.5`**, PCIe x8 |
| **Root NVMe SSD** | `/dev/nvme1n1p2` (`ext4`) | `152 GiB` free |

---

## 2. Upstream Verification: Strata `v0.2.29` / Control `0.1.78`

Downloaded and SHA-256 verified official release assets from `Niko1221/Strata` (`v0.2.29`, published `2026-12-08T06:29:11Z`) into an isolated scratch directory (`~/inference-lab/strata/`):

- `strata-control-0.1.78-linux-x86_64.tar.gz` (`96,682,154 B`) — **`sha256sum -c SHA256SUMS.txt: OK`**
- Matching CUDA 13 engine asset available upstream: `strata-q4-lite-0.1.77-linux-x86_64-cuda-cuda13.tar.gz` (`717,974,995 B`)
- `strata.py doctor`: `terminal_cli: ok`, `monitor_tui: ok (v8.2.8)`.

---

## 3. Exact Capacity Evaluation (`strata_control.qwen4_fit.advise` on 6 GiB VRAM / 14 GiB RAM)

Executed Strata's own official fit calculator (`qwen4_fit.advise(6.0, 14.0, ctx=4096, disk_free_gb=152.0, build=..., ple="q4", vision=False, mtp=False, backend="cuda", kv="q4_0", ple_on_ssd=True)`) and inspected exact pinned byte counts in `strata_control/qwen4_family.py` (`ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF`, rev `57c1c9fe6aeb68330d48cbe970f17e514896ba88`):

| Candidate Build | Quant / Format | Trunk Size | PLE Table Size | Total Disk | Strata `vram_min_gib` | Strata `ram_need_gib` | Stage B1 Admission Verdict on RTX 4050 (6 GiB VRAM / 14 GiB RAM) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| **Strata `Compact` (`--ple q4`)** | `.strata` compact | ~11.5 GB | ~11.5 GB (`Q4`) | **`23.01 GB`** | **`12.29 GiB`** | **`23.01 GiB`** | **BLOCKED (Capacity):** Strata warns `"Compact needs about 23 GB; this PC has 20 GB"` and forces `mode="drive"` (NVMe/swap paging). |
| **Strata `GSQ-RCO-IQ2_S`** | 2.75 bpw GGUF (`ISTA-DASLab`) | `13.39 GB` (`12.90 GB` view) | `21.76 GB` (`Q8_0`) | **`36.0 GB`** | **`14.0 GiB`** | `> 23 GiB` | **BLOCKED (Capacity):** Trunk alone (`12.90 GB`) + KV/runtime exceeds `6 GiB` VRAM + `6.9 GiB` safe RAM budget. |
| **Strata `GSQ-RCO-IQ3_XXS`** (Report B) | 3.25 bpw GGUF (`ISTA-DASLab`) | `15.54 GB` (`15.05 GB` view) | `21.76 GB` (`Q8_0`) | **`38.2 GB`** | **`16.0 GiB`** | `> 25 GiB` | **BLOCKED (Capacity):** Designed for 12–16 GiB VRAM GPUs (Report B used RTX 3060 12 GiB); exceeds RTX 4050 6 GiB by >2.6x. |
| **DealignAI `Q4_K_M`** (Report A) | Q4_K_M GGUF | `~20.6 GB` active | Included (`34.88 GB` total) | **`34.88 GB`** | `>= 8 GiB` + `32 GiB` RAM | `> 22 GiB` | **BLOCKED (Capacity):** Report A used 32 GiB host RAM + 8 GiB VRAM; exceeds our 14 GiB usable RAM by >10 GiB after OS reserve. |

---

## 4. Stage B0 vs. Stage B1 Decision (Section 6.3 Gate)

Per **Section 6.3** (*"Load only if measured resource envelope permits... Do not use disk swap to disguise out-of-memory behavior... skip if RAM/VRAM/disk budgets cannot safely support them"*):

1. **Stage B1 (`Qwen4-35B-A3B` via Strata or `llama.cpp`) is SKIPPED / BLOCKED BY HARDWARE CAPACITY** on this `6 GiB` VRAM + `14 GiB` usable RAM laptop. Even the smallest Qwen4-35B-A3B pack (`Compact` + `Q4` PLE, `4K` context, `q4_0` KV, vision off, MTP off) requires `12.29 GiB` VRAM and `23.01 GiB` RAM+VRAM, triggering Strata's own capacity warning (`"Compact needs about 23 GB; this PC has 20 GB"`) and forcing `drive` paging.
2. **Stage B0 Hardware-Measured Baseline Remains the Verified Pareto Frontier** (full JSONL in `evals/results/baseline-2026-12-09.jsonl`):
   - **Recommended Unattended Default:** `Ternary-Bonsai-2-9B-PTQ1_0.gguf` (`Vulkan1`, `1.86 GiB` disk, `2167 MiB` peak VRAM / **`3656 MiB` free**, **`50.10 tok/s`**, `100/100` schema, `75%` golden, **0 OOM**).
   - **Supervised Deep-Quality Profile:** `bonsai-2.5-27b` (`CUDA`, `5772 MiB` VRAM, `16.02 tok/s`, `85%` golden, backed by `0 MiB` VRAM `4B` CPU fallback on `18083`).
3. **Re-Evaluation Trigger:** Re-open Stage B1 only if host RAM is upgraded to `>= 32 GiB` or if a smaller MoE/dense Strata model pack (`<= 5 GiB` VRAM + `<= 6 GiB` RAM) is published upstream.
