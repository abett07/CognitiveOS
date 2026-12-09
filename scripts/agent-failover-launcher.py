#!/usr/bin/env python3
"""CognitiveOS v3 §13.3 Antigravity <-> Codex single-writer quota failover launcher.

Enforces an exclusive OS flock per worktree so only one coding agent writes at a time.
On quota/rate-limit exhaustion of the primary agent, verifies HANDOFF.md and fails over
deterministically to the standby agent (Antigravity -> Codex or Codex -> Antigravity).
"""

import argparse
import fcntl
import hashlib
import json
import os
import shlex
import subprocess
import sys
import time
from pathlib import Path

LOCK_HELD_EXIT = 73
QUOTA_EXIT_CODES = {42, 75}
QUOTA_MARKERS = (
    "quota",
    "rate limit",
    "rate_limit",
    "429",
    "resource_exhausted",
    "insufficient_quota",
    "usage limit",
)


def sha256_file(path: Path) -> str:
    if not path.is_file():
        return "missing"
    return hashlib.sha256(path.read_bytes()).hexdigest()


def is_quota_exhaustion(exit_code: int, stdout: str, stderr: str) -> bool:
    if exit_code in QUOTA_EXIT_CODES:
        return True
    combined = f"{stdout}\n{stderr}".lower()
    return any(marker in combined for marker in QUOTA_MARKERS)


def append_audit(audit_path: Path, event: dict) -> None:
    audit_path.parent.mkdir(parents=True, exist_ok=True)
    with audit_path.open("a", encoding="utf-8") as fh:
        fh.write(json.dumps(event, sort_keys=True) + "\n")


def run_agent(
    agent_name: str,
    cmd_str: str,
    repo: Path,
    handoff: Path,
    failover_from: str | None,
) -> tuple[int, str, str]:
    env = os.environ.copy()
    env["COGNITIVE_ACTIVE_AGENT"] = agent_name
    env["COGNITIVE_HANDOFF_PATH"] = str(handoff)
    if failover_from:
        env["COGNITIVE_FAILOVER_FROM"] = failover_from
    else:
        env.pop("COGNITIVE_FAILOVER_FROM", None)

    argv = shlex.split(cmd_str)
    if not argv:
        raise ValueError(f"empty command for agent '{agent_name}'")

    proc = subprocess.run(
        argv,
        cwd=str(repo),
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )
    return proc.returncode, proc.stdout, proc.stderr


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Single-writer Antigravity <-> Codex quota failover launcher (§13.3)."
    )
    parser.add_argument("--repo", default=".", help="Target repository/worktree root.")
    parser.add_argument(
        "--primary",
        choices=("antigravity", "codex"),
        default="antigravity",
        help="Primary coding agent to run first.",
    )
    parser.add_argument("--antigravity-cmd", required=True, help="Command to invoke Antigravity.")
    parser.add_argument("--codex-cmd", required=True, help="Command to invoke Codex.")
    parser.add_argument("--handoff", default="HANDOFF.md", help="Relative or absolute handoff path.")
    parser.add_argument(
        "--lock-file",
        default="var/agent-worktree.lock",
        help="Exclusive per-worktree lock file path.",
    )
    parser.add_argument(
        "--audit-log",
        default="var/agent-failover-audit.jsonl",
        help="JSONL audit log path.",
    )
    parser.add_argument(
        "--max-failovers",
        type=int,
        default=1,
        help="Maximum failover hops (0 disables failover; default 1).",
    )
    args = parser.parse_args()

    repo = Path(args.repo).resolve()
    handoff = Path(args.handoff)
    if not handoff.is_absolute():
        handoff = repo / handoff
    lock_path = Path(args.lock_file)
    if not lock_path.is_absolute():
        lock_path = repo / lock_path
    audit_path = Path(args.audit_log)
    if not audit_path.is_absolute():
        audit_path = repo / audit_path

    lock_path.parent.mkdir(parents=True, exist_ok=True)
    lock_fd = os.open(str(lock_path), os.O_CREAT | os.O_RDWR, 0o600)
    try:
        try:
            fcntl.flock(lock_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            sys.stderr.write(f"LOCK_HELD: another writer holds {lock_path}\n")
            return LOCK_HELD_EXIT

        def write_lock_meta(active_agent: str) -> None:
            meta = json.dumps(
                {
                    "active_agent": active_agent,
                    "pid": os.getpid(),
                    "repo": str(repo),
                    "updated_epoch_s": int(time.time()),
                },
                sort_keys=True,
            )
            os.ftruncate(lock_fd, 0)
            os.lseek(lock_fd, 0, os.SEEK_SET)
            os.write(lock_fd, (meta + "\n").encode("utf-8"))
            os.fsync(lock_fd)

        commands = {
            "antigravity": args.antigravity_cmd,
            "codex": args.codex_cmd,
        }
        standby = "codex" if args.primary == "antigravity" else "antigravity"

        current = args.primary
        failover_from: str | None = None
        failovers_used = 0

        while True:
            write_lock_meta(current)
            before_sha = sha256_file(handoff)
            rc, out, err = run_agent(current, commands[current], repo, handoff, failover_from)
            after_sha = sha256_file(handoff)

            if out:
                sys.stdout.write(out)
            if err:
                sys.stderr.write(err)

            append_audit(
                audit_path,
                {
                    "ts_epoch_s": int(time.time()),
                    "agent": current,
                    "failover_from": failover_from,
                    "exit_code": rc,
                    "handoff_before_sha256": before_sha,
                    "handoff_after_sha256": after_sha,
                },
            )

            if rc == 0:
                return 0

            if failovers_used < args.max_failovers and is_quota_exhaustion(rc, out, err):
                failovers_used += 1
                failover_from = current
                current = standby if current == args.primary else args.primary
                append_audit(
                    audit_path,
                    {
                        "ts_epoch_s": int(time.time()),
                        "event": "quota_failover_triggered",
                        "from": failover_from,
                        "to": current,
                        "handoff_sha256": after_sha,
                    },
                )
                continue

            return rc
    finally:
        try:
            fcntl.flock(lock_fd, fcntl.LOCK_UN)
        finally:
            os.close(lock_fd)


if __name__ == "__main__":
    raise SystemExit(main())
