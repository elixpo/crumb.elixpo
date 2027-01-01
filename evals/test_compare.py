import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


COMPARE = Path(__file__).with_name("compare.py").resolve()


class CompareCliTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name)

    def write_result(self, name, data):
        path = self.folder / name
        path.write_text(json.dumps(data), encoding="utf-8")
        return path

    def compare(self, baseline, candidate):
        return subprocess.run(
            [sys.executable, "-X", "utf8", str(COMPARE), str(baseline), str(candidate)],
            cwd=self.folder,
            capture_output=True,
            text=True,
            encoding="utf-8",
        )

    def test_legacy_and_repeated_results_use_shared_scenario_totals(self):
        legacy = self.write_result("legacy.json", [
            {"scenario": "improved", "passed": False},
            {"scenario": "regressed", "passed": True},
            {"scenario": "still-failing", "passed": False},
            {"scenario": "baseline-only", "passed": True},
        ])
        repeated = self.write_result("repeated.json", {
            "crumb_version": "2.9.0",
            "model": "fixture/model",
            "commit": "0123456789abcdef",
            "date": "2026-01-02",
            "repeat": 3,
            "scenarios": [
                {"scenario": "candidate-only", "passed": True, "passes": 3, "runs": 3},
                {"scenario": "improved", "passed": False, "passes": 2, "runs": 3},
                {"scenario": "regressed", "passed": False, "passes": 1, "runs": 3},
                {"scenario": "still-failing", "passed": False, "passes": 0, "runs": 3},
            ],
        })

        result = self.compare(legacy, repeated)

        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr, "")
        headers = result.stdout.splitlines()[:4]
        self.assertIn("legacy.json: unknown", headers[0])
        self.assertTrue(headers[0].endswith("repeat 1"))
        for value in ("repeated.json: 2.9.0", "fixture/model", "0123456789ab",
                      "2026-01-02", "repeat 3"):
            self.assertIn(value, headers[2])
        rows = [line.split() for line in result.stdout.splitlines()[6:]]
        self.assertEqual(rows, [
            ["baseline-only", "1/1", "100%", "-"],
            ["candidate-only", "-", "3/3", "100%"],
            ["improved", "0/1", "0%", "2/3", "67%", "+67%"],
            ["regressed", "1/1", "100%", "1/3", "33%", "-67%"],
            ["still-failing", "0/1", "0%", "0/3", "0%"],
            ["total", "1/3", "33%", "3/9", "33%", "(scenarios", "in", "both", "files)"],
            ["tokens", "per", "run", "-", "-"],
            ["rounds", "per", "run", "-", "-"],
            ["seconds", "per", "run", "-", "-"],
        ])

    def test_missing_result_reports_file_name_on_stderr(self):
        baseline = self.folder / "missing.json"
        candidate = self.write_result("candidate.json", [])

        result = self.compare(baseline, candidate)

        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertIn("could not read result file", result.stderr)
        self.assertIn(baseline.name, result.stderr)

    def test_invalid_json_reports_parse_error_on_stderr(self):
        baseline = self.write_result("baseline.json", [])
        candidate = self.folder / "invalid.json"
        candidate.write_text("{", encoding="utf-8")

        result = self.compare(baseline, candidate)

        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertIn("could not read result file", result.stderr)
        self.assertIn("line 1 column 2", result.stderr)


if __name__ == "__main__":
    unittest.main()
