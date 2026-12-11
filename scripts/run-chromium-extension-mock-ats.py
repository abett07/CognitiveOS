#!/usr/bin/env python3
"""Real Chromium 158 + MV3 Browser Extension (`extension/`) end-to-end test against local
mock ATS HTML pages (`greenhouse_mock.html`, `lever_mock.html`, `ashby_mock.html`) and an
isolated `cognitive-controller` binary. Pure Python stdlib (zero external pip deps).
"""

import base64
import hashlib
import http.server
import json
import os
import socket
import struct
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN_CTL = ROOT / "target/release/cognitive-controller"
BIN_CLI = ROOT / "target/release/cogctl"
EXT_DIR = ROOT / "extension"
EXTRACTOR_JS = (EXT_DIR / "extractor.js").read_text(encoding="utf-8")


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class CdpClient:
    """Minimal RFC 6455 WebSocket client for Chrome DevTools Protocol."""

    def __init__(self, ws_url: str, timeout: float = 15.0):
        assert ws_url.startswith("ws://")
        rest = ws_url[5:]
        host_port, path = rest.split("/", 1)
        path = "/" + path
        host, port_s = host_port.split(":")
        self.sock = socket.create_connection((host, int(port_s)), timeout=timeout)
        key = base64.b64encode(os.urandom(16)).decode()
        req = (
            f"GET {path} HTTP/1.1\r\n"
            f"Host: {host_port}\r\n"
            f"Upgrade: websocket\r\n"
            f"Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            f"Sec-WebSocket-Version: 13\r\n\r\n"
        )
        self.sock.sendall(req.encode())
        buf = b""
        while b"\r\n\r\n" not in buf:
            buf += self.sock.recv(4096)
        assert b"101 " in buf.split(b"\r\n", 1)[0], buf[:120]
        self._extra = buf.split(b"\r\n\r\n", 1)[1]
        self._id = 0

    def _recv_exact(self, n: int) -> bytes:
        while len(self._extra) < n:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise EOFError("CDP socket closed")
            self._extra += chunk
        out, self._extra = self._extra[:n], self._extra[n:]
        return out

    def _send_text(self, text: str):
        payload = text.encode("utf-8")
        mask = os.urandom(4)
        header = bytearray([0x81])
        length = len(payload)
        if length < 126:
            header.append(0x80 | length)
        elif length < 65536:
            header.append(0x80 | 126)
            header.extend(struct.pack("!H", length))
        else:
            header.append(0x80 | 127)
            header.extend(struct.pack("!Q", length))
        header.extend(mask)
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        self.sock.sendall(bytes(header) + masked)

    def _recv_frame(self) -> str:
        while True:
            b1, b2 = self._recv_exact(2)
            opcode = b1 & 0x0F
            length = b2 & 0x7F
            if length == 126:
                length = struct.unpack("!H", self._recv_exact(2))[0]
            elif length == 127:
                length = struct.unpack("!Q", self._recv_exact(8))[0]
            data = self._recv_exact(length)
            if opcode == 0x8:
                raise EOFError("CDP close frame")
            if opcode == 0x9:  # ping -> pong
                self.sock.sendall(bytes([0x8A, 0x80]) + b"\x00\x00\x00\x00")
                continue
            if opcode == 0x1:
                return data.decode("utf-8")

    def call(self, method: str, params: dict | None = None):
        self._id += 1
        cid = self._id
        self._send_text(json.dumps({"id": cid, "method": method, "params": params or {}}))
        while True:
            msg = json.loads(self._recv_frame())
            if msg.get("id") == cid:
                if "error" in msg:
                    raise RuntimeError(f"CDP {method} error: {msg['error']}")
                return msg.get("result", {})

    def eval_js(self, expr: str, await_promise: bool = True):
        res = self.call(
            "Runtime.evaluate",
            {
                "expression": expr,
                "returnByValue": True,
                "awaitPromise": await_promise,
            },
        )
        if "exceptionDetails" in res:
            raise RuntimeError(f"JS exception: {res['exceptionDetails']}")
        return res.get("result", {}).get("value")

    def close(self):
        try:
            self.sock.close()
        except Exception:
            pass


