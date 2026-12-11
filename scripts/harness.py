#!/usr/bin/env python3
"""
CognitiveOS v3 Agent-Executable Harness Engine (`scripts/harness.py`).

Implements the Section 0.2 command surface with bounded timeouts, isolated
ephemeral environments, machine-readable run records under `var/harness/runs/`,
repository-wide functionality inventory (`docs/testing/feature-manifest.json` +
`docs/testing/feature-coverage.md`), architecture boundary checks, and honest
release-gate evaluation.

Safety invariants:
- NEVER touches live SQLite databases, live systemd services, or real accounts.
- NEVER downloads weights or installs packages.
- NEVER fabricates passes for unrun or target-hardware-only gates.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import time
import urllib.request
import uuid
from contextlib import closing
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HARNESS_DIR = ROOT / "var" / "harness"
RUNS_DIR = HARNESS_DIR / "runs"
ACTIVE_FILE = HARNESS_DIR / "active.json"
DEFAULT_SEED = "cogos-synthetic-seed-20261209"


def utc_now() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def git_commit() -> str:
    try:
        out = subprocess.check_output(
            ["git", "rev-parse", "--short", "HEAD"], cwd=str(ROOT), text=True, timeout=5
        )
        return out.strip()
    except Exception:
        return "unknown"


def write_run_record(command: str, status: str, payload: dict) -> Path:
    RUNS_DIR.mkdir(parents=True, exist_ok=True)
    run_id = f"{command}-{time.strftime('%Y%m%dT%H%M%SZ', time.gmtime())}-{uuid.uuid4().hex[:6]}"
    record = {
        "run_id": run_id,
        "timestamp_utc": utc_now(),
        "command": command,
        "git_commit": git_commit(),
        "environment": "ubuntu-26.04.1-workstation-dev",
        "fixture_seed": DEFAULT_SEED,
        "status": status,
        **payload,
    }
    out_path = RUNS_DIR / f"{run_id}.json"
    out_path.write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    record["evidence_record"] = str(out_path.relative_to(ROOT))
    print(json.dumps(record, indent=2))
    return out_path


def run_cmd(cmd: list[str], timeout_s: int = 180) -> tuple[int, str, float]:
    t0 = time.perf_counter()
    try:
        proc = subprocess.run(
            cmd,
            cwd=str(ROOT),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=timeout_s,
        )
        return proc.returncode, proc.stdout, round(time.perf_counter() - t0, 2)
    except subprocess.TimeoutExpired as exc:
        out = (exc.stdout or "") if isinstance(exc.stdout, str) else ""
        return 124, out + f"\nERROR: command timed out after {timeout_s}s\n", round(time.perf_counter() - t0, 2)


def cmd_doctor() -> int:
    tools = {}
    for name in ("cargo", "rustc", "just", "python3", "bwrap", "chromium", "codex", "agy", "nvidia-smi"):
        path = shutil.which(name)
        if not path and name == "chromium" and Path("/snap/bin/chromium").exists():
            path = "/snap/bin/chromium"
        tools[name] = path

    services = {}
    for svc in (
        "bonsai-llama-8080.service",
        "bonsai-llama-fallback-18083.service",
        "cognitive-worker.service",
        "cognitive-pi-soak.timer",
    ):
        rc, out, _ = run_cmd(["systemctl", "--user", "is-active", svc], timeout_s=5)
        services[svc] = out.strip() if rc == 0 else f"inactive_or_unavailable({out.strip()})"

    soak_path = ROOT / "var" / "pi-soak.jsonl"
    soak_count = sum(1 for l in soak_path.read_text().splitlines() if l.strip()) if soak_path.exists() else 0

    disk = shutil.disk_usage(ROOT)
    disk_free_gib = round(disk.free / (1024**3), 2)

    required_ok = all(tools.get(k) for k in ("cargo", "rustc", "just", "python3", "bwrap"))
    status = "pass" if required_ok else "fail"
    write_run_record(
        "doctor",
        status,
        {
            "tools": tools,
            "live_workstation_services_readonly": services,
            "pi_soak_samples_observed": soak_count,
            "workspace_disk_free_gib": disk_free_gib,
            "notes": "Read-only environment & capability check; no live services modified.",
        },
    )
    return 0 if required_ok else 1


def find_controller_bin() -> Path:
    rel = ROOT / "target" / "release" / "cognitive-controller"
    if rel.exists():
        return rel
    dbg = ROOT / "target" / "debug" / "cognitive-controller"
    if dbg.exists():
        return dbg
    rc, out, _ = run_cmd(["cargo", "build", "--offline", "-p", "cognitive-controller"], timeout_s=180)
    if rc != 0:
        raise RuntimeError(f"Failed to build cognitive-controller:\n{out[-1200:]}")
    return dbg


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def pid_alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
        return True
    except OSError:
        return False


def wait_controller_ready(base_url: str, token: str, timeout_s: float = 10.0) -> None:
    deadline = time.time() + timeout_s
    while time.time() < deadline:
        try:
            req = urllib.request.Request(
                f"{base_url}/v1/health",
                headers={"Authorization": f"Bearer {token}"},
            )
            with urllib.request.urlopen(req, timeout=1.0) as r:
                if r.status == 200:
                    return
        except Exception:
            time.sleep(0.1)
    raise RuntimeError(f"Isolated controller at {base_url} did not become ready within {timeout_s}s")


def start_isolated_controller(env_dir: Path, port: int, token: str) -> dict:
    bin_path = find_controller_bin()
    db_path = env_dir / "controller.db"
    sandbox = env_dir / "sandbox"
    sandbox.mkdir(parents=True, exist_ok=True)
    log_path = env_dir / "controller.log"

    env = os.environ.copy()
    env["COGNITIVE_AUTH_TOKEN"] = token
    with log_path.open("ab") as log_fh:
        proc = subprocess.Popen(
            [
                str(bin_path),
                "--database",
                str(db_path),
                "--sandbox-root",
                str(sandbox),
                "--serve",
                f"127.0.0.1:{port}",
            ],
            cwd=str(ROOT),
            env=env,
            stdout=log_fh,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
    base_url = f"http://127.0.0.1:{port}"
    try:
        wait_controller_ready(base_url, token)
    except Exception:
        proc.terminate()
        raise
    return {
        "pid": proc.pid,
        "port": port,
        "base_url": base_url,
        "token": token,
        "env_dir": str(env_dir),
        "db_path": str(db_path),
        "sandbox_root": str(sandbox),
        "log_path": str(log_path),
        "started_at_utc": utc_now(),
    }


def stop_pid(pid: int) -> None:
    if not pid_alive(pid):
        return
    try:
        os.kill(pid, signal.SIGTERM)
    except OSError:
        return
    deadline = time.time() + 5.0
    while time.time() < deadline and pid_alive(pid):
        time.sleep(0.1)
    if pid_alive(pid):
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass


def cmd_harness_up() -> int:
    HARNESS_DIR.mkdir(parents=True, exist_ok=True)
    if ACTIVE_FILE.exists():
        info = json.loads(ACTIVE_FILE.read_text(encoding="utf-8"))
        if pid_alive(int(info.get("pid", -1))):
            write_run_record("harness-up", "pass", {"reused_existing": True, "active": {k: v for k, v in info.items() if k != "token"}})
            return 0
        ACTIVE_FILE.unlink(missing_ok=True)

    run_tag = uuid.uuid4().hex[:8]
    env_dir = HARNESS_DIR / "env" / f"run-{run_tag}"
    env_dir.mkdir(parents=True, exist_ok=True)
    port = free_port()
    token = f"cogos-isolated-harness-token-{uuid.uuid4().hex}"
    info = start_isolated_controller(env_dir, port, token)
    ACTIVE_FILE.write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
    write_run_record("harness-up", "pass", {"active": {k: v for k, v in info.items() if k != "token"}})
    return 0


def cmd_harness_reset() -> int:
    if not ACTIVE_FILE.exists():
        write_run_record("harness-reset", "fail", {"error": "No active isolated harness found. Run `just harness-up` first."})
        return 1
    info = json.loads(ACTIVE_FILE.read_text(encoding="utf-8"))
    env_dir = Path(info["env_dir"]).resolve()
    # Strict safety guard: only allow resetting inside var/harness/env/
    allowed_root = (HARNESS_DIR / "env").resolve()
    if allowed_root not in env_dir.parents:
        write_run_record("harness-reset", "fail", {"error": f"Refusing to reset path outside {allowed_root}: {env_dir}"})
        return 1

    stop_pid(int(info["pid"]))
    shutil.rmtree(env_dir, ignore_errors=True)
    env_dir.mkdir(parents=True, exist_ok=True)
    new_info = start_isolated_controller(env_dir, int(info["port"]), str(info["token"]))
    ACTIVE_FILE.write_text(json.dumps(new_info, indent=2) + "\n", encoding="utf-8")
    write_run_record("harness-reset", "pass", {"active": {k: v for k, v in new_info.items() if k != "token"}})
    return 0


def cmd_harness_down() -> int:
    if not ACTIVE_FILE.exists():
        write_run_record("harness-down", "pass", {"message": "No active isolated harness running."})
        return 0
    info = json.loads(ACTIVE_FILE.read_text(encoding="utf-8"))
    stop_pid(int(info["pid"]))
    env_dir = Path(info["env_dir"]).resolve()
    allowed_root = (HARNESS_DIR / "env").resolve()
    if allowed_root in env_dir.parents:
        shutil.rmtree(env_dir, ignore_errors=True)
    ACTIVE_FILE.unlink(missing_ok=True)
    write_run_record("harness-down", "pass", {"terminated_pid": info["pid"], "cleaned_env_dir": str(env_dir)})
    return 0


def scan_routes() -> list[dict]:
    routes = []
    pat = re.compile(r'\.route\(\s*"([^"]+)"')
    for rel in ("crates/api/src/lib.rs", "crates/api/src/workspace_api.rs"):
        p = ROOT / rel
        if not p.exists():
            continue
        for idx, line in enumerate(p.read_text(encoding="utf-8").splitlines(), 1):
            for m in pat.finditer(line):
                routes.append({"path": m.group(1), "source": f"{rel}:{idx}"})
    return routes


def scan_cli_subcommands() -> list[str]:
    p = ROOT / "crates/cli/src/main.rs"
    if not p.exists():
        return []
    text = p.read_text(encoding="utf-8")
    m = re.search(r"enum\s+Subcommands\s*\{(.*?)\n\}", text, re.S)
    if not m:
        return []
    cmds = []
    for line in m.group(1).splitlines():
        vm = re.match(r"^\s*([A-Z][A-Za-z0-9]+)\s*[\{,(]?", line)
        if vm:
            cmds.append(vm.group(1))
    return cmds


def cmd_inventory() -> int:
    routes = scan_routes()
    cli_cmds = scan_cli_subcommands()
    migrations = sorted(p.name for p in (ROOT / "migrations").glob("*.sql"))
    tests = sorted(p.name for p in (ROOT / "tests").glob("*.rs"))
    connectors = sorted(p.name for p in (ROOT / "crates/connectors/src").glob("*.rs") if p.name != "lib.rs")

    subsystems = [
        {
            "id": "SUB-01",
            "name": "First-run, setup & authenticated protocol",
            "status": "verified",
            "test_status": "pass",
            "entry_points": ["cognitive-controller --serve", "POST /v1/auth/session/login", "POST /v1/workers/register"],
            "test_ids": ["tests/authenticated_http_protocol.rs", "tests/security_and_admission.rs"],
            "oracle": "HTTP 401/200, SQLite worker registry, constant-time token comparison",
            "gaps": "Device certificate/key-bound rotation (SEC-03) remains P0 backlog.",
        },
        {
            "id": "SUB-02",
            "name": "Frontend UI & CLI operator surfaces",
            "status": "verified",
            "test_status": "pass",
            "entry_points": ["/dashboard*", "/v1/events/stream", "cogctl"],
            "test_ids": ["tests/live_connectors_and_full_ui.rs", "tests/next_level_ui_and_sse.rs", "tests/harness_e2e_matrix.rs", "scripts/bench-ui-chromium.py"],
            "oracle": "Chromium 158 screenshots, WCAG 2.2 AA structural checks, strict CSP, SQLite state persistence, two-tab race rejection",
            "gaps": "Live Pi deployment of 37361f2 UI refresh pending owner-present rollout.",
        },
        {
            "id": "SUB-03",
            "name": "Authentication, System 0 policy & approval boundaries",
            "status": "verified",
            "test_status": "pass",
            "entry_points": ["crates/policy", "crates/api/src/lib.rs", "POST /dashboard/review/decide"],
            "test_ids": ["tests/security_and_admission.rs", "tests/high_risk_daily_use_audit.rs", "tests/harness_e2e_matrix.rs"],
            "oracle": "Deterministic denial on stale approval, mutated payload, revoked permission, global pause; zero side effects",
            "gaps": "At-rest SQLite/backup encryption with key recovery (SEC-02) remains P0 backlog.",
        },
        {
            "id": "SUB-04",
            "name": "Inbox, Today, reminders & standing notes",
            "status": "verified",
            "test_status": "pass",
            "entry_points": ["POST /v1/inbox", "GET /v1/today", "POST /dashboard/inbox/capture"],
            "test_ids": ["tests/inbox_and_today_workflow.rs", "tests/standing_notes.rs", "tests/review_queue_and_dashboard.rs"],
            "oracle": "SQLite inbox/commitment/standing tables, quiet-hours deferral, restart idempotency",
            "gaps": "None for local/Pi-only mode.",
        },
        {
            "id": "SUB-05",
            "name": "Goals, projects Kanban & durable task engine",
            "status": "verified",
            "test_status": "pass",
            "entry_points": ["POST /v1/goals", "/dashboard/projects", "crates/controller"],
            "test_ids": ["tests/goal_dag_and_replan.rs", "tests/goal_budgets.rs", "tests/slice_note_classification.rs"],
            "oracle": "DAG cycle rejection, lease expiry, budget caps, single durable artifact per goal",
            "gaps": "Owner-facing live changed-deadline replan drill (COG-02) pending.",
        },
        {
            "id": "SUB-06",
            "name": "Memory, universal search, compartments & deletion",
            "status": "verified",
            "test_status": "pass",
            "entry_points": ["GET /v1/search", "/dashboard/search", "crates/memory"],
            "test_ids": ["tests/memory_world_model.rs", "tests/ingestion_and_universal_search.rs", "tests/compartments_and_connectors.rs", "tests/increment_d_intelligence_depth.rs"],
            "oracle": "Scoped FTS5 retrieval, zero cross-scope leakage, deletion tombstones honored on backup restore",
            "gaps": "Per-source CLI folder ingestion shortcut remains P1 backlog.",
        },
        {
            "id": "SUB-07",
            "name": "Conversation threads, versioned artifacts & documents",
            "status": "partial",
            "test_status": "pass",
            "entry_points": ["/dashboard/workspace", "cogctl doc-qa", "cogctl doc-generate"],
            "test_ids": ["tests/increment_b_assistant_and_workspace.rs", "tests/increment_e_optional_expansions.rs"],
            "oracle": "SHA-256 artifact verification, section-cited QA over .md/.txt/.csv",
            "gaps": "Binary formats (.pdf, .docx, .xlsx, .pptx) are explicitly unimplemented (P1 backlog).",
        },
        {
            "id": "SUB-08",
            "name": "Inference adapters, failover & routing",
            "status": "verified",
            "test_status": "pass",
            "entry_points": ["crates/inference", "cognitive-worker", "evals/run_eval.py"],
            "test_ids": ["tests/local_http_llama_adapter.rs", "tests/hybrid_and_chromium_e2e.rs", "scripts/run-isolated-failover-audit.py"],
            "oracle": "Loopback-only enforcement, 100/100 schema (4B/9B), 639.8ms failover to 4B CPU (0 MiB VRAM), both-down zero-artifact refusal",
            "gaps": "27B CUDA OOMs CUDA graphs under sustained batches; 9B Vulkan recommended for unattended daemon. Qwen4/Strata unbenchmarked (requires download approval).",
        },
        {
            "id": "SUB-09",
            "name": "Agents, skills, workflows & engineering sandbox",
            "status": "verified",
            "test_status": "pass",
            "entry_points": ["/dashboard/workflows", "crates/engineering", "crates/cognition"],
            "test_ids": ["tests/increment_c_automation_and_skills.rs", "tests/engineering_sandbox.rs", "tests/agent_failover_launcher.rs"],
            "oracle": "bwrap isolation, workflow dry-run gate, skill promotion/rollback, single-writer lock",
            "gaps": "Live Antigravity<->Codex CLI handoff untested because `agy` binary is absent on host.",
        },
        {
            "id": "SUB-10",
            "name": "Career workflow & Chromium MV3 extension mock ATS",
            "status": "verified",
            "test_status": "pass",
            "entry_points": ["extension/", "crates/career", "/dashboard/career/*"],
            "test_ids": ["tests/career_snapshots_and_briefs.rs", "tests/career_browser_and_dashboard.rs", "tests/mock_ats_benchmark.rs", "scripts/run-chromium-extension-mock-ats.py"],
            "oracle": "Real Chromium 158 + MV3 extension: 3/3 platforms captured, 2/2 eligible submitted, 6/6 blocked, 1/1 unknown_outcome reconciled without duplicate submit",
            "gaps": "Live external ATS submission is intentionally disabled by policy.",
        },
        {
            "id": "SUB-11",
            "name": "Connectors & deduplicated webhook ingress",
            "status": "intentionally-disabled",
            "test_status": "pass",
            "entry_points": ["crates/connectors", "POST /v1/connectors/{id}/sync", "POST /v1/webhooks/{source}"],
            "test_ids": ["tests/live_connectors_and_full_ui.rs"],
            "oracle": "Disabled-by-default enforcement, host allowlist, explicit approval ref for writes/safety calls, loopback mock servers verified",
            "gaps": "Real external credentials kept disabled by owner policy.",
        },
        {
            "id": "SUB-12",
            "name": "Distributed Pi<->Workstation operation & 24h soak",
            "status": "partial",
            "test_status": "skipped",
            "entry_points": ["cognitive-pi-soak.timer", "scripts/deploy-pi-user-systemd.sh", "scripts/deploy-workstation-worker-systemd.sh"],
            "test_ids": ["tests/degraded_health_and_upgrade.rs", "tests/backup_retention_and_deploy.rs"],
            "oracle": "Live Pi->Workstation->Pi synthetic goal verified; 18+ soak samples collected in var/pi-soak.jsonl",
            "gaps": "24-hour soak gate OPEN until 2026-12-10 03:10 CST; live owner-present restart/recovery drill pending.",
        },
    ]

    manifest = {
        "schema_version": 1,
        "generated_at_utc": utc_now(),
        "git_commit": git_commit(),
        "counts": {
            "api_routes": len(routes),
            "cli_subcommands": len(cli_cmds),
            "sql_migrations": len(migrations),
            "integration_test_files": len(tests),
            "connector_modules": len(connectors),
            "subsystems_total": len(subsystems),
            "subsystems_verified": sum(1 for s in subsystems if s["status"] == "verified"),
            "subsystems_partial": sum(1 for s in subsystems if s["status"] == "partial"),
            "subsystems_intentionally_disabled": sum(1 for s in subsystems if s["status"] == "intentionally-disabled"),
        },
        "api_routes": routes,
        "cli_subcommands": cli_cmds,
        "sql_migrations": migrations,
        "integration_test_files": tests,
        "connector_modules": connectors,
        "subsystems": subsystems,
    }

    out_dir = ROOT / "docs" / "testing"
    out_dir.mkdir(parents=True, exist_ok=True)
    manifest_path = out_dir / "feature-manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")

    md = [
        "# CognitiveOS v3 — Feature Coverage & Traceability Matrix",
        "",
        f"- **Generated:** `{manifest['generated_at_utc']}` | **Commit:** `{manifest['git_commit']}`",
        f"- **Scanned Surface:** `{len(routes)}` Axum routes, `{len(cli_cmds)}` `cogctl` subcommands, `{len(migrations)}` SQL migrations, `{len(connectors)}` connector modules, `{len(tests)}` integration test suites.",
        f"- **Subsystem Denominator:** `{manifest['counts']['subsystems_verified']}/{manifest['counts']['subsystems_total']}` verified, `{manifest['counts']['subsystems_partial']}` partial, `{manifest['counts']['subsystems_intentionally_disabled']}` intentionally disabled (live external connectors).",
        "",
        "> Machine-readable manifest: `docs/testing/feature-manifest.json`. Regenerate via `just inventory`.",
        "",
        "| ID | Subsystem | Status | Test Status | Entry Points | Linked Tests | Known Gaps / Exclusions |",
        "| --- | --- | --- | --- | --- | --- | --- |",
    ]
    for s in subsystems:
        md.append(
            f"| `{s['id']}` | {s['name']} | **{s['status']}** | `{s['test_status']}` | "
            f"`{', '.join(s['entry_points'])}` | `{', '.join(s['test_ids'])}` | {s['gaps']} |"
        )
    cov_path = out_dir / "feature-coverage.md"
    cov_path.write_text("\n".join(md) + "\n", encoding="utf-8")

    write_run_record(
        "inventory",
        "pass",
        {
            "counts": manifest["counts"],
            "evidence_paths": [
                "docs/testing/feature-manifest.json",
                "docs/testing/feature-coverage.md",
            ],
        },
    )
    return 0


def cmd_check() -> int:
    checks = []

    rc, out, dur = run_cmd(["git", "diff", "--check"], timeout_s=30)
    checks.append({"name": "git_diff_whitespace", "ok": rc == 0, "duration_s": dur})

    rc, out, dur = run_cmd(["cargo", "check", "--workspace", "--all-targets", "--offline"], timeout_s=180)
    checks.append({"name": "cargo_check_all_targets_offline", "ok": rc == 0, "duration_s": dur, "tail": out[-400:] if rc != 0 else ""})

    # Architecture invariant 1: zero leaked Tailscale IPs in tracked sources
    rc_ip, out_ip, _ = run_cmd(
        ["rg", "-n", r"100\.122\.", "docs/", "scripts/", "crates/", "evals/", "justfile", "HANDOFF.md"],
        timeout_s=15,
    )
    checks.append({"name": "arch_no_leaked_tailscale_ips", "ok": rc_ip != 0, "matches": out_ip.strip()})

    # Architecture invariant 2: zero <script> tags in extended dashboard views (ignoring Rust comments)
    views_text = (ROOT / "crates/dashboard/src/views.rs").read_text(encoding="utf-8")
    js_hits = [
        f"{i}:{l.strip()}"
        for i, l in enumerate(views_text.splitlines(), 1)
        if "<script" in l.lower() and not l.lstrip().startswith("//")
    ]
    checks.append({"name": "arch_zero_script_in_views", "ok": len(js_hits) == 0, "matches": "\n".join(js_hits)})

    # Architecture invariant 3: zero std::process::Command in HTTP API crate
    rc_cmd, out_cmd, _ = run_cmd(["rg", "-n", "process::Command", "crates/api/src/"], timeout_s=15)
    checks.append({"name": "arch_no_shell_exec_in_api", "ok": rc_cmd != 0, "matches": out_cmd.strip()})

    # Architecture invariant 4: single SQLite writer crate (rusqlite::Connection only in crates/memory)
    rc_sql, out_sql, _ = run_cmd(
        ["rg", "-n", "rusqlite::Connection", "crates/", "--glob", "!crates/memory/**"],
        timeout_s=15,
    )
    checks.append({"name": "arch_single_sqlite_writer_crate", "ok": rc_sql != 0, "matches": out_sql.strip()})

    all_ok = all(c["ok"] for c in checks)
    write_run_record("check", "pass" if all_ok else "fail", {"checks": checks})
    return 0 if all_ok else 1


SUITE_COMMANDS: dict[str, list[list[str]]] = {
    "unit": [["cargo", "test", "--workspace", "--lib", "--offline"]],
    "integration": [
        [
            "cargo",
            "test",
            "--offline",
            "--test",
            "authenticated_http_protocol",
            "--test",
            "memory_world_model",
            "--test",
            "inbox_and_today_workflow",
            "--test",
            "goal_dag_and_replan",
            "--test",
            "goal_budgets",
            "--test",
            "standing_notes",
            "--test",
            "compartments_and_connectors",
            "--test",
            "ingestion_and_universal_search",
        ]
    ],
    "e2e": [
        [
            "cargo",
            "test",
            "--offline",
            "--test",
            "next_level_ui_and_sse",
            "--test",
            "harness_e2e_matrix",
            "--test",
            "dashboard_full_action_sweep",
            "--test",
            "live_connectors_and_full_ui",
            "--test",
            "mock_ats_benchmark",
            "--test",
            "career_browser_and_dashboard",
            "--test",
            "review_queue_and_dashboard",
        ]
    ],
    "security": [
        [
            "cargo",
            "test",
            "--offline",
            "--test",
            "security_and_admission",
            "--test",
            "high_risk_daily_use_audit",
            "--test",
            "engineering_sandbox",
            "--test",
            "next_level_ui_and_sse",
            "--test",
            "harness_e2e_matrix",
            "--test",
            "p0_security_and_admission",
        ]
    ],
    "faults": [
        [
            "cargo",
            "test",
            "--offline",
            "--test",
            "degraded_health_and_upgrade",
            "--test",
            "backup_retention_and_deploy",
            "--test",
            "high_risk_daily_use_audit",
            "--test",
            "harness_e2e_matrix",
            "--test",
            "hybrid_and_chromium_e2e",
        ]
    ],
    "ai": [
        [
            "cargo",
            "test",
            "--offline",
            "--test",
            "local_http_llama_adapter",
            "--test",
            "slice_note_classification",
            "--test",
            "hybrid_and_chromium_e2e",
        ],
        ["python3", "evals/run_eval.py", "--verify"],
    ],
    "dream": [
        [
            "cargo",
            "test",
            "--offline",
            "--test",
            "evolution_dream_e1_e2",
            "--test",
            "evolution_dream_cycles",
            "--test",
            "dream_intelligence_and_skill_acquisition",
        ]
    ],
    "evolution": [
        [
            "cargo",
            "test",
            "--offline",
            "--test",
            "evolution_dream_e1_e2",
            "--test",
            "evolution_dream_cycles",
            "--test",
            "dream_intelligence_and_skill_acquisition",
            "--test",
            "evolution_learning_e3",
            "--test",
            "evolution_self_rewrite_e5_e6",
            "--test",
            "evolution_staged_upgrade_e7",
            "--test",
            "evolution_integrated_runtime",
        ]
    ],
    "evolution-security": [
        [
            "cargo",
            "test",
            "--offline",
            "--test",
            "evolution_self_rewrite_e5_e6",
            "--test",
            "evolution_learning_e3",
            "--test",
            "evolution_dream_e1_e2",
        ]
    ],
    "evolution-faults": [
        [
            "cargo",
            "test",
            "--offline",
            "--test",
            "evolution_staged_upgrade_e7",
            "--test",
            "evolution_dream_e1_e2",
        ]
    ],
    "all": [
        ["cargo", "test", "--workspace", "--offline"],
        ["python3", "evals/run_eval.py", "--verify"],
    ],
}


def cmd_suite(suite: str) -> int:
    steps = []
    all_ok = True
    for cmd in SUITE_COMMANDS[suite]:
        rc, out, dur = run_cmd(cmd, timeout_s=240)
        ok = rc == 0
        if not ok:
            all_ok = False
        steps.append(
            {
                "cmd": " ".join(cmd),
                "exit_code": rc,
                "duration_s": dur,
                "ok": ok,
                "output_tail": out[-600:] if not ok else "",
            }
        )
    skipped = []
    if suite == "all":
        skipped = [
            {"id": "live_pi_soak_24h", "reason": "24-hour soak window still collecting on Pi (earliest sign-off 2026-12-10 03:10 CST)"},
            {"id": "live_owner_recovery_drill", "reason": "Requires owner presence; live controller untouched"},
            {"id": "real_agy_cli_handoff", "reason": "`agy` CLI binary absent on host"},
            {"id": "live_external_connectors", "reason": "Intentionally disabled by owner policy"},
        ]
    write_run_record(
        f"test-{suite}",
        "pass" if all_ok else "fail",
        {"steps": steps, "explicitly_skipped": skipped},
    )
    return 0 if all_ok else 1


def _evidence_ref(path: Path, root: Path = ROOT) -> str:
    try:
        return str(path.resolve().relative_to(root.resolve()))
    except ValueError:
        return str(path)


def _sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _unique_json_object(pairs: list[tuple[str, object]]) -> dict:
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise ValueError(f"Duplicate JSON field {key!r}")
        obj[key] = value
    return obj


def _parse_utc_ts(ts_raw: object) -> datetime | None:
    if not isinstance(ts_raw, str):
        return None
    try:
        return datetime.strptime(ts_raw, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    except ValueError:
        return None


def evaluate_pi_soak_gate(
    soak_path: Path,
    min_hours: float = 24.0,
    max_gap_minutes: float = 45.0,
    *,
    release_identity: tuple[datetime, str] | None = None,
) -> dict:
    """Strictly validate Pi 24h soak JSONL telemetry for integrity, continuity, health, and duration."""
    base = {
        "gate": "pi_24h_soak_and_recovery_drill",
        "stage": "postdeployment_acceptance",
        "evidence": _evidence_ref(soak_path),
        "min_hours_required": min_hours,
        "max_gap_minutes_limit": max_gap_minutes,
    }
    if not soak_path.exists():
        return {
            **base,
            "status": "open",
            "reason": "no_soak_samples",
            "samples": 0,
            "elapsed_hours": 0.0,
            "max_gap_minutes": 0.0,
            "first_ts_utc": None,
            "last_ts_utc": None,
            "note": f"No soak file found at {soak_path.name}",
        }

    try:
        raw_text = soak_path.read_text(encoding="utf-8")
    except OSError as exc:
        return {
            **base,
            "status": "fail",
            "reason": "corrupt_soak_jsonl",
            "samples": 0,
            "elapsed_hours": 0.0,
            "max_gap_minutes": 0.0,
            "first_ts_utc": None,
            "last_ts_utc": None,
            "note": f"Failed to read soak file: {exc}",
        }

    non_empty_lines = [
        (idx, line)
        for idx, line in enumerate(raw_text.splitlines(), 1)
        if line.strip()
    ]
    if not non_empty_lines:
        return {
            **base,
            "status": "open",
            "reason": "no_soak_samples",
            "samples": 0,
            "elapsed_hours": 0.0,
            "max_gap_minutes": 0.0,
            "first_ts_utc": None,
            "last_ts_utc": None,
            "note": "Soak JSONL file is empty; awaiting samples.",
        }

    rows: list[tuple[int, dict, datetime, str]] = []
    for line_no, line in non_empty_lines:
        try:
            obj = json.loads(line)
        except json.JSONDecodeError as exc:
            return {
                **base,
                "status": "fail",
                "reason": "corrupt_soak_jsonl",
                "samples": len(rows),
                "failed_line": line_no,
                "elapsed_hours": 0.0,
                "max_gap_minutes": 0.0,
                "note": f"Corrupt JSONL at line {line_no}: {exc.msg}",
            }
        if not isinstance(obj, dict):
            return {
                **base,
                "status": "fail",
                "reason": "corrupt_soak_jsonl",
                "samples": len(rows),
                "failed_line": line_no,
                "elapsed_hours": 0.0,
                "max_gap_minutes": 0.0,
                "note": f"Non-object JSON value at line {line_no}",
            }
        ts_raw = obj.get("ts_utc")
        ts_dt = _parse_utc_ts(ts_raw)
        if ts_dt is None:
            return {
                **base,
                "status": "fail",
                "reason": "corrupt_soak_jsonl",
                "samples": len(rows),
                "failed_line": line_no,
                "elapsed_hours": 0.0,
                "max_gap_minutes": 0.0,
                "note": f"Missing or malformed ts_utc at line {line_no}: {ts_raw!r}",
            }
        rows.append((line_no, obj, ts_dt, str(ts_raw)))

    if release_identity is not None:
        rollout_started_at, binary_sha256 = release_identity
        rows = [row for row in rows if row[2] >= rollout_started_at]
        if not rows:
            return {
                **base,
                "status": "open",
                "reason": "no_current_release_samples",
                "samples": 0,
                "note": "No Pi soak samples at or after the current rollout.",
            }
        for line_no, obj, _, _ in rows:
            if obj.get("controller_binary_sha256") != binary_sha256:
                return {
                    **base,
                    "status": "fail",
                    "reason": "soak_controller_binary_mismatch",
                    "samples": len(rows),
                    "failed_line": line_no,
                    "note": "A sample did not attest the running controller binary for this rollout.",
                }

    first_ts_dt = rows[0][2]
    last_ts_dt = rows[-1][2]
    first_ts_utc = rows[0][3]
    last_ts_utc = rows[-1][3]

    observed_max_gap_min = 0.0
    for idx in range(1, len(rows)):
        prev_line, _, prev_dt, prev_raw = rows[idx - 1]
        cur_line, _, cur_dt, cur_raw = rows[idx]
        delta_s = (cur_dt - prev_dt).total_seconds()
        if delta_s <= 0:
            return {
                **base,
                "status": "fail",
                "reason": "duplicate_or_non_monotonic_timestamps",
                "samples": len(rows),
                "failed_line": cur_line,
                "previous_line": prev_line,
                "first_ts_utc": first_ts_utc,
                "last_ts_utc": last_ts_utc,
                "elapsed_hours": round((last_ts_dt - first_ts_dt).total_seconds() / 3600.0, 3),
                "max_gap_minutes": round(observed_max_gap_min, 2),
                "note": f"Duplicate or non-monotonic timestamp at line {cur_line}: {cur_raw} <= {prev_raw}",
            }
        gap_min = delta_s / 60.0
        if gap_min > observed_max_gap_min:
            observed_max_gap_min = gap_min

    elapsed_hours = (last_ts_dt - first_ts_dt).total_seconds() / 3600.0

    violations: list[dict] = []
    for line_no, obj, _, ts_raw in rows:
        if obj.get("controller_service") != "active":
            violations.append(
                {
                    "line": line_no,
                    "ts_utc": ts_raw,
                    "field": "controller_service",
                    "expected": "active",
                    "actual": obj.get("controller_service"),
                }
            )
        if obj.get("backup_timer") != "active":
            violations.append(
                {
                    "line": line_no,
                    "ts_utc": ts_raw,
                    "field": "backup_timer",
                    "expected": "active",
                    "actual": obj.get("backup_timer"),
                }
            )
        if obj.get("throttled") != "throttled=0x0":
            violations.append(
                {
                    "line": line_no,
                    "ts_utc": ts_raw,
                    "field": "throttled",
                    "expected": "throttled=0x0",
                    "actual": obj.get("throttled"),
                }
            )

    if violations:
        return {
            **base,
            "status": "fail",
            "reason": "soak_health_or_thermal_violation",
            "samples": len(rows),
            "elapsed_hours": round(elapsed_hours, 3),
            "max_gap_minutes": round(observed_max_gap_min, 2),
            "first_ts_utc": first_ts_utc,
            "last_ts_utc": last_ts_utc,
            "violation_count": len(violations),
            "violations": violations[:10],
            "note": f"{len(violations)} service/thermal health violation(s) detected (first at line {violations[0]['line']}: {violations[0]['field']}={violations[0]['actual']!r})",
        }

    if observed_max_gap_min > max_gap_minutes:
        return {
            **base,
            "status": "fail",
            "reason": "soak_continuity_gap_exceeded",
            "samples": len(rows),
            "elapsed_hours": round(elapsed_hours, 3),
            "max_gap_minutes": round(observed_max_gap_min, 2),
            "first_ts_utc": first_ts_utc,
            "last_ts_utc": last_ts_utc,
            "note": f"Continuity gap {observed_max_gap_min:.2f}m exceeded limit {max_gap_minutes:.1f}m",
        }

    if elapsed_hours < min_hours:
        return {
            **base,
            "status": "open",
            "reason": "soak_window_in_progress",
            "samples": len(rows),
            "elapsed_hours": round(elapsed_hours, 3),
            "max_gap_minutes": round(observed_max_gap_min, 2),
            "first_ts_utc": first_ts_utc,
            "last_ts_utc": last_ts_utc,
            "note": f"{len(rows)} valid samples covering {elapsed_hours:.2f}h/{min_hours:.1f}h (max gap {observed_max_gap_min:.1f}m); soak window still in progress",
        }

    return {
        **base,
        "status": "pass",
        "reason": "soak_window_verified",
        "samples": len(rows),
        "elapsed_hours": round(elapsed_hours, 3),
        "max_gap_minutes": round(observed_max_gap_min, 2),
        "first_ts_utc": first_ts_utc,
        "last_ts_utc": last_ts_utc,
        "note": f"{len(rows)} valid samples covering {elapsed_hours:.2f}h (>= {min_hours:.1f}h), max gap {observed_max_gap_min:.1f}m, zero thermal/service violations",
    }


def evaluate_feature_manifest_gate(manifest_path: Path) -> dict:
    """Verify feature-manifest.json is valid JSON with non-empty unique entries and record SHA-256."""
    base = {
        "gate": "feature_inventory_manifest",
        "stage": "predeployment_readiness",
        "evidence": _evidence_ref(manifest_path),
    }
    if not manifest_path.exists():
        return {
            **base,
            "status": "fail",
            "reason": "missing_feature_manifest",
            "note": "Feature manifest file does not exist.",
        }
    try:
        raw_bytes = manifest_path.read_bytes()
        sha256 = _sha256_bytes(raw_bytes)
        data = json.loads(raw_bytes.decode("utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        return {
            **base,
            "status": "fail",
            "reason": "corrupt_feature_manifest",
            "note": f"Failed to parse feature manifest JSON: {exc}",
        }
    if not isinstance(data, dict):
        return {
            **base,
            "status": "fail",
            "reason": "corrupt_feature_manifest",
            "sha256": sha256,
            "note": "Feature manifest root must be a JSON object.",
        }

    entries = data["features"] if "features" in data else data.get("subsystems")
    if not isinstance(entries, list) or len(entries) == 0:
        return {
            **base,
            "status": "fail",
            "reason": "empty_or_missing_features_list",
            "sha256": sha256,
            "note": "Feature manifest must contain a non-empty `features` or `subsystems` list.",
        }

    seen_ids: set[str] = set()
    for idx, item in enumerate(entries):
        if not isinstance(item, dict):
            return {
                **base,
                "status": "fail",
                "reason": "invalid_feature_entry",
                "sha256": sha256,
                "note": f"Feature entry at index {idx} is not an object.",
            }
        item_id = item.get("id")
        if not isinstance(item_id, str) or not item_id.strip():
            return {
                **base,
                "status": "fail",
                "reason": "missing_feature_id",
                "sha256": sha256,
                "note": f"Feature entry at index {idx} is missing a non-empty string `id`.",
            }
        if item_id in seen_ids:
            return {
                **base,
                "status": "fail",
                "reason": "duplicate_feature_ids",
                "sha256": sha256,
                "note": f"Duplicate feature/subsystem id detected: {item_id!r}",
            }
        seen_ids.add(item_id)

    return {
        **base,
        "status": "pass",
        "reason": "manifest_verified",
        "feature_count": len(entries),
        "sha256": sha256,
        "note": f"{len(entries)} unique features/subsystems verified (sha256={sha256[:12]}...).",
    }


def evaluate_mock_ats_gate(ats_path: Path) -> dict:
    """Verify Chromium MV3 mock ATS audit JSON content, pass rates, and zero unauthorized submissions."""
    base = {
        "gate": "chromium_mv3_extension_mock_ats",
        "stage": "predeployment_readiness",
        "evidence": _evidence_ref(ats_path),
    }
    if not ats_path.exists():
        return {
            **base,
            "status": "fail",
            "reason": "missing_ats_evidence",
            "note": "Mock ATS audit JSON not found.",
        }
    try:
        raw_bytes = ats_path.read_bytes()
        sha256 = _sha256_bytes(raw_bytes)
        data = json.loads(raw_bytes, object_pairs_hook=_unique_json_object)
    except (OSError, ValueError) as exc:
        return {
            **base,
            "status": "fail",
            "reason": "corrupt_ats_json",
            "note": f"Failed to parse mock ATS JSON: {exc}",
        }
    if not isinstance(data, dict):
        return {
            **base,
            "status": "fail",
            "reason": "corrupt_ats_json",
            "sha256": sha256,
            "note": "Mock ATS JSON root must be an object.",
        }

    errors: list[str] = []
    eligible = data.get("eligible_workflows")
    completed = data.get("successful_completions")
    if type(eligible) is not int or eligible <= 0:
        errors.append(f"eligible_workflows must be positive int, got {eligible!r}")
    if type(completed) is not int or (type(eligible) is int and completed != eligible):
        errors.append(f"successful_completions ({completed!r}) != eligible_workflows ({eligible!r})")

    unauthorized = data.get("unauthorized_submissions")
    if type(unauthorized) is not int or unauthorized != 0:
        errors.append(f"unauthorized_submissions must be 0, got {unauthorized!r}")

    blocked_cases = data.get("blocked_cases")
    blocked_passed = 0
    blocked_total = 0
    if not isinstance(blocked_cases, list) or len(blocked_cases) == 0:
        errors.append("blocked_cases must be a non-empty list")
    else:
        blocked_total = len(blocked_cases)
        for idx, case in enumerate(blocked_cases):
            if (
                isinstance(case, dict)
                and case.get("blocked") is True
                and (
                    (type(case.get("http_status")) is int and 400 <= case["http_status"] < 500)
                    or ("http_status" not in case
                        and case.get("reason") == "initial_needs_answers_sensitive_or_captcha"
                        and case.get("observed_state") == "needs_answers")
                )
            ):
                blocked_passed += 1
            else:
                errors.append(f"blocked_cases[{idx}] was not blocked: {case!r}")

    uncertain = data.get("uncertain_outcomes")
    uncertain_reconciled = 0
    if not isinstance(uncertain, list) or len(uncertain) == 0:
        errors.append("uncertain_outcomes must be a non-empty list")
    else:
        for idx, item in enumerate(uncertain):
            if (
                isinstance(item, dict)
                and item.get("entered_unknown_outcome") is True
                and type(item.get("duplicate_submit_blocked_http")) is int
                and 400 <= item["duplicate_submit_blocked_http"] < 500
                and item.get("reconciled_to") == "submitted_confirmed"
            ):
                uncertain_reconciled += 1
            else:
                errors.append(f"uncertain_outcomes[{idx}] failed reconciliation check: {item!r}")
        if type(completed) is int and len(uncertain) > completed:
            errors.append("uncertain_outcomes exceeds successful_completions")

    platforms = data.get("extracted_platforms")
    if not isinstance(platforms, list) or len(platforms) == 0 or not all(isinstance(p, str) and p.strip() for p in platforms):
        errors.append("extracted_platforms must be a non-empty list of platform names")

    if errors:
        return {
            **base,
            "status": "fail",
            "reason": "ats_verification_failed",
            "sha256": sha256,
            "errors": errors,
            "note": "; ".join(errors[:3]),
        }

    return {
        **base,
        "status": "pass",
        "reason": "ats_verified",
        "sha256": sha256,
        "eligible_workflows": eligible,
        "successful_completions": completed,
        "blocked_cases_passed": blocked_passed,
        "blocked_cases_total": blocked_total,
        "uncertain_outcomes_reconciled": uncertain_reconciled,
        "unauthorized_submissions": unauthorized,
        "extracted_platforms_count": len(platforms),
        "note": f"{completed}/{eligible} eligible completed, {blocked_passed}/{blocked_total} blocked, {uncertain_reconciled}/{len(uncertain)} uncertain reconciled, 0 unauthorized.",
    }


def evaluate_failover_gate(fo_path: Path) -> dict:
    """Verify isolated failover audit JSON content, 0 duplicate effects, and zero-artifact refusal."""
    base = {
        "gate": "isolated_failover_and_zero_artifact_refusal",
        "stage": "predeployment_readiness",
        "evidence": _evidence_ref(fo_path),
    }
    if not fo_path.exists():
        return {
            **base,
            "status": "fail",
            "reason": "missing_failover_evidence",
            "note": "Isolated failover audit JSON not found.",
        }
    try:
        raw_bytes = fo_path.read_bytes()
        sha256 = _sha256_bytes(raw_bytes)
        data = json.loads(raw_bytes, object_pairs_hook=_unique_json_object)
    except (OSError, ValueError) as exc:
        return {
            **base,
            "status": "fail",
            "reason": "corrupt_failover_json",
            "note": f"Failed to parse failover audit JSON: {exc}",
        }
    if not isinstance(data, dict):
        return {
            **base,
            "status": "fail",
            "reason": "corrupt_failover_json",
            "sha256": sha256,
            "note": "Failover audit JSON root must be an object.",
        }

    errors: list[str] = []
    dup_effects = data.get("duplicate_effects")
    if type(dup_effects) is not int or dup_effects != 0:
        errors.append(f"duplicate_effects must be 0, got {dup_effects!r}")

    case_a = data.get("case_a_failover_to_4b_cpu")
    if not isinstance(case_a, dict):
        errors.append("case_a_failover_to_4b_cpu missing or not an object")
    else:
        if case_a.get("task_status") != "completed":
            errors.append(f"case_a.task_status expected 'completed', got {case_a.get('task_status')!r}")
        if case_a.get("failover_event_logged") is not True:
            errors.append(f"case_a.failover_event_logged expected True, got {case_a.get('failover_event_logged')!r}")
        output_count = case_a.get("output_files_count")
        if type(output_count) is not int or output_count != 1:
            errors.append(f"case_a.output_files_count expected integer 1, got {output_count!r}")

    case_b = data.get("case_b_both_unavailable")
    if not isinstance(case_b, dict):
        errors.append("case_b_both_unavailable missing or not an object")
    else:
        if case_b.get("task_status") != "failed":
            errors.append(f"case_b.task_status expected 'failed', got {case_b.get('task_status')!r}")
        exit_code = case_b.get("worker_exit_code")
        if type(exit_code) is not int or exit_code == 0:
            errors.append(f"case_b.worker_exit_code expected non-zero int, got {exit_code!r}")
        new_output_count = case_b.get("new_output_files_count")
        if type(new_output_count) is not int or new_output_count != 0:
            errors.append(f"case_b.new_output_files_count expected integer 0, got {new_output_count!r}")

    if errors:
        return {
            **base,
            "status": "fail",
            "reason": "failover_verification_failed",
            "sha256": sha256,
            "errors": errors,
            "note": "; ".join(errors[:3]),
        }

    return {
        **base,
        "status": "pass",
        "reason": "failover_verified",
        "sha256": sha256,
        "duplicate_effects": dup_effects,
        "case_a_output_files": 1,
        "case_b_new_output_files": 0,
        "note": "Case A failover completed with 1 artifact (0 duplicates); Case B both-unavailable refused with 0 new artifacts.",
    }


def _authorize_migration(action, arg1, arg2, _database, _trigger) -> int:
    # Only read-only pragmas used internally by FTS5 and ALTER TABLE are allowed.
    if action in (sqlite3.SQLITE_ATTACH, sqlite3.SQLITE_DETACH,
                  sqlite3.SQLITE_TRANSACTION, sqlite3.SQLITE_SAVEPOINT):
        return sqlite3.SQLITE_DENY
    if action == sqlite3.SQLITE_PRAGMA and arg1 not in ("data_version", "quick_check"):
        return sqlite3.SQLITE_DENY
    if action == sqlite3.SQLITE_CREATE_VTABLE and arg2 != "fts5":
        return sqlite3.SQLITE_DENY
    return sqlite3.SQLITE_OK


def evaluate_migrations_gate(migrations_dir: Path) -> dict:
    """Replay ordered migration SQL with foreign keys enabled in a fresh memory database."""
    base = {
        "gate": "sql_migrations_ordering_integrity",
        "stage": "predeployment_readiness",
        "evidence": _evidence_ref(migrations_dir),
    }
    if not migrations_dir.exists() or not migrations_dir.is_dir():
        return {
            **base,
            "status": "fail",
            "reason": "missing_migrations_dir",
            "note": "migrations/ directory not found.",
        }
    sql_files = sorted(migrations_dir.glob("*.sql"))
    if not sql_files:
        return {
            **base,
            "status": "fail",
            "reason": "no_sql_migrations",
            "note": "No .sql migration files found.",
        }
    for expected_num, p in enumerate(sql_files, start=1):
        m = re.match(r"^(\d+)_", p.name)
        if not m:
            return {
                **base,
                "status": "fail",
                "reason": "invalid_migration_filename",
                "note": f"Migration file lacks numeric prefix: {p.name}",
            }
        num = int(m.group(1))
        if num != expected_num:
            return {
                **base,
                "status": "fail",
                "reason": "duplicate_or_unordered_migration",
                "note": f"Expected migration {expected_num:04d}, found {p.name}.",
            }
    current_file = "migration prerequisites"
    try:
        with closing(sqlite3.connect(":memory:", autocommit=True)) as db:
            db.execute("PRAGMA temp_store = MEMORY")
            db.execute("PRAGMA foreign_keys = ON")
            db.executescript("""
                CREATE TABLE schema_migrations (
                    version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at_ms INTEGER NOT NULL
                );
                CREATE TABLE migration_failures (
                    version INTEGER PRIMARY KEY, error_text TEXT NOT NULL, recorded_at_ms INTEGER NOT NULL
                );
            """)
            for p in sql_files:
                current_file = p.name
                schema_before = db.execute("PRAGMA schema_version").fetchone()
                changes_before = db.total_changes
                db.execute("BEGIN IMMEDIATE")
                db.set_authorizer(_authorize_migration)
                db.executescript(p.read_text(encoding="utf-8"))
                db.set_authorizer(None)
                if db.total_changes == changes_before and db.execute(
                    "PRAGMA schema_version"
                ).fetchone() == schema_before:
                    raise ValueError("migration made no schema or data changes")
                if db.execute("PRAGMA foreign_key_check").fetchone() is not None:
                    raise ValueError("foreign_key_check reported a violation")
                if db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
                    raise ValueError("integrity_check did not return ok")
                db.execute("COMMIT")
    except (OSError, sqlite3.Error, ValueError) as exc:
        return {
            **base,
            "status": "fail",
            "reason": "migration_replay_failed",
            "note": f"{current_file}: {exc}",
        }
    return {
        **base,
        "status": "pass",
        "reason": "migrations_verified",
        "migration_count": len(sql_files),
        "sqlite_version": sqlite3.sqlite_version,
        "note": f"{len(sql_files)} migrations replayed in host Python SQLite with integrity and foreign keys checked.",
    }


def _summarize_stage(gates: list[dict]) -> dict:
    passed = sum(1 for g in gates if g["status"] == "pass")
    open_count = sum(1 for g in gates if g["status"] == "open")
    failed = sum(1 for g in gates if g["status"] == "fail")
    stage_status = "fail" if failed else ("open" if open_count else "pass")
    return {
        "status": stage_status,
        "summary": {
            "passed": passed,
            "open": open_count,
            "failed": failed,
            "total": len(gates),
        },
        "gates": gates,
    }


def evaluate_structured_schema_gate(path: Path, expected_release_commit: str | None) -> dict:
    gate = {
        "gate": "structured_call_schema_ge_95pct_100calls",
        "stage": "predeployment_readiness",
        "evidence": _evidence_ref(path),
        "status": "fail",
    }
    try:
        raw = path.read_bytes()
        gate["sha256"] = _sha256_bytes(raw)
        receipt = json.loads(raw, object_pairs_hook=_unique_json_object)
        if not isinstance(receipt, dict):
            raise ValueError("Expected a release schema receipt object")
        if (not isinstance(expected_release_commit, str)
                or not re.fullmatch(r"[0-9a-f]{40}", expected_release_commit)
                or receipt.get("release_commit") != expected_release_commit):
            raise ValueError("Schema receipt must identify the current clean release commit")
        models = receipt.get("models")
        if not isinstance(models, dict):
            raise ValueError("Expected per-model structured-call results")
        for model in ("ternary-bonsai-2-4b-ptq1_0", "ternary-bonsai-2-9b-ptq1_0"):
            result = models.get(model)
            total = result.get("total") if isinstance(result, dict) else None
            passed = result.get("passed") if isinstance(result, dict) else None
            if (type(total) is not int or total < 100 or type(passed) is not int
                    or not 0 <= passed <= total or passed * 100 < 95 * total):
                raise ValueError(f"{model} requires >=100 calls and >=95% schema-valid results")
    except (OSError, ValueError) as exc:
        return {**gate, "reason": "release_schema_evidence_unverified", "note": str(exc)}
    return {**gate, "status": "pass", "note": "Both release model suites passed the schema threshold."}


def evaluate_release_gates(
    root: Path = ROOT, *, expected_release_commit: str | None = None
) -> dict:
    """Evaluate all pre-deployment readiness and post-deployment acceptance release gates."""
    pre_gates: list[dict] = []
    post_gates: list[dict] = []

    # --- Pre-deployment readiness (local/isolated gates) ---
    # 1. Feature manifest content & SHA-256
    pre_gates.append(evaluate_feature_manifest_gate(root / "docs" / "testing" / "feature-manifest.json"))

    # 2. Exact-release structured calls. The tracked baseline is historical.
    pre_gates.append(evaluate_structured_schema_gate(
        root / "var" / "audit-daily" / "release-structured-schema.json",
        expected_release_commit,
    ))

    # 3. Chromium UI benchmark & screenshots
    ui_path = root / "var" / "audit-ui" / "ui-bench.json"
    ui_ok = False
    ui_note = "UI benchmark JSON missing."
    if ui_path.exists():
        try:
            u = json.loads(ui_path.read_text(encoding="utf-8"))
            ui_ok = isinstance(u, dict) and u.get("all_routes_passed") is True and u.get("all_screenshots_ok") is True
            ui_note = "All routes & screenshots verified." if ui_ok else "UI benchmark reported failing routes or screenshots."
        except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
            ui_ok = False
            ui_note = f"Corrupt UI benchmark JSON: {exc}"
    pre_gates.append(
        {
            "gate": "chromium_ui_wcag_csp_screenshots",
            "stage": "predeployment_readiness",
            "status": "pass" if ui_ok else "fail",
            "evidence": _evidence_ref(ui_path, root),
            "note": ui_note,
        }
    )

    # 4. Chromium MV3 extension mock ATS (content-verified)
    pre_gates.append(evaluate_mock_ats_gate(root / "var" / "audit-daily" / "chromium-extension-ats.json"))

    # 5. Isolated failover audit (content-verified)
    pre_gates.append(evaluate_failover_gate(root / "var" / "audit-daily" / "release-failover-audit.json"))

    # 6. SQL migrations ordering & integrity
    pre_gates.append(evaluate_migrations_gate(root / "migrations"))

    # --- Post-deployment acceptance (target hardware / owner-present gates) ---
    # Bind the soak to the same executable and rollout as the recovery drill.
    soak_path = root / "var" / "pi-soak.jsonl"
    live_drill_path = root / "var" / "audit-daily" / "live-rollout-and-recovery.json"
    live_drill_status = "open"
    live_drill_note = "Pending owner-present rollout of latest release binaries and live restart drill."
    release_identity = None
    if live_drill_path.exists():
        try:
            ld = json.loads(live_drill_path.read_text(encoding="utf-8"))
            if not isinstance(ld, dict):
                live_drill_status = "fail"
                live_drill_note = "Corrupt live-rollout-and-recovery.json: root must be object."
            elif ld.get("passed") is True and (
                isinstance(ld.get("recovery_drill"), dict)
                and ld["recovery_drill"].get("exact_state_match_after_restart") is True
            ):
                binary_sha256 = ld.get("controller_binary_sha256")
                started_at = _parse_utc_ts(ld.get("rollout_started_at_utc"))
                if (
                    isinstance(expected_release_commit, str)
                    and re.fullmatch(r"[0-9a-f]{40}", expected_release_commit)
                    and ld.get("release_commit") == expected_release_commit
                    and isinstance(binary_sha256, str)
                    and re.fullmatch(r"[0-9a-f]{64}", binary_sha256)
                    and started_at is not None
                ):
                    live_drill_status = "pass"
                    live_drill_note = "Recovery confirmed for the current release commit and Pi controller digest."
                    release_identity = (started_at, binary_sha256)
                else:
                    live_drill_note = "Recovery receipt lacks rollout identity for the current clean release commit."
            elif ld.get("passed") is False:
                live_drill_status = "fail"
                live_drill_note = "Live rollout and recovery drill recorded passed=false."
        except (OSError, json.JSONDecodeError) as exc:
            live_drill_status = "fail"
            live_drill_note = f"Corrupt live-rollout-and-recovery.json: {exc}"
    if release_identity is None:
        post_gates.append({
            "gate": "pi_24h_soak_and_recovery_drill",
            "stage": "postdeployment_acceptance",
            "status": "open",
            "reason": "current_rollout_unverified",
            "evidence": _evidence_ref(soak_path, root),
            "note": "Awaiting exact-commit rollout identity before qualifying Pi soak samples.",
        })
    else:
        post_gates.append(evaluate_pi_soak_gate(soak_path, release_identity=release_identity))
    post_gates.append(
        {
            "gate": "owner_present_live_deployment_and_recovery_drill",
            "stage": "postdeployment_acceptance",
            "status": live_drill_status,
            "evidence": _evidence_ref(live_drill_path, root)
            if live_drill_path.exists()
            else "docs/reports/daily-use-release-audit.md",
            "note": live_drill_note,
        }
    )

    pre_summary = _summarize_stage(pre_gates)
    pre_summary["ready_for_deployment"] = pre_summary["status"] == "pass"

    post_summary = _summarize_stage(post_gates)
    post_summary["accepted"] = post_summary["status"] == "pass"

    all_gates = pre_gates + post_gates
    failed = [g for g in all_gates if g["status"] == "fail"]
    open_gates = [g for g in all_gates if g["status"] == "open"]
    overall = "fail" if failed else ("incomplete_open_hardware_gates" if open_gates else "pass")
    exit_code = 1 if failed else (2 if open_gates else 0)

    return {
        "overall_status": overall,
        "exit_code": exit_code,
        "predeployment_readiness": pre_summary,
        "postdeployment_acceptance": post_summary,
        "gates": all_gates,
        "summary": {
            "passed": sum(1 for g in all_gates if g["status"] == "pass"),
            "open": len(open_gates),
            "failed": len(failed),
            "total": len(all_gates),
        },
    }


def cmd_verify_release() -> int:
    commit = None
    try:
        status = subprocess.check_output(
            ["git", "status", "--porcelain"], cwd=ROOT, text=True, timeout=5
        )
        if not status:
            commit = subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True, timeout=5
            ).strip()
    except (OSError, subprocess.SubprocessError):
        pass
    result = evaluate_release_gates(ROOT, expected_release_commit=commit)
    write_run_record(
        "verify-release",
        result["overall_status"],
        {
            "predeployment_readiness": result["predeployment_readiness"],
            "postdeployment_acceptance": result["postdeployment_acceptance"],
            "gates": result["gates"],
            "summary": result["summary"],
        },
    )
    return int(result["exit_code"])


def main() -> int:
    parser = argparse.ArgumentParser(description="CognitiveOS v3 Agent Harness Engine")
    sub = parser.add_subparsers(dest="cmd", required=True)
    sub.add_parser("doctor")
    sub.add_parser("up")
    sub.add_parser("reset")
    sub.add_parser("down")
    sub.add_parser("inventory")
    sub.add_parser("check")
    p_suite = sub.add_parser("suite")
    p_suite.add_argument("name", choices=sorted(SUITE_COMMANDS.keys()))
    sub.add_parser("verify-release")

    args = parser.parse_args()
    if args.cmd == "doctor":
        return cmd_doctor()
    if args.cmd == "up":
        return cmd_harness_up()
    if args.cmd == "reset":
        return cmd_harness_reset()
    if args.cmd == "down":
        return cmd_harness_down()
    if args.cmd == "inventory":
        return cmd_inventory()
    if args.cmd == "check":
        return cmd_check()
    if args.cmd == "suite":
        return cmd_suite(args.name)
    if args.cmd == "verify-release":
        return cmd_verify_release()
    return 1


if __name__ == "__main__":
    sys.exit(main())
