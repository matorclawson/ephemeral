GO ?= go
# Permit the exact Linux SQLite SONAME used by the native backend.
export CGO_LDFLAGS_ALLOW := -l:libsqlite3\.so\.0
VERSION := $(shell cat VERSION)
DIST := dist
PKG := ephemeral-$(VERSION)
FLAGS := -mod=vendor -buildvcs=false -trimpath -ldflags="-s -w"
PREFIX ?= /usr/local
.PHONY: build arm64 test test-portable bench demo release install verify
build:
	CGO_ENABLED=1 $(GO) build $(FLAGS) -o ephemeral ./cmd/ephemeral
arm64:
	mkdir -p $(DIST)/linux-arm64
	GOOS=linux GOARCH=arm64 CGO_ENABLED=0 $(GO) build $(FLAGS) -o $(DIST)/linux-arm64/ephemeral ./cmd/ephemeral
test:
	CGO_ENABLED=1 $(GO) test -mod=vendor -race ./...
test-portable:
	CGO_ENABLED=0 $(GO) test -mod=vendor ./...
bench:
	MEASURE=1 $(GO) test -count=1 -run TestMeasurement -v
demo: build
	python3 examples/demo.py
install: build
	install -Dm755 ephemeral "$(DESTDIR)$(PREFIX)/bin/ephemeral"
release: arm64
	python3 scripts/package.py
verify: test test-portable contracts release
	@files=$$(find . -name '*.go' -not -path './vendor/*') || exit 1; out=$$(gofmt -l $$files) || exit 1; test -z "$$out" || { echo "gofmt needed:"; echo "$$out"; exit 1; }
	$(GO) vet -mod=vendor ./...
	python3 scripts/check_archives.py

# Run after make release. Checks copies in a fresh directory, so only the files themselves count.
.PHONY: release-check
release-check:
	@d=$$(mktemp -d) || exit 1; trap 'rm -rf "$$d"' EXIT; \
	cp $(DIST)/*.tar.gz $(DIST)/SHA256SUMS "$$d"/ || exit 1; \
	cd "$$d" || exit 1; \
	want=$$(printf '%s\n' $(PKG)-linux-arm64.tar.gz $(PKG)-source.tar.gz); \
	have=$$(printf '%s\n' *.tar.gz | LC_ALL=C sort); \
	test "$$have" = "$$want" || { echo "dist must hold exactly:"; echo "$$want"; echo "found:"; echo "$$have"; exit 1; }; \
	listed=$$(awk '{print $$2}' SHA256SUMS | LC_ALL=C sort); \
	test "$$listed" = "$$want" || { echo "SHA256SUMS must list exactly:"; echo "$$want"; echo "listed:"; echo "$$listed"; exit 1; }; \
	sha256sum --strict -c SHA256SUMS

# The cases of contracts/v1, with each SQLite backend opening the other's stores.
.PHONY: contracts
contracts:
	python3 contracts/v1/test_run.py
	CGO_ENABLED=1 $(GO) build $(FLAGS) -o $(DIST)/contracts/system ./cmd/ephemeral-conform
	CGO_ENABLED=0 $(GO) build $(FLAGS) -o $(DIST)/contracts/portable ./cmd/ephemeral-conform
	python3 contracts/v1/run.py --engine system=$(DIST)/contracts/system --engine portable=$(DIST)/contracts/portable

# The Rust engine's gate: format, lints, tests, then the cases of the rows ported so far. The inspection case needs
# runs, which only the Go engine starts yet, so it runs in one order.
.PHONY: contracts-rust
contracts-rust:
	cd rust && cargo fmt --check
	cd rust && CARGO_TARGET_DIR=../$(DIST)/rust cargo clippy --locked --all-targets -- -D warnings
	cd rust && CARGO_TARGET_DIR=../$(DIST)/rust cargo test --locked
	cd rust && CARGO_TARGET_DIR=../$(DIST)/rust cargo build --locked --release
	CGO_ENABLED=1 $(GO) build $(FLAGS) -o $(DIST)/contracts/system ./cmd/ephemeral-conform
	python3 contracts/v1/run.py --engine go=$(DIST)/contracts/system --engine rust=$(DIST)/rust/release/ephemeral-conform \
		--case register --case register-refusals --case schema
	python3 contracts/v1/run.py --engine go=$(DIST)/contracts/system --engine rust=$(DIST)/rust/release/ephemeral-conform \
		--pair go:rust --case inspect

.PHONY: examples
examples:
	CGO_ENABLED=0 $(GO) build $(FLAGS) -o ephemeral ./cmd/ephemeral
	@set -e; d=$$(mktemp -d); trap 'rm -rf "$$d"' EXIT; ./ephemeral "$$d/example.db" < examples/approval.jsonl > "$$d/replies"; python3 -c 'import json,sys; r=list(map(json.loads,open(sys.argv[1]))); assert r[2]==["draft-42"] and r[4]["State"]=="completed" and r[4]["Value"]=={"approved": True} and r[6][-1]["Kind"]=="WorkflowCompleted"' "$$d/replies"
	python3 examples/demo.py
	python3 examples/parallel.py
	CGO_ENABLED=0 $(GO) run -mod=vendor ./examples/retry
