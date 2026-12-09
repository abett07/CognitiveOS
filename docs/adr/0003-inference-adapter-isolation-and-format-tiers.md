# ADR 0003: Process-Isolated Local Inference Adapters and Verified Low-Bit Format Selection

- **Date:** 2026-12-08
- **Status:** Accepted

## Context
Live upstream verification on `2026-12-08` established:
- Workstation GPU is an RTX 4050 Mobile with **6141 MiB VRAM** (`63 W` cap, NVIDIA driver `620.73.04`, CUDA `13.5`), while Radeon 680M renders the Wayland desktop.
- `Bonsai 2` `Q2_0` (group-64) + Hadamard/sign-flip graph transforms are supported in mainline `llama.cpp >= b11556`, whereas `PTQ1_0` and `PQ2_0` require the PrismML `llama.cpp` fork (`prism-b12220-41c86f7`).
- `Ternary-Bonsai-2-9B` (`1.86 GiB` `PTQ1_0` / `2.38 GiB` `Q2_0`) and `Bonsai-8B-Q1_0` (`1.08 GiB`) fit comfortably inside 6141 MiB VRAM with KV cache headroom, while `Ternary-Bonsai-2.5-27B` (`5.58 GiB` `PTQ1_0`) cannot fit 100% in 6141 MiB VRAM once CUDA runtime and KV cache buffers are included.

## Decision
1. Isolate native inference runtimes (`llama.cpp`, PrismML fork, `bitnet.cpp`, optional `Magnitude`) behind the Rust `InferenceBackend` trait over loopback-only HTTP (`127.0.0.1`) or supervised subprocess stdio rather than FFI-linking unstable C++/CUDA ABIs into `cognitive-worker`.
2. Enforce `max_concurrent_inferences = 1` and `max_loaded_large_models = 1` on the workstation initially.
3. Gate test fakes via `InferenceBackend::is_test_fake() -> bool` and refuse unlabeled or accidental test-fake activation in non-test runtime profiles.

## Consequences
- An inference kernel crash or OOM kills only the isolated model server subprocess, never `cognitive-controller` or `cognitive-worker` state reconciliation.
- Backends (`llama.cpp` vs PrismML fork vs `bitnet.cpp`) can be benchmarked and swapped without modifying `cognition`, `policy`, or `memory`.
