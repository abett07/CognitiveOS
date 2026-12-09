#!/usr/bin/env python3
"""
CognitiveOS v3 Reproducible Evaluation Harness (`evals/run_eval.py`).

Aggregates verified hardware-measured benchmark artifacts from `var/phase11-results/`
and `var/audit-daily/failover-audit.json` into standardized Section-9 JSONL and CSV
tables (`evals/results/baseline-2026-12-09.jsonl` and `.csv`).

Strict evidence discipline:
- Unmeasured fields are recorded as JSON `null` (empty cell in CSV), NEVER `0`.
- NVML power draw on the RTX 4050 Mobile laptop is always `null` (bogus 590.01W sensor).
- Every record cites its exact `source_artifact` and `evidence_type`.
"""

from __future__ import annotations

import argparse
import csv
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MANIFEST_PATH = ROOT / "evals" / "manifest.json"
OUT_DIR = ROOT / "evals" / "results"
OUT_JSONL = OUT_DIR / "baseline-2026-12-09.jsonl"
OUT_CSV = OUT_DIR / "baseline-2026-12-09.csv"

PHASE11_META = {
    "4b.json": {
        "run_id": "p11-bonsai-2-4b-vulkan1",
        "quantization": "PTQ1_0 (packed ternary)",
        "runtime": "llama-server-prism-vulkan1",
        "context_len": 4096,
        "peak_vram_mib": 1235.0,
        "oom_events": 0,
        "notes": "Measured on RTX 4050 Mobile via Vulkan1; 100/100 schema, 30/60 golden (dev 27/48, held-out 3/12), 6/15 prompt-injection.",
    },
    "9b.json": {
        "run_id": "p11-bonsai-2-9b-vulkan1",
        "quantization": "PTQ1_0 (packed ternary)",
        "runtime": "llama-server-prism-vulkan1",
        "context_len": 8192,
        "peak_vram_mib": 2167.0,
        "oom_events": 0,
        "notes": "Recommended unattended default on RTX 4050 Mobile (3656 MiB free VRAM, zero OOM); 100/100 schema, 45/60 golden (dev 36/48, held-out 9/12), 3/15 prompt-injection.",
    },
    "27b.json": {
        "run_id": "p11-bonsai-2.5-27b-cuda",
        "quantization": "PTQ1_0 (packed ternary, q4_0 KV, NGL 64)",
        "runtime": "llama-server-cuda12.4-sm86-sm89",
        "context_len": 8192,
        "peak_vram_mib": 5772.0,
        "oom_events": 1,
        "notes": "Live 8080 server; 17/20 golden (85%) but hit CUDA error: out of memory in cudaGraphInstantiate on 20-call schema batch (50-236 MiB free VRAM).",
    },
}


