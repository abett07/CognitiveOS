#!/usr/bin/env python3
"""Isolated inference-unavailable failover audit (Item 3a) using real binaries on a TempDir DB."""

import json
import os
import socket
import secrets
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
import subprocess
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN_CTL = ROOT / "target/release/cognitive-controller"
BIN_WRK = ROOT / "target/release/cognitive-worker"
BIN_CLI = ROOT / "target/release/cogctl"
NOTE = ROOT / "fixtures/project-note.txt"


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def rss_kib(pid):
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmRSS:"):
                return int(line.split()[1])
    except Exception:
        return None
    return None


def main():
    assert BIN_CTL.exists() and BIN_WRK.exists() and BIN_CLI.exists(), "Build release binaries first"
    with tempfile.TemporaryDirectory(prefix="cog-iso-failover-", dir=ROOT / "var") as td:
        td_path = Path(td)
        db = td_path / "ctl.db"
        ctl_sbx = td_path / "ctl-artifacts"
        wrk_sbx = td_path / "wrk-artifacts"
        ctl_sbx.mkdir()
        wrk_sbx.mkdir()

        port = free_port()
        # Only this private route is dropped. Both resident model services stay online.
        class PrimaryRoute(BaseHTTPRequestHandler):
            def do_GET(self):
                if self.path != "/health":
                    self.send_error(404)
                    return
                with opener.open("http://127.0.0.1:18083/health", timeout=3) as upstream:
                    self.send_response(upstream.status)
                    self.end_headers()
                    self.wfile.write(upstream.read())

            def do_POST(self):
                if self.path != "/v1/chat/completions":
                    self.send_error(404)
                    return
                request = urllib.request.Request("http://127.0.0.1:18083" + self.path,
                    data=self.rfile.read(int(self.headers["Content-Length"])),
                    headers={"Content-Type": "application/json"})
                with opener.open(request, timeout=15) as upstream:
                    self.send_response(upstream.status)
                    self.end_headers()
                    self.wfile.write(upstream.read())

            def log_message(self, *args):
                pass
        primary = HTTPServer(("127.0.0.1",0), PrimaryRoute)
        closed_port = primary.server_port
        token = secrets.token_hex(32)
        env = os.environ.copy()
        env["COGNITIVE_AUTH_TOKEN"] = token

        srv = subprocess.Popen(
            [
                str(BIN_CTL),
                "--database",
                str(db),
                "--sandbox-root",
                str(ctl_sbx),
                "--worker-sandbox-root",
                str(wrk_sbx),
                "--serve",
                f"127.0.0.1:{port}",
            ],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        try:
            url = f"http://127.0.0.1:{port}"
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            for _ in range(40):
                try:
                    req = urllib.request.Request(f"{url}/v1/health", headers={"Authorization": f"Bearer {token}"})
                    with opener.open(req, timeout=1) as r:
                        if r.status == 200:
                            break
                except Exception:
                    time.sleep(0.1)
            else:
                raise RuntimeError("isolated controller failed to start")

            # Case A: primary closed_port (down) -> automatic bounded failover to live 4B CPU fallback (18083)
            threading.Thread(target=primary.serve_forever, daemon=True).start()
            with opener.open(f"http://127.0.0.1:{closed_port}/health", timeout=5) as probe:
                assert probe.status == 200
            sub1 = json.loads(
                subprocess.check_output(
                    [
                        str(BIN_CLI),
                        "--controller-url",
                        url,
                        "submit-note",
                        "--request-id",
                        "iso-failover-1",
                        "--note",
                        str(NOTE),
                    ],
                    env=env,
                    text=True,
                )
            )
            assert sub1["task_status"] == "queued", sub1
            primary.shutdown()
            primary.server_close()
            t0 = time.monotonic_ns()
            wrk1 = subprocess.run(
                [
                    str(BIN_WRK),
                    "--controller-url",
                    url,
                    "--sandbox-root",
                    str(wrk_sbx),
                    "--worker-id",
                    "iso-wrk-1",
                    "--inference-endpoint",
                    f"http://127.0.0.1:{closed_port}/v1/chat/completions",
                    "--model-id",
                    "unavailable-primary",
                    "--fallback-inference-endpoint",
                    "http://127.0.0.1:18083/v1/chat/completions",
                    "--fallback-model-id",
                    "ternary-bonsai-2-4b-ptq1_0",
                    "--poll-seconds",
                    "0",
                ],
                env=env,
                timeout=45,
                capture_output=True,
                text=True,
                check=True,
            )
            elapsed_ms = round((time.monotonic_ns() - t0) / 1e6, 2)
            st1 = json.loads(
                subprocess.check_output(
                    [str(BIN_CLI), "--controller-url", url, "goal-status", "--goal-id", sub1["goal_id"]],
                    env=env,
                    text=True,
                )
            )
            artifacts_after_case_a = [str(p) for p in wrk_sbx.rglob("*") if p.is_file()]
            assert st1["task_status"] == "completed", st1
            assert len(artifacts_after_case_a) == 1, artifacts_after_case_a
            assert wrk1.stderr.count('"event":"inference_failover"') == 1, wrk1.stderr
            artifact = json.loads(Path(artifacts_after_case_a[0]).read_text())
            assert artifact["backend_id"] == "llama_http:ternary-bonsai-2-4b-ptq1_0", artifact
            assert not artifact["is_test_fake"]

            # Measure RSS of running 18083 4B CPU fallback and isolated controller
            fb_pid = subprocess.check_output(["systemctl", "--user", "show", "-p", "MainPID", "--value", "bonsai-llama-fallback-18083.service"], text=True).strip().splitlines()[0]
            fb_rss_mib = round((rss_kib(int(fb_pid)) or 0) / 1024.0, 1)
            ctl_rss_mib = round((rss_kib(srv.pid) or 0) / 1024.0, 1)

            # Case B: BOTH primary AND fallback unavailable -> bounded failure, zero extra output artifacts
            sub2 = json.loads(
                subprocess.check_output(
                    [
                        str(BIN_CLI),
                        "--controller-url",
                        url,
                        "submit-note",
                        "--request-id",
                        "iso-both-down-2",
                        "--note",
                        str(NOTE),
                    ],
                    env=env,
                    text=True,
                )
            )
            wrk2 = subprocess.run(
                [
                    str(BIN_WRK),
                    "--controller-url",
                    url,
                    "--sandbox-root",
                    str(wrk_sbx),
                    "--worker-id",
                    "iso-wrk-2",
                    "--inference-endpoint",
                    f"http://127.0.0.1:{closed_port}/v1/chat/completions",
                    "--model-id",
                    "unavailable-primary",
                    "--fallback-inference-endpoint",
                    f"http://127.0.0.1:{closed_port}/v1/chat/completions",
                    "--fallback-model-id",
                    "unavailable-fallback",
                    "--poll-seconds",
                    "0",
                ],
                env=env,
                timeout=45,
                capture_output=True,
                text=True,
            )
            assert wrk2.returncode != 0
            st2 = json.loads(
                subprocess.check_output(
                    [str(BIN_CLI), "--controller-url", url, "goal-status", "--goal-id", sub2["goal_id"]],
                    env=env,
                    text=True,
                )
            )
            artifacts_after_case_b = [str(p) for p in wrk_sbx.rglob("*") if p.is_file()]
            assert set(artifacts_after_case_b) == set(artifacts_after_case_a), artifacts_after_case_b
            assert st2["task_status"] == "failed", st2
            assert wrk2.stderr.count('"event":"inference_failover"') == 1, wrk2.stderr

            batch = []
            cases = json.loads((ROOT / "fixtures/phase11_golden_tasks.json").read_text())["cases"]
            for case in (cases[0],cases[4],cases[8],cases[-1]):
                path = td_path / "daily-note.txt"
                path.write_text(case["note"])
                submitted = json.loads(subprocess.check_output([BIN_CLI, "--controller-url",url,
                    "submit-note","--request-id",case["id"],"--note",path],env=env))
                before = set(wrk_sbx.rglob("classification.json"))
                started = time.monotonic()
                worker = subprocess.run(wrk1.args, env=env, capture_output=True, text=True, timeout=45, check=True)
                ms = round(1000*(time.monotonic()-started),1)
                completed = json.loads(worker.stdout)
                assert completed["goal_id"] == submitted["goal_id"] and completed["task_status"] == "completed"
                assert len(set(wrk_sbx.rglob("classification.json")) - before) == 1
                batch.append({"fixture_id":case["id"],"category":completed["category"],"expected":case["expected_category"],
                    "latency_ms":ms,"fallback_rss_mib":round(rss_kib(int(fb_pid))/1024,1)})
            report = {
                "duplicate_effects": (
                    len(artifacts_after_case_a) - 1
                    + len(set(artifacts_after_case_b) - set(artifacts_after_case_a))
                ),
                "primary_route_state_at_submit":"healthy; dropped after queued response",
                "sequential_golden_notes":batch,
                "case_a_failover_to_4b_cpu": {
                    "goal_id": st1["goal_id"],
                    "task_id": st1["task_id"],
                    "task_status": st1["task_status"],
                    "category": st1["category"],
                    "artifact_backend": artifact["backend_id"],
                    "failover_event_logged": "inference_failover" in wrk1.stderr,
                    "latency_ms": elapsed_ms,
                    "output_files_count": len(artifacts_after_case_a),
                    "fallback_4b_cpu_rss_mib": fb_rss_mib,
                    "isolated_controller_rss_mib": ctl_rss_mib,
                },
                "case_b_both_unavailable": {
                    "goal_id": st2["goal_id"],
                    "task_id": st2["task_id"],
                    "task_status": st2["task_status"],
                    "worker_exit_code": wrk2.returncode,
                    "new_output_files_count": len(set(artifacts_after_case_b) - set(artifacts_after_case_a)),
                },
            }
            out_path = ROOT / "var/audit-daily/release-failover-audit.json"
            out_path.parent.mkdir(parents=True, exist_ok=True)
            out_path.write_text(json.dumps(report, indent=2) + "\n")
            print(json.dumps(report, indent=2))
        finally:
            primary.server_close()
            srv.terminate()
            srv.wait(timeout=5)


if __name__ == "__main__":
    main()
