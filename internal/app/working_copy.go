package app

import (
	"context"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/gitcli/patch"
)

// GetWorkingCopy returns the current WorkingCopy snapshot for repoID.
func (a *AppContext) GetWorkingCopy(ctx context.Context, workspaceID, repoID string) (domain.WorkingCopy, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return domain.WorkingCopy{}, err
	}
	return a.Git.Status(ctx, repo.Path, repo.ID)
}

// GetDirtyRepos returns IDs of active repositories in workspaceID with uncommitted changes.
func (a *AppContext) GetDirtyRepos(ctx context.Context, workspaceID string) ([]string, error) {
	ws, err := a.GetWorkspace(ctx, workspaceID)
	if err != nil {
		return nil, err
	}
	var dirty []string
	for _, r := range ws.Repos {
		if r.Status != domain.RepoStatusActive {
			continue
		}
		staged, unstaged, untracked, err := a.Git.ClassifyDirty(ctx, r.Path)
		if err != nil {
			continue
		}
		if staged || unstaged || untracked {
			dirty = append(dirty, r.ID)
		}
	}
	if dirty == nil {
		return []string{}, nil
	}
	return dirty, nil
}

// GetLineCounts computes per-file addition/deletion counts within the working copy budget.
func (a *AppContext) GetLineCounts(ctx context.Context, workspaceID, repoID string, files []domain.FileChange) (map[gitcli.LineCountKey][2]uint32, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.LineCounts(ctx, repo.Path, files)
}

func (a *AppContext) runWithWatcherSuppressed(fn func() error) error {
	if a.Watcher == nil {
		return fn()
	}
	var err error
	a.Watcher.Suppress(func() {
		err = fn()
	})
	return err
}

// StageFiles stages the selected repository-relative paths.
func (a *AppContext) StageFiles(ctx context.Context, workspaceID, repoID string, paths []string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.StagePaths(ctx, repo.Path, paths)
	})
}

// UnstageFiles unstages the selected repository-relative paths.
func (a *AppContext) UnstageFiles(ctx context.Context, workspaceID, repoID string, paths []string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.UnstagePaths(ctx, repo.Path, paths)
	})
}

// StageAll stages all changes (`git add -A`).
func (a *AppContext) StageAll(ctx context.Context, workspaceID, repoID string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.StageAll(ctx, repo.Path)
	})
}

// PreviewPartial builds a partial-staging preview for relPath.
func (a *AppContext) PreviewPartial(ctx context.Context, workspaceID, repoID, relPath string, staged bool) (*patch.Preview, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.PreviewPartial(ctx, repo.Path, relPath, staged)
}

// ApplyPartial applies selected lines from a partial-staging preview.
func (a *AppContext) ApplyPartial(ctx context.Context, workspaceID, repoID, relPath string, staged bool, sel patch.Selection) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.ApplyPartial(ctx, repo.Path, relPath, staged, sel)
	})
}

// DiscardPartial reverts selected unstaged hunk/lines from a worktree file.
func (a *AppContext) DiscardPartial(ctx context.Context, workspaceID, repoID, relPath string, sel patch.Selection) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.DiscardPartial(ctx, repo.Path, relPath, sel)
	})
}

// Commit creates a new commit from staged changes with message.
func (a *AppContext) Commit(ctx context.Context, workspaceID, repoID, message string) (string, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	var sha string
	err = a.runWithWatcherSuppressed(func() error {
		var cErr error
		sha, cErr = a.Git.Commit(ctx, repo.Path, message)
		return cErr
	})
	return sha, err
}

// CommitAt creates a new commit only if HEAD/branch/index still match expected.
func (a *AppContext) CommitAt(ctx context.Context, workspaceID, repoID, message string, expected gitcli.CommitTarget) (string, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	var sha string
	err = a.runWithWatcherSuppressed(func() error {
		var cErr error
		sha, cErr = a.Git.CommitAt(ctx, repo.Path, message, expected)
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
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	var sha string
	err = a.runWithWatcherSuppressed(func() error {
		var cErr error
		if expected != nil {
			sha, cErr = a.Git.AmendCommitAt(ctx, repo.Path, message, *expected)
		} else {
			sha, cErr = a.Git.AmendCommit(ctx, repo.Path, message)
		}
		return cErr
	})
	return sha, err
}

// CreateFixupCommit creates a `fixup!` commit targeting targetSHA.
func (a *AppContext) CreateFixupCommit(ctx context.Context, workspaceID, repoID, targetSHA string) (string, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	var sha string
	err = a.runWithWatcherSuppressed(func() error {
		var cErr error
		sha, cErr = a.Git.CreateFixupCommit(ctx, repo.Path, targetSHA)
		return cErr
	})
	return sha, err
}

// DiscardChanges discards unstaged worktree changes for paths.
func (a *AppContext) DiscardChanges(ctx context.Context, workspaceID, repoID string, paths []string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.DiscardWorktreeChanges(ctx, repo.Path, paths)
	})
}

// IgnorePath adds pattern to `.gitignore`.
func (a *AppContext) IgnorePath(ctx context.Context, workspaceID, repoID, pattern string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.IgnorePath(ctx, repo.Path, pattern)
	})
}