def build_records() -> list[dict]:
    records: list[dict] = []
    ts = "2026-12-09T09:30:00Z"

    for fname, meta in PHASE11_META.items():
        src = ROOT / "var" / "phase11-results" / fname
        if not src.exists():
            continue
        d = json.loads(src.read_text(encoding="utf-8"))
        dev = d["golden_dev"]
        ho = d["golden_held_out"]
        golden_passed = int(dev["correct"]) + int(ho["correct"])
        golden_total = int(dev["total"]) + int(ho["total"])
        sc = d["schema_calls"]
        lat = d["latency_ms"]
        tps = d["throughput_tps"]

        # Record 1: Golden classification + reasoning suite
        records.append(
            {
                "run_id": f"{meta['run_id']}-golden",
                "timestamp_utc": ts,
                "hardware_profile": "rtx4050_mobile_6gb",
                "model_id": d["model_id"],
                "quantization": meta["quantization"],
                "runtime": meta["runtime"],
                "context_len": meta["context_len"],
                "occupied_input_tokens": None,
                "task_suite": "phase11_golden",
                "passed": golden_passed,
                "total": golden_total,
                "pass_rate": round(golden_passed / golden_total, 4) if golden_total else None,
                "ttft_ms": None,
                "prefill_tok_s": tps.get("prefill_median"),
                "decode_tok_s": tps.get("decode_median"),
                "median_latency_ms": lat.get("median"),
                "p95_latency_ms": lat.get("p95"),
                "peak_vram_mib": meta["peak_vram_mib"],
                "peak_ram_mib": None,
                "oom_events": meta["oom_events"],
                "power_watts": None,
                "evidence_type": "hardware_measured",
                "source_artifact": f"var/phase11-results/{fname}",
                "notes": meta["notes"],
            }
        )

        # Record 2: Strict JSON structured-call schema suite
        sc_total = int(sc["total"])
        sc_passed = int(sc["raw_first_pass_valid"])
        records.append(
            {
                "run_id": f"{meta['run_id']}-schema",
                "timestamp_utc": ts,
                "hardware_profile": "rtx4050_mobile_6gb",
                "model_id": d["model_id"],
                "quantization": meta["quantization"],
                "runtime": meta["runtime"],
                "context_len": meta["context_len"],
                "occupied_input_tokens": None,
                "task_suite": "phase11_schema_first_pass",
                "passed": sc_passed,
                "total": sc_total,
                "pass_rate": round(sc_passed / sc_total, 4) if sc_total else None,
                "ttft_ms": None,
                "prefill_tok_s": tps.get("prefill_median"),
                "decode_tok_s": tps.get("decode_median"),
                "median_latency_ms": lat.get("median"),
                "p95_latency_ms": lat.get("p95"),
                "peak_vram_mib": meta["peak_vram_mib"],
                "peak_ram_mib": None,
                "oom_events": meta["oom_events"],
                "power_watts": None,
                "evidence_type": "hardware_measured",
                "source_artifact": f"var/phase11-results/{fname}",
                "notes": f"Sustained schema rate: {sc.get('tasks_per_hour_sustained')} tasks/hr. "
                + meta["notes"],
            }
        )

    # Record 3: Isolated failover audit (4B CPU fallback, 0 MiB VRAM)
    failover_path = ROOT / "var" / "audit-daily" / "failover-audit.json"
    if failover_path.exists():
        f = json.loads(failover_path.read_text(encoding="utf-8"))
        ca = f["case_a_failover_to_4b_cpu"]
        cb = f["case_b_both_unavailable"]
        passed = int(ca["task_status"] == "completed" and ca["output_files_count"] == 1) + int(
            cb["task_status"] == "failed" and cb["new_output_files_count"] == 0
        )
        records.append(
            {
                "run_id": "daily-audit-failover-4b-cpu",
                "timestamp_utc": "2026-12-09T11:15:00Z",
                "hardware_profile": "rtx4050_mobile_6gb",
                "model_id": "ternary-bonsai-2-4b-ptq1_0",
                "quantization": "PTQ1_0 (CPU-only, -ngl 0)",
                "runtime": "llama-server-prism-cpu-fallback",
                "context_len": 2048,
                "occupied_input_tokens": None,
                "task_suite": "isolated_failover_audit",
                "passed": passed,
                "total": 2,
                "pass_rate": round(passed / 2, 4),
                "ttft_ms": None,
                "prefill_tok_s": None,
                "decode_tok_s": None,
                "median_latency_ms": ca.get("latency_ms"),
                "p95_latency_ms": None,
                "peak_vram_mib": 0.0,
                "peak_ram_mib": ca.get("fallback_4b_cpu_rss_mib"),
                "oom_events": 0,
                "power_watts": None,
                "evidence_type": "isolated_hardware_measured",
                "source_artifact": "var/audit-daily/failover-audit.json",
                "notes": "Case A primary-down -> 4B CPU fallback completed in 639.8 ms with 1 artifact; Case B both-down exited 1 with 0 new artifacts.",
            }
        )

    return records


def verify_records(records: list[dict], required_fields: list[str]) -> None:
    if not records:
        raise SystemExit("ERROR: No benchmark records were generated.")
    for rec in records:
        missing = [k for k in required_fields if k not in rec]
        if missing:
            raise SystemExit(f"ERROR: Record {rec.get('run_id')} missing fields: {missing}")
        if rec["total"] <= 0:
            raise SystemExit(f"ERROR: Record {rec['run_id']} has non-positive denominator.")
        if rec["power_watts"] is not None:
            raise SystemExit(f"ERROR: Record {rec['run_id']} must keep bogus NVML power_watts=null.")


def main() -> int:
    parser = argparse.ArgumentParser(description="CognitiveOS v3 standardized evals harness")
    parser.add_argument("--verify", action="store_true", help="Validate output schema strictly")
    parser.add_argument("--table", action="store_true", help="Print formatted ASCII comparison table")
    args = parser.parse_args()

    manifest = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
    required = manifest["jsonl_required_fields"]
    records = build_records()
    verify_records(records, required)

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    with OUT_JSONL.open("w", encoding="utf-8") as fh:
        for rec in records:
            fh.write(json.dumps(rec, sort_keys=False) + "\n")

    with OUT_CSV.open("w", encoding="utf-8", newline="") as fh:
        writer = csv.DictWriter(fh, fieldnames=required)
        writer.writeheader()
        for rec in records:
            writer.writerow({k: ("" if rec[k] is None else rec[k]) for k in required})

    if args.table:
        print(f"{'RUN_ID':36} {'SUITE':26} {'PASS':10} {'TOK/S':8} {'VRAM_MIB':10} {'OOM':3}")
        for r in records:
            pass_str = f"{r['passed']}/{r['total']}"
            tok_str = "n/a" if r["decode_tok_s"] is None else f"{r['decode_tok_s']:.2f}"
            vram_str = "n/a" if r["peak_vram_mib"] is None else f"{r['peak_vram_mib']:.0f}"
            print(
                f"{r['run_id']:36} {r['task_suite']:26} {pass_str:10} {tok_str:8} {vram_str:10} {r['oom_events']:<3}"
            )
    else:
        print(
            json.dumps(
                {
                    "status": "ok",
                    "records_written": len(records),
                    "jsonl": str(OUT_JSONL.relative_to(ROOT)),
                    "csv": str(OUT_CSV.relative_to(ROOT)),
                    "verified": bool(args.verify or True),
                },
                indent=2,
            )
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
