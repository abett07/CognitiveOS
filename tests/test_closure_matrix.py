#!/usr/bin/env python3
"""Machine-checked validation tests for docs/testing/closure-matrix.json (CLOSE-09)."""

from __future__ import annotations

import json
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MATRIX_PATH = ROOT / "docs" / "testing" / "closure-matrix.json"

REQUIRED_ROW_FIELDS = {
    "id",
    "spec_source",
    "required_behavior",
    "priority",
    "applicability",
    "production_caller",
    "config_state",
    "evidence_path",
    "verdict",
    "defect_refs",
    "remaining_work",
    "acceptance_owner",
    "implemented",
    "runtime_integrated",
    "independently_verified",
    "real_hardware_verified",
    "production_enabled",
}

VALID_PRIORITIES = {"P0", "P1", "P2", "P3"}
VALID_APPLICABILITY = {"required", "optional"}
VALID_CONFIG_STATES = {"enabled", "opt_in_disabled", "blocked"}
VALID_VERDICTS = {"PASS", "PARTIAL", "OPEN", "BLOCKED", "OPTIONAL_DISABLED"}

REQUIRED_FAMILY_PREFIXES = {
    # Core §21 families
    "COG-",
    "MEM-",
    "AGT-",
    "AUT-",
    "PERS-",
    "INT-",
    "UI-",
    "MM-",
    "RES-",
    "JOB-",
    "SEC-",
    "LRN-",
    # Cognitive & evolution families
    "EVO-",
    "DRM-",
    "META-",
    "WM-",
    "CI-",
    "DI-",
    "MA-",
    "ASDA-",
}

REQUIRED_CLOSE_IDS = {f"CLOSE-0{i}" for i in range(1, 10)}


