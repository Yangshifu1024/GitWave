package state

import (
	"context"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
)

type historyBookmark struct {
	graph     domain.HistoryGraph
	cursor    string
	more      bool
	selection string
	session   *gitcli.HistorySession
}

func (s *AppState) cancelHistoryLocate(rs *RepoUIState) {
	if rs.pendingLocate == nil {
		return
	}
	s.CancelTask("history-locate:" + rs.RepoID)
	rs.pendingLocate.Close()
	rs.pendingLocate = nil
}

func (rs *RepoUIState) scrollToCommit(sha string) {
	rs.LocateCommitSHA.Set(sha)
	rs.LocateCommitSeq.Update(func(n uint64) uint64 { return n + 1 })
}

// LocateCommit scrolls an already loaded row into view, or fetches a bounded
// graph beginning at the target. Its first parent can be many pages from HEAD.
func (s *AppState) LocateCommit(workspaceID, repoID, sha string) {
	if sha == "" {
		return
	}
	rs := s.RepoState(repoID)
	s.cancelHistoryLocate(rs)
	previous := rs.SelectedCommit.Peek()
	rs.DetailMode.Set(DetailDiff)
	rs.SelectedCommit.Set(sha)
	rs.scrollToCommit(sha)
	if s.Ctx == nil || workspaceID == "" {
		return
	}
	s.SelectCommit(workspaceID, repoID, sha)
	if rs.Commits.Index(sha) >= 0 {
		return
	}

	session := &gitcli.HistorySession{}
	rs.pendingLocate = session
	RunTask(s, "history-locate:"+repoID, func(ctx context.Context) (domain.CommitPage, error) {
		return s.Ctx.GetCommitPage(ctx, workspaceID, repoID, gitcli.HistoryPageOptions{Limit: 250, Start: sha, Session: session})
	}, func(page domain.CommitPage, err error) {
		rs.pendingLocate = nil
		if err != nil {
			session.Close()
			s.ShowError(err)
			return
		}
		// Preserve the main graph and its cursor across successive jumps.
		s.CancelTask("history:" + repoID)
		rs.setRefreshPart("history", false)
		s.CancelTask("history-more:" + repoID)
		rs.HistoryLoadingMore.Set(false)
		if rs.historyBookmark == nil {
			if rs.Commits.Index(previous) < 0 && len(rs.Commits.Peek()) > 0 {
				previous = rs.Commits.Peek()[0].SHA
			}
			rs.historyBookmark = &historyBookmark{graph: rs.Commits.graph, cursor: rs.HistoryCursor.Peek(), more: rs.HistoryHasMore.Peek(), selection: previous, session: rs.graphSession}
		} else {
			rs.graphSession.Close()
		}
		rs.graphSession = session
		rs.HistoryStart.Set(sha)
		rs.setHistoryPage(page)
	})
}

// RestoreHistory returns to the main graph without replaying its loaded pages.
func (s *AppState) RestoreHistory(workspaceID, repoID string) {
	rs := s.RepoState(repoID)
	saved := rs.historyBookmark
	if saved == nil {
		return
	}
	rs.historyBookmark = nil
	s.cancelHistoryLocate(rs)
	s.CancelTask("history:" + repoID)
	rs.setRefreshPart("history", false)
	s.CancelTask("history-more:" + repoID)
	rs.HistoryLoadingMore.Set(false)
	rs.graphSession.Close()
	rs.graphSession = saved.session
	rs.HistoryStart.Set("")
	rs.Commits.graph = saved.graph
	rs.Commits.Signal.Set(saved.graph.Rows)
	rs.HistoryCursor.Set(saved.cursor)
	rs.HistoryHasMore.Set(saved.more)
	if saved.selection != "" {
		rs.scrollToCommit(saved.selection)
		s.SelectCommit(workspaceID, repoID, saved.selection)
	}
	if len(saved.graph.Rows) == 0 {
		s.LoadHistoryInitial(workspaceID, repoID)
	}
}

func (rs *RepoUIState) setHistoryPage(page domain.CommitPage) {
	if !rs.Commits.equals(page.Commits) {
		rs.Commits.Set(page.Commits)
	}
	cursor := ""
	if page.NextCursor != nil {
		cursor = *page.NextCursor
	}
	rs.HistoryCursor.Set(cursor)
	rs.HistoryHasMore.Set(page.HasMore)
}
