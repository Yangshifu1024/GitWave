package gitcli

import (
	"context"
	"os"
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// RebaseBranch rebases the current branch onto upstream (`git rebase <upstream>`).
// Returns (paused=true, nil) if rebase stopped on conflicts.
func (c *GitClient) RebaseBranch(ctx context.Context, repoPath, upstream string) (bool, error) {
	if strings.TrimSpace(upstream) == "" {
		return false, domain.NewProtocolError(errcodes.GitRefNoName, "upstream ref cannot be empty")
	}
	if c.IsMergeInProgress(ctx, repoPath) || c.IsRebaseInProgress(ctx, repoPath) {
		return false, domain.NewProtocolError(
			errcodes.GitRebaseBlocked,
			"Finish the current Git operation before rebasing.",
		)
	}
	res, err := c.RunWrite(ctx, repoPath, "rebase", upstream)
	if err != nil {
		return false, ClassifyGitError("rebase", res, err)
	}
	if res.ExitCode != 0 {
		if err := c.rollbackSigningFailure(ctx, repoPath, "rebase", res); err != nil {
			return false, err
		}
		if c.IsRebaseInProgress(ctx, repoPath) {
			return true, nil
		}
		return false, ClassifyGitError("rebase", res, err)
	}
	return false, nil
}

// RebaseContinue continues a paused rebase (`git -c core.editor=true rebase --continue`).
// Returns (paused=true, nil) if another edit or conflict pause occurs.
func (c *GitClient) RebaseContinue(ctx context.Context, repoPath string) (bool, error) {
	res, err := c.RunWrite(ctx, repoPath, "-c", "core.editor=true", "rebase", "--continue")
	if err != nil {
		return false, ClassifyGitError("rebase", res, err)
	}
	if res.ExitCode != 0 {
		if err := signingFailure(res); err != nil {
			return false, err
		}
		if c.IsRebaseInProgress(ctx, repoPath) {
			return true, nil
		}
		return false, ClassifyGitError("rebase", res, err)
	}
	return false, nil
}

// RebaseAbort aborts an in-progress rebase (`git rebase --abort`).
func (c *GitClient) RebaseAbort(ctx context.Context, repoPath string) error {
	res, err := c.RunWrite(ctx, repoPath, "rebase", "--abort")
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("rebase", res, err)
	}
	return nil
}

// RebaseSkip skips the current commit during a conflicted rebase (`git rebase --skip`).
func (c *GitClient) RebaseSkip(ctx context.Context, repoPath string) (bool, error) {
	res, err := c.RunWrite(ctx, repoPath, "rebase", "--skip")
	if err != nil {
		return false, ClassifyGitError("rebase", res, err)
	}
	if res.ExitCode != 0 {
		if err := signingFailure(res); err != nil {
			return false, err
		}
		if c.IsRebaseInProgress(ctx, repoPath) {
			return true, nil
		}
		return false, ClassifyGitError("rebase", res, err)
	}
	return false, nil
}

// IsRebaseInProgress reports whether `<git-dir>/rebase-merge` or `<git-dir>/rebase-apply` exists.
func (c *GitClient) IsRebaseInProgress(ctx context.Context, repoPath string) bool {
	gitDir, err := c.GitDir(ctx, repoPath)
	if err != nil {
		return false
	}
	for _, dir := range []string{"rebase-merge", "rebase-apply"} {
		if _, statErr := os.Stat(filepath.Join(gitDir, dir)); statErr == nil {
			return true
		}
	}
	return false
}
