# Reference Verification & Package Research (`2026-12-08`)

Checked live from the Ubuntu 26.04.1 LTS development workstation on **2026-12-08** against Ubuntu `resolute` APT indices, GitHub REST metadata, raw repository documentation, and HuggingFace Hub `?blobs=true` metadata.

---

## 1. Upstream Reference Index Verification (R1–R22)

| Ref | Upstream Target | Checked Status (`2026-12-08`) | License | Verified Revision / Key Evidence & Caveats |
|---|---|---|---|---|
| R1 | Ubuntu 26.04.1 release announcement | HTTP 200 | CC-BY-SA | Live host runs `Ubuntu 26.04.1 LTS (Resolute Raccoon)` on Linux `7.0.0-48-generic`. |
| R2 | Ubuntu 26.04 LTS release notes | HTTP 200 | CC-BY-SA | Confirmed `resolute` archive structure and HWE/kernel 7.0 integration. |
| R3 | Ubuntu `sudo-rs` / `uutils` docs | HTTP 200 | Docs | Confirmed on live host: `/etc/alternatives/sudo -> /usr/lib/cargo/bin/sudo` (`sudo-rs 0.2.13-0ubuntu1.3`) and `/usr/bin/ls -> ../lib/cargo/bin/coreutils/ls` (`rust-coreutils 0.10.0-1ubuntu2~26.04.1`), with `gnu-coreutils 9.7` also installed. |
| R4 | Ubuntu Raspberry Pi ARM64 docs | HTTP 200 | Docs | ARM64 supported on Pi 4B 8 GB; actual OS on owner's Pi still pending `scripts/probe-node-readonly.sh`. |
| R5 | `microsoft/BitNet` (`bitnet.cpp`) | Active repo (pushed `2026-07-27`) | MIT | Native ARM64 (`TL1`) and x86 (`TL2`) low-bit CPU kernels; isolate via subprocess adapter. |
| R6 | `microsoft/bitnet-b1.58-2B-4T-gguf` | Verified HF rev `a1f2f1c76581` | MIT | File `ggml-model-i2_s.gguf`, `1,187,801,280` bytes (~1.11 GiB), SHA-256 `4221b252fdd5fd25e15847adfeb5ee88886506ba50b8a34548374492884c2162`. Note: verify `bitnet.cpp` `i2_s` runtime compatibility on ARM64 vs `TL1` conversion script. |
| R7 | `prism-ml` HuggingFace catalog | Verified 15+ repos | Apache-2.0 | Includes `Ternary-Bonsai-2-{2B,4B,9B,27B}-gguf`, `Ternary-Bonsai-2.5-27B-GGUF`, `Bonsai-{8B,27B}-gguf`. Note: spec mentions `Ternary Bonsai 1.7B`, while current PrismML catalog publishes **`Ternary-Bonsai-2-2B-gguf`** as the small ternary model — recorded as verified substitution. |
| R8 | `PrismML-Eng/Bonsai-demo` (`MODEL-FORMATS.md`, `BACKEND-SUPPORT.md`) | Active (pushed `2026-12-09Z`) | Apache-2.0 | **Critical finding:** Demo pins `prism-b12220-41c86f7`. `Bonsai 2` official group-64 `Q2_0` (type 42) + Hadamard/sign-flip graph transforms merged into **mainline `llama.cpp` `b11556+`**. `PQ2_0` (type 142, group-128) and `PTQ1_0` require the **PrismML fork**. Old pre-v7 group-128 `Q2_0` files are deprecated. |
| R9 | `prism-ml/Ternary-Bonsai-2.5-27B-GGUF` | Verified HF rev `28a7093cc25b` | Apache-2.0 | `PTQ1_0.gguf` is `5,993,834,848` bytes (~5.58 GiB); `PTQ1_0-mtp.gguf` is `6,232,818,944` bytes (~5.80 GiB); `Q2_0.gguf` is `7,673,194,848` bytes (~7.15 GiB). None can fit 100% on a 6141 MiB RTX 4050 once CUDA context + KV cache + desktop reserve are added; partial CPU layer offload (`-ngl`) is mandatory if evaluated. |
| R10 | `PrismML-Eng/llama.cpp` & `ggml-org/llama.cpp` | Both active (`2026-12-08/09`) | MIT | Mainline `llama.cpp` (`b11556+`) handles conventional GGUF, `Q1_0` binary Bonsai, and `Bonsai 2` `Q2_0`. PrismML fork (`branch=prism`, pin `prism-b12220-41c86f7`) adds `PTQ1_0` and `PQ2_0` CUDA/CPU kernels. |
| R11 | `magnitudedev/magnitude` & `qwen4-35b-a3b` | Repo active (`2026-12-09Z`), HTTP 200 | Apache-2.0 | Optional System 3 expert-streaming backend. Disabled by default until System 2 baseline and NVMe wear/read benchmarks justify evaluation. |
| R12 | `EricLBuehler/mistral.rs` & `huggingface/candle` | Active (`2026-12-04` / `12-07`) | MIT / Apache-2.0 | Suitable for standard quantized models / local embeddings; do **not** assume PrismML `PTQ1_0`/`PQ2_0` or Bonsai 2 Hadamard transforms work there. |
| R13 | `deepgrove/maple-preview` | Verified HF rev `ac1ddd79d2b5` | MIT | **Caution:** Ships 9 `.safetensors` shards totaling ~40.4 GB (no packed ternary GGUF present in repo). Exceeds 16 GB workstation RAM + 6 GB VRAM without verified custom quantization/runtime; marked `experimental_disabled`. |
| R14 | `storytold/craft-anything` | Active (pushed `2026-12-08`) | Apache-2.0 | Clean-room rules verified in `AGENTS.md` (external text treated strictly as data, operator approval required before irreversible actions). |
| R15 | `modelcontextprotocol/rust-sdk` (`rmcp`) | Active (`v3.12.1`, pushed `2026-12-09Z`) | Apache-2.0 | `Cargo.toml` specifies `edition = "2024"`, `rust-version = "1.88"`, `license = "Apache-2.0"`. Ubuntu 26.04 ships `rustc 1.93.1`, meeting MSRV. |
| R16 | `block/goose` -> **`aaif-goose/goose`**; `anomalyco/opencode` | Both active (`2026-12-08/09`) | Apache-2.0 / MIT | **Ownership note:** `block/goose` transferred to Linux Foundation / AAIF org **`aaif-goose/goose`** (Apache-2.0). Select at most one optional coding harness in Phase 10. |
| R18 | `asg017/sqlite-vec` | Repo reachable (last push `2026-05-18`) | Apache-2.0 / MIT | Keep optional behind SQLite FTS5 lexical baseline (§7, §18.1). |
| R19 | `chromiumoxide`, `odilia-app/atspi`, `bilelmoussaoui/ashpd` | All reachable (`atspi`/`ashpd` Dec 2026; `chromiumoxide` Apr 2026) | Apache-2.0 / MIT | Note: Ubuntu 26.04 `chromium-browser` APT package is a Snap wrapper (`2:1snap1-0ubuntu4`); verify CDP profile isolation and snap confinement when implementing Phase 7. |
| R20 | Tsenta (`tsenta.com`) | HTTP 200 | Proprietary (public observation only) | Clean-room behavioral inspiration only; zero proprietary code, assets, or private endpoints permitted. |

