package state

import (
	"context"
	"errors"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"time"

	"github.com/egoist/mygo/ui"

	"github.com/Yangshifu1024/GitWave/internal/app"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/ui/theme"
)

// BootstrapPreferences loads saved desktop preferences into Theme, Locale, Layout, and Shortcuts.
func (s *AppState) BootstrapPreferences() {
	if s.Ctx == nil {
		return
	}
	prefs, err := s.Ctx.GetDesktopPreferences(context.Background())
	if err != nil {
		return
	}
	s.Theme.Style.Set(theme.ParseStyle(prefs.Style))
	s.Theme.Mode.Set(theme.ParseMode(prefs.Theme))
	s.Theme.SansFont.Set(prefs.FontSans)
	s.Theme.MonoFont.Set(prefs.FontMono)
	if prefs.UISize > 0 {
		s.Theme.UISize.Set(prefs.UISize)
	}
	if sz, err := strconv.ParseFloat(prefs.FontMonoSize, 32); err == nil && sz > 0 {
		s.Theme.MonoSize.Set(float32(sz))
	}
	if prefs.Language != "" && prefs.Language != "system" {
		s.Locale.SetLocale(prefs.Language)
	}
	s.Layout.Restore(prefs.Layout)
	s.Shortcuts.Set(prefs.Shortcuts)
	s.AutoUpdateEnabled.Set(prefs.AutoUpdate)
	s.ShowResources.Set(prefs.ShowResourceUsage)
	s.PreferredTerminal.Set(prefs.Terminal)
	s.PreferredEditor.Set(prefs.Editor)

	if cfg, cErr := s.Ctx.GetAutoRefreshConfig(context.Background()); cErr == nil {
		s.AutoRefreshEnabled.Set(cfg.Enabled)
		if cfg.IntervalSeconds > 0 {
			s.AutoRefreshIntervalSec.Set(cfg.IntervalSeconds)
		}
	}
	if s.Ctx.ExtTools != nil {
		s.DetectedTerminals.Set(s.Ctx.ExtTools.DetectTerminals())
		s.DetectedEditors.Set(s.Ctx.ExtTools.DetectEditors())
	}
}

// CheckGitVersion verifies the host Git executable meets minimum requirements (>= 2.32.0).
func (s *AppState) CheckGitVersion() {
	if s.Ctx == nil {
		return
	}
	RunTask(s, "git-version", func(ctx context.Context) (gitcli.GitVersion, error) {
		return s.Ctx.VerifyGitVersion(ctx)
	}, func(_ gitcli.GitVersion, err error) {
		if err != nil {
			s.GitCheckError.Set(s.Locale.TranslateError(err))
			return
		}
		s.GitCheckError.Set("")
	})
}

// LoadWorkspaces fetches all workspaces and activates the first one if none is active.
func (s *AppState) LoadWorkspaces(selectID string) {
	if s.Ctx == nil {
		return
	}
	RunTask(s, "workspaces", func(ctx context.Context) ([]domain.WorkspaceSummary, error) {
		return s.Ctx.ListWorkspaces(ctx)
	}, func(list []domain.WorkspaceSummary, err error) {
		if err != nil {
			s.ShowError(err)
			return
		}
		s.Workspaces.Set(list)
		if selectID != "" {
			s.SelectWorkspace(selectID)
			return
		}
		cur := s.ActiveWorkspace.Peek()
		if cur == nil && len(list) > 0 {
			s.SelectWorkspace(list[0].ID)
		} else if cur != nil {
			s.SelectWorkspace(cur.ID)
		}
	})
}

// SelectWorkspace loads workspaceID and activates its last active or first active repository.
func (s *AppState) SelectWorkspace(workspaceID string) {
	if s.Ctx == nil || workspaceID == "" {
		return
	}
	RunTask(s, "workspace.select", func(ctx context.Context) (*domain.Workspace, error) {
		return s.Ctx.GetWorkspace(ctx, workspaceID)
	}, func(ws *domain.Workspace, err error) {
		if err != nil {
			s.ShowError(err)
			return
		}
		if ws == nil {
			return
		}
		copyWS := *ws
		s.ActiveWorkspace.Set(&copyWS)
		targetRepo := ""
		if ws.LastActiveRepoID != nil {
			targetRepo = *ws.LastActiveRepoID
		}
		if targetRepo == "" && len(ws.Repos) > 0 {
			targetRepo = ws.Repos[0].ID
		}
		s.SelectRepo(targetRepo)
		s.RefreshDirtyRepos()
	})
}

