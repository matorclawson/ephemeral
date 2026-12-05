# Changelog

## Unreleased

- Added `StartOnceAt`: an idempotent start whose first activity becomes eligible at an absolute instant. It was already in use from an unpublished revision; the database tables are unchanged.
- Added `contracts/v1`, engine contract cases that do not depend on the implementation language, with a driver for this engine. `make contracts` runs them with both SQLite backends, and `make verify` includes it. The released commands and the database format are unchanged.

## 0.3.0 — 2026-11-26

- Added `make release-check`, which checks the built archives against SHA256SUMS in a fresh directory.
- Added idempotent workflow submission with conflict detection and immutable start receipts.
- Added per-attempt retry delays and fenced permanent failures.
- Added indexed deadline lookup and read-only idle polling. Reused loaded workflow definitions during transitions and removed redundant post-commit rollbacks.
- Added state-filtered attribute lookup for scoped, paginated recovery.
- The binary tarball now includes the LICENSE file.
- `make verify` fails when gofmt or the file search errors, even with empty output. It runs scripts/check_archives.py, which reads both archives in full and checks their exact top-level contents, instead of checking SHA256SUMS against itself.
- Added the MIT LICENSE, copyright Dreamhuggers Pte. Ltd. The source tarball already packages LICENSE files.

## 0.2.2 — 2026-11-22

- The module path is now github.com/rodriveracom/ephemeral. Update Go imports from `ephemeral` to the new path. The CLI protocol and database format are unchanged. Ephemeral is now a standalone community project. README install, use and contribute instructions are standalone, with a go get install and a build-from-source fallback. Use v0.2.2 or later: v0.2.1 declares the old module name `ephemeral` and cannot be fetched with go get.

## 0.2.1 — 2026-11-22

- Added runnable CLI approval, branching and parallel review, and embedded Go retry examples with expected results. Run all four examples through make examples. The ARM64 package includes the CLI examples.

## 0.2.0 — 2026-11-22

- Added conditional routing on string fields, named forward jumps and explicit workflow completion targets.
- Added version-pinned child workflows and parallel groups of up to 64 children. All children receive the step input. Joins return results in declaration order and survive worker or engine restarts. Cancellation reaches active descendants.
- Added a statically linked Linux ARM64 CLI with embedded SQLite, offline vendored source distribution, SHA-256 checksums, and a tag-driven release workflow with native ARM64 tests.
- Expanded the Makefile with ARM64 cross-builds, portable tests, packaging, checksum verification and installation. The CLI reports its embedded release with --version.
- Existing 0.1 workflow definitions and run IDs remain valid. Opening an existing database creates the children table. Source builds now require Go 1.25 or later.

## 0.1.0 — 2026-11-21

- Introduced durable sequential workflows with activities, timers and signals.
- Added activity leases, heartbeats, retries, cancellation and recovery on reopen.
- Added ordered history, string search attributes, run inspection, a JSON CLI and an embedded Go API.