class TestClosureMatrix(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.raw_text = MATRIX_PATH.read_text(encoding="utf-8")
        cls.data = json.loads(cls.raw_text)
        cls.rows = cls.data["rows"]
        cls.rows_by_id = {row["id"]: row for row in cls.rows}

    def test_top_level_metadata(self) -> None:
        self.assertEqual(self.data.get("schema_version"), 16)
        self.assertEqual(self.data.get("baseline_commit"), "272db8d")
        self.assertEqual(self.data.get("generated_date"), "2026-12-09")
        self.assertIsInstance(self.data.get("denominators"), dict)
        self.assertIsInstance(self.rows, list)
        self.assertGreater(len(self.rows), 0)

    def test_unique_row_ids_and_required_fields(self) -> None:
        seen_ids: set[str] = set()
        for idx, row in enumerate(self.rows):
            with self.subTest(index=idx, row_id=row.get("id")):
                missing = REQUIRED_ROW_FIELDS - set(row.keys())
                self.assertEqual(missing, set(), f"Missing fields in row {row.get('id')}: {missing}")
                row_id = row["id"]
                self.assertIsInstance(row_id, str)
                self.assertTrue(row_id.strip())
                self.assertNotIn(row_id, seen_ids, f"Duplicate row id: {row_id}")
                seen_ids.add(row_id)

                self.assertIn(row["priority"], VALID_PRIORITIES)
                self.assertIn(row["applicability"], VALID_APPLICABILITY)
                self.assertIn(row["config_state"], VALID_CONFIG_STATES)
                self.assertIn(row["verdict"], VALID_VERDICTS)
                self.assertIsInstance(row["defect_refs"], list)
                for ref in row["defect_refs"]:
                    self.assertIsInstance(ref, str)
                for flag in (
                    "implemented",
                    "runtime_integrated",
                    "independently_verified",
                    "real_hardware_verified",
                    "production_enabled",
                ):
                    self.assertIsInstance(row[flag], bool, f"{row_id}.{flag} must be bool")

    def test_all_required_families_and_close_ids_present(self) -> None:
        all_ids = set(self.rows_by_id.keys())
        for prefix in REQUIRED_FAMILY_PREFIXES:
            matched = [rid for rid in all_ids if rid.startswith(prefix)]
            self.assertTrue(matched, f"No rows found for required family prefix {prefix}")
        missing_close = REQUIRED_CLOSE_IDS - all_ids
        self.assertEqual(missing_close, set(), f"Missing CLOSE IDs: {sorted(missing_close)}")

    def test_evidence_paths_exist_and_pass_rows_have_evidence(self) -> None:
        for row in self.rows:
            row_id = row["id"]
            evidence_path = row["evidence_path"]
            with self.subTest(row_id=row_id, evidence_path=evidence_path):
                self.assertIsInstance(evidence_path, str)
                if row["verdict"] == "PASS":
                    self.assertTrue(
                        evidence_path.strip(),
                        f"PASS row {row_id} is missing evidence_path",
                    )
                if evidence_path.strip():
                    target = ROOT / evidence_path
                    self.assertTrue(
                        target.exists(),
                        f"Evidence path for {row_id} does not exist on disk: {evidence_path}",
                    )

    def test_denominators_match_computed_counts(self) -> None:
        expected = {
            "total_rows": len(self.rows),
            "required_rows": sum(1 for r in self.rows if r["applicability"] == "required"),
            "optional_rows": sum(1 for r in self.rows if r["applicability"] == "optional"),
            "implemented_rows": sum(1 for r in self.rows if r["implemented"]),
            "runtime_integrated_rows": sum(1 for r in self.rows if r["runtime_integrated"]),
            "independently_verified_rows": sum(1 for r in self.rows if r["independently_verified"]),
            "real_hardware_verified_rows": sum(1 for r in self.rows if r["real_hardware_verified"]),
            "production_enabled_rows": sum(1 for r in self.rows if r["production_enabled"]),
            "open_or_blocked_rows": sum(1 for r in self.rows if r["verdict"] in {"OPEN", "BLOCKED"}),
        }
        self.assertEqual(self.data["denominators"], expected)
        self.assertEqual(
            expected["required_rows"] + expected["optional_rows"],
            expected["total_rows"],
        )

    def test_cross_field_consistency_and_honesty_invariants(self) -> None:
        for row in self.rows:
            row_id = row["id"]
            if row["production_enabled"]:
                self.assertTrue(row["implemented"], f"{row_id}: production_enabled requires implemented")
                self.assertTrue(row["runtime_integrated"], f"{row_id}: production_enabled requires runtime_integrated")
                self.assertEqual(row["config_state"], "enabled", f"{row_id}: production_enabled requires config_state=enabled")
            if row["verdict"] == "BLOCKED":
                self.assertEqual(row["config_state"], "blocked", f"{row_id}: BLOCKED verdict requires config_state=blocked")
            if row["verdict"] == "OPTIONAL_DISABLED":
                self.assertEqual(row["applicability"], "optional", f"{row_id}: OPTIONAL_DISABLED requires applicability=optional")
                self.assertEqual(row["config_state"], "opt_in_disabled", f"{row_id}: OPTIONAL_DISABLED requires config_state=opt_in_disabled")

        # Explicit honesty checks for known open/blocked/partial/disabled items
        self.assertEqual(self.rows_by_id["RES-02"]["verdict"], "OPEN")
        self.assertEqual(self.rows_by_id["AGT-02"]["verdict"], "BLOCKED")
        self.assertEqual(self.rows_by_id["INT-02"]["verdict"], "OPTIONAL_DISABLED")
        self.assertEqual(self.rows_by_id["DI-02"]["verdict"], "PARTIAL")
        self.assertEqual(self.rows_by_id["DI-02"]["config_state"], "opt_in_disabled")
        self.assertEqual(self.rows_by_id["ASDA-03"]["verdict"], "PARTIAL")
        self.assertEqual(self.rows_by_id["ASDA-03"]["config_state"], "opt_in_disabled")
        self.assertEqual(self.rows_by_id["SEC-02"]["verdict"], "PASS")
        self.assertEqual(self.rows_by_id["SEC-03"]["verdict"], "OPTIONAL_DISABLED")


if __name__ == "__main__":
    unittest.main()
