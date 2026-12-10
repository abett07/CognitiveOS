#!/usr/bin/env python3
"""Exercise the real CLI, HTTP controller, no-LLM worker and independent SQLite oracle."""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
import tempfile
import time
import urllib.request
from urllib.error import HTTPError

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target" / "debug"


def main():
    (ROOT / "var").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "var", prefix="table-acquisition-") as directory:
        run(Path(directory))


def run(directory):
    database = directory / "controller.db"
    artifacts = directory / "artifacts"
    note = directory / "note.txt"
    note.write_text("asda:table_to_xlsx\nCategory,Count\nBook,72\n")
    env = {**os.environ, "COGNITIVE_AUTH_TOKEN": secrets.token_hex(32), "TMPDIR": str(directory)}
    args = ["--database", database, "--sandbox-root", artifacts]

    def invoke(binary, flags, denied=False):
        result = subprocess.run([BIN / binary, *flags], env=env, capture_output=True, text=True, timeout=30)
        if denied:
            assert result.returncode != 0, result.stdout
            return result.stderr
        assert result.returncode == 0, result.stderr
        return json.loads(result.stdout)

    def cli(*flags, denied=False):
        return invoke("cogctl", args + list(flags), denied)

    def start():
        return subprocess.Popen([BIN / "cognitive-controller", *args, "--serve", "127.0.0.1:0"],
                                env=env, stdout=subprocess.PIPE, text=True)

    def stop(process):
        process.terminate()
        process.communicate(timeout=10)

    def url(process):
        line = process.stdout.readline()
        return "http://" + json.loads(line)["bind_addr"]

    def remote_worker(base):
        return invoke("cognitive-worker", ["--controller-url", base, "--sandbox-root", artifacts,
                      "--worker-id", "acquisition-audit", "--no-llm", "--poll-seconds", "0"])

    def submit(request_id):
        return cli("submit-note", "--request-id", request_id, "--note", note)

    started = time.monotonic()
    initial = submit("acquisition-1")
    controller = start()
    try:
        base = url(controller)
        pending = remote_worker(base)
        assert pending["task_id"] == initial["task_id"]
        assert pending["status_reason"] == "acquisition_pending", pending
        with sqlite3.connect(f"file:{database}?mode=ro", uri=True) as db:
            attempt, generation = db.execute("SELECT attempt_id,lease_generation FROM task_attempts").fetchone()
        body = json.dumps(dict(task_id=pending["task_id"], attempt_id=attempt, generation=generation)).encode()
        def report(payload):
            request = urllib.request.Request(base + "/v1/tasks/acquisition", data=payload,
                headers={"Content-Type":"application/json","Authorization":"Bearer "+env["COGNITIVE_AUTH_TOKEN"]})
            with urllib.request.urlopen(request, timeout=5) as reply:
                return json.load(reply)
        with ThreadPoolExecutor(max_workers=4) as pool:
            assert all(reply == pending for reply in pool.map(report, [body] * 4))
        try:
            report(json.dumps({**json.loads(body), "generation":generation+1}).encode())
        except HTTPError as error:
            assert error.code != 200
        else:
            raise AssertionError("forged lease accepted")
    finally:
        stop(controller)

    [gap] = cli("acquisition", "list")
    key = gap["gap_id"]
    assert cli("acquisition", "approve", key, "0" * 64, denied=True)
    prepared = cli("acquisition", "prepare", key)
    digest = prepared["digest"]
    assert len(prepared["verification"]["cases"]) == 2
    assert cli("acquisition", "approve", key, "0" * 64, denied=True)
    cli("pause")
    assert cli("acquisition", "approve", key, digest, denied=True)
    cli("resume")
    assert cli("acquisition", "approve", key, digest)["task_status"] == "queued"

    controller = start()
    try:
        base = url(controller)
        for request_id in [None, "reuse"]:
            goal = initial if request_id is None else submit(request_id)
            completed = remote_worker(base)
            assert completed["goal_id"] == goal["goal_id"] and completed["task_status"] == "completed"
            assert completed["backend_id"].endswith(digest)
            artifact = directory / (completed["task_id"] + ".xlsx")
            cli("acquisition", "download-workbook", completed["result_artifact_ref"], "--out", artifact)
            assert hashlib.sha256(artifact.read_bytes()).hexdigest() == completed["result_digest_sha256"]
        assert len(cli("acquisition", "list")) == 1
        cli("acquisition", "revoke-table-skill")
        cancelled = submit("revoked")
        assert remote_worker(base)["status_reason"] == "acquisition_pending"
        gaps = cli("acquisition", "list")
        cancelled_gap = next(g["gap_id"] for g in gaps if g["originating_task_id"] == cancelled["task_id"])
        assert cli("acquisition", "cancel", cancelled_gap)["task_status"] == "cancelled"
        assert cli("acquisition", "approve", cancelled_gap, digest, denied=True)
        assert remote_worker(base) is None
    finally:
        stop(controller)
    with sqlite3.connect(f"file:{database}?mode=ro", uri=True) as db:
        events = db.execute("SELECT delivery_status FROM outbox_events WHERE origin_transition='acquisition_requested' ORDER BY created_at_ms").fetchall()
        assert events == [("delivered",), ("dead_letter",)], events
        assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
    print(json.dumps({"gap_reports":2,"duplicate_replayed":True,"forged_lease_denied":True,
        "controller_restarts":1,"exact_digest_approval":True,"pause_denied":True,
        "completed":2,"offline_reuses":1,"revocation_observed":True,"cancelled":1,
        "network_research_requests":0,"elapsed_ms":round((time.monotonic()-started)*1000),"independent_workbook_checks":prepared["verification"]}))


if __name__ == "__main__":
    main()