const repoSelectGeneration = "repo.select"

// SelectRepo switches ActiveRepoID, updates file watcher, and refreshes all repo panels.
func (s *AppState) SelectRepo(repoID string) {
	if prev := s.ActiveRepoID.Peek(); prev != "" && prev != repoID {
		old := s.RepoState(prev)
		old.graphSession.Close()
		old.graphSession = nil
		s.CancelTask("history:" + prev)
		s.CancelTask("history-more:" + prev)
		old.HistoryLoadingMore.Set(false)
		old.setRefreshPart("history", false)
		s.ClearHistorySearch(prev)
	}
	s.ActiveRepoID.Set(repoID)
	gen := s.NextGeneration(repoSelectGeneration)
	ws := s.ActiveWorkspace.Peek()
	if s.Ctx == nil || ws == nil || repoID == "" {
		if s.Ctx != nil {
			go s.retireRepoSelection(gen)
		}
		return
	}
	wsID := ws.ID
	var repoRef *domain.RepoRef
	for i := range ws.Repos {
		if ws.Repos[i].ID == repoID {
			r := ws.Repos[i]
			repoRef = &r
			break
		}
	}
	go func() {
		s.repoSelectMu.Lock()
		defer s.repoSelectMu.Unlock()
		// This generation both admits the goroutine and owns the Watch below.
		// A newer selection skips the install and the error.
		if !s.IsCurrentGeneration(repoSelectGeneration, gen) {
			return
		}
		rid := repoID
		_ = s.Ctx.SetActiveRepo(context.Background(), wsID, &rid)
		if !s.IsCurrentGeneration(repoSelectGeneration, gen) {
			return
		}
		if repoRef == nil || repoRef.Status != domain.RepoStatusActive || s.Ctx.Watcher == nil {
			s.stopWatcherIfCurrent(gen)
			return
		}
		watcher := s.Ctx.Watcher
		watchGen, err := watcher.WatchWithGeneration(repoRef.Path, func() {
			s.Post(func() {
				if !s.IsCurrentGeneration(repoSelectGeneration, gen) {
					return
				}
				if cur := s.ActiveRepo(); cur != nil && cur.ID == repoRef.ID {
					s.RefreshActiveRepo()
				}
			})
		})
		if !s.IsCurrentGeneration(repoSelectGeneration, gen) {
			watcher.StopIfGeneration(watchGen)
			return
		}
		if err != nil {
			s.Post(func() {
				if s.IsCurrentGeneration(repoSelectGeneration, gen) {
					s.ShowError(domain.NewUnknownErrorWith(
						errcodes.RepoWatchFailed, "Could not watch this repository for changes: {{detail}}",
						domain.ErrorParam{Key: "detail", Value: err.Error()},
					).WithCause(err))
				}
			})
		}
	}()
	s.RefreshActiveRepo()
}

// retireRepoSelection stops the running watcher when this selection is still current.
func (s *AppState) retireRepoSelection(gen uint64) {
	s.repoSelectMu.Lock()
	defer s.repoSelectMu.Unlock()
	s.stopWatcherIfCurrent(gen)
}

// stopWatcherIfCurrent stops the watcher when gen is still the latest selection.
// Caller must hold repoSelectMu.
func (s *AppState) stopWatcherIfCurrent(gen uint64) {
	if !s.IsCurrentGeneration(repoSelectGeneration, gen) || s.Ctx == nil || s.Ctx.Watcher == nil {
		return
	}
	s.Ctx.Watcher.Stop()
}

