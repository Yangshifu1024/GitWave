package state

import (
	"context"
	"errors"
	"fmt"
	"io"
	"maps"
	"math"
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
	"github.com/Yangshifu1024/GitWave/internal/gitcli/batch"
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
	if s.Ctx.HasExternalTools() {
		s.DetectedTerminals.Set(s.Ctx.DetectTerminals())
		s.DetectedEditors.Set(s.Ctx.DetectEditors())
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
	s.selectWorkspace(workspaceID, "")
}

// SelectWorkspaceRepo loads workspaceID and activates preferredRepoID if it exists in the workspace,
// falling back to the workspace's last active or first repository.
func (s *AppState) SelectWorkspaceRepo(workspaceID, preferredRepoID string) {
	s.selectWorkspace(workspaceID, preferredRepoID)
}

func (s *AppState) selectWorkspace(workspaceID, preferredRepoID string) {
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
		prevWSID := ""
		if prev := s.ActiveWorkspace.Peek(); prev != nil {
			prevWSID = prev.ID
		}
		if prevWSID != copyWS.ID || len(copyWS.Repos) < SidebarRepoFilterThreshold {
			s.SidebarRepoFilter.Set("")
		}
		s.ActiveWorkspace.Set(&copyWS)
		targetRepo := ""
		if preferredRepoID != "" {
			for _, r := range copyWS.Repos {
				if r.ID == preferredRepoID {
					targetRepo = r.ID
					break
				}
			}
		}
		if targetRepo == "" && ws.LastActiveRepoID != nil {
			targetRepo = *ws.LastActiveRepoID
		}
		if targetRepo == "" && len(ws.Repos) > 0 {
			targetRepo = ws.Repos[0].ID
		}
		s.RepoChanges.Set(nil)
		s.SelectRepo(targetRepo)
		if repo := s.ActiveRepo(); repo == nil || repo.Status != domain.RepoStatusActive {
			RunTask(s, "workspace-badges", func(ctx context.Context) (map[string]app.RepoChanges, error) {
				return s.Ctx.ProbeRepoChanges(ctx, ws.Repos, "", app.ChangesUnknown)
			}, func(m map[string]app.RepoChanges, _ error) {
				if current := s.ActiveWorkspace.Peek(); current != nil && current.ID == workspaceID {
					s.RepoChanges.Set(m)
				}
			})
		}
	})
}

const repoSelectGeneration = "repo.select"

