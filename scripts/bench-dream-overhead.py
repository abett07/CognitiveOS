#!/usr/bin/env python3
"""
Phase E4 Dream-Overhead & Real Local-Model Dream Smoke Benchmark (`scripts/bench-dream-overhead.py`).

Measures:
1. Interactive baseline HTTP latency (`/v1/health`) with evolution disabled.
2. Deterministic autonomous micro-dream SQLite + HTTP latency on an isolated controller.
3. Real local-model structured JSON dream proposal generation against the already-running
   `127.0.0.1:18083` (`Ternary-Bonsai-2-4B-PTQ1_0`, CPU-only, 0 MiB VRAM, zero impact on 8080).

Writes `var/audit-evolution/dream-overhead.json`.
"""

from __future__ import annotations

import json
import os
import socket
import statistics
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release" / "cognitive-controller"
OUT_PATH = ROOT / "var" / "audit-evolution" / "dream-overhead.json"
TOKEN = "cogos-dream-overhead-bench-token-2026-abcdef"
LOCAL_4B_URL = "http://127.0.0.1:18083/v1/chat/completions"


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def req_json(url: str, method: str = "GET", body: dict | None = None, bearer: str | None = TOKEN) -> tuple[int, dict, float]:
    hdrs = {}
    if bearer:
        hdrs["Authorization"] = f"Bearer {bearer}"
    data = None
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        hdrs["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=hdrs, method=method)
    t0 = time.perf_counter()
    with urllib.request.urlopen(req, timeout=30) as r:
        raw = r.read().decode("utf-8")
        elapsed = (time.perf_counter() - t0) * 1000.0
        return r.status, json.loads(raw), round(elapsed, 3)


def main() -> int:
    if not BIN.exists():
        raise SystemExit(f"ERROR: {BIN} missing. Run `cargo build --release --offline -p cognitive-controller`.")

    port = free_port()
    base = f"http://127.0.0.1:{port}"
    OUT_PATH.parent.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(prefix="cogos-dream-bench-") as tmp:
        tmp_p = Path(tmp)
        env = os.environ.copy()
        env["COGNITIVE_AUTH_TOKEN"] = TOKEN
        proc = subprocess.Popen(
            [
                str(BIN),
                "--database",
                str(tmp_p / "controller.db"),
                "--sandbox-root",
                str(tmp_p / "sandbox"),
                "--serve",
                f"127.0.0.1:{port}",
            ],
            cwd=str(ROOT),
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            for _ in range(50):
                try:
                    st, _, _ = req_json(f"{base}/v1/health")
                    if st == 200:
                        break
                except Exception:
                    time.sleep(0.1)

            # 1. Baseline interactive latency (20 samples, evolution paused)
            base_lats = [req_json(f"{base}/v1/health")[2] for _ in range(20)]

            # 2. Opt in, seed 4 episodes, run 10 deterministic autonomous micro dreams
            req_json(f"{base}/v1/evolution/pause", "POST", {"paused": False, "reason": "bench"})
            for i in range(4):
                req_json(
                    f"{base}/v1/evolution/episodes",
                    "POST",
                    {
                        "source_event_key": f"bench-ep-{i}",
                        "scope": "bench.scope",
                        "outcome_class": "verified_success" if i % 2 == 0 else "failed",
                        "evidence_sha256": f"{i:064x}",
                        "summary": f"Benchmark synthetic episode {i}",
                    },
                )
            dream_lats = []
            for i in range(10):
                _, _, ms = req_json(
                    f"{base}/v1/evolution/dreams/autonomous",
                    "POST",
                    {
                        "scope": "bench.scope",
                        "idempotency_key": f"bench-dream-{i}",
                        "budget_tokens": 256,
                    },
                )
                dream_lats.append(ms)

            after_lats = [req_json(f"{base}/v1/health")[2] for _ in range(20)]
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()

    # 3. Real local-model structured JSON dream proposal smoke (127.0.0.1:18083, 4B CPU, 0 MiB VRAM)
    real_model_result: dict = {"endpoint": LOCAL_4B_URL, "available": False}
    try:
        prompt = (
            "You are CognitiveOS Dream Processor. Return ONLY valid JSON with keys "
            '{"kind":"memory_correction_proposal","claim":"...","confidence":"low|medium|high"}. '
            "Evidence: Episode 1 says deadline Thursday; Episode 2 owner correction says deadline Friday."
        )
        st, resp, ms = req_json(
            LOCAL_4B_URL,
            "POST",
            {
                "model": "ternary-bonsai-2-4b-ptq1_0",
                "messages": [{"role": "user", "content": prompt}],
                "temperature": 0.0,
                "max_tokens": 120,
                "chat_template_kwargs": {"enable_thinking": False},
            },
            bearer=None,
        )
        content = resp["choices"][0]["message"]["content"].strip()
        # Strip optional markdown code fences
        cleaned = content
        if cleaned.startswith("```"):
            cleaned = "\n".join(l for l in cleaned.splitlines() if not l.strip().startswith("```")).strip()
        parsed_ok = False
        parsed_obj = None
        try:
            parsed_obj = json.loads(cleaned)
            parsed_ok = isinstance(parsed_obj, dict) and "claim" in parsed_obj
        except Exception:
            pass
        usage = resp.get("usage", {})
        real_model_result = {
            "endpoint": LOCAL_4B_URL,
            "model_id": "ternary-bonsai-2-4b-ptq1_0 (CPU-only, 0 MiB VRAM)",
            "available": True,
            "http_status": st,
            "latency_ms": ms,
            "prompt_tokens": usage.get("prompt_tokens"),
            "completion_tokens": usage.get("completion_tokens"),
            "schema_valid_json": parsed_ok,
            "parsed_proposal": parsed_obj,
        }
    except Exception as exc:
        real_model_result["error"] = str(exc)

    report = {
        "timestamp_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "baseline_health_median_ms": round(statistics.median(base_lats), 3),
        "baseline_health_p95_ms": round(sorted(base_lats)[19], 3),
        "post_dream_health_median_ms": round(statistics.median(after_lats), 3),
        "post_dream_health_p95_ms": round(sorted(after_lats)[19], 3),
        "deterministic_autonomous_dream_median_ms": round(statistics.median(dream_lats), 3),
        "deterministic_autonomous_dream_p95_ms": round(sorted(dream_lats)[9], 3),
        "real_local_model_dream_smoke": real_model_result,
    }
    OUT_PATH.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