// RefreshDirtyRepos updates dirty dot indicators for all active repositories in the workspace.
func (s *AppState) RefreshDirtyRepos() {
	ws := s.ActiveWorkspace.Peek()
	if s.Ctx == nil || ws == nil {
		return
	}
	wsID := ws.ID
	RunTask(s, "dirty-repos:"+wsID, func(ctx context.Context) (map[string]bool, error) {
		ids, err := s.Ctx.GetDirtyRepos(ctx, wsID)
		if err != nil {
			return nil, err
		}
		m := make(map[string]bool, len(ids))
		for _, id := range ids {
			m[id] = true
		}
		return m, nil
	}, func(m map[string]bool, err error) {
		if err == nil && m != nil && !maps.Equal(s.DirtyRepoIDs.Peek(), m) {
			s.DirtyRepoIDs.Set(m)
		}
	})
}

// RefreshActiveRepo reloads working copy, state, sidebar references, and initial commit page.
func (s *AppState) RefreshActiveRepo() {
	ws := s.ActiveWorkspace.Peek()
	repo := s.ActiveRepo()
	if s.Ctx == nil || ws == nil || ws.ID == "" || repo == nil || repo.ID == "" || repo.Status != domain.RepoStatusActive {
		return
	}
	s.RepoState(repo.ID).beginRefresh()
	s.RefreshWorkingCopy(ws.ID, repo.ID)
	s.LoadSidebarResources(ws.ID, repo.ID)
	s.LoadHistoryInitial(ws.ID, repo.ID)
	s.RefreshDirtyRepos()
}

// RefreshWorkingCopy fetches working copy files, line counts, repo op state, and conflicts.
func (s *AppState) RefreshWorkingCopy(workspaceID, repoID string) {
	if s.Ctx == nil || workspaceID == "" || repoID == "" {
		return
	}
	rs := s.RepoState(repoID)
	type wcResult struct {
		wc        domain.WorkingCopy
		counts    map[gitcli.LineCountKey][2]uint32
		op        app.RepoOpState
		conflicts []gitcli.ConflictFile
	}
	rs.setRefreshPart("wc", true)
	RunTask(s, "wc:"+repoID, func(ctx context.Context) (wcResult, error) {
		wc, err := s.Ctx.GetWorkingCopy(ctx, workspaceID, repoID)
		if err != nil {
			return wcResult{}, err
		}
		counts, _ := s.Ctx.GetLineCounts(ctx, workspaceID, repoID, wc.Files)
		op, _ := s.Ctx.DetectRepoState(ctx, workspaceID, repoID)
		var conflicts []gitcli.ConflictFile
		if op != app.RepoStateClean {
			conflicts, _ = s.Ctx.ListConflicts(ctx, workspaceID, repoID)
		}
		return wcResult{wc: wc, counts: counts, op: op, conflicts: conflicts}, nil
	}, func(res wcResult, err error) {
		rs.setRefreshPart("wc", false)
		if err != nil {
			s.ShowError(err)
			return
		}
		if !sameWorkingCopy(rs.WorkingCopy.Peek(), res.wc) {
			rs.WorkingCopy.Set(res.wc)
		}
		if res.counts == nil {
			res.counts = map[gitcli.LineCountKey][2]uint32{}
		}
		if !maps.Equal(rs.LineCounts.Peek(), res.counts) {
			rs.LineCounts.Set(res.counts)
		}
		rs.RepoOpState.Set(res.op)
		if !slices.Equal(rs.Conflicts.Peek(), res.conflicts) {
			rs.Conflicts.Set(res.conflicts)
		}

		curPath := rs.SelectedFile.Peek()
		curStaged := rs.SelectedFileStaged.Peek()
		found := false
		for _, f := range res.wc.Files {
			if f.Path == curPath && f.Staged == curStaged {
				found = true
				break
			}
		}
		if !found {
			if len(res.wc.Files) > 0 {
				rs.SelectedFile.Set(res.wc.Files[0].Path)
				rs.SelectedFileStaged.Set(res.wc.Files[0].Staged)
			} else {
				rs.SelectedFile.Set("")
				rs.DiffPreview.Set(nil)
			}
		}
		if p := rs.SelectedFile.Peek(); p != "" {
			s.LoadWorkdirFileDiff(workspaceID, repoID, p, rs.SelectedFileStaged.Peek(), false)
		}
	})
}

