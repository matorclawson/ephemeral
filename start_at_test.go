package ephemeral

import (
	"encoding/json"
	"errors"
	"path/filepath"
	"strconv"
	"testing"
	"time"
)

func TestAbsoluteStartReplay(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "db")
	s, e := Open(dir)
	if e != nil {
		t.Fatal(e)
	}
	if e = s.Register("f", 1, []Step{{Kind: "activity", Name: "work", Attempts: 2}}); e != nil {
		t.Fatal(e)
	}
	at := time.Now().Add(24 * time.Hour)
	input := json.RawMessage(`{}`)
	if _, e = s.StartOnceAt("x", "f", 1, "q", input, nil, at); e != nil {
		t.Fatal(e)
	}
	s.Close()
	s, e = Open(dir)
	if e != nil {
		t.Fatal(e)
	}
	defer s.Close()
	if made, e := s.StartOnceAt("x", "f", 1, "q", input, nil, at); made || e != nil {
		t.Fatal(made, e)
	}
	if _, e = s.StartOnceAt("x", "f", 1, "q", input, nil, at.Add(time.Minute)); !errors.Is(e, ErrStartConflict) {
		t.Fatal(e)
	}
	if v, e := s.Poll("q", time.Minute); v != nil || e != nil {
		t.Fatal(v, e)
	}
	due, ok, e := s.NextDue("q")
	if e != nil || !ok || due != at.UnixMilli() {
		t.Fatal(due, ok, e)
	}
}

func registerFirst(t *testing.T, s *Store) {
	t.Helper()
	check(t, s.Register("f", 1, []Step{{Kind: "activity", Name: "work", Attempts: 2}}))
	check(t, s.Register("sig", 1, []Step{{Kind: "signal", Name: "go"}}))
}

func TestAbsoluteStartRefusals(t *testing.T) {
	s := open(t, filepath.Join(t.TempDir(), "db"))
	defer s.Close()
	registerFirst(t, s)
	at := time.Now().Add(time.Hour)
	in := json.RawMessage(`{}`)
	for name, run := range map[string]func() (bool, error){
		"empty id":           func() (bool, error) { return s.StartOnceAt("", "f", 1, "q", in, nil, at) },
		"empty queue":        func() (bool, error) { return s.StartOnceAt("a", "f", 1, "", in, nil, at) },
		"zero instant":       func() (bool, error) { return s.StartOnceAt("a", "f", 1, "q", in, nil, time.Time{}) },
		"invalid JSON":       func() (bool, error) { return s.StartOnceAt("a", "f", 1, "q", json.RawMessage(`{`), nil, at) },
		"unknown definition": func() (bool, error) { return s.StartOnceAt("a", "nope", 1, "q", in, nil, at) },
		"signal first":       func() (bool, error) { return s.StartOnceAt("a", "sig", 1, "q", in, nil, at) },
	} {
		if made, e := run(); made || e == nil {
			t.Fatalf("%s: made=%v err=%v", name, made, e)
		}
	}
	// Nothing was left behind: the same id starts, and has no history of a refused attempt.
	if made, e := s.StartOnceAt("a", "f", 1, "q", in, nil, at); !made || e != nil {
		t.Fatal(made, e)
	}
}

func TestAbsoluteStartAgainstPlainStartIsAConflictBothWays(t *testing.T) {
	s := open(t, filepath.Join(t.TempDir(), "db"))
	defer s.Close()
	registerFirst(t, s)
	in := json.RawMessage(`{}`)
	at := time.Now().Add(time.Hour)
	if _, e := s.StartOnce("plain", "f", 1, "q", in, nil); e != nil {
		t.Fatal(e)
	}
	if _, e := s.StartOnceAt("plain", "f", 1, "q", in, nil, at); !errors.Is(e, ErrStartConflict) {
		t.Fatal(e)
	}
	if _, e := s.StartOnceAt("timed", "f", 1, "q", in, nil, at); e != nil {
		t.Fatal(e)
	}
	if _, e := s.StartOnce("timed", "f", 1, "q", in, nil); !errors.Is(e, ErrStartConflict) {
		t.Fatal(e)
	}
}

func TestAbsoluteStartInThePastIsLeasedAtOnceAndRecordsItsInstant(t *testing.T) {
	s := open(t, filepath.Join(t.TempDir(), "db"))
	defer s.Close()
	registerFirst(t, s)
	at := time.Now().Add(-time.Minute)
	if _, e := s.StartOnceAt("late", "f", 1, "q", json.RawMessage(`{}`), nil, at); e != nil {
		t.Fatal(e)
	}
	task, e := s.Poll("q", time.Minute)
	if e != nil || task == nil {
		t.Fatal(task, e)
	}
	events, e := s.History("late", 0, 20)
	if e != nil || len(events) < 2 {
		t.Fatal(events, e)
	}
	last := events[len(events)-1]
	if last.Kind != "ActivityScheduledFor" || last.Step != 0 || last.Data != strconv.FormatInt(at.UnixMilli(), 10) {
		t.Fatal(events)
	}
}
