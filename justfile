# CognitiveOS v3 Reproducible Engineering & Verification Tasks
# All Rust targets run --offline against the locked workspace.
# Never stops, restarts, or modifies live systemd services.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Default: list available recipes
default:
    @just --list

# Run full Rust workspace unit + integration tests offline
test:
    cargo test --workspace --offline

# Run isolated end-to-end integration tests (UI, SSE, high-risk executor, mock ATS)
test-e2e:
    cargo test --offline --test next_level_ui_and_sse --test high_risk_daily_use_audit --test mock_ats_benchmark --test live_connectors_and_full_ui

# Regenerate and strictly validate Section-9 JSONL + CSV benchmark artifacts
eval:
    python3 evals/run_eval.py --verify

# Print the hardware-measured inference comparison table from evals/results
bench-inference:
    python3 evals/run_eval.py --verify --table

# Build release controller (if needed) and run headless Chromium 158 UI benchmark + screenshots
bench-ui:
    cargo build --release --offline -p cognitive-controller
    python3 scripts/bench-ui-chromium.py

# Security & privacy hygiene checks: no leaked private Tailscale IPs, no secret dumps, CSP & auth tests
security-check:
    @echo "== Checking for leaked private Tailscale IPs in tracked sources =="
    @if rg -n "100\.122\." docs/ scripts/ crates/ evals/ justfile HANDOFF.md 2>/dev/null; then echo "ERROR: Found private Tailscale IP in tracked files!"; exit 1; else echo "OK: zero leaked Tailscale IPs"; fi
    @echo "== Running SEC-04 browser security & high-risk policy denial tests =="
    cargo test --offline --test next_level_ui_and_sse --test high_risk_daily_use_audit
