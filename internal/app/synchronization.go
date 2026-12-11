package app

import (
	"context"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
)

func (a *AppContext) ListRemotes(ctx context.Context, workspaceID, repoID string) ([]gitcli.RemoteInfo, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListRemoteDetails(ctx, repoPath)
}

func (a *AppContext) AddRemote(ctx context.Context, workspaceID, repoID, name, remoteURL string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.AddRemote(ctx, repoPath, name, remoteURL)
	})
}

func (a *AppContext) SetRemoteURL(ctx context.Context, workspaceID, repoID, name, remoteURL string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.SetRemoteURL(ctx, repoPath, name, remoteURL)
	})
}

func (a *AppContext) SetRemotePushURL(ctx context.Context, workspaceID, repoID, name string, pushURL *string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.SetRemotePushURL(ctx, repoPath, name, pushURL)
	})
}

func (a *AppContext) RenameRemote(ctx context.Context, workspaceID, repoID, oldName, newName string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.RenameRemote(ctx, repoPath, oldName, newName)
	})
}

func (a *AppContext) RemoveRemote(ctx context.Context, workspaceID, repoID, name string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.RemoveRemote(ctx, repoPath, name)
	})
}

// Fetch runs an interactive/cancellable fetch registered in SyncCancelRegistry.
func (a *AppContext) Fetch(ctx context.Context, workspaceID, repoID string, opts gitcli.FetchOptions) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	syncCtx, cleanup := a.syncCancels.Register(workspaceID, repoID, ctx)
	defer cleanup()
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.Fetch(syncCtx, repoPath, opts)
	})
}

// Pull runs an interactive/cancellable pull registered in SyncCancelRegistry.
func (a *AppContext) Pull(ctx context.Context, workspaceID, repoID string, opts gitcli.PullOptions) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	syncCtx, cleanup := a.syncCancels.Register(workspaceID, repoID, ctx)
	defer cleanup()
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.Pull(syncCtx, repoPath, opts)
	})
}

// Push runs an interactive/cancellable push registered in SyncCancelRegistry.
func (a *AppContext) Push(ctx context.Context, workspaceID, repoID string, opts gitcli.PushOptions) (gitcli.PushOutcome, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.PushOutcome{}, err
	}
	syncCtx, cleanup := a.syncCancels.Register(workspaceID, repoID, ctx)
	defer cleanup()
	var out gitcli.PushOutcome
	err = a.runWithWatcherSuppressed(func() error {
		var pErr error
		out, pErr = a.Git.Push(syncCtx, repoPath, opts)
		return pErr
	})
	return out, err
}

func (a *AppContext) DeleteRemoteBranch(ctx context.Context, workspaceID, repoID, remote, branch string, askPass gitcli.AskPassHandler) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	syncCtx, cleanup := a.syncCancels.Register(workspaceID, repoID, ctx)
	defer cleanup()
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.DeleteRemoteBranch(syncCtx, repoPath, remote, branch, askPass)
	})
}

func (a *AppContext) DeleteRemoteTag(ctx context.Context, workspaceID, repoID, remote, tag string, askPass gitcli.AskPassHandler) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	syncCtx, cleanup := a.syncCancels.Register(workspaceID, repoID, ctx)
	defer cleanup()
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.DeleteRemoteTag(syncCtx, repoPath, remote, tag, askPass)
	})
}

// CancelSync cancels any active Fetch/Pull/Push running for (workspaceID, repoID).
func (a *AppContext) CancelSync(workspaceID, repoID string) bool {
	return a.syncCancels.Cancel(workspaceID, repoID)
}

// FetchWorkspaceRepos performs non-interactive background fetches (AskPass: nil) across all active repos in workspaceID.
func (a *AppContext) FetchWorkspaceRepos(ctx context.Context, workspaceID string) (domain.WorkspaceFetchSummary, error) {
	var summary domain.WorkspaceFetchSummary
	if err := ctx.Err(); err != nil {
		return summary, err
	}
	ws, err := a.GetWorkspace(ctx, workspaceID)
	if ctxErr := ctx.Err(); ctxErr != nil {
		return summary, ctxErr
	}
	if err != nil {
		return summary, err
	}
	for _, r := range ws.Repos {
		if err := ctx.Err(); err != nil {
			return summary, err
		}
		if r.Status != domain.RepoStatusActive {
			continue
		}
		attempted, fetchErr := a.fetchWorkspaceRepo(ctx, workspaceID, r)
		if !attempted {
			continue
		}
		summary.Total++
		if fetchErr == nil {
			summary.Succeeded++
		} else {
			summary.Failed++
		}
	}
	return summary, ctx.Err()
}

// fetchWorkspaceRepo reports whether the fetch was attempted, so skipped
// repositories do not affect the summary.
func (a *AppContext) fetchWorkspaceRepo(ctx context.Context, workspaceID string, repo domain.RepoRef) (bool, error) {
	syncCtx, cleanup, ok := a.syncCancels.TryRegister(workspaceID, repo.ID, ctx)
	if !ok {
		return false, nil
	}
	defer cleanup()
	remotes, err := a.Git.ListRemotes(syncCtx, repo.Path)
	if err != nil || len(remotes) == 0 || syncCtx.Err() != nil {
		return false, nil
	}
	return true, a.runWithWatcherSuppressed(func() error {
		return a.Git.Fetch(syncCtx, repo.Path, gitcli.FetchOptions{
			Remote:  remotes[0],
			Prune:   true,
			AskPass: nil, // Never pop askpass dialogs in background auto-refresh.
		})
	})
}