// LoadWorkdirFileDiff loads the DiffPreview for a staged or unstaged file in Changes.
func (s *AppState) LoadWorkdirFileDiff(workspaceID, repoID, filePath string, staged, expanded bool) {
	if s.Ctx == nil || filePath == "" {
		return
	}
	rs := s.RepoState(repoID)
	p := filePath
	st := staged
	RunTask(s, "wcdiff:"+repoID, func(ctx context.Context) (gitcli.DiffPreview, error) {
		return s.Ctx.GetDiffPreview(ctx, workspaceID, repoID, gitcli.PreviewOptions{
			Path:     &p,
			Staged:   &st,
			Expanded: expanded,
		})
	}, func(prev gitcli.DiffPreview, err error) {
		if err != nil {
			s.ShowError(err)
			return
		}
		cp := prev
		if !sameDiffPreview(rs.DiffPreview.Peek(), &cp) {
			rs.DiffPreview.Set(&cp)
		}
	})
}

// LoadSidebarResources fetches branches, tags, stashes, remotes, worktrees, and submodules.
func (s *AppState) LoadSidebarResources(workspaceID, repoID string) {
	if s.Ctx == nil || workspaceID == "" || repoID == "" {
		return
	}
	rs := s.RepoState(repoID)
	type resBundle struct {
		branches   []domain.BranchInfo
		tags       []gitcli.TagInfo
		stashes    []domain.StashEntry
		remotes    []gitcli.RemoteInfo
		worktrees  []domain.WorktreeInfo
		submodules []gitcli.SubmoduleInfo
	}
	rs.setRefreshPart("res", true)
	RunTask(s, "res:"+repoID, func(ctx context.Context) (resBundle, error) {
		var out resBundle
		var err error
		out.branches, err = s.Ctx.ListBranches(ctx, workspaceID, repoID)
		if err != nil {
			return out, err
		}
		out.tags, _ = s.Ctx.ListTags(ctx, workspaceID, repoID)
		out.stashes, _ = s.Ctx.ListStashes(ctx, workspaceID, repoID)
		out.remotes, _ = s.Ctx.ListRemotes(ctx, workspaceID, repoID)
		out.worktrees, _ = s.Ctx.ListWorktrees(ctx, workspaceID, repoID)
		out.submodules, _ = s.Ctx.ListSubmodules(ctx, workspaceID, repoID)
		return out, nil
	}, func(res resBundle, err error) {
		rs.setRefreshPart("res", false)
		if err != nil {
			return
		}
		if !slices.EqualFunc(rs.Branches.Peek(), res.branches, sameBranchInfo) {
			rs.Branches.Set(res.branches)
		}
		if !slices.Equal(rs.Tags.Peek(), res.tags) {
			rs.Tags.Set(res.tags)
		}
		if !slices.Equal(rs.Stashes.Peek(), res.stashes) {
			rs.Stashes.Set(res.stashes)
		}
		if !slices.Equal(rs.Remotes.Peek(), res.remotes) {
			rs.Remotes.Set(res.remotes)
		}
		if !slices.EqualFunc(rs.Worktrees.Peek(), res.worktrees, sameWorktreeInfo) {
			rs.Worktrees.Set(res.worktrees)
		}
		if !slices.Equal(rs.Submodules.Peek(), res.submodules) {
			rs.Submodules.Set(res.submodules)
		}
	})
}

