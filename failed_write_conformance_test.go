//go:build linux

// This test makes the operating system refuse a store's writes part of the way
// through one transition. A child process lowers its file size limit and makes
// one call; the limit is raised by one write-ahead-log frame per trial until the
// call succeeds. A refused call must leave the run as it was, and repeating it
// without a limit must record the whole transition. It covers a write that fails,
// not a failing sync or a power loss.
//
// Linux only: it copies the database file alone, which needs the write-ahead log
// to be gone after Close, and macOS's system SQLite keeps it.
package ephemeral_test

import (
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"reflect"
	"slices"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"

	"github.com/rodriveracom/ephemeral"
)

const (
	failDBEnv    = "EPHEMERAL_CONFORMANCE_FAIL_DB"
	failOpEnv    = "EPHEMERAL_CONFORMANCE_FAIL_OP"
	failTokenEnv = "EPHEMERAL_CONFORMANCE_FAIL_TOKEN"
	failLimitEnv = "EPHEMERAL_CONFORMANCE_FAIL_LIMIT"

	// A frame header and a page of SQLite's default size.
	walFrame = 24 + 4096
)

// Large enough that a transition which stores it writes several frames.
var big = json.RawMessage(`"` + strings.Repeat("x", 20000) + `"`)

type transitionCase struct {
	name  string
	steps []ephemeral.Step
	// setup brings run r to the point just before the call and returns the lease
	// token, if the call needs one.
	setup func(*testing.T, *ephemeral.Store) string
	call  func(s *ephemeral.Store, token string) error
	// The history events that the whole transition adds.
	adds []string
}

func started(t *testing.T, s *ephemeral.Store) string {
	must(t, s.Start("r", "job", 1, "q", in, nil))
	return ""
}

func leased(t *testing.T, s *ephemeral.Store) string {
	started(t, s)
	return lease(t, s, "q", time.Hour).Token
}

func poll(s *ephemeral.Store, _ string) error {
	_, e := s.Poll("q", time.Hour)
	return e
}

var transitionCases = []transitionCase{
	{
		name:  "start",
		steps: one,
		setup: func(*testing.T, *ephemeral.Store) string { return "" },
		call: func(s *ephemeral.Store, _ string) error {
			return s.Start("r", "job", 1, "q", big, map[string]string{"k": "v"})
		},
		adds: []string{"WorkflowStarted", "AttributesUpdated", "ActivityScheduled"},
	},
	{
		name:  "lease",
		steps: one,
		setup: started,
		call:  poll,
		adds:  []string{"ActivityStarted"},
	},
	{
		name:  "finish",
		steps: []ephemeral.Step{{Kind: "activity", Name: "call"}, {Kind: "activity", Name: "next"}},
		setup: leased,
		call: func(s *ephemeral.Store, token string) error {
			return s.Finish("r", token, big, "")
		},
		adds: []string{"ActivityCompleted", "ActivityScheduled"},
	},
	{
		name:  "failure",
		steps: []ephemeral.Step{{Kind: "activity", Name: "call", Attempts: 2}},
		setup: leased,
		call: func(s *ephemeral.Store, token string) error {
			return s.Finish("r", token, nil, string(big))
		},
		adds: []string{"ActivityFailed", "RetryScheduled"},
	},
	{
		name:  "signal",
		steps: []ephemeral.Step{{Kind: "signal", Name: "go"}, {Kind: "activity", Name: "call"}},
		setup: started,
		call: func(s *ephemeral.Store, _ string) error {
			return s.Signal("r", "k", "go", big)
		},
		adds: []string{"SignalReceived", "SignalConsumed", "ActivityScheduled"},
	},
	{
		name:  "expiry",
		steps: one,
		setup: func(t *testing.T, s *ephemeral.Store) string {
			started(t, s)
			lease(t, s, "q", time.Millisecond)
			time.Sleep(20 * time.Millisecond)
			return ""
		},
		call: poll,
		adds: []string{"ActivityTimedOut", "WorkflowFailed"},
	},
}

type observed struct {
	Missing bool
	Run     ephemeral.Description
	History []ephemeral.Event
}

func observe(t *testing.T, s *ephemeral.Store) observed {
	t.Helper()
	var o observed
	d, e := s.Describe("r")
	if errors.Is(e, ephemeral.ErrMissing) {
		o.Missing = true
	} else {
		must(t, e)
		o.Run = d
	}
	o.History, e = s.History("r", 0, 1000)
	must(t, e)
	return o
}

