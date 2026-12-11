"""Exercise historical evidence verification from a checkout without ignored files."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class EvalVerificationTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.scratch = Path(temporary.name)
        self.checkout = self.scratch / "checkout"
        shutil.copytree(ROOT / "evals", self.checkout / "evals")
        self.script = self.checkout / "evals" / "run_eval.py"
        self.results = self.checkout / "evals" / "results"
        self.original = {path: path.read_bytes() for path in self.results.iterdir()}
        self.env = os.environ.copy()
        self.evidence = self.env.pop("COGOS_EVAL_EVIDENCE_ROOT", None)

    def verify(self, *args):
        return subprocess.run(
            [sys.executable, str(self.script), "--verify", *args],
            cwd=self.scratch,
            env=self.env,
            capture_output=True,
            text=True,
            check=False,
        )

    def assert_untouched(self):
        self.assertEqual({path: path.read_bytes() for path in self.results.iterdir()}, self.original)
        self.assertFalse((self.checkout / "var").exists())

    def test_missing_evidence_in_clean_checkout(self):
        result = self.verify()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("Cannot read required benchmark evidence", result.stderr)
        self.assertIn("phase11-results/4b.json", result.stderr)
        self.assert_untouched()

    def test_corrupt_evidence_in_explicit_root(self):
        evidence = self.scratch / "evidence"
        path = evidence / "phase11-results" / "4b.json"
        path.parent.mkdir(parents=True)
        path.write_bytes(b"{}")
        result = self.verify("--evidence-root", str(evidence))
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("SHA-256 mismatch", result.stderr)
        self.assert_untouched()

    def test_canonical_replay_in_clean_checkout(self):
        if self.evidence is None:
            self.skipTest("Set COGOS_EVAL_EVIDENCE_ROOT to the original historical evidence root")
        evidence = Path(self.evidence).resolve()
        self.env["COGOS_EVAL_EVIDENCE_ROOT"] = str(evidence)
        result = self.verify()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["records_verified"], 7)
        self.assert_untouched()

        # The explicit root takes precedence. A partial set of real inputs must fail.
        partial = self.scratch / "partial"
        (partial / "phase11-results").mkdir(parents=True)
        for filename in ("4b.json", "9b.json", "27b.json"):
            shutil.copyfile(evidence / "phase11-results" / filename,
                            partial / "phase11-results" / filename)
        result = self.verify("--evidence-root", str(partial))
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("audit-daily/failover-audit.json", result.stderr)
        self.assert_untouched()

        # Verification must refuse to bless or overwrite a changed baseline.
        csv_path = self.results / "baseline-2026-12-09.csv"
        changed = csv_path.read_bytes() + b"\n"
        csv_path.write_bytes(changed)
        result = self.verify()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("Historical baseline differs", result.stderr)
        self.assertEqual(csv_path.read_bytes(), changed)
