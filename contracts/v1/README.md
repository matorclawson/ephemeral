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

`input`, `value`, `failure` and history `data` are base64 on the wire, in the standard alphabet with padding. A case file
writes them as text, or as `{"base64": ...}` for bytes that are not UTF-8. A driver's standard error is free text and is
not compared.

| op | fields | result |
|---|---|---|
| `open` | `db` | |
| `close` | | |
| `register` | `name`, `version`, `steps` as in the main README | |
| `start` | `run`, `name`, `version`, `queue`, `input`, `attrs` | |
| `start_once` | as `start` | `created` |
| `start_once_at` | as `start`, and `at_ms`, the Unix time in milliseconds at which the first activity becomes due; left out, there is no instant | `created` |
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
| `switch` | close the driver and open the store with the other engine of the pair. Compared before and after: the SQLite schema, every run's description and history, and the `list`, `find` and `next_due` results for each state, attribute and queue those runs have |
| `kill` | kill the driver and start it again; the same reads must be the same |
| `sleep` | wait `ms` milliseconds; the engine reads the system clock |
| `db` | run `query` on the file, read-only; the rows must equal `rows` exactly |

`expect` must be contained in the result: objects may hold more keys, lists must have the same length, and values must
have the same type. `"<nonzero>"` stands for any value that is not empty or zero. `save` names a value from a result,
and `"$name"` uses it later, anywhere but inside
`steps`, whose labels such as `$end` are sent as written. Before comparing, only values the engine itself makes random
or time-dependent are replaced: the due time in the data of `ActivityScheduled`, `SignalWaitStarted` and `TimerStarted`
becomes `"due":T`, and child run IDs (as a run ID, in `ChildrenStarted`, and in the reason `child ID failed` or
`cancelled`) become `child#1`, `child#2` and so on in the order a case first sees them. Inputs, results, signals,
failures and database rows are compared as they are. Delays are checked with `db` steps that bound the stored due time
against the event that set it, within 250 ms. The runner refuses a case with an unknown action or key, and fails when
nothing ran.

## What an implementation must reproduce byte for byte

- The SQLite schema (`cases/schema.json`) and write-ahead-log journal mode.
- Every string and byte field stored with SQLite's TEXT storage class, including bytes that are not UTF-8.
- JSON the engine writes: compact; in strings `"` and `\` escaped, `\b`, `\f`, `\n`, `\r`, `\t` in short form, other
  control characters, `<`, `>`, `&`, U+2028 and U+2029 as `\u` with four lowercase hex digits, and everything else
  (including `/`, DEL and other non-ASCII) as it is.
- A definition's `spec` column: keys in the order `retry_delays_ms`, `label`, `next`, `field`, `cases`, `default`,
  `children`, `kind`, `name`, `millis`, `attempts`, `backoff_ms`, empty ones other than `kind` left out; the keys of
  `cases` in byte order; each child as `name`, `version`, `queue`, an empty queue left out.
- The start fingerprint in `start_requests.digest`: SHA-256, in hex, over these fields, each preceded by its length as
  8 bytes, big endian: name, version in decimal, queue, input bytes, number of attributes in decimal, then each
  attribute's key and value, keys in byte order. For `start_once_at` the column holds `at/`, the instant in decimal
  milliseconds, `/` and that fingerprint.
- Inputs, results, signal values and failure texts as the bytes given.
- Event data the engine builds has its object keys in byte order (`due`, `name`; `id`, `name`, `value`; attributes).
  Caller JSON placed inside it (a received signal's `value`, the results of a `parallel` join) is only compacted, with
  `<`, `>`, `&`, U+2028 and U+2029 escaped: its key order, repeated keys, number text and existing escapes stay. The
  joined result of a single `child` is the child's bytes unchanged.
- Child run IDs: `child-` and 32 lowercase hex digits.

## Not covered

Power loss, a failing write or sync (the Go test suite covers a refused write on Linux), the `synchronous` setting,
concurrent drivers on one store, a kill in the middle of a call, clock changes, and the command-line protocol of
`cmd/ephemeral`.
