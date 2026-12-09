#!/usr/bin/env python3
"""
CognitiveOS v3 Headless Chromium 158 UI Benchmark & Screenshot Verifier (`scripts/bench-ui-chromium.py`).

Spawns an isolated `target/release/cognitive-controller` on a temporary SQLite DB and
ephemeral loopback port (zero impact on live services), measures:
- Raw HTML & gzip-compressed payload bytes across core operator routes
- 20-sample HTTP latency (median & p95) per route
- WCAG 2.2 AA structural checks (lang="en", skip-link, #main-content, strict CSP, dark-mode tokens)
- Real headless Chromium 158 desktop (1440x900) and mobile (390x844) PNG screenshots

Writes `var/audit-ui/ui-bench.json` and PNG screenshots under `var/audit-ui/`.
"""

from __future__ import annotations

import gzip
import http.server
import json
import os
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release" / "cognitive-controller"
OUT_DIR = ROOT / "var" / "audit-ui"
TOKEN = "cogos-ui-bench-isolated-ephemeral-token-2026"

ROUTES = [
    "/dashboard",
    "/dashboard/models",
    "/dashboard/observatory",
    "/dashboard/evolution",
    "/dashboard/projects",
    "/dashboard/mobile",
]


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def wait_ready(base_url: str, timeout_s: float = 10.0) -> None:
    deadline = time.time() + timeout_s
    while time.time() < deadline:
        try:
            req = urllib.request.Request(
                f"{base_url}/v1/health",
                headers={"Authorization": f"Bearer {TOKEN}"},
            )
            with urllib.request.urlopen(req, timeout=1.0) as r:
                if r.status == 200:
                    return
        except Exception:
            time.sleep(0.1)
    raise RuntimeError("Isolated cognitive-controller did not become ready in time")


def measure_route(base_url: str, path: str, samples: int = 20) -> dict:
    latencies_ms: list[float] = []
    raw_bytes = b""
    csp_header = ""
    for _ in range(samples):
        req = urllib.request.Request(
            f"{base_url}{path}",
            headers={"Authorization": f"Bearer {TOKEN}"},
        )
        t0 = time.perf_counter()
        with urllib.request.urlopen(req, timeout=5.0) as r:
            body = r.read()
            csp_header = r.headers.get("Content-Security-Policy", "")
        latencies_ms.append((time.perf_counter() - t0) * 1000.0)
        raw_bytes = body

    gz_bytes = gzip.compress(raw_bytes, compresslevel=6)
    html = raw_bytes.decode("utf-8", errors="replace")
    lat_sorted = sorted(latencies_ms)
    p95_idx = min(len(lat_sorted) - 1, int(len(lat_sorted) * 0.95))

    checks = {
        "has_lang_en": '<html lang="en">' in html,
        "has_skip_link": 'class="skip-link" href="#main-content"' in html,
        "has_main_landmark": '<main id="main-content"' in html,
        "has_dark_tokens": "@media(prefers-color-scheme:dark)" in html,
        "has_reduced_motion": "@media(prefers-reduced-motion:reduce)" in html,
        "has_strict_csp": "default-src 'none'" in csp_header,
        "zero_script_tags": "<script" not in html,
    }
    return {
        "route": path,
        "raw_bytes": len(raw_bytes),
        "gzip_bytes": len(gz_bytes),
        "median_ms": round(statistics.median(latencies_ms), 3),
        "p95_ms": round(lat_sorted[p95_idx], 3),
        "checks": checks,
        "all_checks_passed": all(checks.values()),
    }


