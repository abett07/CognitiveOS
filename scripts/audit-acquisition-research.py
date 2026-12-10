#!/usr/bin/env python3
"""Real bounded HTTPS and interruption checks from an ordinary suspended table task."""
import hashlib
import json
import xml.etree.ElementTree as ET
import zipfile
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/debug"


def audit(directory):
    directory = Path(directory)
    db = directory / "controller.db"
    args = ["--database", db, "--sandbox-root", directory / "artifacts"]
    env = {**os.environ, "TMPDIR": str(directory)}
    note = directory / "table.txt"
    note.write_text("asda:table_to_xlsx\nTitle,Count,Optional\ncafé,2,\n=2+2,004,test\n")
    contract = directory / "contract.json"

    def run(binary, *flags, deny=False):
        result = subprocess.run([BIN / binary, *args, *flags], capture_output=True,
                                text=True, env=env, timeout=30)
        if deny:
            assert result.returncode != 0, result.stdout
            return result.stderr
        assert result.returncode == 0, result.stderr
        return json.loads(result.stdout)

    def cli(*flags, **kwargs):
        return run("cogctl", *flags, **kwargs)

    def gap(request):
        goal = cli("submit-note", "--request-id", request, "--note", note)
        outcome = run("cognitive-worker", "--worker-id", "research-fixture", "--no-llm")
        assert outcome["goal_id"] == goal["goal_id"] and outcome["status_reason"] == "acquisition_pending"
        return next(g["gap_id"] for g in cli("acquisition", "list") if g["originating_task_id"] == goal["task_id"])

    base = dict(url="https://raw.githubusercontent.com/BurntSushi/rust-csv/master/README.md",
                destination="raw.githubusercontent.com", question="Does the CSV library support Serde?",
                expected_passage="with support for Serde.", max_requests=1,
                max_response_bytes=16384, max_elapsed_ms=12000, token_budget=0,
                retry_limit=0, expires_at_ms=int(time.time()*1000)+120000,
                stop_condition="first_matching_passage", policy_revision=1)

    def authorize(key, **changes):
        contract.write_text(json.dumps(base | changes))
        preview = cli("acquisition", "research-digest", key, contract)
        digest = preview["digest"]
        assert "wrong research digest" in cli("acquisition", "authorize-research", key, contract, "0"*64, deny=True)
        first = cli("acquisition", "authorize-research", key, contract, digest)
        assert first == cli("acquisition", "authorize-research", key, contract, digest)
        return first

    key = gap("public-source")
    bound = authorize(key)
    prepared = cli("acquisition", "prepare", key)
    assert "research evidence is incomplete" in cli("acquisition", "approve", key, prepared["digest"], deny=True)
    contract.write_text(json.dumps(base | {"question":"different question"}))
    changed = cli("acquisition", "research-digest", key, contract)["digest"]
    assert changed != bound["digest"]
    assert "immutable" in cli("acquisition", "authorize-research", key, contract, changed, deny=True)
    cli("pause")
    assert "paused" in cli("acquisition", "run-research", key, deny=True)
    cli("resume")
    retrieved = cli("acquisition", "run-research", key)
    assert retrieved == cli("acquisition", "research-status", key)
    assert retrieved == cli("acquisition", "run-research", key)
    assert retrieved["attempts"] == 1 and retrieved["contract"] == bound["contract"]
    assert retrieved["evidence"]["supporting_passage"] == base["expected_passage"]
    assert retrieved["evidence"]["url"] == base["url"]
    assert cli("acquisition", "approve", key, prepared["digest"])["task_status"] == "queued"
    completed = run("cognitive-worker", "--worker-id","research-fixture","--no-llm")
    assert completed["task_status"] == "completed"
    artifact = completed["result_artifact_ref"]
    output = directory / "first.xlsx"
    result = cli("acquisition", "download-workbook", artifact, "--out", output)
    assert "spreadsheetml" in result["mime_type"]
    assert result["byte_len"] == output.stat().st_size
    assert hashlib.sha256(output.read_bytes()).hexdigest() == completed["result_digest_sha256"]
    with zipfile.ZipFile(output) as archive:
        ns = {"x": "http://schemas.openxmlformats.org/spreadsheetml/2006/main"}
        sheets = ET.fromstring(archive.read("xl/workbook.xml")).findall(".//x:sheet",ns)
        assert [s.get("name") for s in sheets] == ["ExtractedTable"]
        shared = ["".join(node.itertext()) for node in ET.fromstring(archive.read("xl/sharedStrings.xml"))]
        root = ET.fromstring(archive.read("xl/worksheets/sheet1.xml"))
        assert not root.findall(".//x:f",ns)
        def cell(ref):
            node = root.find(f".//x:c[@r='{ref}']",ns)
            if node is None:
                return None
            value = node.find("x:v",ns).text
            return (node.get("t"),shared[int(value)] if node.get("t")=="s" else value)
        assert cell("A3") == ("s","café")
        assert cell("B3") == ("n","2")
        assert cell("C3") is None
        assert cell("A4") == ("s","=2+2") and cell("B4") == ("s","004")
    reopened = directory / "reopened.xlsx"
    assert cli("acquisition", "download-workbook", artifact, "--scope","career.private","--out", reopened, deny=True)
    cli("acquisition", "download-workbook", artifact, "--out", reopened)
    assert reopened.read_bytes() == output.read_bytes()
    assert cli("acquisition", "download-workbook", artifact, "--out", reopened, deny=True)

    cli("acquisition", "revoke-table-skill")
    key = gap("private-source")
    authorize(key, url="https://127.0.0.1/", destination="127.0.0.1")
    assert "forbidden" in cli("acquisition", "run-research", key, deny=True)
    assert cli("acquisition", "research-status", key)["attempts"] == 1
    assert "limit exhausted" in cli("acquisition", "run-research", key, deny=True)
    cli("acquisition", "cancel", key)
    assert "no longer suspended" in cli("acquisition", "run-research", key, deny=True)

    key = gap("expired-source")
    expiry = int(time.time()*1000)+1200
    authorize(key, expires_at_ms=expiry)
    time.sleep(max(0, (expiry-int(time.time()*1000))/1000)+0.01)
    assert "exhausted" in cli("acquisition", "run-research", key, deny=True)
    assert cli("acquisition", "research-status", key)["attempts"] == 0

    key = gap("redirect-source")
    authorize(key, url="https://github.com/BurntSushi/rust-csv/archive/refs/heads/master.zip", destination="github.com",
              expected_passage="an intentionally absent phrase for redirect auditing")
    denied = cli("acquisition", "run-research", key, deny=True)
    assert "non_2xx_status:3" in denied, denied
    with sqlite3.connect(f"file:{db}?mode=ro", uri=True) as independent:
        stored = independent.execute("SELECT payload_json FROM outbox_events WHERE event_id=?",
                                    ("research:"+retrieved["contract"]["gap_id"],)).fetchone()
        assert json.loads(stored[0]) == retrieved
        assert independent.execute("PRAGMA integrity_check").fetchone() == ("ok",)
    return dict(evidence=retrieved["evidence"], duplicate_request_suppressed=True, wrong_digest_denied=True,
                immutable=True, restart_persistence=True, paused=True, cancelled=True, expired=True,
                private_address_denied=True, budget_exhaustion=True, redirect_denied=True,
                workbook=result, workbook_values_types_and_download_verified=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "var", prefix="research-audit-") as temporary:
        print(json.dumps(audit(temporary), indent=2))
