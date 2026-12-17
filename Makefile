GO ?= go
# Permit the exact Linux SQLite SONAME used by the native backend.
export CGO_LDFLAGS_ALLOW := -l:libsqlite3\.so\.0
VERSION := $(shell cat VERSION)
DIST := dist
PKG := ephemeral-$(VERSION)
FLAGS := -mod=vendor -buildvcs=false -trimpath -ldflags="-s -w"
PREFIX ?= /usr/local
# With ZEO_ROOT set, scratch files (mktemp, Go, Python) go to its tmp folder, not the system one.
ifneq ($(ZEO_ROOT),)
export TMPDIR := $(ZEO_ROOT)/tmp
$(shell mkdir -p "$(TMPDIR)")
endif
# Examples write scratch files, so they refuse to start without ZEO_ROOT. This is checked when make reads the file,
# before any recipe runs, so a parallel build (-j) cannot start building first.
ifneq ($(filter demo examples,$(MAKECMDGOALS)),)
ifeq ($(ZEO_ROOT),)
$(error ZEO_ROOT is not set)
endif
endif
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
verify: test test-portable release
	@files=$$(find . -name '*.go' -not -path './vendor/*') || exit 1; out=$$(gofmt -l $$files) || exit 1; test -z "$$out" || { echo "gofmt needed:"; echo "$$out"; exit 1; }
	$(GO) vet -mod=vendor ./...
	python3 scripts/check_archives.py

# Run after make release. Checks copies in a fresh directory, so only the files themselves count.
.PHONY: release-check
release-check:
	@d=$$(mktemp -d -p "$${ZEO_ROOT:?ZEO_ROOT is not set}/tmp") || exit 1; trap 'rm -rf "$$d"' EXIT; \
	cp $(DIST)/*.tar.gz $(DIST)/SHA256SUMS "$$d"/ || exit 1; \
	cd "$$d" || exit 1; \
	want=$$(printf '%s\n' $(PKG)-linux-arm64.tar.gz $(PKG)-source.tar.gz); \
	have=$$(printf '%s\n' *.tar.gz | LC_ALL=C sort); \
	test "$$have" = "$$want" || { echo "dist must hold exactly:"; echo "$$want"; echo "found:"; echo "$$have"; exit 1; }; \
	listed=$$(awk '{print $$2}' SHA256SUMS | LC_ALL=C sort); \
	test "$$listed" = "$$want" || { echo "SHA256SUMS must list exactly:"; echo "$$want"; echo "listed:"; echo "$$listed"; exit 1; }; \
	sha256sum --strict -c SHA256SUMS

.PHONY: examples
examples:
	CGO_ENABLED=0 $(GO) build $(FLAGS) -o ephemeral ./cmd/ephemeral
	@set -e; d=$$(mktemp -d "$$ZEO_ROOT/tmp/approval.XXXXXX"); trap 'rm -rf "$$d"' EXIT; ./ephemeral "$$d/example.db" < examples/approval.jsonl > "$$d/replies"; python3 -c 'import json,sys; r=list(map(json.loads,open(sys.argv[1]))); assert r[2]==["draft-42"] and r[4]["State"]=="completed" and r[4]["Value"]=={"approved": True} and r[6][-1]["Kind"]=="WorkflowCompleted"' "$$d/replies"
	python3 examples/demo.py
	python3 examples/parallel.py
	CGO_ENABLED=0 $(GO) build $(FLAGS) -o "$${ZEO_ROOT:?ZEO_ROOT is not set}/cache/ephemeral/retry" ./examples/retry
	"$$ZEO_ROOT/cache/ephemeral/retry"
