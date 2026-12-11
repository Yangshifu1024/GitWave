package gitcli

// HistorySession owns the cached Git walks for a view. Its zero value is ready
// to use. Closing a session also invalidates any in-flight publication.
type HistorySession struct {
	closed bool // protected by historyOrdMu
}

func (s *HistorySession) Close() {
	if s == nil {
		return
	}
	historyOrdMu.Lock()
	s.closed = true
	var stopped []*historyLogWalk
	for id, walk := range historyLogWalksByID {
		if walk.key.session == s {
			delete(historyLogWalksByID, id)
			delete(historyLogWalksByKey, walk.key)
			stopped = append(stopped, walk)
		}
	}
	historyOrdMu.Unlock()
	// Match stopWalks: cancel first, then join so git log children do not linger.
	stopWalks(stopped)
}
