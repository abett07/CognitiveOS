# Third-Party Licenses & Upstream Inventory

This manifest tracks direct Rust crate dependencies and verified optional runtime/model candidates referenced by CognitiveOS. Exact crate versions and checksums are locked in `Cargo.lock` once `cargo generate-lockfile` executes on the authorized build host.

## 1. Core Rust Dependencies (`Cargo.toml`)

| Crate | Expected License | Role |
|---|---|---|
| `serde`, `serde_json` | MIT OR Apache-2.0 | Typed contract serialization and strict schema parsing |
| `rusqlite` | MIT | Authoritative SQLite WAL persistence and FTS5 lexical retrieval |
| `sha2`, `hex` | MIT OR Apache-2.0 | Deterministic SHA-256 digests for requests, approvals, and artifacts |
| `thiserror`, `anyhow` | MIT OR Apache-2.0 | Typed library errors and CLI/binary boundary diagnostics |
| `clap` | MIT OR Apache-2.0 | Operator CLI (`cogctl`, `cognitive-controller`, `cognitive-worker`) |
| `toml` | MIT OR Apache-2.0 | Versioned configuration and `models.lock` parsing |
| `tracing`, `tracing-subscriber` | MIT | Structured local telemetry |
| `tokio`, `axum`, `reqwest` (`rustls-tls`) | MIT / MIT OR Apache-2.0 | Phase 4+ authenticated HTTP/RPC and local `llama-server` transport |

## 2. Optional Isolated Native Inference Runtimes & Models (`models.lock`)

| Component | Upstream Repository | Verified License (`2026-12-08`) |
|---|---|---|
| `llama.cpp` | `https://github.com/ggml-org/llama.cpp` | MIT |
| PrismML `llama.cpp` fork | `https://github.com/PrismML-Eng/llama.cpp` | MIT |
| PrismML Bonsai & Ternary Bonsai 2 / 2.5 | `https://huggingface.co/prism-ml` | Apache-2.0 |
| Microsoft `BitNet` & `bitnet-b1.58-2B-4T-gguf` | `https://github.com/microsoft/BitNet` | MIT |
| `Magnitude` | `https://github.com/magnitudedev/magnitude` | Apache-2.0 |
| `Craft Anything` | `https://github.com/storytold/craft-anything` | Apache-2.0 |
| `rmcp` (Rust MCP SDK) | `https://github.com/modelcontextprotocol/rust-sdk` | Apache-2.0 |
| `Goose` (`aaif-goose/goose`) / `OpenCode` | `https://github.com/aaif-goose/goose` / `https://github.com/anomalyco/opencode` | Apache-2.0 / MIT |
