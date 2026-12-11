package app

import (
	"context"
	"sync"
)

// Admission and shutdown share a lock so that Wait cannot race the first Add.
type undoLifecycle struct {
	mu      sync.Mutex
	closing bool
	active  sync.WaitGroup
}

func (a *AppContext) beginUndoMutation() (func(), error) {
	u := &a.undoLifecycle
	u.mu.Lock()
	defer u.mu.Unlock()
	if u.closing {
		return nil, context.Canceled
	}
	u.active.Add(1)
	return u.active.Done, nil
}

// UndoClosing reports that the journal is draining and UI notifications should stop.
func (a *AppContext) UndoClosing() bool {
	u := &a.undoLifecycle
	u.mu.Lock()
	defer u.mu.Unlock()
	return u.closing
}

func (a *AppContext) stopUndoMutations() {
	u := &a.undoLifecycle
	u.mu.Lock()
	u.closing = true
	u.mu.Unlock()
	a.SetUndoObserver(nil)
	u.active.Wait()
}
