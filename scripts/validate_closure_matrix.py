#!/usr/bin/env python3
"""Strict adversarial validator for docs/testing/closure-matrix.json.

Parses CognitiveOS_v3_Coding_Agent_Master_Prompt (1).md (§21) directly as the
immutable source of truth for all 136 §21 requirement IDs, titles, priorities,
and verbatim acceptance wording, and enforces honesty invariants across both
§21 rows and extended cognitive/evolution/ASDA/closure rows.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path
from typing import Any

MASTER_PROMPT_FILENAME = "CognitiveOS_v3_Coding_Agent_Master_Prompt (1).md"

REQUIRED_ROW_FIELDS = {
    "id",
    "spec_source",
    "original_title",
    "original_wording",
    "priority",
    "applicability",
    "implementation_locations",
    "production_entry_points",
    "runtime_callers",
    "config_state",
    "runtime_integrated",
    "production_enabled",
    "live_external_verified",
    "evidence_path",
    "verdict",
    "defect_refs",
    "remaining_work",
    "acceptance_owner",
}

VALID_PRIORITIES = {"P0", "P1", "P2", "P3"}
VALID_APPLICABILITY = {"required", "optional"}
VALID_CONFIG_STATES = {"enabled", "opt_in_disabled", "blocked"}
VALID_VERDICTS = {
    "PASS",
    "PARTIAL",
    "OPEN",
    "BLOCKED",
    "OPTIONAL_DISABLED",
    "NOT_IMPLEMENTED",
}

EXPECTED_EXTENDED_ID_GROUPS: dict[str, list[str]] = {
    "DRM": [f"DRM-{i:02d}" for i in range(1, 12)],
    "EVO": [f"EVO-{i:02d}" for i in range(1, 8)],
    "META": [f"META-{i:02d}" for i in range(1, 9)],
    "WM": [f"WM-{i:02d}" for i in range(1, 7)],
    "DI": [f"DI-{i:02d}" for i in range(1, 4)],
    "MA": [f"MA-{i:02d}" for i in range(1, 7)],
    "ASDA": [f"ASDA-{i:02d}" for i in range(1, 12)],
    "CLOSE": [f"CLOSE-{i:02d}" for i in range(1, 10)],
}

EXPECTED_EXTENDED_IDS: list[str] = [
    rid for group in EXPECTED_EXTENDED_ID_GROUPS.values() for rid in group
]

NON_RUNTIME_CALLER_TOKENS = {
    "",
    "none",
    "n/a",
    "test-only",
    "tests-only",
    "test only",
    "mock-only",
    "unwired",
}

ROW_RE = re.compile(
    r"^\|\s*([A-Z]+-\d{2})\s*\|\s*(.+?)\s*\|\s*([MU])\s*\|\s*(P[0-3])\s*\|\s*(.+?)\s*\|$"
)
SECTION_RE = re.compile(r"^###\s+(21\.\d+\s+.+?)\s*$")


def parse_master_prompt_requirements(
    master_prompt_path: Path,
) -> dict[str, dict[str, str]]:
    """Parse all 136 canonical §21 requirement rows from the master prompt."""
    if not master_prompt_path.exists():
        raise FileNotFoundError(
            f"Master prompt not found at {master_prompt_path}"
        )

    requirements: dict[str, dict[str, str]] = {}
    in_section_21 = False
    current_section = "§21"

    for line in master_prompt_path.read_text(encoding="utf-8").splitlines():
        if line.startswith("## 21."):
            in_section_21 = True
            continue
        if not in_section_21:
            continue
        if line.startswith("### 21.13"):
            break

        sec_match = SECTION_RE.match(line)
        if sec_match:
            current_section = f"§{sec_match.group(1)}"
            continue

        row_match = ROW_RE.match(line.strip())
        if row_match:
            req_id, title, gap, priority, wording = row_match.groups()
            requirements[req_id] = {
                "id": req_id,
                "section": current_section,
                "original_title": title.strip(),
                "gap": gap.strip(),
                "priority": priority.strip(),
                "original_wording": wording.strip(),
            }

    return requirements


def _count_subset(rows: list[dict[str, Any]]) -> dict[str, int]:
    return {
        "total_rows": len(rows),
        "required_rows": sum(1 for r in rows if r.get("applicability") == "required"),
        "optional_rows": sum(1 for r in rows if r.get("applicability") == "optional"),
        "runtime_integrated_rows": sum(1 for r in rows if r.get("runtime_integrated") is True),
        "production_enabled_rows": sum(1 for r in rows if r.get("production_enabled") is True),
        "live_external_verified_rows": sum(
            1 for r in rows if r.get("live_external_verified") is True
        ),
        "pass_rows": sum(1 for r in rows if r.get("verdict") == "PASS"),
        "partial_rows": sum(1 for r in rows if r.get("verdict") == "PARTIAL"),
        "open_rows": sum(1 for r in rows if r.get("verdict") == "OPEN"),
        "blocked_rows": sum(1 for r in rows if r.get("verdict") == "BLOCKED"),
        "optional_disabled_rows": sum(
            1 for r in rows if r.get("verdict") == "OPTIONAL_DISABLED"
        ),
        "not_implemented_rows": sum(
            1 for r in rows if r.get("verdict") == "NOT_IMPLEMENTED"
        ),
    }


def compute_denominators(
    rows: list[dict[str, Any]], section21_ids: set[str]
) -> dict[str, Any]:
    s21_rows = [r for r in rows if r.get("id") in section21_ids]
    ext_rows = [r for r in rows if r.get("id") not in section21_ids]
    overall = _count_subset(rows)
    overall["section21_rows"] = len(s21_rows)
    overall["extended_rows"] = len(ext_rows)
    return {
        "overall": overall,
        "section21": _count_subset(s21_rows),
        "extended": _count_subset(ext_rows),
    }


def _has_real_runtime_caller(runtime_callers: Any) -> bool:
    if not isinstance(runtime_callers, list) or not runtime_callers:
        return False
    for entry in runtime_callers:
        if not isinstance(entry, str):
            continue
        norm = entry.strip().lower()
        if not norm or norm in NON_RUNTIME_CALLER_TOKENS:
            continue
        if "test-only" in norm or "test only" in norm or "mock-only" in norm:
            continue
        return True
    return False


def validate_matrix(matrix_data: dict[str, Any], repo_root: Path) -> list[str]:
    """Validate closure matrix against master prompt and strict honesty invariants.

    Returns a list of error strings. An empty list indicates a fully valid matrix.
    """
    errors: list[str] = []

    if not isinstance(matrix_data, dict):
        return ["matrix_root_not_object: top-level JSON must be an object"]

    master_prompt_path = repo_root / MASTER_PROMPT_FILENAME
    try:
        canonical_s21 = parse_master_prompt_requirements(master_prompt_path)
    except Exception as exc:
        return [f"master_prompt_parse_error: {exc}"]

    if len(canonical_s21) != 136:
        errors.append(
            f"master_prompt_count_mismatch: expected 136 §21 requirements, parsed {len(canonical_s21)}"
        )

    rows = matrix_data.get("rows")
    if not isinstance(rows, list):
        return errors + ["missing_rows: top-level 'rows' must be a list"]
    if len(rows) != 197:
        errors.append(f"matrix_row_count_mismatch: expected 197 rows, found {len(rows)}")

    seen_ids: set[str] = set()
    rows_by_id: dict[str, dict[str, Any]] = {}

    for idx, row in enumerate(rows):
        if not isinstance(row, dict):
            errors.append(f"row_{idx}_not_object: row at index {idx} is not a dict")
            continue

        row_id = row.get("id")
        if not isinstance(row_id, str) or not row_id.strip():
            errors.append(f"row_{idx}_missing_id: row at index {idx} has missing/empty id")
            continue

        if row_id in seen_ids:
            errors.append(f"duplicate_id: {row_id} appears more than once")
        else:
            seen_ids.add(row_id)
            rows_by_id[row_id] = row

        missing_fields = sorted(REQUIRED_ROW_FIELDS - set(row.keys()))
        if missing_fields:
            errors.append(
                f"missing_fields:{row_id}: missing required fields {missing_fields}"
            )
            continue

        # Enum & type checks
        if row["priority"] not in VALID_PRIORITIES:
            errors.append(f"invalid_priority:{row_id}: {row['priority']!r}")
        if row["applicability"] not in VALID_APPLICABILITY:
            errors.append(f"invalid_applicability:{row_id}: {row['applicability']!r}")
        if row["config_state"] not in VALID_CONFIG_STATES:
            errors.append(f"invalid_config_state:{row_id}: {row['config_state']!r}")
        if row["verdict"] not in VALID_VERDICTS:
            errors.append(f"invalid_verdict:{row_id}: {row['verdict']!r}")

        for list_field in (
            "implementation_locations",
            "production_entry_points",
            "runtime_callers",
            "defect_refs",
        ):
            if not isinstance(row[list_field], list) or not all(
                isinstance(x, str) for x in row[list_field]
            ):
                errors.append(f"invalid_list_field:{row_id}.{list_field}")

        for bool_field in (
            "runtime_integrated",
            "production_enabled",
            "live_external_verified",
        ):
            if not isinstance(row[bool_field], bool):
                errors.append(f"invalid_bool_field:{row_id}.{bool_field}")

        # Verbatim master prompt check for all §21 IDs (anti-reassignment)
        if row_id in canonical_s21:
            spec = canonical_s21[row_id]
            if row["original_title"] != spec["original_title"]:
                errors.append(
                    f"reassigned_meaning:{row_id}: original_title mismatch "
                    f"(got {row['original_title']!r}, expected {spec['original_title']!r})"
                )
            if row["original_wording"] != spec["original_wording"]:
                errors.append(
                    f"reassigned_meaning:{row_id}: original_wording mismatch "
                    f"(got {row['original_wording']!r}, expected {spec['original_wording']!r})"
                )
            if row["priority"] != spec["priority"]:
                errors.append(
                    f"reassigned_meaning:{row_id}: priority mismatch "
                    f"(got {row['priority']!r}, expected {spec['priority']!r})"
                )

        # Evidence path check
        evidence_path = row["evidence_path"]
        if not isinstance(evidence_path, str):
            errors.append(f"invalid_evidence_path:{row_id}: must be string")
        else:
            if row["verdict"] == "PASS":
                if not evidence_path.strip():
                    errors.append(
                        f"missing_evidence_for_pass:{row_id}: PASS verdict requires non-empty evidence_path"
                    )
                elif not (repo_root / evidence_path).exists():
                    errors.append(
                        f"nonexistent_evidence_path:{row_id}: {evidence_path!r} does not exist"
                    )
            elif evidence_path.strip() and not (repo_root / evidence_path).exists():
                errors.append(
                    f"nonexistent_evidence_path:{row_id}: {evidence_path!r} does not exist"
                )

        # Production enabled consistency
        if row["production_enabled"] is True:
            if row["config_state"] != "enabled":
                errors.append(
                    f"invalid_production_enabled:{row_id}: production_enabled=true requires config_state=='enabled' (got {row['config_state']!r})"
                )
            if row["runtime_integrated"] is not True:
                errors.append(
                    f"invalid_production_enabled:{row_id}: production_enabled=true requires runtime_integrated==true"
                )

        # Runtime integration honesty check
        if row["runtime_integrated"] is True:
            if not _has_real_runtime_caller(row["runtime_callers"]):
                errors.append(
                    f"invalid_runtime_integrated:{row_id}: runtime_integrated=true requires non-empty, non-test-only runtime_callers (got {row['runtime_callers']!r})"
                )

        # Live external verification honesty check
        if row["live_external_verified"] is True:
            if row["verdict"] in {"OPTIONAL_DISABLED", "NOT_IMPLEMENTED", "BLOCKED"}:
                errors.append(
                    f"invalid_live_external_verified:{row_id}: verdict={row['verdict']} cannot have live_external_verified=true"
                )
            if row["config_state"] != "enabled":
                errors.append(
                    f"invalid_live_external_verified:{row_id}: config_state={row['config_state']} cannot have live_external_verified=true"
                )
            callers_blob = " ".join(row["runtime_callers"]).lower()
            if "mock" in callers_blob or "synthetic" in callers_blob:
                errors.append(
                    f"invalid_live_external_verified:{row_id}: mock/synthetic callers cannot have live_external_verified=true"
                )

        # Verdict-specific consistency checks
        if row["verdict"] == "BLOCKED":
            if row["config_state"] != "blocked":
                errors.append(
                    f"invalid_blocked_state:{row_id}: BLOCKED verdict requires config_state=='blocked'"
                )
        if row["verdict"] == "OPTIONAL_DISABLED":
            if row["config_state"] != "opt_in_disabled":
                errors.append(
                    f"invalid_optional_disabled_state:{row_id}: OPTIONAL_DISABLED verdict requires config_state=='opt_in_disabled'"
                )
        if row["verdict"] == "NOT_IMPLEMENTED":
            if row["runtime_integrated"] or row["production_enabled"] or row["live_external_verified"]:
                errors.append(
                    f"invalid_not_implemented_flags:{row_id}: NOT_IMPLEMENTED cannot be runtime_integrated, production_enabled, or live_external_verified"
                )

    # Check missing canonical §21 IDs
    missing_s21 = sorted(set(canonical_s21.keys()) - seen_ids)
    if missing_s21:
        errors.append(
            f"missing_section21_ids: missing {len(missing_s21)} canonical §21 IDs: {missing_s21}"
        )

    # Check missing extended IDs (DRM-01..11, CLOSE-01..09, EVO, META, WM, DI, MA, ASDA)
    for group_name, expected_ids in EXPECTED_EXTENDED_ID_GROUPS.items():
        missing_ext = [eid for eid in expected_ids if eid not in seen_ids]
        if missing_ext:
            errors.append(
                f"missing_{group_name.lower()}_ids: missing {len(missing_ext)} {group_name} IDs: {missing_ext}"
            )

    unexpected_ids = sorted(seen_ids - (set(canonical_s21) | set(EXPECTED_EXTENDED_IDS)))
    if unexpected_ids:
        errors.append(f"unexpected_requirement_ids: {unexpected_ids}")

    # Denominator consistency check
    computed = compute_denominators(rows, set(canonical_s21.keys()))
    declared_denoms = matrix_data.get("denominators")
    if not isinstance(declared_denoms, dict):
        errors.append("missing_denominators: top-level 'denominators' dict is required")
    else:
        for key, expected_val in computed["overall"].items():
            if declared_denoms.get(key) != expected_val:
                errors.append(
                    f"denominator_mismatch:denominators.{key}: declared={declared_denoms.get(key)!r}, computed={expected_val!r}"
                )

    for subkey in ("section21_denominators", "extended_denominators"):
        expected_sub = computed["section21"] if subkey.startswith("section21") else computed["extended"]
        declared_sub = matrix_data.get(subkey)
        if not isinstance(declared_sub, dict):
            errors.append(f"missing_{subkey}: top-level '{subkey}' dict is required")
        else:
            for key, expected_val in expected_sub.items():
                if declared_sub.get(key) != expected_val:
                    errors.append(
                        f"denominator_mismatch:{subkey}.{key}: declared={declared_sub.get(key)!r}, computed={expected_val!r}"
                    )

    return errors


def main(argv: list[str]) -> int:
    repo_root = Path(__file__).resolve().parent.parent
    matrix_path = (
        Path(argv[1]).resolve()
        if len(argv) > 1
        else repo_root / "docs" / "testing" / "closure-matrix.json"
    )
    if not matrix_path.exists():
        print(f"ERROR: closure matrix not found at {matrix_path}", file=sys.stderr)
        return 1

    try:
        data = json.loads(matrix_path.read_text(encoding="utf-8"))
    except Exception as exc:
        print(f"ERROR: invalid JSON in {matrix_path}: {exc}", file=sys.stderr)
        return 1

    errors = validate_matrix(data, repo_root)
    if errors:
        print(f"VALIDATION FAILED ({len(errors)} error(s)):", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    d = data["denominators"]
    s21 = data["section21_denominators"]
    ext = data["extended_denominators"]
    print("VALIDATION PASSED: docs/testing/closure-matrix.json")
    print(
        f"  Total rows: {d['total_rows']} "
        f"(§21: {d['section21_rows']}, Extended: {d['extended_rows']})"
    )
    print(
        f"  §21 (§21.1–§21.12, n={s21['total_rows']}): "
        f"PASS={s21['pass_rows']}, PARTIAL={s21['partial_rows']}, "
        f"OPEN={s21['open_rows']}, BLOCKED={s21['blocked_rows']}, "
        f"OPTIONAL_DISABLED={s21['optional_disabled_rows']}, "
        f"NOT_IMPLEMENTED={s21['not_implemented_rows']} | "
        f"runtime_integrated={s21['runtime_integrated_rows']}, "
        f"production_enabled={s21['production_enabled_rows']}, "
        f"live_external_verified={s21['live_external_verified_rows']}"
    )
    print(
        f"  Extended (DRM/EVO/META/WM/DI/MA/ASDA/CLOSE, n={ext['total_rows']}): "
        f"PASS={ext['pass_rows']}, PARTIAL={ext['partial_rows']}, "
        f"OPEN={ext['open_rows']}, BLOCKED={ext['blocked_rows']}, "
        f"OPTIONAL_DISABLED={ext['optional_disabled_rows']}, "
        f"NOT_IMPLEMENTED={ext['not_implemented_rows']} | "
        f"runtime_integrated={ext['runtime_integrated_rows']}, "
        f"production_enabled={ext['production_enabled_rows']}, "
        f"live_external_verified={ext['live_external_verified_rows']}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