func addedKinds(t *testing.T, before, after observed) []string {
	t.Helper()
	n := len(before.History)
	if len(after.History) < n || !slices.Equal(after.History[:n], before.History) {
		t.Fatal("earlier history changed", before.History, after.History)
	}
	kinds := []string{}
	for _, event := range after.History[n:] {
		kinds = append(kinds, event.Kind)
	}
	return kinds
}

// callWithLimit runs in the child. It leaves without closing the store, so that
// nothing but the one call has written.
func callWithLimit(t *testing.T, path string) {
	limit, e := strconv.ParseUint(os.Getenv(failLimitEnv), 10, 64)
	must(t, e)
	i := slices.IndexFunc(transitionCases, func(c transitionCase) bool { return c.name == os.Getenv(failOpEnv) })
	if i < 0 {
		t.Fatal("unknown case", os.Getenv(failOpEnv))
	}
	s, e := ephemeral.Open(path)
	must(t, e)
	// Without this the process is killed instead of seeing the write fail.
	signal.Ignore(syscall.SIGXFSZ)
	var r syscall.Rlimit
	must(t, syscall.Getrlimit(syscall.RLIMIT_FSIZE, &r))
	r.Cur = limit
	must(t, syscall.Setrlimit(syscall.RLIMIT_FSIZE, &r))
	if e := transitionCases[i].call(s, os.Getenv(failTokenEnv)); e != nil {
		fmt.Println("refused:", e)
	} else {
		fmt.Println("done")
	}
	os.Exit(0)
}

func copyDB(t *testing.T, from string) string {
	t.Helper()
	b, e := os.ReadFile(from)
	must(t, e)
	to := filepath.Join(t.TempDir(), "db")
	must(t, os.WriteFile(to, b, 0o600))
	return to
}

func TestFailedWriteLeavesNoPartOfATransition(t *testing.T) {
	if path := os.Getenv(failDBEnv); path != "" {
		callWithLimit(t, path)
	}
	for _, c := range transitionCases {
		t.Run(c.name, func(t *testing.T) {
			base := filepath.Join(t.TempDir(), "db")
			s := newStore(t, base)
			must(t, s.Register("job", 1, c.steps))
			token := c.setup(t, s)
			s.Close()
			// The copies below take the database file alone.
			if _, e := os.Stat(base + "-wal"); !errors.Is(e, fs.ErrNotExist) {
				t.Fatal("setup left a write-ahead log", e)
			}
			s = newStore(t, copyDB(t, base))
			before := observe(t, s)
			s.Close()

			// How many refused calls had already written part of their log.
			partWritten := 0
			for frames := 0; ; frames++ {
				if frames > 200 {
					t.Fatal("the call never succeeded")
				}
				path := copyDB(t, base)
				limit := frames * walFrame
				child := exec.Command(os.Args[0], "-test.run=^TestFailedWriteLeavesNoPartOfATransition$")
				child.Env = append(os.Environ(), failDBEnv+"="+path, failOpEnv+"="+c.name,
					failTokenEnv+"="+token, failLimitEnv+"="+strconv.Itoa(limit))
				out, e := child.CombinedOutput()
				if e != nil {
					t.Fatalf("limit %d: %v\n%s", limit, e, out)
				}
				written := int64(0)
				if info, e := os.Stat(path + "-wal"); e == nil {
					written = info.Size()
				} else if !errors.Is(e, fs.ErrNotExist) {
					t.Fatal(e)
				}

				s := newStore(t, path)
				after := observe(t, s)
				switch {
				case string(out) == "done\n":
					if got := addedKinds(t, before, after); !slices.Equal(got, c.adds) {
						t.Fatal("successful call recorded", got)
					}
					s.Close()
					if partWritten == 0 {
						t.Fatal("no trial refused a call after it had begun to write")
					}
					t.Logf("succeeded at %d bytes; %d refused calls had written part of the log", limit, partWritten)
					return
				case strings.HasPrefix(string(out), "refused: "):
					if !reflect.DeepEqual(after, before) {
						t.Fatalf("limit %d, %srun changed from %+v to %+v", limit, out, before, after)
					}
					if written > 0 {
						partWritten++
					}
					// Nothing hidden may stand in the way of the same call.
					must(t, c.call(s, token))
					if got := addedKinds(t, before, observe(t, s)); !slices.Equal(got, c.adds) {
						t.Fatalf("limit %d: repeated call recorded %v", limit, got)
					}
					s.Close()
				default:
					t.Fatalf("limit %d: child printed %q", limit, out)
				}
			}
		})
	}
}
