package app

import (
	"context"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
)

// GetWorkingCopy returns the current WorkingCopy snapshot for repoID.
func (a *AppContext) GetWorkingCopy(ctx context.Context, workspaceID, repoID string) (domain.WorkingCopy, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return domain.WorkingCopy{}, err
	}
	return a.Git.Status(ctx, repoPath, repoID)
}

type RepoChanges uint8

const (
	ChangesUnknown RepoChanges = iota
	ChangesClean
	ChangesPresent
)

// ProbeRepoChanges reuses the active repo's status, including an unknown result on failure.
// Other repositories only need a cheap yes/no check, not per-file details.
func (a *AppContext) ProbeRepoChanges(ctx context.Context, repos []domain.RepoRef, activeID string, active RepoChanges) (map[string]RepoChanges, error) {
	result := make(map[string]RepoChanges, len(repos))
	var firstErr error
	for _, r := range repos {
		if r.Status != domain.RepoStatusActive {
			continue
		}
		if r.ID == activeID {
			result[r.ID] = active
			continue
		}
		if err := ctx.Err(); err != nil {
			result[r.ID] = ChangesUnknown
			if firstErr == nil {
				firstErr = err
			}
			continue
		}
		staged, unstaged, untracked, err := a.Git.ClassifyDirty(ctx, r.Path)
		switch {
		case err != nil:
			result[r.ID] = ChangesUnknown
			if firstErr == nil {
				firstErr = err
			}
		case staged || unstaged || untracked:
			result[r.ID] = ChangesPresent
		default:
			result[r.ID] = ChangesClean
		}
	}
	return result, firstErr
}

// GetDirtyRepos returns dirty repository IDs in workspace order.
func (a *AppContext) GetDirtyRepos(ctx context.Context, workspaceID string) ([]string, error) {
	ws, err := a.GetWorkspace(ctx, workspaceID)
	if err != nil {
		return nil, err
	}
	changes, err := a.ProbeRepoChanges(ctx, ws.Repos, "", ChangesUnknown)
	dirty := []string{}
	for _, r := range ws.Repos {
		if changes[r.ID] == ChangesPresent {
			dirty = append(dirty, r.ID)
		}
	}
	return dirty, err
}

// GetLineCounts computes per-file addition/deletion counts within the working copy budget.
func (a *AppContext) GetLineCounts(ctx context.Context, workspaceID, repoID string, files []domain.FileChange) (map[gitcli.LineCountKey][2]uint32, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.LineCounts(ctx, repoPath, files)
}

func (a *AppContext) runWithWatcherSuppressed(fn func() error) error {
	if a.watcher == nil {
		return fn()
	}
	var err error
	a.watcher.Suppress(func() {
		err = fn()
	})
	return err
}

// StageFiles stages the selected repository-relative paths.
func (a *AppContext) StageFiles(ctx context.Context, workspaceID, repoID string, paths []string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.StagePaths(ctx, repoPath, paths)
	})
}

// UnstageFiles unstages the selected repository-relative paths.
func (a *AppContext) UnstageFiles(ctx context.Context, workspaceID, repoID string, paths []string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.UnstagePaths(ctx, repoPath, paths)
	})
}

// StageAll stages all changes (`git add -A`).
func (a *AppContext) StageAll(ctx context.Context, workspaceID, repoID string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.StageAll(ctx, repoPath)
	})
}

// PreviewPartial builds a partial-staging preview for relPath.
func (a *AppContext) PreviewPartial(ctx context.Context, workspaceID, repoID, relPath string, staged bool) (*patch.Preview, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.PreviewPartial(ctx, repoPath, relPath, staged)
}

// ApplyPartial applies selected lines from a partial-staging preview.
func (a *AppContext) ApplyPartial(ctx context.Context, workspaceID, repoID, relPath string, staged bool, sel patch.Selection) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.ApplyPartial(ctx, repoPath, relPath, staged, sel)
	})
}

// DiscardPartial reverts selected unstaged hunk/lines from a worktree file.
func (a *AppContext) DiscardPartial(ctx context.Context, workspaceID, repoID, relPath string, sel patch.Selection) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.DiscardPartial(ctx, repoPath, relPath, sel)
	})
}

// Commit creates a new commit from staged changes with message.
func (a *AppContext) Commit(ctx context.Context, workspaceID, repoID, message string) (string, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	var sha string
	err = a.recordMutation(ctx, repoPath, "commit", "", false, func(ctx context.Context) error {
		var cErr error
		sha, cErr = a.Git.Commit(ctx, repoPath, message)
		return cErr
	})
	return sha, err
}

// CommitAt creates a new commit only if HEAD/branch/index still match expected.
func (a *AppContext) CommitAt(ctx context.Context, workspaceID, repoID, message string, expected gitcli.CommitTarget) (string, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	var sha string
	err = a.recordMutation(ctx, repoPath, "commit", "", false, func(ctx context.Context) error {
		var cErr error
		sha, cErr = a.Git.CommitAt(ctx, repoPath, message, expected)
		return cErr
	})
	return sha, err
}

// AmendCommit amends HEAD with message.
func (a *AppContext) AmendCommit(ctx context.Context, workspaceID, repoID, message string) (string, error) {
	return a.amendCommit(ctx, workspaceID, repoID, message, nil)
}

// AmendCommitAt amends only the reviewed commit on its original branch.
func (a *AppContext) AmendCommitAt(ctx context.Context, workspaceID, repoID, message string, expected gitcli.AmendTarget) (string, error) {
	return a.amendCommit(ctx, workspaceID, repoID, message, &expected)
}

func (a *AppContext) amendCommit(ctx context.Context, workspaceID, repoID, message string, expected *gitcli.AmendTarget) (string, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	var sha string
	err = a.recordMutation(ctx, repoPath, "amend", "", false, func(ctx context.Context) error {
		var cErr error
		if expected != nil {
			sha, cErr = a.Git.AmendCommitAt(ctx, repoPath, message, *expected)
		} else {
			sha, cErr = a.Git.AmendCommit(ctx, repoPath, message)
		}
		return cErr
	})
	return sha, err
}

// CreateFixupCommit creates a `fixup!` commit targeting targetSHA.
func (a *AppContext) CreateFixupCommit(ctx context.Context, workspaceID, repoID, targetSHA string) (string, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	var sha string
	err = a.recordMutation(ctx, repoPath, "commit", "", false, func(ctx context.Context) error {
		var cErr error
		sha, cErr = a.Git.CreateFixupCommit(ctx, repoPath, targetSHA)
		return cErr
	})
	return sha, err
}

// DiscardChanges discards unstaged worktree changes for paths.
func (a *AppContext) DiscardChanges(ctx context.Context, workspaceID, repoID string, paths []string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.DiscardWorktreeChanges(ctx, repoPath, paths)
	})
}

// IgnorePath adds pattern to `.gitignore`.
func (a *AppContext) IgnorePath(ctx context.Context, workspaceID, repoID, pattern string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.IgnorePath(ctx, repoPath, pattern)
	})
}

// GetSigningConfig reads effective repository settings without loading key material.
func (a *AppContext) GetSigningConfig(ctx context.Context, workspaceID, repoID string) (gitcli.SigningConfig, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.SigningConfig{}, err
	}
	return a.Git.SigningConfig(ctx, repoPath)
}