// LoadHistoryInitial loads the first commit page for the main repository graph (never replaced by search).
func (s *AppState) LoadHistoryInitial(workspaceID, repoID string) {
	if s.Ctx == nil || workspaceID == "" || repoID == "" {
		return
	}
	rs := s.RepoState(repoID)
	if rs.graphSession == nil {
		rs.graphSession = &gitcli.HistorySession{}
	}
	session := rs.graphSession
	s.startGeneration("history-more:"+repoID, nil)
	rs.HistoryLoadingMore.Set(false)
	rs.setRefreshPart("history", true)
	RunTask(s, "history:"+repoID, func(ctx context.Context) (domain.CommitPage, error) {
		return s.Ctx.GetCommitPage(ctx, workspaceID, repoID, gitcli.HistoryPageOptions{
			Limit: 250, Session: session,
		})
	}, func(page domain.CommitPage, err error) {
		rs.setRefreshPart("history", false)
		if err != nil {
			s.ShowError(err)
			return
		}
		if !rs.Commits.equals(page.Commits) {
			rs.Commits.Set(page.Commits)
		}
		cursor := ""
		if page.NextCursor != nil {
			cursor = *page.NextCursor
		}
		rs.HistoryCursor.Set(cursor)
		rs.HistoryHasMore.Set(page.HasMore)
		if sel := rs.SelectedCommit.Peek(); sel == "" && len(page.Commits) > 0 {
			s.SelectCommit(workspaceID, repoID, page.Commits[0].SHA)
		}
	})
}

// LoadHistoryMore fetches the next page when scrolled near the bottom.
func (s *AppState) LoadHistoryMore(workspaceID, repoID string) {
	rs := s.RepoState(repoID)
	cursor := rs.HistoryCursor.Peek()
	if s.Ctx == nil || !rs.HistoryHasMore.Peek() || cursor == "" || rs.HistoryLoadingMore.Peek() {
		return
	}
	session := rs.graphSession
	rs.HistoryLoadingMore.Set(true)
	RunTask(s, "history-more:"+repoID, func(ctx context.Context) (domain.CommitPage, error) {
		return s.Ctx.GetCommitPage(ctx, workspaceID, repoID, gitcli.HistoryPageOptions{
			Limit:  250,
			Cursor: cursor, Session: session,
		})
	}, func(page domain.CommitPage, err error) {
		rs.HistoryLoadingMore.Set(false)
		if err != nil {
			s.recoverHistoryPage(workspaceID, repoID, err)
			return
		}
		rs.Commits.Append(page.Commits)
		nextCur := ""
		if page.NextCursor != nil {
			nextCur = *page.NextCursor
		}
		rs.HistoryCursor.Set(nextCur)
		rs.HistoryHasMore.Set(page.HasMore)
	})
}

func (s *AppState) recoverHistoryPage(workspaceID, repoID string, err error) {
	var appErr *domain.AppError
	if errors.As(err, &appErr) && appErr.Code == errcodes.GitHistoryCursorExpired {
		rs := s.RepoState(repoID)
		rs.HistoryCursor.Set("")
		rs.HistoryHasMore.Set(false)
		s.LoadHistoryInitial(workspaceID, repoID)
		return
	}
	s.ShowError(err)
}

func (s *AppState) ClearHistorySearch(repoID string) {
	rs := s.RepoState(repoID)
	s.CancelTask("history-search:" + repoID)
	rs.searchSession.Close()
	rs.searchSession = nil
	rs.HistorySearchResults.Set(nil)
	rs.HistorySearchMatched.Set(nil)
	rs.HistorySearchScanned.Set(0)
	rs.HistorySearchCursor.Set("")
	rs.HistorySearchHasMore.Set(false)
	rs.HistorySearchRunning.Set(false)
}

