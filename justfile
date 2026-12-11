# CognitiveOS v3 Agent-Executable Harness & Verification Surface (Section 0.2)
# All Rust targets run --offline against the locked workspace.
# Never stops, restarts, or modifies live systemd services or owner data.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Default: list available recipes
default:
    @just --list

# --- Section 0.2 Agent Harness Commands ---

# Read-only dependency, host capability, and live-service status checks
doctor:
    python3 scripts/harness.py doctor

# Start an isolated controller on an ephemeral loopback port + temporary SQLite DB
harness-up:
    python3 scripts/harness.py up

# Reset only this isolated harness run's synthetic DB/sandbox (never owner state)
harness-reset:
    python3 scripts/harness.py reset

# Terminate owned isolated harness process and clean up temporary resources
harness-down:
    python3 scripts/harness.py down

# Enumerate routes, CLI commands, migrations, connectors, and test coverage links
inventory:
    python3 scripts/harness.py inventory

# Whitespace, offline workspace build, and architecture boundary checks
check:
    python3 scripts/harness.py check

# Workspace unit tests (--lib)
test-unit:
    python3 scripts/harness.py suite unit

# Real SQLite and process contract integration tests
test-integration:
    python3 scripts/harness.py suite integration

# End-to-end UI/CLI/API/SSE/mock-ATS verification suites
test-e2e:
    python3 scripts/harness.py suite e2e

# Denial, isolation, CSRF/CSP, approval mutation, revocation, and hostile input tests
test-security:
    python3 scripts/harness.py suite security

# Crash, failover, resource exhaustion, restart, and concurrent race tests
test-faults:
    python3 scripts/harness.py suite faults

# Deterministic fixture AI adapter tests + Section-9 hardware eval verification
test-ai:
    python3 scripts/harness.py suite ai

# Phases E1-E2 Experience Reservoir, Micro Dream & Evolution Governor tests
test-dream:
    python3 scripts/harness.py suite dream

# Evolution lifecycle, scope isolation, deletion invalidation & pause tests
test-evolution:
    python3 scripts/harness.py suite evolution

# Evolution isolation, protected-path denial, sentinel & promotion security tests
test-evolution-security:
    python3 scripts/harness.py suite evolution-security

# Evolution crash, power-loss, staged upgrade & unsafe rollback guard tests
test-evolution-faults:
    python3 scripts/harness.py suite evolution-faults

# Phase E4 dream-overhead and real local-model dream smoke benchmark
bench-dream:
    cargo build --release --offline -p cognitive-controller
    python3 scripts/bench-dream-overhead.py

# Real-hardware DRM-04 Deep Dream + Autonomous Skill-Acquisition Speedup benchmark (4B CPU, 0 VRAM)
bench-skill-speedup:
    cargo run --release --offline --example bench_dream_and_skill

# MC0-MC8 & WM0-WM8 & DI1 Metacognitive / World-Model / Conceptual acceptance suites & benchmarks
test-metacognition:
    cargo test --offline --test metacognition_mc0_mc1 --test metacognition_mc2_mc5 --test metacognition_mc6_mc8 --test adversarial_cognitive_eval --test wm0_wm2_telemetry_and_4b_evolution --test wm3_wm5_world_model_and_causal --test wm6_wm8_predictive_counterfactual_composition --test ci_wm4_wm7_wm8_integration --test di1_autonomous_prompt_lifecycle

bench-metacognition:
    cargo run --release --offline --example bench_metacognition_mc1

bench-metacognition-live:
    cargo run --release --offline --example bench_metacognition_live

bench-intelligence-100:
    cargo run --release --offline --example bench_intelligence_100

bench-cognitive-e2e:
    cargo run --release --offline --example bench_real_cognitive_e2e

bench-wm1-4b:
    cargo run --release --offline --example bench_wm1_4b_classification

bench-ci-fresh-4b:
    cargo run --release --offline --example bench_ci_fresh_4b

bench-di1-auto-prompt:
    cargo run --release --offline --example bench_di1_autonomous_prompt_opt

bench-di8-self-rewrite:
    cargo run --release --offline --example bench_di8_self_rewrite

drill-v15-migration:
    cargo run --release --offline --example drill_v13_to_v15_migration

bench-ma4-classical:
    cargo run --release --offline --example bench_ma4_classical_vs_llm

bench-ma10-hybrid:
    cargo run --release --offline --example bench_ma10_hybrid_40

bench-ma2-model-agnostic:
    cargo run --release --offline --example bench_ma2_model_agnostic_eval

# Controlled performance benchmarks (inference table + real Chromium 158 UI benchmark)
bench: bench-inference bench-ui

# Aggregate required local checks with explicit hardware/owner skips
test-all: check
    python3 scripts/harness.py suite all

# Evaluate collected evidence against Section 0.7 / Section 10 release gates
verify-release:
    python3 scripts/harness.py verify-release

# --- Section 9 Direct Targets (preserved for compatibility) ---

# Run full Rust workspace unit + integration tests offline
test:
    cargo test --workspace --offline

# Verify historical evidence and compare the Section-9 JSONL and CSV baselines
eval:
    python3 evals/run_eval.py --verify

# Print the hardware-measured inference comparison table from evals/results
bench-inference:
    python3 evals/run_eval.py --verify --table

# Build release controller (if needed) and run headless Chromium 158 UI benchmark + screenshots
bench-ui:
    cargo build --release --offline -p cognitive-controller
    python3 scripts/bench-ui-chromium.py

# Security & privacy hygiene checks
security-check: test-security
    @if rg -n "100\.122\." docs/ scripts/ crates/ evals/ justfile HANDOFF.md 2>/dev/null; then echo "ERROR: Found private Tailscale IP in tracked files!"; exit 1; else echo "OK: zero leaked Tailscale IPs"; fi