// SelectRepo switches ActiveRepoID, updates file watcher, and refreshes all repo panels.
func (s *AppState) SelectRepo(repoID string) {
	if prev := s.ActiveRepoID.Peek(); prev != "" && prev != repoID {
		old := s.RepoState(prev)
		s.cancelHistoryLocate(old)
		if old.historyBookmark != nil {
			old.historyBookmark.session.Close()
			old.historyBookmark = nil
			old.HistoryStart.Set("")
		}
		old.graphSession.Close()
		old.graphSession = nil
		s.CancelTask("history:" + prev)
		s.CancelTask("history-more:" + prev)
		old.HistoryLoadingMore.Set(false)
		s.CancelTask("refresh:" + prev)
		s.CancelTask("imgdiff:" + prev)
		s.CancelTask("cimgdiff:" + prev)
		old.finishRefresh()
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
		if err := s.Ctx.SetActiveRepo(s.Ctx.Lifetime(), wsID, &rid); err != nil {
			s.Post(func() {
				if s.IsCurrentGeneration(repoSelectGeneration, gen) && s.Ctx.Lifetime().Err() == nil {
					s.ShowError(err)
				}
			})
		}
		if !s.IsCurrentGeneration(repoSelectGeneration, gen) {
			return
		}
		if repoRef == nil || repoRef.Status != domain.RepoStatusActive {
			s.stopWatcherIfCurrent(gen)
			return
		}
		watchGen, err := s.Ctx.WatchRepository(repoRef.Path, func() {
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
			s.Ctx.StopRepositoryWatchIfCurrent(watchGen)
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
	if !s.IsCurrentGeneration(repoSelectGeneration, gen) || s.Ctx == nil {
		return
	}
	s.Ctx.StopRepositoryWatch()
}

type repoRefresh struct {
	wc                        wcResult
	res                       resBundle
	history                   domain.CommitPage
	wcErr, resErr, historyErr error
	changes                   map[string]app.RepoChanges
}

// RefreshActiveRepo publishes a coherent refresh and coalesces events while it is running.
func (s *AppState) RefreshActiveRepo() {
	ws, repo := s.ActiveWorkspace.Peek(), s.ActiveRepo()
	if s.Ctx == nil || ws == nil || repo == nil || repo.Status != domain.RepoStatusActive {
		return
	}
	workspaceID, repoID := ws.ID, repo.ID
	rs := s.RepoState(repoID)
	if !rs.requestRefresh() {
		return
	}
	s.CancelTask("workspace-badges")
	historyGen := s.startGeneration("history:"+repoID, nil)
	options := rs.historyPageOptions()
	s.CancelTask("history-more:" + repoID)
	rs.HistoryLoadingMore.Set(false)
	RunTask(s, "refresh:"+repoID, func(ctx context.Context) (repoRefresh, error) {
		var batch repoRefresh
		batch.wc, batch.wcErr = s.readWorkingCopy(ctx, workspaceID, repoID)
		changes := app.ChangesUnknown
		if batch.wc.wc.RepoID == repoID {
			changes = app.ChangesClean
			if len(batch.wc.wc.Files) > 0 {
				changes = app.ChangesPresent
			}
		}
		batch.res, batch.resErr = s.readResources(ctx, workspaceID, repoID)
		batch.history, batch.historyErr = s.Ctx.GetCommitPage(ctx, workspaceID, repoID, options)
		batch.changes, _ = s.Ctx.ProbeRepoChanges(ctx, ws.Repos, repoID, changes)
		return batch, nil
	}, func(batch repoRefresh, _ error) {
		defer s.clearCancel("history:"+repoID, historyGen)
		pending := rs.finishRefresh()
		current := s.ActiveWorkspace.Peek()
		if current == nil || current.ID != workspaceID || s.ActiveRepoID.Peek() != repoID {
			return
		}
		if !maps.Equal(s.RepoChanges.Peek(), batch.changes) {
			s.RepoChanges.Set(batch.changes)
		}
		if batch.wcErr == nil {
			s.applyWorkingCopy(workspaceID, repoID, rs, batch.wc)
		} else {
			s.ShowError(batch.wcErr)
		}
		if batch.resErr == nil {
			s.applyResources(rs, batch.res)
		} else {
			s.ShowError(batch.resErr)
		}
		if s.IsCurrentGeneration("history:"+repoID, historyGen) {
			if batch.historyErr == nil {
				s.applyHistory(workspaceID, repoID, rs, batch.history)
			} else {
				s.ShowError(batch.historyErr)
			}
		}
		if pending {
			s.RefreshActiveRepo()
		}
	})
}

type wcResult struct {
	wc        domain.WorkingCopy
	counts    map[gitcli.LineCountKey][2]uint32
	op        app.RepoOpState
	conflicts []gitcli.ConflictFile
}

func (s *AppState) readWorkingCopy(ctx context.Context, workspaceID, repoID string) (wcResult, error) {
	wc, err := s.Ctx.GetWorkingCopy(ctx, workspaceID, repoID)
	if err != nil {
		return wcResult{}, err
	}
	counts, err := s.Ctx.GetLineCounts(ctx, workspaceID, repoID, wc.Files)
	if err != nil {
		return wcResult{wc: wc}, err
	}
	op, err := s.Ctx.DetectRepoState(ctx, workspaceID, repoID)
	if err != nil {
		return wcResult{wc: wc}, err
	}
	var conflicts []gitcli.ConflictFile
	if op != app.RepoStateClean {
		conflicts, err = s.Ctx.ListConflicts(ctx, workspaceID, repoID)
	}
	return wcResult{wc: wc, counts: counts, op: op, conflicts: conflicts}, err
}

func (s *AppState) applyWorkingCopy(workspaceID, repoID string, rs *RepoUIState, res wcResult) {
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

type resBundle struct {
	branches   []domain.BranchInfo
	tags       []gitcli.TagInfo
	stashes    []domain.StashEntry
	remotes    []gitcli.RemoteInfo
	worktrees  []domain.WorktreeInfo
	submodules []gitcli.SubmoduleInfo
}

func (s *AppState) readResources(ctx context.Context, workspaceID, repoID string) (resBundle, error) {
	var out resBundle
	var err error
	out.branches, err = s.Ctx.ListBranches(ctx, workspaceID, repoID)
	if err != nil {
		return out, err
	}
	out.tags, err = s.Ctx.ListTags(ctx, workspaceID, repoID)
	if err != nil {
		return out, err
	}
	out.stashes, err = s.Ctx.ListStashes(ctx, workspaceID, repoID)
	if err != nil {
		return out, err
	}
	out.remotes, err = s.Ctx.ListRemotes(ctx, workspaceID, repoID)
	if err != nil {
		return out, err
	}
	out.worktrees, err = s.Ctx.ListWorktrees(ctx, workspaceID, repoID)
	if err != nil {
		return out, err
	}
	out.submodules, err = s.Ctx.ListSubmodules(ctx, workspaceID, repoID)
	if err != nil {
		return out, err
	}
	return out, nil
}

func (s *AppState) applyResources(rs *RepoUIState, res resBundle) {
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
}

// LoadHistoryInitial reloads just the graph for a standalone navigation request.
func (s *AppState) LoadHistoryInitial(workspaceID, repoID string) {
	if s.Ctx == nil || workspaceID == "" || repoID == "" {
		return
	}
	rs := s.RepoState(repoID)
	s.cancelHistoryLocate(rs)
	s.CancelTask("history-more:" + repoID)
	rs.HistoryLoadingMore.Set(false)
	options := rs.historyPageOptions()
	RunTask(s, "history:"+repoID, func(ctx context.Context) (domain.CommitPage, error) {
		return s.Ctx.GetCommitPage(ctx, workspaceID, repoID, options)
	}, func(page domain.CommitPage, err error) {
		if err != nil {
			s.ShowError(err)
			return
		}
		s.applyHistory(workspaceID, repoID, rs, page)
	})
}

func (rs *RepoUIState) historyPageOptions() gitcli.HistoryPageOptions {
	if rs.graphSession == nil {
		rs.graphSession = &gitcli.HistorySession{}
	}
	return gitcli.HistoryPageOptions{Limit: 250, Start: rs.HistoryStart.Peek(), Session: rs.graphSession}
}

func (s *AppState) applyHistory(workspaceID, repoID string, rs *RepoUIState, page domain.CommitPage) {
	rs.setHistoryPage(page)
	if rs.SelectedCommit.Peek() == "" && rs.Inspection.Peek() == nil && len(page.Commits) > 0 {
		s.SelectCommit(workspaceID, repoID, page.Commits[0].SHA)
	}
}

// LoadHistoryMore fetches the next page when scrolled near the bottom.
func (s *AppState) LoadHistoryMore(workspaceID, repoID string) {
	rs := s.RepoState(repoID)
	cursor := rs.HistoryCursor.Peek()
	if s.Ctx == nil || rs.Refreshing.Peek() || !rs.HistoryHasMore.Peek() || cursor == "" || rs.HistoryLoadingMore.Peek() {
		return
	}
	start, session := rs.HistoryStart.Peek(), rs.graphSession
	rs.HistoryLoadingMore.Set(true)
	RunTask(s, "history-more:"+repoID, func(ctx context.Context) (domain.CommitPage, error) {
		return s.Ctx.GetCommitPage(ctx, workspaceID, repoID, gitcli.HistoryPageOptions{
			Limit:  250,
			Cursor: cursor, Start: start, Session: session,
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
	path := rs.SearchPath.Peek()
	if author == "" {
		author = rs.SearchAuthor.Peek()
	}
	if query == "" && author == "" && path == "" {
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
			Path:   path,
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
		}
		rs.HistorySearchScanned.Set(int(page.Scanned))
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

// SelectCommit loads full CommitDetails for commitSHA.
func (s *AppState) SelectCommit(workspaceID, repoID, commitSHA string) {
	if s.Ctx == nil || commitSHA == "" {
		return
	}
	rs := s.RepoState(repoID)
	s.cancelHistoryLocate(rs)
	rs.Inspection.Set(nil)
	rs.SelectedCommit.Set(commitSHA)
	RunTask(s, "commit-details:"+repoID, func(ctx context.Context) (domain.CommitDetails, error) {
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

// ErrFileTooLarge indicates a file or Git blob exceeded the caller's byte limit.
var ErrFileTooLarge = errors.New("file exceeds size limit")

// IsFileTooLarge reports whether err represents a worktree or Git blob size limit error.
func IsFileTooLarge(err error) bool {
	return errors.Is(err, ErrFileTooLarge) || errors.Is(err, batch.ErrObjectTooLarge)
}

// ReadWorktreeOrBlob reads file bytes either from working tree ("WORKDIR") or Git revision/index stage.
func (s *AppState) ReadWorktreeOrBlob(ctx context.Context, workspaceID, repoID, rev, relPath string, maxBytes int64) ([]byte, error) {
	if s == nil || s.Ctx == nil {
		return nil, os.ErrInvalid
	}
	if rev == "WORKDIR" {
		if err := gitcli.RejectEscapingSyntax(relPath); err != nil {
			return nil, err
		}
		ws, err := s.Ctx.GetWorkspace(ctx, workspaceID)
		if err != nil {
			return nil, err
		}
		for _, r := range ws.Repos {
			if r.ID == repoID {
				return readBoundedWorktreeFile(r.Path, relPath, maxBytes)
			}
		}
		return nil, os.ErrNotExist
	}
	data, _, err := s.Ctx.ReadBlobAt(ctx, workspaceID, repoID, rev, relPath, maxBytes)
	return data, err
}

func readBoundedWorktreeFile(repoPath, relPath string, maxBytes int64) ([]byte, error) {
	root, err := os.OpenRoot(repoPath)
	if err != nil {
		return nil, err
	}
	defer func() { _ = root.Close() }()

	localPath := filepath.FromSlash(relPath)
	linfo, err := root.Lstat(localPath)
	if err != nil {
		return nil, err
	}
	if !linfo.Mode().IsRegular() {
		return nil, fmt.Errorf("worktree entry %q is not a regular file", relPath)
	}

	f, err := root.Open(localPath)
	if err != nil {
		return nil, err
	}
	defer func() { _ = f.Close() }()

	info, err := f.Stat()
	if err != nil {
		return nil, err
	}
	if !info.Mode().IsRegular() {
		return nil, fmt.Errorf("worktree entry %q is not a regular file", relPath)
	}
	if maxBytes <= 0 {
		return io.ReadAll(f)
	}
	if info.Size() > maxBytes {
		return nil, fmt.Errorf("%w: %q exceeds %d bytes", ErrFileTooLarge, relPath, maxBytes)
	}
	limit := maxBytes
	if limit < math.MaxInt64 {
		limit++
	}
	data, err := io.ReadAll(io.LimitReader(f, limit))
	if err != nil {
		return nil, err
	}
	if int64(len(data)) > maxBytes {
		return nil, fmt.Errorf("%w: %q exceeds %d bytes", ErrFileTooLarge, relPath, maxBytes)
	}
	return data, nil
}

// FormatUnixTimestamp formats a commit unix timestamp via app settings.
func (s *AppState) FormatUnixTimestamp(unixSec int64) string {
	return time.Unix(unixSec, 0).Local().Format("2006-01-02 15:04")
}

func (s *AppState) LoadSigningConfig(workspaceID, repoID string) {
	if s.Ctx == nil || workspaceID == "" || repoID == "" {
		return
	}
	rs := s.RepoState(repoID)
	RunTask(s, "signing-config:"+repoID, func(ctx context.Context) (gitcli.SigningConfig, error) {
		return s.Ctx.GetSigningConfig(ctx, workspaceID, repoID)
	}, func(cfg gitcli.SigningConfig, err error) {
		if err != nil {
			rs.SigningConfig.Set(nil)
			s.ShowError(err)
			return
		}
		rs.SigningConfig.Set(&cfg)
	})
}
