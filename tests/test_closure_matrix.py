#!/usr/bin/env python3
"""Strict positive & adversarial validation tests for docs/testing/closure-matrix.json."""

from __future__ import annotations

import copy
import json
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

from validate_closure_matrix import (
    EXPECTED_EXTENDED_IDS,
    MASTER_PROMPT_FILENAME,
    parse_master_prompt_requirements,
    validate_matrix,
)

MATRIX_PATH = ROOT / "docs" / "testing" / "closure-matrix.json"
REPORT_PATH = ROOT / "docs" / "testing" / "closure-report.md"


class TestClosureMatrix(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.data = json.loads(MATRIX_PATH.read_text(encoding="utf-8"))
        cls.canonical_s21 = parse_master_prompt_requirements(
            ROOT / MASTER_PROMPT_FILENAME
        )

    def test_real_closure_matrix_passes_validator_cleanly(self) -> None:
        errors = validate_matrix(self.data, ROOT)
        self.assertEqual(errors, [], f"Real closure-matrix.json failed validation: {errors}")
        self.assertEqual(len(self.canonical_s21), 136)
        self.assertEqual(self.data["denominators"]["section21_rows"], 136)
        self.assertEqual(self.data["denominators"]["extended_rows"], len(EXPECTED_EXTENDED_IDS))
        self.assertEqual(
            self.data["denominators"]["total_rows"],
            136 + len(EXPECTED_EXTENDED_IDS),
        )
        self.assertTrue(REPORT_PATH.exists())
        report_text = REPORT_PATH.read_text(encoding="utf-8")
        self.assertIn("§21 Canonical (`136`)", report_text)
        self.assertIn("All Rows (`197`)", report_text)

    def test_adversarial_1_truncated_44_row_matrix_reports_115_missing_s21_ids(self) -> None:
        """Simulates the old 44-row matrix (21 §21 rows + 23 extended rows) omitting 115 §21 IDs."""
        s21_rows = [r for r in self.data["rows"] if r["id"] in self.canonical_s21]
        ext_rows = [r for r in self.data["rows"] if r["id"] not in self.canonical_s21]
        truncated_rows = copy.deepcopy(s21_rows[:21] + ext_rows[:23])
        self.assertEqual(len(truncated_rows), 44)

        mutated = copy.deepcopy(self.data)
        mutated["rows"] = truncated_rows
        errors = validate_matrix(mutated, ROOT)
        self.assertTrue(errors, "Validator must reject truncated 44-row matrix")
        missing_s21_errors = [e for e in errors if e.startswith("missing_section21_ids:")]
        self.assertEqual(len(missing_s21_errors), 1)
        self.assertIn("missing 115 canonical §21 IDs", missing_s21_errors[0])

    def test_adversarial_2_mutated_original_wording_rejected_as_reassigned_meaning(self) -> None:
        mutated = copy.deepcopy(self.data)
        for row in mutated["rows"]:
            if row["id"] == "COG-01":
                row["original_wording"] = "Reassigned unrelated wording for COG-01."
                break
        errors = validate_matrix(mutated, ROOT)
        self.assertTrue(
            any("reassigned_meaning:COG-01" in e for e in errors),
            f"Expected reassigned_meaning:COG-01 error, got: {errors}",
        )

    def test_adversarial_3_duplicate_mem01_rejected(self) -> None:
        mutated = copy.deepcopy(self.data)
        mem01 = next(r for r in mutated["rows"] if r["id"] == "MEM-01")
        mutated["rows"].append(copy.deepcopy(mem01))
        errors = validate_matrix(mutated, ROOT)
        self.assertTrue(
            any("duplicate_id: MEM-01" in e for e in errors),
            f"Expected duplicate_id: MEM-01 error, got: {errors}",
        )

    def test_adversarial_4_pass_with_nonexistent_evidence_path_rejected(self) -> None:
        mutated = copy.deepcopy(self.data)
        for row in mutated["rows"]:
            if row["id"] == "COG-01":
                row["verdict"] = "PASS"
                row["evidence_path"] = "tests/does_not_exist_fabricated_evidence.rs"
                break
        errors = validate_matrix(mutated, ROOT)
        self.assertTrue(
            any("nonexistent_evidence_path:COG-01" in e for e in errors),
            f"Expected nonexistent_evidence_path:COG-01 error, got: {errors}",
        )

    def test_adversarial_5_production_enabled_on_opt_in_disabled_row_rejected(self) -> None:
        mutated = copy.deepcopy(self.data)
        target_id = None
        for row in mutated["rows"]:
            if row["config_state"] == "opt_in_disabled":
                row["production_enabled"] = True
                target_id = row["id"]
                break
        self.assertIsNotNone(target_id)
        errors = validate_matrix(mutated, ROOT)
        self.assertTrue(
            any(f"invalid_production_enabled:{target_id}" in e for e in errors),
            f"Expected invalid_production_enabled:{target_id} error, got: {errors}",
        )

    def test_adversarial_6_runtime_integrated_with_empty_or_test_only_callers_rejected(self) -> None:
        # Case A: test-only callers
        mutated_a = copy.deepcopy(self.data)
        for row in mutated_a["rows"]:
            if row["id"] == "COG-03":
                row["runtime_callers"] = ["test-only"]
                row["runtime_integrated"] = True
                break
        errors_a = validate_matrix(mutated_a, ROOT)
        self.assertTrue(
            any("invalid_runtime_integrated:COG-03" in e for e in errors_a),
            f"Expected invalid_runtime_integrated:COG-03 error, got: {errors_a}",
        )

        # Case B: empty callers
        mutated_b = copy.deepcopy(self.data)
        for row in mutated_b["rows"]:
            if row["id"] == "COG-12":
                row["runtime_callers"] = []
                row["runtime_integrated"] = True
                break
        errors_b = validate_matrix(mutated_b, ROOT)
        self.assertTrue(
            any("invalid_runtime_integrated:COG-12" in e for e in errors_b),
            f"Expected invalid_runtime_integrated:COG-12 error, got: {errors_b}",
        )

    def test_adversarial_7_live_external_verified_on_optional_disabled_connector_rejected(self) -> None:
        mutated = copy.deepcopy(self.data)
        for row in mutated["rows"]:
            if row["id"] == "INT-03":
                self.assertEqual(row["verdict"], "OPTIONAL_DISABLED")
                row["live_external_verified"] = True
                break
        errors = validate_matrix(mutated, ROOT)
        self.assertTrue(
            any("invalid_live_external_verified:INT-03" in e for e in errors),
            f"Expected invalid_live_external_verified:INT-03 error, got: {errors}",
        )

    def test_adversarial_8_denominator_mismatch_and_missing_drm_close_rejected(self) -> None:
        mutated = copy.deepcopy(self.data)
        mutated["denominators"]["pass_rows"] = 999
        mutated["rows"] = [r for r in mutated["rows"] if r["id"] not in {"DRM-08", "CLOSE-09"}]
        errors = validate_matrix(mutated, ROOT)
        self.assertTrue(any("denominator_mismatch:denominators.pass_rows" in e for e in errors))
        self.assertTrue(any("missing_drm_ids:" in e and "DRM-08" in e for e in errors))
        self.assertTrue(any("missing_close_ids:" in e and "CLOSE-09" in e for e in errors))


if __name__ == "__main__":
    unittest.main()
