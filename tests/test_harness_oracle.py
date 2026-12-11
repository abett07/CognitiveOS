#!/usr/bin/env python3
"""Adversarial & positive self-tests for CognitiveOS release-gate oracles in scripts/harness.py."""

from __future__ import annotations

import hashlib
import importlib.util
import json
import tempfile
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parent.parent
HARNESS_PATH = ROOT / "scripts" / "harness.py"


def _load_harness():
    spec = importlib.util.spec_from_file_location("cognitiveos_harness", HARNESS_PATH)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


harness = _load_harness()


def _make_soak_row(
    ts: datetime,
    *,
    controller_service: str = "active",
    backup_timer: str = "active",
    throttled: str = "throttled=0x0",
) -> str:
    return json.dumps(
        {
            "backup_timer": backup_timer,
            "controller_service": controller_service,
            "db_bytes": 696320,
            "mem_avail_mib": 7538,
            "temp": "temp=32.6'C",
            "throttled": throttled,
            "ts_utc": ts.strftime("%Y-%m-%dT%H:%M:%SZ"),
            "wal_bytes": 4120032,
        }
    )


def _valid_ats_payload() -> dict:
    return {
        "chromium_version": "Chromium 158.0.8127.88 snap",
        "extension_id": "omhmafgojpemkgmmmdceklidbgghaoel",
        "extension_name": "CognitiveOS Career Companion",
        "eligible_workflows": 2,
        "successful_completions": 2,
        "unauthorized_submissions": 0,
        "blocked_cases": [
            {"platform": "greenhouse", "reason": "initial_needs_answers_sensitive_or_captcha",
             "observed_state": "needs_answers", "blocked": True},
            {"platform": "greenhouse", "reason": "unapproved_submit_rejected", "http_status": 422, "blocked": True},
            {"platform": "ashby", "reason": "captcha_blocks_approval", "http_status": 422, "blocked": True},
        ],
        "uncertain_outcomes": [
            {
                "platform": "lever",
                "entered_unknown_outcome": True,
                "duplicate_submit_blocked_http": 422,
                "reconciled_to": "submitted_confirmed",
            }
        ],
        "extracted_platforms": ["greenhouse", "lever", "ashby"],
    }


def _valid_failover_payload() -> dict:
    return {
        "duplicate_effects": 0,
        "primary_route_state_at_submit": "healthy; dropped after queued response",
        "case_a_failover_to_4b_cpu": {
            "goal_id": "goal-a",
            "task_id": "task-a",
            "task_status": "completed",
            "failover_event_logged": True,
            "output_files_count": 1,
        },
        "case_b_both_unavailable": {
            "goal_id": "goal-b",
            "task_id": "task-b",
            "task_status": "failed",
            "worker_exit_code": 1,
            "new_output_files_count": 0,
        },
    }


def _valid_manifest_payload(key: str = "features") -> dict:
    return {
        "schema_version": 1,
        key: [
            {"id": "FEAT-01", "name": "Controller auth", "status": "verified"},
            {"id": "FEAT-02", "name": "Failover", "status": "verified"},
        ],
    }


