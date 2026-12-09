# MA0 — Model Dependency Audit & Installed Model Inventory (`00fe8e4`)

- **Date:** 2026-12-09
- **Audited Commit:** `00fe8e4` (`main`)

---

## 1. Production Capability Model-Dependency Matrix (`§2`)

| Capability | Classification | Operates in `no_llm` Mode? | Opportunity to Eliminate Unnecessary LLM Calls |
| --- | --- | --- | --- |
| **Durable Goal/Task Engine, Leases & Policy** | Fully Deterministic | **Yes** | Already 0 LLM calls |
| **Inbox, Reminders, Quiet Hours & DST** | Fully Deterministic | **Yes** | Already 0 LLM calls |
| **Scoped Memory FTS5 Retrieval & Temporal World Model** | Retrieval / Symbolic | **Yes** | Already 0 LLM calls |
| **Bounded PDF / DOCX / XLSX / MD / CSV Document QA** | Fully Deterministic | **Yes** | Already 0 LLM calls (`DEF-004`) |
| **Arithmetic, DAG Planning & Compositional Skill Validation** | Symbolic Reasoning | **Yes** | Already 0 LLM calls (`MC5`, `WM8`) |
| **Active Learned Skills (`ActiveLearnedSkill`)** | Procedural Intelligence | **Yes** | Already 0 LLM calls (`689.5×` speedup) |
| **Encrypted Backup / Restore & Staged Upgrade** | Fully Deterministic | **Yes** | Already 0 LLM calls |
| **Note Classification (`project`/`reminder`/`other`/`abstain`)** | **Unnecessarily LLM-Dependent (baseline)** | **Yes (via `MA4` Classical Naive Bayes!)** | Replace routine 4B/27B calls with verified Classical ML (`0` tokens, `< 50 µs`) + escalate only low-confidence/novel notes |
| **Dream Cycles (`DRM-02/03/05/06/07/10/11`)** | Fully Deterministic / Symbolic | **Yes** | Already 0 LLM calls |
| **Deep Dream Reflection (`DRM-04`) & Prompt Synthesis (`DI1`)** | LLM-Dependent | Graceful skip/defer | Optional executive accelerator when workstation available |
| **Source-Code Patch Synthesis (`DI8`)** | LLM-Dependent | Graceful skip/defer | Requires dedicated `9B+` coding model |

---

## 2. Verified Installed / Locked Model Inventory (`models.lock`, `§3`)

| Model ID | Quantization | Size | SHA-256 (first 16) | License | Hardware & Verified Status | Measured Strengths / Known Failures |
| --- | --- | ---: | --- | --- | --- | --- |
| `ternary-bonsai-2-4b-ptq1_0` | `PTQ1_0` | `905.6 MiB` | `56711263ec9a9ffe` | Apache-2.0 | Live CPU fallback `127.0.0.1:18083` (`~1.4 GiB` RAM, **`0 MiB` VRAM**) | **Strength:** `90%`–`100%` note classification with explicit defs; valid `DRM-04` JSON. **Failure:** `27.5%`–`36.7%` on terse prompt; echoed code in `DI8` Rust patching. |
| `ternary-bonsai-2-9b-ptq1_0` | `PTQ1_0` | `1,904.9 MiB` | `3561df7ac7d26a71` | Apache-2.0 | RTX 4050 Vulkan1 verified (`2,167 MiB` peak VRAM, `50.10 tok/s`) | **Strength:** Pareto winner (`100/100` schema, `45/60` golden, `0` OOM, `414 ms` median). |
| `bonsai-2.5-27b` (`PTQ1_0`) | `PTQ1_0` | Live `8080` | Live server | Apache-2.0 | Live RTX 4050 CUDA `127.0.0.1:8080` (`5,772 MiB` VRAM, `16.02 tok/s`) | **Strength:** Strongest single-turn reasoning (`17/20` golden). **Failure:** Hits CUDA graph OOM on sustained batches under `6 GiB` VRAM. |
| `ternary-bonsai-2-2b-ptq1_0` | `PTQ1_0` | `409.3 MiB` | `36061ad406df8a49` | Apache-2.0 | Pi 4B ARM64 candidate (untested on Pi) | Not yet downloaded; reserved for optional Pi-native System 1. |
| `qwen4-35b-a3b` (Strata `Compact`) | `Compact+Q4` | `23.01 GB` | Audited `T-066` | Upstream | **Blocked by hardware** (`12.29 GiB` VRAM / `23.01 GiB` RAM+VRAM needed) | Fails §6.3 reserve gate on `6 GiB` VRAM / `14 GiB` RAM. |
