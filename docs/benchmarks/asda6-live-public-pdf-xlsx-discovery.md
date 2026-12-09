# ASDA6 Benchmark — Live Public-Internet Skill Discovery, Isolated Chromium DOM & Independent Python OOXML Verification

- **Date:** 2026-12-09
- **Reproduce Command:** `cargo run --release --offline --example bench_asda6_live_public_discovery`
- **Source:** `examples/bench_asda6_live_public_discovery.rs`
- **Raw Evidence:** `var/audit-evolution/asda6-live-public-discovery.json`
- **Runtime LLM Calls / VRAM Overhead:** `0` LLM calls / `0 MiB` VRAM

## 1. Live Public HTTPS Research (DNS-Rebinding-Safe Pinned IP + OpenSSL TLS)

All requests enforced `https://` only, `--max-redirs 0`, pre-validated public DNS IPs pinned via `--connect-to`, zero cookies, and zero credentials:

| Public Endpoint | Resolved Public IP | HTTP Status | Bytes Read | Content SHA-256 (prefix) | Top Discovered Candidates |
|---|---|---:|---:|---|---|
| `https://crates.io/api/v1/crates?q=pdf+extract&per_page=5` | `151.101.66.137` | `200` | `5,292` | `c6bc25920a99...` | `pdfsink-rs` (`0.2.20`, `13,707` dl), `clark-pdf-extract`, `hygg-pdf-extract`, `ossuary-extract-pdf`, `anymd-pdf-extract` |
| `https://api.github.com/search/repositories?q=pdf+table+extract+rust&per_page=3` | `140.82.113.5` | `200` | `16,659` | `ff4dee842287...` | `dreamyoungs/trex`, `MartinsMessias/rasgapdf` (`AGPL-3.0`), `ismailocal/pdf-table-extractor` |

## 2. Live Isolated Headless Chromium DOM Capture

| Target URL | Resolved Public IP | Isolated Ephemeral Profile | Bytes Read | DOM SHA-256 (prefix) | Verified Content |
|---|---|---:|---:|---|---|
| `https://example.com/` | `172.66.147.243` | `true` (`--user-data-dir=<temp>`) | `2,375` | `eabafb95d6db...` | `Example Domain` present (`untrusted_content = true`) |

## 3. Candidate Selection, Independent Python OOXML Verification & SQLite Restart Durability

- **Selected Solution:** Local audited Poppler `/usr/bin/pdftotext` + pure-Rust OOXML builder (`cand-pdf-xlsx-v1`, `multipage_pdf_table_to_xlsx:1.0.0`, `requires_llm_at_runtime = false`, exact digest `37fec34b992d...`) — preferred over adding unvetted external crates or `AGPL-3.0` repositories.
- **Independent Verifier (`python3_stdlib_zipfile_xml`, independent of Rust writer/reader):**
  - **Primary 2-Page PDF -> XLSX:** `1` worksheet, `11` recovered cells (including `pdf:quarterly-report.pdf:pages=1-2`, `pi-4b-controller`, `32.1`, `7537`, `workstation-rtx4050`, `9800`), SHA-256 `3efb6d069f89...`.
  - **SQLite Restart Durability:** Persisted `CapabilityGapRecord` and `SkillAcquisitionRegistry` via `DurableStore::save_asda_registry`, dropped and reopened SQLite, verified exact digest `37fec34b992d...` survived restart.
  - **Unseen 2-Page PDF Offline Reuse (`0` LLM calls, `0` network calls):** `11` recovered cells (`pdf:unseen-bench.pdf:pages=1-2`, `NaiveBayes`, `Hybrid_NB_4B`, `3309`), SHA-256 `4fa61d8d6a02...`.
