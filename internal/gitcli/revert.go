package gitcli

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// RevertCommit reverts oid without committing (`git revert --no-edit <oid>`).
func (c *GitClient) RevertCommit(ctx context.Context, repoPath, oid string) error {
	catRes, err := c.RunRead(ctx, repoPath, "rev-list", "--parents", "-n", "1", oid, "--")
	if err != nil || catRes.ExitCode != 0 {
		return domain.NewProtocolErrorWith(
			errcodes.GitCommitNotFound,
			fmt.Sprintf("commit not found: %s", oid),
			domain.ErrorParam{Key: "oid", Value: oid},
		)
	}
	fields := strings.Fields(string(catRes.Stdout))
	if len(fields) > 2 {
		return domain.NewProtocolError(
			errcodes.GitRevertMergeCommit,
			"reverting a merge commit is not supported — use an explicit reverse merge",
		)
	}

	if len(fields) == 0 {
		return domain.NewProtocolErrorWith(errcodes.GitCommitNotFound, "commit not found", domain.ErrorParam{Key: "oid", Value: oid})
	}
	// A one-commit range keeps the sequencer's abort point even when Git
	// cannot write a signed revert and does not create REVERT_HEAD.
	res, err := c.RunWrite(ctx, repoPath, "revert", "--no-edit", fields[0]+"^!")
	if err != nil {
		return ClassifyGitError("revert", res, err)
	}
	if res.ExitCode != 0 {
		if err := c.rollbackSigningFailure(ctx, repoPath, "revert", res); err != nil {
			return err
		}
		if c.hasGitDirMarker(ctx, repoPath, "REVERT_HEAD") {
			conflicts, _ := c.ListConflicts(ctx, repoPath)
			var paths []string
			for _, cf := range conflicts {
				paths = append(paths, cf.Path)
			}
			return domain.NewProtocolErrorWith(
				errcodes.GitRevertConflicts,
				fmt.Sprintf("revert hit conflicts in: %s", strings.Join(paths, ", ")),
				domain.ErrorParam{Key: "conflicts", Value: strings.Join(paths, ", ")},
			)
		}
		return ClassifyGitError("revert", res, err)
	}
	return nil
}

// CherryPickCommit applies oid onto current HEAD (`git cherry-pick <oid>`).
func (c *GitClient) CherryPickCommit(ctx context.Context, repoPath, oid string) error {
	res, err := c.RunWrite(ctx, repoPath, "cherry-pick", oid)
	if err != nil {
		return ClassifyGitError("cherry-pick", res, err)
	}
	if res.ExitCode != 0 {
		if err := c.rollbackSigningFailure(ctx, repoPath, "cherry-pick", res); err != nil {
			return err
		}
		if c.hasGitDirMarker(ctx, repoPath, "CHERRY_PICK_HEAD") {
			conflicts, _ := c.ListConflicts(ctx, repoPath)
			var paths []string
			for _, cf := range conflicts {
				paths = append(paths, cf.Path)
			}
			return domain.NewProtocolErrorWith(
				errcodes.GitCherryPickConflicts,
				fmt.Sprintf("cherry-pick hit conflicts in: %s", strings.Join(paths, ", ")),
				domain.ErrorParam{Key: "conflicts", Value: strings.Join(paths, ", ")},
			)
		}
		combined := strings.ToLower(string(res.Stdout) + "\n" + string(res.Stderr))
		if strings.Contains(combined, "previous cherry-pick is now empty") ||
			strings.Contains(combined, "nothing to commit") {
			return domain.NewProtocolError(
				errcodes.GitCherryPickNoChanges,
				"cherry-pick produced no changes — this commit is already contained in the current branch",
			)
		}
		return ClassifyGitError("cherry-pick", res, err)
	}
	return nil
}

// ContinueRevert continues a paused revert (`git -c core.editor=true revert --continue`).
func (c *GitClient) ContinueRevert(ctx context.Context, repoPath string) error {
	res, err := c.RunWrite(ctx, repoPath, "-c", "core.editor=true", "revert", "--continue")
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("revert", res, err)
	}
	return nil
}

// AbortRevert aborts an in-progress revert (`git revert --abort`).
func (c *GitClient) AbortRevert(ctx context.Context, repoPath string) error {
	res, err := c.RunWrite(ctx, repoPath, "revert", "--abort")
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("revert", res, err)
	}
	return nil
}

// ContinueCherryPick continues a paused cherry-pick (`git -c core.editor=true cherry-pick --continue`).
func (c *GitClient) ContinueCherryPick(ctx context.Context, repoPath string) error {
	res, err := c.RunWrite(ctx, repoPath, "-c", "core.editor=true", "cherry-pick", "--continue")
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("cherry-pick", res, err)
	}
	return nil
}

// AbortCherryPick aborts an in-progress cherry-pick (`git cherry-pick --abort`).
func (c *GitClient) AbortCherryPick(ctx context.Context, repoPath string) error {
	res, err := c.RunWrite(ctx, repoPath, "cherry-pick", "--abort")
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("cherry-pick", res, err)
	}
	return nil
}

func (c *GitClient) hasGitDirMarker(ctx context.Context, repoPath, name string) bool {
	gitDir, err := c.GitDir(ctx, repoPath)
	if err != nil {
		return false
	}
	_, statErr := os.Stat(filepath.Join(gitDir, name))
	return statErr == nil
}
