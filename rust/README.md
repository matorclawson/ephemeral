# The Rust engine

A port of the Go engine in the repository root, one row at a time, held to the cases in `../contracts/v1`. It reads and
writes the same database file. The Go engine keeps shipping; nothing here is released.

| Row | Holds | State |
| ---: | --- | --- |
| 1 | open and schema, register with graph validation, the reads `describe`, `history`, `list`, `find`, `next_due` | ported |
| later | start, poll, finish, heartbeat, signal, cancel, attributes, timers, branches, children, the command line | not ported |

Run as: your normal user. Where: a Linux or macOS machine with rustup, Go 1.25+, a C compiler, the system SQLite
library, Make and Python 3.9+, in the repository root. sudo: no.

```sh
make contracts-rust
```

## Dependencies

The toolchain is pinned in `rust-toolchain.toml`. Direct dependencies are pinned in `Cargo.toml` and everything in
`Cargo.lock`; each version was at least 14 days old when pinned.

| Crate | Why |
| --- | --- |
| `rusqlite` | the system SQLite library, as the Go engine's native build uses it |
| `serde`, `serde_json` | reading definitions and driver requests |

JSON that is stored is written by `src/gojson.rs`, because the bytes must be those the Go engine writes.
