package ephemeral

import (
	"encoding/json"
	"errors"
	"path/filepath"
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
