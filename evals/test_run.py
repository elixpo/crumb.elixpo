import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import run


def write(directory, name, content):
    text = content if isinstance(content, str) else json.dumps(content)
    (directory / f"{name}.json").write_text(text)


GOOD = {"prompt": "do it", "files": {"a.txt": "x"}, "file_contains": {"a.txt": "x"}}


class ListTests(unittest.TestCase):
    def run_list(self, directory):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = run.list_scenarios(Path(directory))
        return code, out.getvalue(), err.getvalue()

    def test_valid_scenario_is_listed(self):
        with tempfile.TemporaryDirectory() as d:
            write(Path(d), "good", GOOD)
            code, out, _ = self.run_list(d)
        self.assertEqual(code, 0)
        self.assertIn("good", out)
        self.assertIn("file_contains", out)

    def test_malformed_scenarios_fail_with_clear_messages(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            write(d, "good", GOOD)
            write(d, "no_prompt", {"files": {"a": "x"}, "files_absent": ["b"]})
            write(d, "no_checks", {"prompt": "p", "files": {"a": "x"}})
            write(d, "bad_json", "{ not json")
            code, out, err = self.run_list(d)
        self.assertEqual(code, 1)
        self.assertIn("no_prompt.json: missing or empty 'prompt'", err)
        self.assertIn("no_checks.json: needs at least one outcome check", err)
        self.assertIn("bad_json.json: cannot parse", err)
        self.assertIn("good", out)


if __name__ == "__main__":
    unittest.main()