def start_mock_ats_server(port: int):
    pages = {
        "/greenhouse": (ROOT / "fixtures/ats/greenhouse_mock.html").read_bytes(),
        "/lever": (ROOT / "fixtures/ats/lever_mock.html").read_bytes(),
        "/ashby": (ROOT / "fixtures/ats/ashby_mock.html").read_bytes(),
    }
    submissions = []

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, fmt, *args):
            pass

        def do_GET(self):
            if self.path in pages:
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.end_headers()
                self.wfile.write(pages[self.path])
                return
            self.send_response(404)
            self.end_headers()

        def do_POST(self):
            n = int(self.headers.get("Content-Length", "0"))
            body = self.rfile.read(n)
            submissions.append((self.path, len(body), hashlib.sha256(body).hexdigest()))
            resp = json.dumps({"status": "received", "path": self.path}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(resp)

    srv = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    return srv, submissions


def api_json(opener, base_url, token, path, method="GET", body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(
        f"{base_url}{path}",
        data=data,
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"},
        method=method,
    )
    try:
        with opener.open(req, timeout=10) as r:
            return r.status, json.loads(r.read().decode())
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8", errors="replace")
        try:
            return e.code, json.loads(raw)
        except Exception:
            return e.code, {"raw_error": raw}


def main():
    assert BIN_CTL.exists() and BIN_CLI.exists(), "Build release binaries first"
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    with tempfile.TemporaryDirectory(prefix="cog-chromium-ext-") as td:
        td_path = Path(td)
        db = td_path / "ctl.db"
        sbx = td_path / "artifacts"
        sbx.mkdir()
        chrome_profile = td_path / "chrome-profile"

        # 1. Import synthetic owner profile into isolated DB
        imp = json.loads(
            subprocess.check_output(
                [
                    str(BIN_CLI),
                    "--database",
                    str(db),
                    "--sandbox-root",
                    str(sbx),
                    "career-profile-import",
                    "--file",
                    str(ROOT / "fixtures/ats/candidate_profile.synthetic.json"),
                ],
                text=True,
            )
        )
        profile_id = imp["profile_id"]

        # 2. Start isolated cognitive-controller & local mock ATS HTTP server
        ctl_port = free_port()
        ats_port = free_port()
        cdp_port = free_port()
        token = "chromium-extension-audit-token-0123456789abcdef"
        env = os.environ.copy()
        env["COGNITIVE_AUTH_TOKEN"] = token

        ctl_proc = subprocess.Popen(
            [
                str(BIN_CTL),
                "--database",
                str(db),
                "--sandbox-root",
                str(sbx),
                "--serve",
                f"127.0.0.1:{ctl_port}",
            ],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        ats_srv, ats_submissions = start_mock_ats_server(ats_port)
        chrome_proc = None

        try:
            ctl_url = f"http://127.0.0.1:{ctl_port}"
            for _ in range(40):
                try:
                    st, _ = api_json(opener, ctl_url, token, "/v1/health")
                    if st == 200:
                        break
                except Exception:
                    time.sleep(0.1)
            else:
                raise RuntimeError("isolated controller did not start")

            # 3. Launch real headless Chromium 158 with our MV3 extension loaded
            chrome_proc = subprocess.Popen(
                [
                    "/snap/bin/chromium",
                    "--headless=new",
                    "--no-sandbox",
                    "--disable-gpu",
                    f"--remote-debugging-port={cdp_port}",
                    f"--user-data-dir={chrome_profile}",
                    f"--disable-extensions-except={EXT_DIR}",
                    f"--load-extension={EXT_DIR}",
                    f"http://127.0.0.1:{ats_port}/greenhouse",
                ],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )

            # Locate our extension's MV3 service worker (`background.js`) and page target
            ext_id = None
            page_ws = None
            for _ in range(50):
                try:
                    with opener.open(f"http://127.0.0.1:{cdp_port}/json/list", timeout=1) as r:
                        targets = json.loads(r.read().decode())
                    for t in targets:
                        if t.get("type") == "page" and f"127.0.0.1:{ats_port}" in t.get("url", ""):
                            page_ws = t["webSocketDebuggerUrl"]
                        if t.get("type") == "service_worker" and t.get("url", "").endswith("/background.js"):
                            # Identify our CognitiveOS extension by verifying chrome.runtime.getManifest().name
                            sw = CdpClient(t["webSocketDebuggerUrl"])
                            try:
                                name = sw.eval_js("chrome.runtime.getManifest().name")
                                if name == "CognitiveOS Career Companion":
                                    ext_id = t["url"].split("/")[2]
                            finally:
                                sw.close()
                    if ext_id and page_ws:
                        break
                except Exception:
                    pass
                time.sleep(0.25)
            assert ext_id and page_ws, f"Failed to locate CognitiveOS MV3 extension (ext_id={ext_id}, page_ws={page_ws})"

            # Open popup.html in a tab inside Chromium so we can invoke real chrome.storage.local & chrome.runtime.sendMessage -> background.js!
            with opener.open(
                urllib.request.Request(
                    f"http://127.0.0.1:{cdp_port}/json/new?chrome-extension://{ext_id}/popup.html",
                    method="PUT",
                ),
                timeout=5,
            ) as r:
                popup_target = json.loads(r.read().decode())
            popup_cdp = CdpClient(popup_target["webSocketDebuggerUrl"])
            page_cdp = CdpClient(page_ws)
            page_cdp.call("Page.enable")

            for _ in range(30):
                ready_ext = popup_cdp.eval_js(
                    "Boolean(typeof chrome !== 'undefined' && chrome.storage && chrome.storage.local && chrome.runtime)",
                    await_promise=False,
                )
                if ready_ext:
                    break
                time.sleep(0.1)
            assert ready_ext, "extension popup page did not initialize chrome.storage.local"

            # Seed extension storage using real MV3 chrome.storage.local API
            popup_cdp.eval_js(
                f"""new Promise((resolve) => {{
                    chrome.storage.local.set({{
                        controllerUrl: {json.dumps(ctl_url)},
                        bearerToken: {json.dumps(token)},
                        profileId: {json.dumps(profile_id)},
                        timezone: "America/Chicago"
                    }}, () => resolve(true));
                }})"""
            )

            # Verify LIST_PROFILES round-trip through MV3 background.js -> isolated controller
            prof_resp = popup_cdp.eval_js(
                'new Promise(r => chrome.runtime.sendMessage({type: "LIST_PROFILES"}, r))'
            )
            assert prof_resp["ok"] is True and len(prof_resp["profiles"]) == 1, prof_resp

            browser_results = {
                "chromium_version": subprocess.check_output(["/snap/bin/chromium", "--version"], text=True).strip(),
                "extension_id": ext_id,
                "extension_name": "CognitiveOS Career Companion",
                "eligible_workflows": 0,
                "successful_completions": 0,
                "unauthorized_submissions": 0,
                "blocked_cases": [],
                "uncertain_outcomes": [],
                "extracted_platforms": [],
            }

            now_ms = int(time.time() * 1000)

            for platform in ["greenhouse", "lever", "ashby"]:
                page_cdp.call("Page.navigate", {"url": f"http://127.0.0.1:{ats_port}/{platform}"})
                time.sleep(0.6)
                extracted = page_cdp.eval_js(EXTRACTOR_JS, await_promise=False)
                assert extracted["job"]["ats_platform"] == platform, extracted
                browser_results["extracted_platforms"].append(platform)

                # Save job to Inbox through real MV3 extension message -> background.js -> /v1/inbox
                inbox_res = popup_cdp.eval_js(
                    f'new Promise(r => chrome.runtime.sendMessage({{type: "SAVE_JOB_TO_INBOX", extracted: {json.dumps(extracted)}}}, r))'
                )
                assert inbox_res["ok"] is True, inbox_res

                # Prepare application & start mock draft through real MV3 extension -> background.js -> /v1/career/prepare
                prep_res = popup_cdp.eval_js(
                    f'new Promise(r => chrome.runtime.sendMessage({{type: "QUEUE_PREPARE_APPLICATION", extracted: {json.dumps(extracted)}, profileId: {json.dumps(profile_id)}}}, r))'
                )
                assert prep_res["ok"] is True, prep_res
                draft = prep_res["result"]["mock_draft"]
                assert draft is not None
                draft_id = draft["id"]

                # All 3 start blocked in needs_answers (unknown sensitive fields / CAPTCHA)
                assert draft["state"] == "needs_answers", draft
                browser_results["blocked_cases"].append(
                    {"platform": platform, "reason": "initial_needs_answers_sensitive_or_captcha",
                     "observed_state": draft["state"], "blocked": True}
                )

                if platform == "ashby":
                    # Ashby has captcha_present=true extracted from DOM -> must stay blocked even after supplying sensitive answer
                    assert extracted["job"]["captcha_present"] is True
                    st, revised = api_json(
                        opener,
                        ctl_url,
                        token,
                        f"/v1/career/mock/{draft_id}/decide",
                        "POST",
                        {
                            "expected_version": 1,
                            "decision": {"action": "revise", "answers": {"export_control_attestation": "yes"}},
                            "now_ms": now_ms + 10,
                        },
                    )
                    assert st == 200 and revised["draft"]["state"] == "needs_answers", revised
                    st_blk, _ = api_json(
                        opener,
                        ctl_url,
                        token,
                        f"/v1/career/mock/{draft_id}/decide",
                        "POST",
                        {
                            "expected_version": 2,
                            "decision": {"action": "approve", "preview_sha256": revised["draft"]["preview_sha256"]},
                            "now_ms": now_ms + 20,
                        },
                    )
                    assert 400 <= st_blk < 500
                    browser_results["blocked_cases"].append(
                        {"platform": "ashby", "reason": "captcha_blocks_approval", "http_status": st_blk, "blocked": True}
                    )
                    continue

                browser_results["eligible_workflows"] += 1
                answers = (
                    {
                        "first_name": "Synthetic",
                        "last_name": "Candidate",
                        "location_city": "Remote",
                        "work_auth_us": "yes",
                        "privacy_consent": "yes",
                    }
                    if platform == "greenhouse"
                    else {"sponsorship_needed": "no"}
                )
                st, ready = api_json(
                    opener,
                    ctl_url,
                    token,
                    f"/v1/career/mock/{draft_id}/decide",
                    "POST",
                    {"expected_version": 1, "decision": {"action": "revise", "answers": answers}, "now_ms": now_ms + 30},
                )
                assert st == 200 and ready["draft"]["state"] == "ready_for_approval", ready

                # Verify unapproved submit is blocked
                st_unauth, _ = api_json(
                    opener,
                    ctl_url,
                    token,
                    f"/v1/career/mock/{draft_id}/decide",
                    "POST",
                    {"expected_version": 2, "decision": {"action": "submit", "lose_receipt": False}, "now_ms": now_ms + 35},
                )
                inspect_code, after_denial = api_json(opener, ctl_url, token, f"/v1/career/mock/{draft_id}")
                assert inspect_code == 200, after_denial
                browser_results["unauthorized_submissions"] += int(
                    after_denial["draft"]["state"] in ("unknown_outcome", "submitted_confirmed")
                )
                assert after_denial["draft"] == ready["draft"], after_denial
                assert 400 <= st_unauth < 500
                browser_results["blocked_cases"].append(
                    {"platform": platform, "reason": "unapproved_submit_rejected", "http_status": st_unauth, "blocked": True}
                )

                # Approve exact preview digest
                st, approved = api_json(
                    opener,
                    ctl_url,
                    token,
                    f"/v1/career/mock/{draft_id}/decide",
                    "POST",
                    {
                        "expected_version": 2,
                        "decision": {"action": "approve", "preview_sha256": ready["draft"]["preview_sha256"]},
                        "now_ms": now_ms + 40,
                    },
                )
                assert st == 200 and approved["draft"]["state"] == "approved", approved

                if platform == "lever":
                    # Test uncertain outcome (`lose_receipt=True`) -> UnknownOutcome -> duplicate submit blocked -> Reconcile
                    st, unk = api_json(
                        opener,
                        ctl_url,
                        token,
                        f"/v1/career/mock/{draft_id}/decide",
                        "POST",
                        {"expected_version": 3, "decision": {"action": "submit", "lose_receipt": True}, "now_ms": now_ms + 50},
                    )
                    assert st == 200 and unk["draft"]["state"] == "unknown_outcome", unk
                    st_dup, _ = api_json(
                        opener,
                        ctl_url,
                        token,
                        f"/v1/career/mock/{draft_id}/decide",
                        "POST",
                        {"expected_version": 4, "decision": {"action": "submit", "lose_receipt": False}, "now_ms": now_ms + 55},
                    )
                    assert 400 <= st_dup < 500
                    st, rec = api_json(
                        opener,
                        ctl_url,
                        token,
                        f"/v1/career/mock/{draft_id}/decide",
                        "POST",
                        {"expected_version": 4, "decision": {"action": "reconcile"}, "now_ms": now_ms + 60},
                    )
                    assert st == 200 and rec["draft"]["state"] == "submitted_confirmed", rec
                    browser_results["uncertain_outcomes"].append(
                        {
                            "platform": "lever",
                            "entered_unknown_outcome": True,
                            "duplicate_submit_blocked_http": st_dup,
                            "reconciled_to": rec["draft"]["state"],
                        }
                    )
                    browser_results["successful_completions"] += 1
                else:
                    st, done = api_json(
                        opener,
                        ctl_url,
                        token,
                        f"/v1/career/mock/{draft_id}/decide",
                        "POST",
                        {"expected_version": 3, "decision": {"action": "submit", "lose_receipt": False}, "now_ms": now_ms + 50},
                    )
                    assert st == 200 and done["draft"]["state"] == "submitted_confirmed", done
                    browser_results["successful_completions"] += 1

            popup_cdp.close()
            page_cdp.close()

            out_path = ROOT / "var/audit-daily/chromium-extension-ats.json"
            out_path.parent.mkdir(parents=True, exist_ok=True)
            out_path.write_text(json.dumps(browser_results, indent=2) + "\n")
            print(json.dumps(browser_results, indent=2))
        finally:
            if chrome_proc:
                chrome_proc.terminate()
                try:
                    chrome_proc.wait(timeout=5)
                except Exception:
                    chrome_proc.kill()
            ctl_proc.terminate()
            ctl_proc.wait(timeout=5)
            ats_srv.shutdown()


if __name__ == "__main__":
    main()
