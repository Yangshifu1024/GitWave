package state

// HistoryInspection selects the read-only panel below the main commit graph.
type HistoryInspection struct {
	Base, Target string
	ThreeDot     bool
	FilePath     string
}

func (rs *RepoUIState) OpenComparison(base, target string, threeDot bool) {
	rs.Inspection.Set(&HistoryInspection{Base: base, Target: target, ThreeDot: threeDot})
	rs.ActiveTab.Set(TabHistory)
}

func (rs *RepoUIState) OpenFileHistory(path string) {
	if path == "" {
		return
	}
	rs.Inspection.Set(&HistoryInspection{FilePath: path})
	rs.ActiveTab.Set(TabHistory)
}
