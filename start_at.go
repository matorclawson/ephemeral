package ephemeral

import (
	"encoding/json"
	"errors"
	"strconv"
	"time"
)

// StartOnceAt starts a workflow whose first activity becomes eligible at an
// absolute instant. The deadline and start fingerprint are immutable together.
// The instant is kept in milliseconds: two instants inside one millisecond are
// the same request. A definition that does not begin with an activity is
// refused and leaves no run, event or start request behind.
func (s *Store) StartOnceAt(id, name string, version int, queue string, input json.RawMessage, attrs map[string]string, at time.Time) (bool, error) {
	if id == "" || queue == "" || at.IsZero() || !json.Valid(input) {
		return false, errors.New("run, queue, input and scheduled instant required")
	}
	if attrs == nil {
		attrs = map[string]string{}
	}
	due := at.UnixMilli()
	digest := "at/" + strconv.FormatInt(due, 10) + "/" + startFingerprint(name, version, queue, input, attrs)
	made := false
	err := s.tx(func() error {
		r, e := s.query("SELECT coalesce(digest,'') FROM runs LEFT JOIN start_requests ON run=id WHERE id=?", id)
		if e != nil {
			return e
		}
		if len(r) > 0 {
			if r[0][0] != digest {
				return ErrStartConflict
			}
			return nil
		}
		if e = s.start(id, name, version, queue, input, attrs); e != nil {
			return e
		}
		run, e := s.run(id)
		if e != nil {
			return e
		}
		if run.state != "ready" || run.step != 0 {
			return errors.New("scheduled workflow must begin with an activity")
		}
		if e = s.exec("UPDATE runs SET due=? WHERE id=?", due, id); e != nil {
			return e
		}
		if e = s.event(id, "ActivityScheduledFor", 0, strconv.FormatInt(due, 10)); e != nil {
			return e
		}
		if e = s.exec("INSERT INTO start_requests VALUES(?,?)", id, digest); e != nil {
			return e
		}
		made = true
		return nil
	})
	return made && err == nil, err
}