// RunHistorySearch searches repository history independently while preserving the main commit graph.
func (s *AppState) RunHistorySearch(workspaceID, repoID, query, author string, reset bool) {
	if s.Ctx == nil || workspaceID == "" || repoID == "" {
		return
	}
	rs := s.RepoState(repoID)
	if query == "" && author == "" {
		s.ClearHistorySearch(repoID)
		return
	}
	if reset || rs.searchSession == nil {
		rs.searchSession.Close()
		rs.searchSession = &gitcli.HistorySession{}
	}
	session := rs.searchSession
	cursor := ""
	if !reset {
		cursor = rs.HistorySearchCursor.Peek()
		if !rs.HistorySearchHasMore.Peek() || cursor == "" {
			return
		}
	}
	rs.HistorySearchRunning.Set(true)
	RunTask(s, "history-search:"+repoID, func(ctx context.Context) (domain.CommitPage, error) {
		return s.Ctx.GetCommitPage(ctx, workspaceID, repoID, gitcli.HistoryPageOptions{
			Limit: 100, Session: session,
			Cursor: cursor,
			Query:  query,
			Author: author,
		})
	}, func(page domain.CommitPage, err error) {
		rs.HistorySearchRunning.Set(false)
		if err != nil {
			s.ShowError(err)
			return
		}
		var results []domain.CommitSummary
		matched := make(map[string]bool)
		if !reset {
			results = append(results, rs.HistorySearchResults.Peek()...)
			for k, v := range rs.HistorySearchMatched.Peek() {
				matched[k] = v
			}
			rs.HistorySearchScanned.Update(func(v int) int { return v + int(page.Scanned) })
		} else {
			rs.HistorySearchScanned.Set(int(page.Scanned))
		}
		results = append(results, page.Commits...)
		for _, c := range results {
			matched[c.SHA] = true
		}
		rs.HistorySearchResults.Set(results)
		rs.HistorySearchMatched.Set(matched)
		nextCur := ""
		if page.NextCursor != nil {
			nextCur = *page.NextCursor
		}
		rs.HistorySearchCursor.Set(nextCur)
		rs.HistorySearchHasMore.Set(page.HasMore)
	})
}

// LocateCommit ensures commitSHA is selected, requests the history list to scroll it into view,
// and loads additional pages if needed so it appears in the graph.
func (s *AppState) LocateCommit(workspaceID, repoID, commitSHA string) {
	if commitSHA == "" {
		return
	}
	rs := s.RepoState(repoID)
	rs.DetailMode.Set(DetailDiff)
	rs.SelectedCommit.Set(commitSHA)
	rs.LocateCommitSHA.Set(commitSHA)
	rs.LocateCommitSeq.Update(func(v uint64) uint64 { return v + 1 })

	if s.Ctx == nil || workspaceID == "" {
		return
	}
	s.SelectCommit(workspaceID, repoID, commitSHA)
	for _, c := range rs.Commits.Peek() {
		if c.SHA == commitSHA {
			return
		}
	}
	if rs.HistoryHasMore.Peek() {
		s.loadHistoryUntilCommit(workspaceID, repoID, commitSHA, 10)
	}
}

func (s *AppState) loadHistoryUntilCommit(workspaceID, repoID, commitSHA string, remainingPages int) {
	if remainingPages <= 0 || s.Ctx == nil {
		return
	}
	rs := s.RepoState(repoID)
	cursor := rs.HistoryCursor.Peek()
	if !rs.HistoryHasMore.Peek() || cursor == "" {
		return
	}
	session := rs.graphSession
	rs.HistoryLoadingMore.Set(true)
	RunTask(s, "history-more:"+repoID, func(ctx context.Context) (domain.CommitPage, error) {
		return s.Ctx.GetCommitPage(ctx, workspaceID, repoID, gitcli.HistoryPageOptions{
			Limit:  250,
			Cursor: cursor, Session: session,
		})
	}, func(page domain.CommitPage, err error) {
		rs.HistoryLoadingMore.Set(false)
		if err != nil {
			s.recoverHistoryPage(workspaceID, repoID, err)
			return
		}
		rs.Commits.Append(page.Commits)
		nextCur := ""
		if page.NextCursor != nil {
			nextCur = *page.NextCursor
		}
		rs.HistoryCursor.Set(nextCur)
		rs.HistoryHasMore.Set(page.HasMore)

		if rs.LocateCommitSHA.Peek() != commitSHA {
			return
		}
		for _, c := range page.Commits {
			if c.SHA == commitSHA {
				return
			}
		}
		if page.HasMore && remainingPages > 1 {
			s.loadHistoryUntilCommit(workspaceID, repoID, commitSHA, remainingPages-1)
		}
	})
}