def capture_screenshot(chromium: str, url: str, out_png: Path, width: int, height: int) -> dict:
    cmd = [
        chromium,
        "--headless=new",
        "--no-sandbox",
        "--disable-gpu",
        "--hide-scrollbars",
        f"--window-size={width},{height}",
        f"--screenshot={out_png}",
        url,
    ]
    t0 = time.perf_counter()
    proc = subprocess.run(cmd, capture_output=True, text=True, timeout=30)
    elapsed_ms = round((time.perf_counter() - t0) * 1000.0, 1)
    ok = proc.returncode == 0 and out_png.exists() and out_png.stat().st_size > 1000
    return {
        "url": url,
        "output": str(out_png.relative_to(ROOT)),
        "viewport": f"{width}x{height}",
        "ok": ok,
        "bytes": out_png.stat().st_size if out_png.exists() else 0,
        "capture_ms": elapsed_ms,
    }


def start_auth_screenshot_proxy(target_base_url: str) -> tuple[http.server.ThreadingHTTPServer, str]:
    """Localhost-only proxy used solely to attach the ephemeral Bearer token for headless Chromium screenshots."""
    class ProxyHandler(http.server.BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            req = urllib.request.Request(
                f"{target_base_url}{self.path}",
                headers={"Authorization": f"Bearer {TOKEN}"},
            )
            with urllib.request.urlopen(req, timeout=5.0) as resp:
                data = resp.read()
                self.send_response(resp.status)
                for k, v in resp.headers.items():
                    if k.lower() in ("content-type", "content-security-policy", "cache-control"):
                        self.send_header(k, v)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        def log_message(self, fmt: str, *args: object) -> None:
            return

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), ProxyHandler)
    port = server.server_address[1]
    t = threading.Thread(target=server.serve_forever, daemon=True)
    t.start()
    return server, f"http://127.0.0.1:{port}"


def main() -> int:
    if not BIN.exists():
        raise SystemExit(f"ERROR: {BIN} not found. Run `cargo build --release --offline -p cognitive-controller`.")

    chromium = shutil.which("chromium") or "/snap/bin/chromium"
    if not Path(chromium).exists():
        raise SystemExit(f"ERROR: Chromium binary not found at {chromium}")

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    port = free_port()
    base_url = f"http://127.0.0.1:{port}"

    with tempfile.TemporaryDirectory(prefix="cogos-ui-bench-") as tmp:
        tmp_path = Path(tmp)
        db_path = tmp_path / "controller.db"
        sandbox = tmp_path / "sandbox"
        sandbox.mkdir()

        env = os.environ.copy()
        env["COGNITIVE_AUTH_TOKEN"] = TOKEN

        proc = subprocess.Popen(
            [
                str(BIN),
                "--database",
                str(db_path),
                "--sandbox-root",
                str(sandbox),
                "--serve",
                f"127.0.0.1:{port}",
            ],
            cwd=str(ROOT),
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            wait_ready(base_url)
            route_results = [measure_route(base_url, r) for r in ROUTES]
            proxy_srv, proxy_url = start_auth_screenshot_proxy(base_url)
            try:
                screenshots = [
                    capture_screenshot(chromium, f"{proxy_url}/dashboard", OUT_DIR / "dashboard-desktop.png", 1440, 900),
                    capture_screenshot(chromium, f"{proxy_url}/dashboard/models", OUT_DIR / "models-desktop.png", 1440, 900),
                    capture_screenshot(chromium, f"{proxy_url}/dashboard/observatory", OUT_DIR / "observatory-desktop.png", 1440, 900),
                    capture_screenshot(chromium, f"{proxy_url}/dashboard/evolution", OUT_DIR / "evolution-desktop.png", 1440, 900),
                    capture_screenshot(chromium, f"{proxy_url}/dashboard/mobile", OUT_DIR / "mobile.png", 390, 844),
                ]
            finally:
                proxy_srv.shutdown()
                proxy_srv.server_close()
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()

    report = {
        "timestamp_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "chromium_binary": chromium,
        "routes": route_results,
        "screenshots": screenshots,
        "all_routes_passed": all(r["all_checks_passed"] for r in route_results),
        "all_screenshots_ok": all(s["ok"] for s in screenshots),
    }
    out_json = OUT_DIR / "ui-bench.json"
    out_json.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))

    if not report["all_routes_passed"] or not report["all_screenshots_ok"]:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