---

## 2. Ubuntu 26.04.1 (`resolute`) Package Availability Matrix

Verified via `apt-cache policy` on `2026-12-08`:

| Package | Repository | Candidate Version | Status on Host | Role / Notes |
|---|---|---|---|---|
| `rustc` | `resolute/main` | `1.93.1ubuntu1` | Not installed | Meets `edition = "2024"` and `rmcp` MSRV (`1.88`) without external curl installer |
| `cargo` | `resolute/main` | `1.93.1ubuntu1` | Not installed | Official Ubuntu main archive build tool |
| `rustup` | `resolute/universe` | `1.27.1-8` | Not installed | Optional if `aarch64-unknown-linux-gnu` rust-std target is needed (`rust-std` cross check) |
| `build-essential` | `resolute-updates/main` | `12.12ubuntu2.26.04.2` | Not installed | Required C compiler (`gcc-15`/`16`) and `make` for Rust linking |
| `gcc-aarch64-linux-gnu` | `resolute/main` | `4:15.2.0-5ubuntu1` | Not installed | Required C cross-linker for Raspberry Pi 4B (`aarch64`) builds |
| `git` | `resolute-updates/main` | `1:2.53.0-1ubuntu1.2` | Not installed | Required VCS |
| `sqlite3` / `libsqlite3-dev` | `resolute-updates/main` | `3.46.1-9ubuntu0.5` | `libsqlite3-0` installed; CLI/dev missing | FTS5 enabled in system SQLite `3.46.1` |
| `libssl-dev` | `resolute-updates/main` | `3.5.5-1ubuntu3.8` | Not installed | Needed only if native TLS crates are pulled; prefer `rustls` |
| `pkg-config` | `resolute/main` | `2.5.1-4` | **Installed** | Build discovery |
| `bubblewrap` | `resolute-updates/main` | `0.11.1-1ubuntu0.3` | **Installed** | Unprivileged user-namespace tool sandboxing (§7, §11) |
| `tailscale` | `pkgs.tailscale.com` | `1.106.4` | **Installed** | Authenticated WireGuard-based private mesh option (§10) |
| `wireguard-tools` | `resolute/main` | `1.0.20250521-1ubuntu1` | Not installed | Native kernel WireGuard tooling option |
| `ripgrep` | `resolute/universe` | `15.1.0-1ubuntu1` | Not installed | §4.2 Core tool |
| `fd-find` | `resolute/universe` | `10.3.0-2ubuntu1` | Not installed | §4.2 Core tool (binary `/usr/bin/fdfind`) |
| `bat` / `eza` | `resolute/universe` | `0.25.0-5ubuntu1` / `0.23.4-1ubuntu1` | Not installed | §4.2 Core human inspection tools |
| `just` / `hyperfine` | `resolute/universe` | `1.45.0-1` / `1.19.0-2ubuntu1` | Not installed | §4.2 Core task runner and benchmark tool |
| `watchexec-cli` / `watchexec` | *Not in `resolute` APT* | N/A | Unavailable via APT | **Substitution:** Use Rust `notify` crate directly inside `cognitive-os` for debounced file events; skip external `watchexec` binary until needed. |
| `systemd-zram-generator` | `resolute/universe` | `1.2.1-2` | Not installed | Preferred systemd-native ZRAM option over legacy `zram-tools` if swap tuning is benchmarked later |
