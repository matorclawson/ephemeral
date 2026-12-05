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
    elif request["op"] == "next_due":
        result = {{"due": None}}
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
        for want, got in [(1, True), (1, "1"), ({"a": 1}, {}), ([1], [1, 2]), ("<nonzero>", "0"), ("<nonzero>", []),
                          ("<nonzero>", {}), (None, {})]:
            with self.subTest(want=want, got=got), self.assertRaises(run.Failed):
                case.match(want, got, "")

    def test_only_engine_written_values_are_replaced(self):
        case = run.Case("unused")
        first, second = "child-" + "a" * 32, "child-" + "b" * 32
        self.assertEqual(case.stable({"runs": [second, first, second]}), {"runs": ["child#1", "child#2", "child#1"]})
        payload = '{"due":5,"name":"' + first + '"}'
        events = [{"kind": "ActivityScheduled", "data": '{"due":7,"name":"x \\"due\\":8"}'},
                  {"kind": "ChildrenStarted", "data": f'["{first}","{second}"]'},
                  {"kind": "WorkflowFailed", "data": f"child {first} failed"},
                  {"kind": "WorkflowStarted", "data": payload}, {"kind": "ActivityFailed", "data": payload},
                  {"kind": "WorkflowFailed", "data": payload}]
        got = [e["data"] for e in case.stable({"events": events})["events"]]
        self.assertEqual(got, ['{"due":T,"name":"x \\"due\\":8"}', '["child#2","child#1"]', "child child#2 failed",
                               payload, payload, payload])
        self.assertEqual(case.stable({"task": {"run": first, "input": payload}})["task"],
                         {"run": "child#2", "input": payload})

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

    def test_a_bad_driver_fails(self):
        for name, body in [("exit", 'print(\'{"ok": true}\', flush=True)\nsys.stdin.read()\nsys.exit(3)'),
                           ("list", 'print("[]", flush=True)\nsys.stdin.read()'),
                           ("refuses", 'print(\'{"ok": false}\', flush=True)\nsys.stdin.read()')]:
            path = self.folder / name
            path.write_text(f"#!{sys.executable}\nimport sys\nsys.stdin.readline()\n{body}\n")
            path.chmod(0o700)
            with self.subTest(driver=name), self.assertRaises(run.Failed):
                run.run_case([{"do": "sleep", "ms": 1}], str(path), str(path))

    def test_kill_compares_before_and_after(self):
        # This driver's list of runs grows each time it is started.
        path = pathlib.Path(self.fake("grows", "list(pathlib.Path(__file__ + '.starts').read_text())"))
        path.write_text(path.read_text().replace(
            "for line in sys.stdin:", "open(__file__ + '.starts', 'a').write('s')\nfor line in sys.stdin:"))
        with self.assertRaisesRegex(run.Failed, "after the kill"):
            run.run_case([{"do": "kill"}], str(path), str(path))

    def test_db_rows_must_be_exact(self):
        one = self.fake("one", "[]")
        run.run_case([{"do": "db", "query": "SELECT 1,'a'", "rows": [[1, "a"]]}], one, one)
        with self.assertRaises(run.Failed):
            run.run_case([{"do": "db", "query": "SELECT 1", "rows": [["1"]]}], one, one)

    def test_pair_selects_who_opens_first(self):
        one, two = self.fake("one", '["a"]'), self.fake("two", "[]")
        (self.folder / "list.json").write_text(json.dumps({"steps": [{"do": "list", "expect": {"runs": ["a"]}}]}))
        arguments = ["--engine", "one=" + one, "--engine", "two=" + two, "--cases", str(self.folder), "--pair"]
        for pair, status in [("one:two", 0), ("two:one", 1)]:
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(run.main(arguments + [pair]), status, pair)
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            run.main(arguments + ["one:three"])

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
