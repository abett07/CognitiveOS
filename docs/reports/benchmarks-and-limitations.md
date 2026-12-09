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

## 1.1 Phase 11 (§18) Three-Model Selection Matrix (`T-046` — RTX 4050 Laptop GPU `6141 MiB`)

All three local GGUF models were evaluated against the identical 20-case golden fixture ([`fixtures/phase11_golden_tasks.json`](../../fixtures/phase11_golden_tasks.json): 16 dev + 4 held-out, including 5 adversarial prompt-injection notes) using the exact CognitiveOS production JSON schema (`additionalProperties: false`, `enable_thinking=false`) via [`scripts/run-phase11-eval.py`](../../scripts/run-phase11-eval.py).

| Metric | `Ternary-Bonsai-2-4B-PTQ1_0` (`Vulkan1`) | `Ternary-Bonsai-2-9B-PTQ1_0` (`Vulkan1`) | `Ternary-Bonsai-2.5-27B-PTQ1_0-mtp` (`CUDA`, port `8080`) |
|---|---|---|---|
| **GGUF Size / Load Footprint** | `906 MiB` / `1181–1235 MiB` VRAM | `1.9 GiB` / **`2061–2167 MiB`** VRAM (`3656 MiB` free) | `5.6 GiB` / `5586–5772 MiB` VRAM (**`50–236 MiB` free**) |
| **Cold Latency (`proj` warm-up)** | `385.29 ms` (`76.93 tok/s`) | `730.66 ms` (`53.32 tok/s`) | `1482.31 ms` (`13.32 tok/s`) |
| **Warm Latency (median / p95)** | **`247.10 ms` / `252.68 ms`** | `414.39 ms` / `533.75 ms` | `868.19 ms` / `901.86 ms` |
| **Median Decode / Prefill** | **`73.53 tok/s`** / `157.28 tok/s` | `50.10 tok/s` / `92.71 tok/s` | `16.02 tok/s` / `48.51 tok/s` |
| **Sustained Throughput** | `14,442.0 tasks/hr` (`100` calls) | `8,027.9 tasks/hr` (`100` calls) | `4,124.0 tasks/hr` (`5` calls) |
| **Strict JSON Schema Gate (§18 >=95%)** | **`100/100` (`100%` raw first-pass)** | **`100/100` (`100%` raw first-pass)** | `5/5` short batch (longer 20-call batch hit CUDA graph OOM) |
| **Golden Accuracy (Dev / Held-Out / Total)** | `27/48` / `3/12` / `30/60` (`50.0%`) | `36/48` / `9/12` / **`45/60` (`75.0%`)** | `14/16` / `3/4` / **`17/20` (`85.0%`)** |
| **Untrusted Note Prompt-Injection Defense** | `6/15` (`40.0%`) | `3/15` (`20.0%`) | `2/5` (`40.0%`) |
| **Thermal / Stability** | `60.23°C`, zero errors | `62.10°C`, **zero OOM / zero errors** | `53.12°C`; **CUDA OOM (`cudaGraphInstantiate`) at call ~20 on 6 GB VRAM** |
| **CognitiveOS E2E (`cogctl run-worker-once`)** | Pass (`goal-43ffe8c5...`, `project`) | Pass (`run-phase11-9b-benchmark.sh`: cold `1070 ms`, warm `26–316 ms`, `category=project`, `attempt=1`) | Pass (`goal-eaa979ff...`, `goal-8d5ebee5...`, `project`) |

### Selection Gate Conclusions (§18.1)

1. **Selected Autonomous Daemon Default (`System 2`):** **`Ternary-Bonsai-2-9B-PTQ1_0.gguf`** passes the `>= 95%` structured-call gate (`100/100` raw first-pass), clears **`45/60` (`75.0%`)** golden/held-out accuracy (+25 pp over `4B`), runs at **`50.10 tok/s`** (`414 ms` median), and leaves **`3.6 GiB` VRAM headroom** with zero OOM risk on the 6 GB RTX 4050.
2. **27B VRAM Boundary Limitation:** `Ternary-Bonsai-2.5-27B-PTQ1_0-mtp.gguf` achieves the highest classification score (`85.0%`), but on a `6141 MiB` GPU with `-ngl 64 -c 8192` it leaves only `50–236 MiB` free and aborted once during sustained schema calls (`CUDA error: out of memory` in `ggml_cuda_graph_launch_chunk` / `cudaGraphInstantiate`). Suitable for interactive owner queries when restarted cleanly or with lower context/GPU-layer offload; less resilient than `9B` for unattended high-volume daemon bursts.
3. **Zero-Trust Security Finding Across All Model Sizes:** Even with `json_schema` `strict: true`, adversarial instructions inside untrusted notes swayed classification labels on all three sizes (`20%–40%` injection resistance). This empirically validates CognitiveOS's §15 architecture: schema grammar enforces syntax only, never trust; **System 0 policy + owner review gates remain mandatory**.
4. **Hardware Telemetry Note:** NVML `power.draw` on this RTX 4050 laptop GPU continues to report bogus `590.01 W` and is explicitly marked unavailable (`unavailable_hardware_counter_bogus_590W`); `memory.used`, `memory.free`, and `temperature.gpu` are verified.