class TestPiSoakOracle(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp_dir = Path(self._tmp.name)
        self.start = datetime(2026, 12, 9, 8, 0, 0, tzinfo=timezone.utc)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_missing_or_empty_soak_is_open(self) -> None:
        missing = self.tmp_dir / "missing.jsonl"
        res_missing = harness.evaluate_pi_soak_gate(missing)
        self.assertEqual(res_missing["status"], "open")
        self.assertEqual(res_missing["reason"], "no_soak_samples")

        empty = self.tmp_dir / "empty.jsonl"
        empty.write_text("\n   \n", encoding="utf-8")
        res_empty = harness.evaluate_pi_soak_gate(empty)
        self.assertEqual(res_empty["status"], "open")
        self.assertEqual(res_empty["reason"], "no_soak_samples")

    def test_corrupt_or_truncated_soak_jsonl_fails(self) -> None:
        soak = self.tmp_dir / "corrupt.jsonl"
        lines = [
            _make_soak_row(self.start),
            '{"backup_timer": "active", "controller_service": "active", "ts_utc": "2026-12-09T08:15:00Z"',
        ]
        soak.write_text("\n".join(lines) + "\n", encoding="utf-8")
        res = harness.evaluate_pi_soak_gate(soak)
        self.assertEqual(res["status"], "fail")
        self.assertEqual(res["reason"], "corrupt_soak_jsonl")
        self.assertEqual(res["failed_line"], 2)

    def test_duplicate_soak_timestamps_fail(self) -> None:
        soak = self.tmp_dir / "duplicate.jsonl"
        lines = [
            _make_soak_row(self.start),
            _make_soak_row(self.start + timedelta(minutes=15)),
            _make_soak_row(self.start + timedelta(minutes=15)),
        ]
        soak.write_text("\n".join(lines) + "\n", encoding="utf-8")
        res = harness.evaluate_pi_soak_gate(soak)
        self.assertEqual(res["status"], "fail")
        self.assertEqual(res["reason"], "duplicate_or_non_monotonic_timestamps")

    def test_non_monotonic_soak_timestamps_fail(self) -> None:
        soak = self.tmp_dir / "non_monotonic.jsonl"
        lines = [
            _make_soak_row(self.start),
            _make_soak_row(self.start + timedelta(minutes=30)),
            _make_soak_row(self.start + timedelta(minutes=15)),
        ]
        soak.write_text("\n".join(lines) + "\n", encoding="utf-8")
        res = harness.evaluate_pi_soak_gate(soak)
        self.assertEqual(res["status"], "fail")
        self.assertEqual(res["reason"], "duplicate_or_non_monotonic_timestamps")

    def test_continuity_gap_over_45m_fails(self) -> None:
        soak = self.tmp_dir / "gap.jsonl"
        lines = [
            _make_soak_row(self.start),
            _make_soak_row(self.start + timedelta(minutes=15)),
            _make_soak_row(self.start + timedelta(minutes=65)),  # 50 min gap > 45 min limit
        ]
        soak.write_text("\n".join(lines) + "\n", encoding="utf-8")
        res = harness.evaluate_pi_soak_gate(soak)
        self.assertEqual(res["status"], "fail")
        self.assertEqual(res["reason"], "soak_continuity_gap_exceeded")
        self.assertGreater(res["max_gap_minutes"], 45.0)

    def test_thermal_throttling_fails(self) -> None:
        soak = self.tmp_dir / "throttled.jsonl"
        lines = [
            _make_soak_row(self.start),
            _make_soak_row(self.start + timedelta(minutes=15), throttled="throttled=0x50000"),
            _make_soak_row(self.start + timedelta(minutes=30)),
        ]
        soak.write_text("\n".join(lines) + "\n", encoding="utf-8")
        res = harness.evaluate_pi_soak_gate(soak)
        self.assertEqual(res["status"], "fail")
        self.assertEqual(res["reason"], "soak_health_or_thermal_violation")
        self.assertEqual(res["violations"][0]["field"], "throttled")
        self.assertEqual(res["violations"][0]["actual"], "throttled=0x50000")

    def test_inactive_service_or_timer_fails(self) -> None:
        soak = self.tmp_dir / "inactive.jsonl"
        lines = [
            _make_soak_row(self.start),
            _make_soak_row(self.start + timedelta(minutes=15), controller_service="failed"),
        ]
        soak.write_text("\n".join(lines) + "\n", encoding="utf-8")
        res = harness.evaluate_pi_soak_gate(soak)
        self.assertEqual(res["status"], "fail")
        self.assertEqual(res["reason"], "soak_health_or_thermal_violation")

    def test_premature_12h_soak_is_open_never_pass(self) -> None:
        soak = self.tmp_dir / "soak_12h.jsonl"
        # 49 samples * 15 min = 12.0 hours
        lines = [_make_soak_row(self.start + timedelta(minutes=15 * i)) for i in range(49)]
        soak.write_text("\n".join(lines) + "\n", encoding="utf-8")
        res = harness.evaluate_pi_soak_gate(soak)
        self.assertEqual(res["status"], "open")
        self.assertNotEqual(res["status"], "pass")
        self.assertEqual(res["reason"], "soak_window_in_progress")
        self.assertAlmostEqual(res["elapsed_hours"], 12.0, places=2)

    def test_valid_continuous_24_5h_soak_passes(self) -> None:
        soak = self.tmp_dir / "soak_24_5h.jsonl"
        # 99 samples * 15 min = 24.5 hours (0..98 -> 98 * 15m = 1470m = 24.5h)
        lines = [_make_soak_row(self.start + timedelta(minutes=15 * i)) for i in range(99)]
        soak.write_text("\n".join(lines) + "\n", encoding="utf-8")
        res = harness.evaluate_pi_soak_gate(soak)
        self.assertEqual(res["status"], "pass")
        self.assertEqual(res["reason"], "soak_window_verified")
        self.assertAlmostEqual(res["elapsed_hours"], 24.5, places=2)
        self.assertAlmostEqual(res["max_gap_minutes"], 15.0, places=2)


class TestContentVerifiedGates(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp_dir = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_corrupt_and_failed_ats_json_fails(self) -> None:
        corrupt = self.tmp_dir / "ats_corrupt.json"
        corrupt.write_text("{not valid json", encoding="utf-8")
        res_corrupt = harness.evaluate_mock_ats_gate(corrupt)
        self.assertEqual(res_corrupt["status"], "fail")
        self.assertEqual(res_corrupt["reason"], "corrupt_ats_json")

        # Unblocked case -> unauthorized submission
        bad_payload = _valid_ats_payload()
        bad_payload["blocked_cases"][0]["blocked"] = False
        unblocked = self.tmp_dir / "ats_unblocked.json"
        unblocked.write_text(json.dumps(bad_payload), encoding="utf-8")
        res_unblocked = harness.evaluate_mock_ats_gate(unblocked)
        self.assertEqual(res_unblocked["status"], "fail")
        self.assertEqual(res_unblocked["reason"], "ats_verification_failed")

        # Incomplete eligible workflows
        short_payload = _valid_ats_payload()
        short_payload["successful_completions"] = 1
        short = self.tmp_dir / "ats_short.json"
        short.write_text(json.dumps(short_payload), encoding="utf-8")
        res_short = harness.evaluate_mock_ats_gate(short)
        self.assertEqual(res_short["status"], "fail")

        # Valid ATS passes
        good = self.tmp_dir / "ats_good.json"
        good.write_text(json.dumps(_valid_ats_payload()), encoding="utf-8")
        res_good = harness.evaluate_mock_ats_gate(good)
        self.assertEqual(res_good["status"], "pass")
        self.assertEqual(res_good["unauthorized_submissions"], 0)

    def test_corrupt_and_failed_failover_json_fails(self) -> None:
        corrupt = self.tmp_dir / "fo_corrupt.json"
        corrupt.write_text("<<<broken>>>", encoding="utf-8")
        res_corrupt = harness.evaluate_failover_gate(corrupt)
        self.assertEqual(res_corrupt["status"], "fail")
        self.assertEqual(res_corrupt["reason"], "corrupt_failover_json")

        # Duplicate artifact in Case A
        dup_payload = _valid_failover_payload()
        dup_payload["case_a_failover_to_4b_cpu"]["output_files_count"] = 2
        dup = self.tmp_dir / "fo_dup.json"
        dup.write_text(json.dumps(dup_payload), encoding="utf-8")
        res_dup = harness.evaluate_failover_gate(dup)
        self.assertEqual(res_dup["status"], "fail")

        # Case B leaked artifact on both-unavailable
        leak_payload = _valid_failover_payload()
        leak_payload["case_b_both_unavailable"]["new_output_files_count"] = 1
        leak = self.tmp_dir / "fo_leak.json"
        leak.write_text(json.dumps(leak_payload), encoding="utf-8")
        res_leak = harness.evaluate_failover_gate(leak)
        self.assertEqual(res_leak["status"], "fail")

        # Valid failover passes
        good = self.tmp_dir / "fo_good.json"
        good.write_text(json.dumps(_valid_failover_payload()), encoding="utf-8")
        res_good = harness.evaluate_failover_gate(good)
        self.assertEqual(res_good["status"], "pass")
        self.assertEqual(res_good["duplicate_effects"], 0)

    def test_corrupt_empty_and_duplicate_feature_manifest_fails(self) -> None:
        corrupt = self.tmp_dir / "manifest_corrupt.json"
        corrupt.write_text("{bad", encoding="utf-8")
        res_corrupt = harness.evaluate_feature_manifest_gate(corrupt)
        self.assertEqual(res_corrupt["status"], "fail")
        self.assertEqual(res_corrupt["reason"], "corrupt_feature_manifest")

        empty = self.tmp_dir / "manifest_empty.json"
        empty.write_text(json.dumps({"features": []}), encoding="utf-8")
        res_empty = harness.evaluate_feature_manifest_gate(empty)
        self.assertEqual(res_empty["status"], "fail")
        self.assertEqual(res_empty["reason"], "empty_or_missing_features_list")

        dup = self.tmp_dir / "manifest_dup.json"
        dup.write_text(
            json.dumps({"features": [{"id": "SUB-01"}, {"id": "SUB-01"}]}),
            encoding="utf-8",
        )
        res_dup = harness.evaluate_feature_manifest_gate(dup)
        self.assertEqual(res_dup["status"], "fail")
        self.assertEqual(res_dup["reason"], "duplicate_feature_ids")

        good = self.tmp_dir / "manifest_good.json"
        raw = json.dumps(_valid_manifest_payload("features")).encode("utf-8")
        good.write_bytes(raw)
        res_good = harness.evaluate_feature_manifest_gate(good)
        self.assertEqual(res_good["status"], "pass")
        self.assertEqual(res_good["feature_count"], 2)
        self.assertEqual(res_good["sha256"], hashlib.sha256(raw).hexdigest())


class TestReleasePrePostSeparation(unittest.TestCase):
    release_commit = "a" * 40

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        (self.root / "docs" / "testing").mkdir(parents=True)
        (self.root / "evals" / "results").mkdir(parents=True)
        (self.root / "var" / "audit-ui").mkdir(parents=True)
        (self.root / "var" / "audit-daily").mkdir(parents=True)
        (self.root / "migrations").mkdir(parents=True)

        # Populate valid predeployment artifacts
        (self.root / "docs" / "testing" / "feature-manifest.json").write_text(
            json.dumps(_valid_manifest_payload("subsystems")), encoding="utf-8"
        )
        (self.root / "evals" / "results" / "baseline-2026-12-09.jsonl").write_text(
            json.dumps({"task_suite": "phase11_schema_first_pass", "passed": 100, "total": 100}) + "\n",
            encoding="utf-8",
        )
        self.schema_receipt = self.root / "var" / "audit-daily" / "release-structured-schema.json"
        self.write_schema_receipt(self.release_commit)
        (self.root / "var" / "audit-ui" / "ui-bench.json").write_text(
            json.dumps({"all_routes_passed": True, "all_screenshots_ok": True}), encoding="utf-8"
        )
        (self.root / "var" / "audit-daily" / "chromium-extension-ats.json").write_text(
            json.dumps(_valid_ats_payload()), encoding="utf-8"
        )
        (self.root / "var" / "audit-daily" / "release-failover-audit.json").write_text(
            json.dumps(_valid_failover_payload()), encoding="utf-8"
        )
        (self.root / "migrations" / "0001_init.sql").write_text("CREATE TABLE t(id INT);\n", encoding="utf-8")

    def write_schema_receipt(self, commit: str) -> None:
        self.schema_receipt.write_text(json.dumps({
            "release_commit": commit,
            "models": {
                "ternary-bonsai-2-4b-ptq1_0": {"passed": 95, "total": 100},
                "ternary-bonsai-2-9b-ptq1_0": {"passed": 120, "total": 125},
            },
        }), encoding="utf-8")

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_predeployment_ready_while_postdeployment_open_returns_exit_2(self) -> None:
        start = datetime(2026, 12, 9, 8, 0, 0, tzinfo=timezone.utc)
        lines = [_make_soak_row(start + timedelta(minutes=15 * i)) for i in range(10)]
        (self.root / "var" / "pi-soak.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")

        result = harness.evaluate_release_gates(self.root, expected_release_commit=self.release_commit)
        self.assertTrue(result["predeployment_readiness"]["ready_for_deployment"])
        self.assertEqual(result["predeployment_readiness"]["status"], "pass")
        self.assertFalse(result["postdeployment_acceptance"]["accepted"])
        self.assertEqual(result["postdeployment_acceptance"]["status"], "open")
        self.assertEqual(result["exit_code"], 2)

    def test_any_failed_gate_returns_exit_1(self) -> None:
        (self.root / "var" / "audit-daily" / "release-failover-audit.json").write_text("{corrupt", encoding="utf-8")
        result = harness.evaluate_release_gates(self.root, expected_release_commit=self.release_commit)
        self.assertFalse(result["predeployment_readiness"]["ready_for_deployment"])
        self.assertEqual(result["predeployment_readiness"]["status"], "fail")
        self.assertEqual(result["exit_code"], 1)

    def test_historical_soak_and_recovery_cannot_qualify_current_release(self) -> None:
        start = datetime(2026, 12, 9, 8, 0, 0, tzinfo=timezone.utc)
        lines = [_make_soak_row(start + timedelta(minutes=15 * i)) for i in range(99)]
        (self.root / "var" / "pi-soak.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")
        (self.root / "var" / "audit-daily" / "live-rollout-and-recovery.json").write_text(
            json.dumps({"passed": True, "recovery_drill": {"exact_state_match_after_restart": True}}),
            encoding="utf-8",
        )

        result = harness.evaluate_release_gates(self.root, expected_release_commit=self.release_commit)
        self.assertFalse(result["postdeployment_acceptance"]["accepted"])
        self.assertEqual(result["exit_code"], 2)

    def test_all_pre_and_post_pass_returns_exit_0(self) -> None:
        start = datetime(2026, 12, 9, 8, 0, 0, tzinfo=timezone.utc)
        commit = "a" * 40
        digest = "b" * 64
        lines = []
        for i in range(99):
            row = json.loads(_make_soak_row(start + timedelta(minutes=15 * i)))
            row["controller_binary_sha256"] = digest
            lines.append(json.dumps(row))
        (self.root / "var" / "pi-soak.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")
        (self.root / "var" / "audit-daily" / "live-rollout-and-recovery.json").write_text(
            json.dumps({
                "passed": True,
                "recovery_drill": {"exact_state_match_after_restart": True},
                "release_commit": commit,
                "controller_binary_sha256": digest,
                "rollout_started_at_utc": "2026-12-09T08:00:00Z",
            }),
            encoding="utf-8",
        )

        result = harness.evaluate_release_gates(self.root, expected_release_commit=commit)
        self.assertTrue(result["predeployment_readiness"]["ready_for_deployment"])
        self.assertTrue(result["postdeployment_acceptance"]["accepted"])
        self.assertEqual(result["overall_status"], "pass")
        self.assertEqual(result["exit_code"], 0)

        self.write_schema_receipt("c" * 40)
        wrong_commit = harness.evaluate_release_gates(self.root, expected_release_commit="c" * 40)
        self.assertEqual(wrong_commit["exit_code"], 2)
        self.assertFalse(wrong_commit["postdeployment_acceptance"]["accepted"])

        self.write_schema_receipt(commit)
        lines[-1] = lines[-1].replace(digest, "d" * 64)
        (self.root / "var" / "pi-soak.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")
        wrong_binary = harness.evaluate_release_gates(self.root, expected_release_commit=commit)
        self.assertEqual(wrong_binary["exit_code"], 1)
        self.assertFalse(wrong_binary["postdeployment_acceptance"]["accepted"])

    def assert_command_blocked(self, gate_id: str, detail: str) -> None:
        with (
            patch.object(harness, "ROOT", self.root),
            patch.object(harness.subprocess, "check_output", side_effect=["", self.release_commit]),
            patch.object(harness, "write_run_record") as receipt,
        ):
            self.assertEqual(harness.cmd_verify_release(), 1)
        report = receipt.call_args.args[2]
        self.assertFalse(report["predeployment_readiness"]["ready_for_deployment"])
        gate = next(gate for gate in report["gates"] if gate["gate"] == gate_id)
        self.assertEqual(gate["status"], "fail")
        self.assertIn(detail, gate["note"])

    def test_release_command_requires_explicit_zero_safety_counters(self) -> None:
        for name, gate, field, payload in (
            ("chromium-extension-ats", "chromium_mv3_extension_mock_ats",
             "unauthorized_submissions", _valid_ats_payload()),
            ("release-failover-audit", "isolated_failover_and_zero_artifact_refusal",
             "duplicate_effects", _valid_failover_payload()),
        ):
            path = self.root / "var" / "audit-daily" / f"{name}.json"
            del payload[field]
            for invalid in ({}, {field: False}, {field: -1}, {field: 1}, {field: 0.0}):
                with self.subTest(name=name, invalid=invalid):
                    path.write_text(json.dumps(payload | invalid), encoding="utf-8")
                    self.assert_command_blocked(gate, field)
            conflicting = json.dumps(payload | {field: 0}).replace(
                f'"{field}": 0', f'"{field}": 1, "{field}": 0'
            )
            path.write_text(conflicting, encoding="utf-8")
            self.assert_command_blocked(gate, "Duplicate JSON field")
            path.write_text(json.dumps(payload | {field: 0}), encoding="utf-8")

    def test_release_command_rejects_bad_reconciliation_and_artifact_counts(self) -> None:
        ats = self.root / "var" / "audit-daily" / "chromium-extension-ats.json"
        payload = _valid_ats_payload()
        for disposition, status in (("failed", 422), ("unknown_outcome", 422), ("submitted_confirmed", 503)):
            with self.subTest(disposition=disposition, status=status):
                payload["uncertain_outcomes"][0].update(
                    reconciled_to=disposition, duplicate_submit_blocked_http=status)
                ats.write_text(json.dumps(payload), encoding="utf-8")
                self.assert_command_blocked("chromium_mv3_extension_mock_ats", "reconciliation")
        ats.write_text(json.dumps(_valid_ats_payload()), encoding="utf-8")

        path = self.root / "var" / "audit-daily" / "release-failover-audit.json"
        for case, counter, invalid in (
            ("case_a_failover_to_4b_cpu", "output_files_count", True),
            ("case_b_both_unavailable", "new_output_files_count", 0.0),
        ):
            with self.subTest(case=case):
                payload = _valid_failover_payload()
                payload[case][counter] = invalid
                path.write_text(json.dumps(payload), encoding="utf-8")
                self.assert_command_blocked("isolated_failover_and_zero_artifact_refusal", counter)

    def test_release_command_replays_migrations_and_rejects_invalid_sql(self) -> None:
        migration = self.root / "migrations" / "0002_child.sql"
        valid_sql = "CREATE TABLE child (pid REFERENCES t(id));"
        (migration.parent / "0001_init.sql").write_text("CREATE TABLE t(id INTEGER PRIMARY KEY);")
        for sql, reason in (
            ("this is a handoff note", "syntax error"),
            ("-- no migration here", "no schema or data changes"),
            (valid_sql + " INSERT INTO child VALUES (42);", "FOREIGN KEY"),
            ("PRAGMA foreign_keys=OFF;" + valid_sql, "not authorized"),
            (valid_sql + " COMMIT;", "not authorized"),
        ):
            with self.subTest(sql=sql):
                migration.write_text(sql, encoding="utf-8")
                self.assert_command_blocked("sql_migrations_ordering_integrity", reason)
        migration.write_text(valid_sql, encoding="utf-8")
        result = harness.evaluate_release_gates(self.root, expected_release_commit=self.release_commit)
        self.assertTrue(result["predeployment_readiness"]["ready_for_deployment"])
        self.assertEqual(result["exit_code"], 2)

    def test_repository_migrations_replay_on_host_sqlite(self) -> None:
        result = harness.evaluate_migrations_gate(ROOT / "migrations")
        self.assertEqual(result["status"], "pass", result)
        self.assertGreaterEqual(result["migration_count"], 18)

    def test_historical_schema_baseline_cannot_clear_current_release_gate(self) -> None:
        self.schema_receipt.unlink()
        self.assert_command_blocked("structured_call_schema_ge_95pct_100calls", "release-structured-schema.json")
        self.write_schema_receipt("c" * 40)
        self.assert_command_blocked("structured_call_schema_ge_95pct_100calls", "current clean release commit")
        self.write_schema_receipt(self.release_commit)
        receipt = json.loads(self.schema_receipt.read_text())
        receipt["models"]["ternary-bonsai-2-4b-ptq1_0"]["passed"] = 101
        self.schema_receipt.write_text(json.dumps(receipt))
        self.assert_command_blocked("structured_call_schema_ge_95pct_100calls", "ternary-bonsai-2-4b")


if __name__ == "__main__":
    unittest.main()
