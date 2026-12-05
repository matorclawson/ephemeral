"""Checks that the runner fails when it should. Standard library only."""
import contextlib
import io
import json
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import run  # noqa: E402

# A driver whose list of runs is fixed when it is written.
FAKE = """#!{python}
import json, pathlib, sys
for line in sys.stdin:
    request = json.loads(line)
    result = None
    if request["op"] == "open":
        pathlib.Path(request["db"]).touch()
    elif request["op"] == "list":
        result = {{"runs": {runs}}}
    elif request["op"] == "describe":
        result = {{"id": request["run"]}}
    elif request["op"] == "history":
        result = {{"events": []}}
    print(json.dumps({{"ok": True, "result": result}}), flush=True)
"""


class RunnerTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = pathlib.Path(folder.name)

    def fake(self, name, runs):
        path = self.folder / name
        path.write_text(FAKE.format(python=sys.executable, runs=runs))
        path.chmod(0o700)
        return str(path)

    def test_refuses_what_it_would_skip(self):
        for step in [{"do": "nothing"}, {"do": "list", "limt": 1}, {"do": "sleep"},
                     {"do": "switch", "ms": 1}, {"do": "list", "error": "invalid", "expect": {}}]:
            with self.subTest(step=step), self.assertRaises(run.Failed):
                run.check_shape([step])
        with self.assertRaises(run.Failed):
            run.check_shape([])

    def test_match_is_strict(self):
        case = run.Case("unused")
        case.match({"a": [1, "<nonzero>"]}, {"a": [1, "x"], "b": 2}, "")
        for want, got in [(1, True), (1, "1"), ({"a": 1}, {}), ([1], [1, 2]), ("<nonzero>", "0"), (None, {})]:
            with self.subTest(want=want, got=got), self.assertRaises(run.Failed):
                case.match(want, got, "")

    def test_child_ids_keep_their_order(self):
        case = run.Case("unused")
        first, second = "child-" + "a" * 32, "child-" + "b" * 32
        self.assertEqual(case.stable([second, first, second]), ["child#1", "child#2", "child#1"])

    def test_expected_error_and_result(self):
        one = self.fake("one", '["a"]')
        run.run_case([{"do": "list", "expect": {"runs": ["a"]}}], one, one)
        for step in [{"do": "list", "expect": {"runs": ["b"]}}, {"do": "list", "error": "invalid"}]:
            with self.subTest(step=step), self.assertRaises(run.Failed):
                run.run_case([step], one, one)

    def test_switch_compares_the_engines(self):
        one, two = self.fake("one", '["a"]'), self.fake("two", "[]")
        run.run_case([{"do": "switch"}], one, one)
        with self.assertRaisesRegex(run.Failed, "the other engine reads"):
            run.run_case([{"do": "switch"}], one, two)

    def test_a_failure_or_nothing_run_fails(self):
        one = self.fake("one", "[]")
        cases, empty = self.folder / "cases", self.folder / "empty"
        cases.mkdir()
        empty.mkdir()
        (cases / "bad.json").write_text(json.dumps({"steps": [{"do": "list", "expect": {"runs": ["a"]}}]}))
        for folder in [cases, empty]:
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(run.main(["--engine", "one=" + one, "--cases", str(folder)]), 1)
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            run.main(["--engine", "one=" + one, "--case", "absent"])


if __name__ == "__main__":
    unittest.main()