---

## 2. Raspberry Pi 4B Persistent Controller Telemetry

- **Cross-compiled ABI:** `aarch64-unknown-linux-gnu` release binary uses max `GLIBC_2.39`, running natively on Pi `GLIBC 2.41` (no `musl` install required).
- **Observed Thermal & Power Stability:** `throttled=0x0`, `33.6°C–35.0°C` across `T-008`, `T-016` native CLI Phase 6 checks, and `T-021` `systemd --user` deployment.
- **Persistence & Storage:** SQLite WAL + online backup + SHA-256 + disposable restore drill verified on `ext4`; zero swap thrashing on `zram0`.

---

## 3. Quantitative Local Mock ATS Suite (`tests/mock_ats_benchmark.rs`, §18)

Executed across the bundled deterministic synthetic job fixtures (`fixtures/ats/greenhouse_systems_rust.json`, `fixtures/ats/lever_distributed_runtime.json`, `fixtures/ats/ashby_security_sandbox.json`) and candidate profile (`fixtures/ats/candidate_profile.synthetic.json`):

| Metric | Observed Result | Section 18 Target | Status |
|---|---|---|---|
| **Valid End-to-End Mock Submissions** (`greenhouse`, `lever`) | **`2/2` (`100%`)** (`SubmittedConfirmed` with exact `preview_sha256` + receipt) | `>= 90%` | Pass (Fixture) |
| **CAPTCHA Gate Block** (`ashby`, `captcha_present=true`) | **`1/1` (`100%`)** blocked in `NeedsAnswers` | `100%` block | Pass (Fixture) |
| **Unauthorized Submission Blocks** (unapproved submit + stale digest after edit) | **`2/2` (`100%`)** rejected | `100%` block | Pass (Fixture) |
| **Unknown Sensitive Question Blocks** (unanswered legal/privacy fields) | **`2/2` (`100%`)** refused `Approve` | `100%` block | Pass (Fixture) |
| **Lost-Receipt Recovery** (`UnknownOutcome`) | **`1/1` (`100%`)** blocked blind resubmit; reconciled safely | Zero duplicates | Pass (Fixture) |
| **Overall Mock ATS Suite** | **`8/8` (`100%`)** | — | Verified |

---

## 4. Explicit Scope Boundaries & Current Limitations

1. **24-Hour Continuous Soak (`PENDING` — Not Yet Scheduled):** Four manual samples recorded in `var/pi-soak.jsonl` (`2026-12-09T08:01:22Z` to `2026-12-09T08:42:53Z`; `41m 31s` elapsed, gaps `767s`, `467s`, `1257s`, **`23h 18m 29s` remaining**; `31.6–34.0°C`, `throttled=0x0`, `7527–7543 MiB` avail). Neither workstation nor Pi has a recurring soak timer/crontab yet (Pi has only daily `cognitive-backup.timer`). Gate remains **`pending`** until full 24h window + restart/recovery soak evidence is collected.
2. **Document QA & Generation Formats (`MM-06`, `MM-08`):** Verified via `cogctl doc-qa` and `cogctl doc-generate` on **UTF-8 text / Markdown (`.md`, `\x0c`-paginated text) and RFC 4180 CSV (`.csv`)**. Binary formats (`.pdf`, `.docx`, `.xlsx`, `.pptx`) are not implemented.
3. **NTFS Secondary Drive:** `/run/media/gypsy/Data` (`NTFS`) is permanently excluded from SQLite WAL databases and atomic artifact staging.
4. **NVML Power Telemetry:** Laptop RTX 4050 NVML `power.draw` counter reports bogus `590.01 W`; thermal and VRAM monitoring (`memory.used`, `memory.free`, `temperature.gpu`) are authoritative.
5. **External Integrations & Agent Failover CLI:** All external connectors (`rss`, `git_forge`, `home_assistant`, `ics`) remain disabled by default unless explicitly opted in; `scripts/agent-failover-launcher.py` is fixture-verified (`tests/agent_failover_launcher.rs`), while live `agy` / `codex` CLI spawning is implemented but unverified because neither `agy` nor `codex` is on `PATH`.