// SelectCommit loads full CommitDetails for commitSHA.
func (s *AppState) SelectCommit(workspaceID, repoID, commitSHA string) {
	if s.Ctx == nil || commitSHA == "" {
		return
	}
	rs := s.RepoState(repoID)
	rs.SelectedCommit.Set(commitSHA)
	RunTask(s, "commit:"+repoID, func(ctx context.Context) (domain.CommitDetails, error) {
		return s.Ctx.GetCommitDetails(ctx, workspaceID, repoID, commitSHA)
	}, func(det domain.CommitDetails, err error) {
		if err != nil {
			s.ShowError(err)
			return
		}
		cp := det
		if len(cp.Files) > 0 {
			rs.SelectedCommitFile.Set(domain.FirstTreeFilePath(cp.Files))
		} else {
			rs.SelectedCommitFile.Set("")
		}
		rs.CommitDetails.Set(&cp)
	})
}

// LoadConflictSides loads :1:/:2:/:3: sides for relPath and enters DetailConflict mode.
func (s *AppState) LoadConflictSides(workspaceID, repoID, relPath string) {
	if s.Ctx == nil || relPath == "" {
		return
	}
	rs := s.RepoState(repoID)
	rs.ConflictPath.Set(relPath)
	RunTask(s, "conflict:"+repoID, func(ctx context.Context) (gitcli.ConflictSides, error) {
		return s.Ctx.GetConflictSides(ctx, workspaceID, repoID, relPath)
	}, func(sides gitcli.ConflictSides, err error) {
		if err != nil {
			s.ShowError(err)
			return
		}
		cp := sides
		rs.ConflictSide.Set(&cp)
		rs.DetailMode.Set(DetailConflict)
	})
}

// LoadBlame loads blame annotations for relPath and switches to DetailBlame.
func (s *AppState) LoadBlame(workspaceID, repoID, relPath string) {
	if s.Ctx == nil || relPath == "" {
		return
	}
	rs := s.RepoState(repoID)
	rs.BlamePath.Set(relPath)
	RunTask(s, "blame:"+repoID, func(ctx context.Context) ([]domain.BlameLine, error) {
		return s.Ctx.GetBlame(ctx, workspaceID, repoID, relPath)
	}, func(lines []domain.BlameLine, err error) {
		if err != nil {
			s.ShowError(err)
			return
		}
		rs.BlameLines.Set(lines)
		rs.DetailMode.Set(DetailBlame)
	})
}

// HandleAskPass bridges gitcli.AskPassHandler callbacks onto the UI thread cleanly.
func (s *AppState) HandleAskPass(ctx context.Context, req gitcli.AskPassRequest) (string, error) {
	ch := make(chan askpassReply, 1)
	s.Post(func() {
		s.AskpassPrompt.Set(&AskpassRequest{
			Prompt:     req.Prompt,
			IsSecret:   req.IsSecret,
			RemoteName: req.RemoteName,
			Secret:     ui.NewSignal(""),
			Reply:      ch,
		})
		s.OpenDialog(DialogAskpass)
	})
	select {
	case <-ctx.Done():
		return "", ctx.Err()
	case resp := <-ch:
		return resp.Value, resp.Err
	}
}

// ReadWorktreeOrBlob reads file bytes either from working tree ("WORKDIR") or Git revision/index stage.
func (s *AppState) ReadWorktreeOrBlob(ctx context.Context, workspaceID, repoID, rev, relPath string, maxBytes int64) ([]byte, error) {
	if rev == "WORKDIR" {
		ws, err := s.Ctx.GetWorkspace(ctx, workspaceID)
		if err != nil {
			return nil, err
		}
		for _, r := range ws.Repos {
			if r.ID == repoID {
				return os.ReadFile(filepath.Join(r.Path, filepath.FromSlash(relPath)))
			}
		}
		return nil, os.ErrNotExist
	}
	data, _, err := s.Ctx.ReadBlobAt(ctx, workspaceID, repoID, rev, relPath, maxBytes)
	return data, err
}

// FormatUnixTimestamp formats a commit unix timestamp via app settings.
func (s *AppState) FormatUnixTimestamp(unixSec int64) string {
	return time.Unix(unixSec, 0).Local().Format("2006-01-02 15:04")
}
