"""Run the contract cases against one or more engine drivers.

    python3 contracts/v1/run.py --engine NAME=PATH [--engine NAME=PATH] [--case NAME]

With several engines every case runs once for each ordered pair, including an
engine with itself; a "switch" step moves the store to the other one of the pair.
See README.md. Standard library only.
"""
import argparse
import base64
import json
import pathlib
import queue
import re
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time

CASES = pathlib.Path(__file__).resolve().parent / "cases"
BYTES = {"input", "value", "failure", "data"}
REPLY_SECONDS = 30
# The fields a request may carry. "state" and "after" are not bytes.
FIELDS = {"name", "version", "steps", "run", "queue", "input", "attrs", "lease_ms", "token",
          "value", "failure", "key", "equal", "state", "after", "after_id", "limit"}
OPS = {"register", "start", "start_once", "poll", "finish", "fail_permanent", "heartbeat", "signal",
       "cancel", "attributes", "describe", "history", "list", "find", "next_due"}
RUNNER = {
    "switch": set(),
    "kill": set(),
    "sleep": {"ms"},
    "db": {"query", "rows"},
}


class Failed(Exception):
    pass


class Engine:
    def __init__(self, path, db):
        self.process = subprocess.Popen([path], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.lines = queue.Queue()
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()
        reply = self.call({"op": "open", "db": db})
        if not reply.get("ok"):
            raise Failed(f"open: {reply}")

    def _read(self):
        for line in self.process.stdout:
            self.lines.put(line)
        self.lines.put(None)

    def call(self, request):
        try:
            self.process.stdin.write((json.dumps(request) + "\n").encode())
            self.process.stdin.flush()
            line = self.lines.get(timeout=REPLY_SECONDS)
        except (BrokenPipeError, queue.Empty) as e:
            raise Failed(f"no reply to {request['op']}: {type(e).__name__}") from None
        if line is None:
            raise Failed(f"driver ended during {request['op']}")
        return json.loads(line)

    def close(self):
        self.process.stdin.close()
        status = self._end()
        if status != 0:
            raise Failed(f"driver exited with status {status}")

    def kill(self):
        self.process.kill()
        self._end()

    def _end(self):
        status = self.process.wait(timeout=REPLY_SECONDS)
        self.reader.join(timeout=REPLY_SECONDS)
        self.process.stdout.close()
        try:
            self.process.stdin.close()
        except BrokenPipeError:
            pass
        return status


def encode(value):
    """A byte field in a case file is text, or {"base64": ...}."""
    if isinstance(value, dict) and set(value) == {"base64"}:
        return value["base64"]
    if not isinstance(value, str):
        raise Failed(f"byte field must be text: {value!r}")
    return base64.b64encode(value.encode()).decode()


def decode(result):
    """Turn the byte fields of a reply back into the form case files use."""
    if isinstance(result, list):
        return [decode(v) for v in result]
    if not isinstance(result, dict):
        return result
    out = {}
    for key, value in result.items():
        if key == "attrs":
            out[key] = value
        elif key in BYTES and isinstance(value, str):
            raw = base64.b64decode(value, validate=True)
            try:
                out[key] = raw.decode()
            except UnicodeDecodeError:
                out[key] = {"base64": value}
        else:
            out[key] = decode(value)
    return out


class Case:
    def __init__(self, db):
        self.db = db
        self.saved = {}
        self.children = {}

    def stable(self, value):
        """Replace what differs from run to run: due times and child run IDs."""
        if isinstance(value, list):
            return [self.stable(v) for v in value]
        if isinstance(value, dict):
            return {k: self.stable(v) for k, v in value.items()}
        if not isinstance(value, str):
            return value
        value = re.sub(r'"due":\d+', '"due":T', value)
        return re.sub(r"child-[0-9a-f]{32}",
                      lambda m: self.children.setdefault(m[0], f"child#{len(self.children) + 1}"), value)

    def substitute(self, value):
        if isinstance(value, list):
            return [self.substitute(v) for v in value]
        if isinstance(value, dict):
            return {k: self.substitute(v) for k, v in value.items()}
        if isinstance(value, str) and value.startswith("$") and value[1:].isidentifier():
            if value[1:] not in self.saved:
                raise Failed(f"nothing saved as {value}")
            return self.saved[value[1:]]
        return value

    def match(self, want, got, where):
        if want == "<nonzero>":
            if got in (None, 0, "", "0", False):
                raise Failed(f"{where}: want a value, got {got!r}")
            return
        if isinstance(want, dict) and isinstance(got, dict):
            for key, value in want.items():
                if key not in got:
                    raise Failed(f"{where}.{key}: missing from {got!r}")
                self.match(value, got[key], f"{where}.{key}")
            return
        if isinstance(want, list) and isinstance(got, list):
            if len(want) != len(got):
                raise Failed(f"{where}: want {len(want)} items, got {got!r}")
            for i, (w, g) in enumerate(zip(want, got)):
                self.match(w, g, f"{where}[{i}]")
            return
        if type(want) is not type(got) or want != got:
            raise Failed(f"{where}: want {want!r}, got {got!r}")

    def query(self, sql):
        connection = sqlite3.connect(pathlib.Path(self.db).as_uri() + "?mode=ro", uri=True)
        try:
            return [list(row) for row in connection.execute(sql)]
        finally:
            connection.close()


def snapshot(engine):
    """Everything the public reads show, and the schema."""
    def ask(request):
        reply = engine.call(request)
        if not reply.get("ok"):
            raise Failed(f"snapshot {request['op']}: {reply}")
        return reply["result"]

    runs = ask({"op": "list", "limit": 1000})["runs"]
    if len(runs) >= 1000:
        raise Failed("too many runs for a snapshot")
    out = {}
    for run in runs:
        events = ask({"op": "history", "run": run, "limit": 1000})["events"]
        if len(events) >= 1000:
            raise Failed("too many events for a snapshot")
        out[run] = [ask({"op": "describe", "run": run}), events]
    return out


SCHEMA = "SELECT type,name,tbl_name,sql FROM sqlite_master ORDER BY type,name"


def request_for(case, step):
    request = {"op": step["do"]}
    for key, value in step.items():
        if key in FIELDS:
            # A definition holds labels such as "$end", never saved names.
            if key != "steps":
                value = case.substitute(value)
            request[key] = encode(value) if key in BYTES else value
    return request


def check_shape(steps):
    """Refuse a case that holds anything the runner would silently skip."""
    if not steps:
        raise Failed("no steps")
    for number, step in enumerate(steps, 1):
        do = step.get("do")
        if do in OPS:
            unknown = set(step) - FIELDS - {"do", "expect", "error", "save"}
            if "error" in step and ("expect" in step or "save" in step):
                raise Failed(f"step {number}: a refused request has no result")
        elif do in RUNNER:
            unknown = set(step) - RUNNER[do] - {"do"}
            if RUNNER[do] - set(step):
                raise Failed(f"step {number}: {do} needs {sorted(RUNNER[do])}")
        else:
            raise Failed(f"step {number}: unknown action {do!r}")
        if unknown:
            raise Failed(f"step {number}: unknown keys {sorted(unknown)}")


def run_case(steps, first, second):
    check_shape(steps)
    with tempfile.TemporaryDirectory() as folder:
        case = Case(str(pathlib.Path(folder).resolve() / "db"))
        paths = [first, second]
        engine = Engine(paths[0], case.db)
        try:
            for number, step in enumerate(steps, 1):
                do = step["do"]
                where = f"step {number} {do}"
                if do == "sleep":
                    time.sleep(step["ms"] / 1000)
                elif do == "db":
                    case.match(case.substitute(step["rows"]), case.stable(case.query(step["query"])), where)
                elif do == "switch":
                    before = snapshot(engine), case.query(SCHEMA)
                    engine.close()
                    paths.reverse()
                    engine = Engine(paths[0], case.db)
                    after = snapshot(engine), case.query(SCHEMA)
                    if before != after:
                        raise Failed(f"{where}: the other engine reads {after!r}, not {before!r}")
                elif do == "kill":
                    before = snapshot(engine)
                    engine.kill()
                    engine = Engine(paths[0], case.db)
                    after = snapshot(engine)
                    if before != after:
                        raise Failed(f"{where}: after the kill {after!r}, not {before!r}")
                else:
                    reply = engine.call(request_for(case, step))
                    if "error" in step:
                        if reply.get("ok") or reply.get("error") != step["error"]:
                            raise Failed(f"{where}: want error {step['error']}, got {reply}")
                        continue
                    if not reply.get("ok"):
                        raise Failed(f"{where}: {reply}")
                    result = decode(reply.get("result"))
                    if "expect" in step:
                        # Expected child IDs are written as child#N or as "$name".
                        want = case.stable(case.substitute(step["expect"]))
                        case.match(want, case.stable(result), where)
                    for name, path in step.get("save", {}).items():
                        value = result
                        for part in path.split("."):
                            if not isinstance(value, dict) or part not in value:
                                raise Failed(f"{where}: nothing at {path} in {result!r}")
                            value = value[part]
                        case.saved[name] = value
            engine.close()
        finally:
            if engine.process.poll() is None:
                engine.kill()


def main(arguments=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--engine", action="append", required=True, metavar="NAME=PATH")
    parser.add_argument("--case", action="append", help="a case file's name without .json")
    parser.add_argument("--cases", type=pathlib.Path, default=CASES)
    options = parser.parse_args(arguments)
    engines = {}
    for text in options.engine:
        name, found, path = text.partition("=")
        if not (name and found and path) or name in engines:
            parser.error(f"bad or repeated engine {text!r}")
        engines[name] = str(pathlib.Path(path).resolve())
    files = {p.stem: p for p in sorted(options.cases.glob("*.json"))}
    for name in options.case or []:
        if name not in files:
            parser.error(f"unknown case {name!r}")
    if options.case:
        files = {name: files[name] for name in options.case}
    passed = failed = 0
    for name, path in files.items():
        for first in engines:
            for second in engines:
                label = f"{name} {first}->{second}"
                try:
                    run_case(json.loads(path.read_text())["steps"], engines[first], engines[second])
                    passed += 1
                    print("PASS", label)
                except (Failed, OSError, ValueError, KeyError, sqlite3.Error, subprocess.TimeoutExpired) as e:
                    failed += 1
                    print("FAIL", label, f"{type(e).__name__}: {e}")
    print(f"{passed} passed, {failed} failed")
    return 0 if passed and not failed else 1


if __name__ == "__main__":
    sys.exit(main())
