package state

import (
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/egoist/mygo/ui"
)

// HistoryList exposes stable row pointers to the virtual list. Each append
// notifies mounted rows, including older rows whose parent edges just closed.
type HistoryList struct {
	*ui.Signal[[]*domain.HistoryRow]
	graph domain.HistoryGraph
}

func newHistoryList() *HistoryList {
	return &HistoryList{Signal: ui.NewSignalFunc([]*domain.HistoryRow(nil), nil)}
}
func (h *HistoryList) Set(commits []domain.CommitSummary) {
	h.graph = domain.HistoryGraph{}
	h.Append(commits)
}
func (h *HistoryList) Append(page []domain.CommitSummary) {
	h.graph.Append(page)
	h.Signal.Set(h.graph.Rows)
}
func (h *HistoryList) Index(sha string) int {
	if row, ok := h.graph.Find(sha); ok {
		return row.Index
	}
	return -1
}
func (h *HistoryList) equals(page []domain.CommitSummary) bool {
	if len(h.graph.Rows) != len(page) {
		return false
	}
	for i, row := range h.graph.Rows {
		if !sameCommitSummary(row.CommitSummary, page[i]) {
			return false
		}
	}
	return true
}
