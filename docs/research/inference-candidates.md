# CognitiveOS — Local Inference Backend & Model Research Matrix

- **Last updated:** 2026-12-09
- **Hardware under evaluation:**
  - **Workstation:** AMD Ryzen 5 7535HS, 16 GB RAM, NVIDIA RTX 4050 Laptop GPU (`6141 MiB` VRAM), Ubuntu 26.04.1 LTS (`ext4`).
  - **Controller:** Raspberry Pi 4B 8 GB ARM64 (`BCM2711`), Debian 13.6 (`trixie`), `glibc 2.41`.
- **Evidence Policy:** Community reports are labeled **`external_community_report` (unverified)** and are never blended with observed CognitiveOS measurements.

## 1. Candidate Backends Matrix

| Backend | Evaluation Role | License / Architecture | Current CognitiveOS Status | Observed / Documented Notes |
|---|---|---|---|---|
| **llama.cpp (CUDA / Vulkan / CPU)** | Primary GGUF baseline, CUDA/Vulkan offload, CPU fallback | MIT; x86_64 CUDA/Vulkan + ARM64 NEON | **`live`** | Active on port `8080` (`bonsai-2.5-27b` CUDA) and `18083` (`4B` CPU `--device none`). Supports `json_schema` + `enable_thinking=false`. |
| **PrismML / Bonsai (`llama.cpp` fork)** | Packed ternary (`PTQ1_0`) & binary (`Q1_0`) kernels | Apache-2.0 / MIT | **`live` (4B/9B Vulkan, 27B CUDA)** | `9B PTQ1_0` Vulkan1: `50.10 tok/s`, `100/100` schema, `2167 MiB` VRAM. Note: `#218` CUDA build regressed 3.9× on Bonsai 2.5 hybrid layer-0 CPU fallback. |
| **Strata (`Niko1221/Strata`)** | High-priority experimental Qwen4 MoE challenger (elastic KV + GSQ-RCO) | Verify release `0.2.29` / engine `0.1.77` license & CUDA sm89 support | **`owner-deferred` (not installed)** | External community report claims high tok/s on RTX 3060 12 GB (`IQ3_XXS`); upstream issues `#8750` (8 GB KV-growth failure) & `#7920` (parallel-slot cache contention) require strict memory guards on our 6 GB RTX 4050. |
| **bitnet.cpp / Microsoft BitNet** | Pi 4B ARM64 1.58-bit (`i2_s` / `TL1`) candidate | MIT | **`owner-deferred` (candidate in `models.lock`)** | Compare against deterministic System 0 rules before adopting on Pi. |
| **Magnitude** | Optional expert-streaming MoE candidate | Verify upstream | **`owner-deferred`** | Evaluate SSD I/O & stall latency only if Strata/llama.cpp MoE fits memory envelope. |
| **mistral.rs / Candle** | Rust-native inference candidates | MIT/Apache-2.0 | **`owner-deferred`** | Revisit when GGUF/ternary kernel parity matches `llama.cpp`. |
| **ONNX Runtime** | Small deterministic classifiers / embeddings | MIT | **`owner-deferred`** | Candidate for lightweight local embeddings/reranking if FTS5 misses are documented. |
| **TensorRT-LLM / ExLlamaV2/V3** | Optional CUDA candidates | Apache-2.0 / MIT | **`owner-deferred`** | High build/VRAM overhead on 6 GB laptop GPU; low priority vs GGUF/GSQ-RCO. |
| **Basalt NVFP4** | Community-mentioned NVFP4 candidate | Verify upstream & Ada `sm_89` vs Blackwell `sm_100` support | **`unverified_external_lead`** | RTX 4050 is Ada Lovelace (`sm_89`), not Blackwell; do not assume native hardware FP4 acceleration. |

---

## 2. Qwen4-35B-A3B Adaptation Plan for RTX 4050 6 GB + 16 GB RAM

**Important:** Community reports on RTX 5060 8 GB + 32 GB RAM (`Q4_K_M`, 128K context) and RTX 3060 12 GB + 16 GB RAM (`Strata` `IQ3_XXS`, 256K context) are **unverified external reports** on hardware with `2×` RAM or `2×` VRAM compared to our workstation. Never default to 128K/256K or `Q4_K_M` blindly.

| Stage | Configuration | Resource Guard & Exit Gate |
|---|---|---|
| **B0 (Complete)** | `Ternary-Bonsai-2-4B/9B-PTQ1_0` (`Vulkan1`, `4K` ctx) + `4B` CPU fallback (`18083`) | **Verified:** `100/100` schema, `3.6 GiB` free VRAM (`9B`), `0 MiB` VRAM (`4B` CPU), `639.8 ms` failover. |
| **B1 (Owner-Gated)** | `Strata` pinned release with lower-bit `GSQ-RCO IQ2_S` (2.75-bit) first, then `IQ3_XXS` (3.25-bit), `2K–4K` context, `--vision off`, no drafting | Require `>= 3 GiB` free host RAM & `>= 512 MiB` free VRAM reserve; abort on swap thrash or `#8750`-style KV allocation failure. |
| **B2 (Owner-Gated)** | Same-quantization GGUF on pinned `llama.cpp` (`--load-mode mmap --lazy-mode on` vs off) | Identical prompts, tokenizer, template, `3` reps; measure page faults, SSD read MB/s, TTFT, sustained decode. |
| **B3–B4 (Owner-Gated)** | Fixed vs elastic KV (`q4_0`), context ladder `4K -> 8K -> 16K -> 32K` | Must pass filled-context retrieval + tool schema at every rung before stepping up; never enable `mlock` beyond free RAM. |
| **B5–B6 (Owner-Gated)** | MTP/DFlash2 ablation vs pure decode; skip `Q4_K_M` if active weights exceed safe combined RAM/VRAM budget | Keep only Pareto improvements that preserve desktop responsiveness and `>= 95%` schema gate. |
