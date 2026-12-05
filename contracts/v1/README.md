# Contract cases, version 1

Cases that every implementation of the engine must pass. They drive an engine from outside, through a driver program,
and read the SQLite file it leaves. Nothing in a case depends on the language the engine is written in.

Run as: your normal user. Where: a Linux or macOS machine with Go 1.25+, a C compiler, the system SQLite library,
Make and Python 3.9+, in the repository root. sudo: no.

```sh
make contracts
```

This builds the Go driver twice, against the system SQLite library and against the embedded pure-Go SQLite, and runs
every case for each ordered pair of the two. Another implementation joins with one more `--engine NAME=PATH`:

```sh
python3 contracts/v1/run.py --engine go=PATH --engine rust=PATH
```

A case that passes with the pair `go->rust` shows that the second engine reads and continues a store the first one wrote,
and `rust->go` shows the way back.

## Driver protocol

One JSON object per line in, one per line out, until end of input; the driver then exits with status 0. The runner sends
`{"op": "open", "db": PATH}` first. Replies are `{"ok": true, "result": ...}` or
`{"ok": false, "error": CODE, "message": TEXT}`. Only the code is compared, never the text.

`input`, `value`, `failure` and history `data` are base64 on the wire. A case file writes them as text, or as
`{"base64": ...}` for bytes that are not UTF-8.

| op | fields | result |
|---|---|---|
| `open` | `db` | |
| `close` | | |
| `register` | `name`, `version`, `steps` as in the main README | |
| `start` | `run`, `name`, `version`, `queue`, `input`, `attrs` | |
| `start_once` | as `start` | `created` |
| `poll` | `queue`, `lease_ms` | `task`: null, or `run`, `activity`, `token`, `step`, `attempt`, `input` |
| `finish` | `run`, `token`, `value`, `failure` | |
| `fail_permanent` | `run`, `token`, `failure` | |
| `heartbeat` | `run`, `token`, `lease_ms` | |
| `signal` | `run`, `key`, `name`, `value` | |
| `cancel` | `run` | |
| `attributes` | `run`, `attrs` | |
| `describe` | `run` | `id`, `name`, `queue`, `state`, `version`, `step`, `attempt`, `due` (string, ms), `value`, `attrs` |
| `history` | `run`, `after`, `limit` | `events`: `sequence`, `time` (string, ms), `kind`, `step`, `data` |
| `list` | `state`, `after_id`, `limit` | `runs` |
| `find` | `key`, `equal`, `state`, `after_id`, `limit` | `runs` |
| `next_due` | `queue` | `due`: null, or a string, ms |

| code | meaning |
|---|---|
| `invalid` | a request or definition the engine refuses to accept |
| `missing` | no such run |
| `exists` | `start` with a run ID already used |
| `unknown_definition` | a run or child names a definition that is not registered |
| `version_conflict` | the name and version are registered with other steps |
| `start_conflict` | `start_once` for an ID bound to another request, or started without a record |
| `stale` | the lease token is not the current, unexpired one |
| `signal_conflict` | a signal ID reused with another name or payload |
| `run_closed` | a new signal for a finished run |
| `not_open` | no store is open |
| `other` | anything else |

## Case files

`cases/*.json` hold `about` and `steps`. A step is a driver request (`do` is the op) with optionally `error`, `expect`
and `save`, or an action of the runner:

| action | meaning |
|---|---|
| `switch` | close the driver and open the store with the other engine of the pair; every public read of every run, and the SQLite schema, must be the same before and after |
| `kill` | kill the driver and start it again; every public read must be the same |
| `sleep` | wait `ms` milliseconds; the engine reads the system clock |
| `db` | run `query` on the file, read-only; the rows must equal `rows` exactly |

`expect` must be contained in the result: objects may hold more keys, lists must have the same length, and values must
have the same type. `"<nonzero>"` stands for any value that is not empty or zero. `save` names a value from a result,
and `"$name"` uses it later, anywhere but inside
`steps`, whose labels such as `$end` are sent as written. Before comparing, due times inside event data become `"due":T`, and random child run IDs
become `child#1`, `child#2` and so on in the order a case first sees them. The runner refuses a case with an unknown
action or key, and fails when nothing ran.

## What an implementation must reproduce byte for byte

- The SQLite schema (`cases/schema.json`) and write-ahead-log journal mode.
- A definition's `spec` column: compact JSON with the keys in the order `retry_delays_ms`, `label`, `next`, `field`,
  `cases`, `default`, `children`, `kind`, `name`, `millis`, `attempts`, `backoff_ms`; empty ones other than `kind` left
  out; map keys sorted; `<`, `>`, `&`, U+2028 and U+2029 written as `\u` escapes.
- The start fingerprint in `start_requests.digest`: SHA-256, in hex, over these fields, each preceded by its length as
  8 bytes, big endian: name, version in decimal, queue, input bytes, number of attributes in decimal, then each
  attribute's key and value, keys in byte order.
- Inputs, results, signal values and failure texts as the bytes given. JSON that the engine builds itself (event data
  for attributes, schedules, received signals, child IDs and joined results) is compact, with the same escapes.

## Not covered

Power loss, a failing write or sync (the Go test suite covers a refused write on Linux), the `synchronous` setting,
concurrent drivers on one store, a kill in the middle of a call, clock changes, and the command-line protocol of
`cmd/ephemeral`.
