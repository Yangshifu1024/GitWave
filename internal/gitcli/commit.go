package gitcli

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// CommitTarget captures the branch, HEAD, and index snapshot reviewed before committing.
type CommitTarget struct {
	Branch    string
	HeadSHA   string
	IndexHash string
	MergeHead string
}

// CommitTargetSnapshot captures the current branch, HEAD SHA, MERGE_HEAD, and index digest.
func (c *GitClient) CommitTargetSnapshot(ctx context.Context, repoPath string) (CommitTarget, error) {
	var target CommitTarget

	symRes, err := c.RunRead(ctx, repoPath, "symbolic-ref", "-q", "HEAD")
	if err != nil {
		return target, ClassifyGitError("symbolic-ref", symRes, err)
	}
	if symRes.ExitCode == 0 {
		target.Branch = strings.TrimSpace(string(symRes.Stdout))
	} else {
		target.Branch = "HEAD"
	}

	headRes, err := c.RunRead(ctx, repoPath, "rev-parse", "--verify", "HEAD")
	if err != nil {
		return target, ClassifyGitError("rev-parse", headRes, err)
	}
	if headRes.ExitCode == 0 {
		target.HeadSHA = strings.TrimSpace(string(headRes.Stdout))
	}

	lsRes, err := c.RunRead(ctx, repoPath, "ls-files", "-s", "-z")
	if err != nil || lsRes.ExitCode != 0 {
		return target, ClassifyGitError("ls-files", lsRes, err)
	}
	target.IndexHash = indexSnapshotHash(lsRes.Stdout)

	if gitDir, gdErr := c.GitDir(ctx, repoPath); gdErr == nil {
		if mh, readErr := os.ReadFile(filepath.Join(gitDir, "MERGE_HEAD")); readErr == nil {
			target.MergeHead = strings.TrimSpace(string(mh))
		}
	}
	return target, nil
}

// CanCommit reports whether the repository is clean or in a merge state (not rebase/cherry-pick/revert).
func (c *GitClient) CanCommit(ctx context.Context, repoPath string) bool {
	gitDir, err := c.GitDir(ctx, repoPath)
	if err != nil {
		return false
	}
	for _, marker := range []string{"rebase-merge", "rebase-apply", "CHERRY_PICK_HEAD", "REVERT_HEAD", "BISECT_LOG"} {
		if _, statErr := os.Stat(filepath.Join(gitDir, marker)); statErr == nil {
			return false
		}
	}
	return true
}

// Commit creates a commit from the staged index with message and returns the new HEAD SHA.
func (c *GitClient) Commit(ctx context.Context, repoPath, message string) (string, error) {
	return c.commitInner(ctx, repoPath, message, nil)
}

// CommitAt commits only if the branch, HEAD, and index still match expected.
// The reviewed target is re-checked after the repository write lock is held.
func (c *GitClient) CommitAt(ctx context.Context, repoPath, message string, expected CommitTarget) (string, error) {
	return c.commitInner(ctx, repoPath, message, &expected)
}

func (c *GitClient) commitInner(ctx context.Context, repoPath, message string, expected *CommitTarget) (string, error) {
	trimmed := strings.TrimSpace(message)
	if trimmed == "" {
		return "", domain.NewProtocolError(errcodes.GitCommitMessageEmpty, "commit message cannot be empty")
	}

	if expected == nil {
		mergeInProgress := c.isMergeHeadPresent(ctx, repoPath)
		if !mergeInProgress && !c.hasStagedChanges(ctx, repoPath) {
			return "", domain.NewProtocolError(errcodes.GitNothingToCommit, "nothing to commit")
		}
		res, err := c.RunWriteWithStdin(ctx, repoPath, strings.NewReader(trimmed), "commit", "--file=-")
		if err != nil || res.ExitCode != 0 {
			return "", ClassifyGitError("commit", res, err)
		}
		return c.headSHA(context.WithoutCancel(ctx), repoPath)
	}

	want := *expected
	check := func() error {
		current, err := c.commitTargetSnapshotLocked(ctx, repoPath)
		if err != nil {
			return err
		}
		if current != want {
			return domain.NewVersionConflictError(
				errcodes.GitCommitTargetChanged,
				"The branch or staged changes changed. Review the refreshed changes before committing.",
			)
		}
		mergeInProgress := c.mergeHeadPresentLocked(ctx, repoPath)
		if !mergeInProgress && !c.hasStagedChangesLocked(ctx, repoPath) {
			return domain.NewProtocolError(errcodes.GitNothingToCommit, "nothing to commit")
		}
		return nil
	}
	res, err := c.runCheckedWrite(ctx, repoPath, strings.NewReader(trimmed), check, "commit", "--file=-")
	if err != nil || res.ExitCode != 0 {
		var appErr *domain.AppError
		if errors.As(err, &appErr) {
			return "", err
		}
		return "", ClassifyGitError("commit", res, err)
	}
	return c.headSHA(context.WithoutCancel(ctx), repoPath)
}

// commitTargetSnapshotLocked mirrors CommitTargetSnapshot but must run under the
// repository write lock, so it talks to the runner directly instead of RunRead.
func (c *GitClient) commitTargetSnapshotLocked(ctx context.Context, repoPath string) (CommitTarget, error) {
	var target CommitTarget

	symRes, err := c.runner.Run(ctx, c.builder.Build(repoPath, true, false, "symbolic-ref", "-q", "HEAD"))
	if err != nil {
		return target, ClassifyGitError("symbolic-ref", symRes, err)
	}
	if symRes.ExitCode == 0 {
		target.Branch = strings.TrimSpace(string(symRes.Stdout))
	} else {
		target.Branch = "HEAD"
	}

	headRes, err := c.runner.Run(ctx, c.builder.Build(repoPath, true, false, "rev-parse", "--verify", "HEAD"))
	if err != nil {
		return target, ClassifyGitError("rev-parse", headRes, err)
	}
	if headRes.ExitCode == 0 {
		target.HeadSHA = strings.TrimSpace(string(headRes.Stdout))
	}

	lsRes, err := c.runner.Run(ctx, c.builder.Build(repoPath, true, false, "ls-files", "-s", "-z"))
	if err != nil || lsRes.ExitCode != 0 {
		return target, ClassifyGitError("ls-files", lsRes, err)
	}
	target.IndexHash = indexSnapshotHash(lsRes.Stdout)

	if gitDir, gdErr := c.gitDirLocked(ctx, repoPath); gdErr == nil {
		if mh, readErr := os.ReadFile(filepath.Join(gitDir, "MERGE_HEAD")); readErr == nil {
			target.MergeHead = strings.TrimSpace(string(mh))
		}
	}
	return target, nil
}

func (c *GitClient) gitDirLocked(ctx context.Context, repoPath string) (string, error) {
	res, err := c.runner.Run(ctx, c.builder.Build(repoPath, true, false, "rev-parse", "--path-format=absolute", "--git-dir"))
	if err != nil || res.ExitCode != 0 {
		return "", ClassifyGitError("rev-parse", res, err)
	}
	dir := strings.TrimSpace(string(res.Stdout))
	if !filepath.IsAbs(dir) {
		dir = filepath.Join(repoPath, dir)
	}
	return filepath.Clean(dir), nil
}

func (c *GitClient) mergeHeadPresentLocked(ctx context.Context, repoPath string) bool {
	gitDir, err := c.gitDirLocked(ctx, repoPath)
	if err != nil {
		return false
	}
	_, statErr := os.Stat(filepath.Join(gitDir, "MERGE_HEAD"))
	return statErr == nil
}

func (c *GitClient) hasStagedChangesLocked(ctx context.Context, repoPath string) bool {
	head, err := c.runner.Run(ctx, c.builder.Build(repoPath, true, false, "rev-parse", "--verify", "HEAD"))
	hasHead := err == nil && head.ExitCode == 0
	args := []string{"diff", "--cached", "--quiet"}
	if !hasHead {
		args = append(args, EmptyTreeOID)
	}
	res, runErr := c.runner.Run(ctx, c.builder.Build(repoPath, true, false, args...))
	return runErr == nil && res.ExitCode == 1
}

// AmendTarget pins the named branch and commit selected in the composer.
type AmendTarget struct{ Branch, SHA string }

func (c *GitClient) AmendCommitAt(ctx context.Context, repoPath, message string, expected AmendTarget) (string, error) {
	return c.amendCommit(ctx, repoPath, message, &expected)
}

// AmendCommit amends the current HEAD commit with message and returns the new HEAD SHA.
func (c *GitClient) AmendCommit(ctx context.Context, repoPath, message string) (string, error) {
	return c.amendCommit(ctx, repoPath, message, nil)
}

func (c *GitClient) amendCommit(ctx context.Context, repoPath, message string, expected *AmendTarget) (string, error) {
	trimmed := strings.TrimSpace(message)
	if trimmed == "" {
		return "", domain.NewProtocolError(errcodes.GitCommitMessageEmpty, "commit message cannot be empty")
	}
	if c.isMergeHeadPresent(ctx, repoPath) {
		return "", domain.NewProtocolError(
			errcodes.GitAmendMergeInProgress,
			"amend is not allowed while a merge is in progress — finish or abort the merge first",
		)
	}
	if !c.hasHeadCommit(ctx, repoPath) {
		return "", domain.NewProtocolError(errcodes.GitHeadUnborn, "no commit to amend — HEAD is unborn")
	}
	symRes, err := c.RunRead(ctx, repoPath, "symbolic-ref", "-q", "HEAD")
	if err != nil || symRes.ExitCode != 0 {
		return "", domain.NewProtocolError(
			errcodes.GitResetDetachedHead,
			"detached HEAD — checkout a branch before amending",
		)
	}

	var check func() error
	if expected != nil {
		check = func() error {
			branch, err := c.runner.Run(ctx, c.builder.Build(repoPath, true, false, "symbolic-ref", "-q", "HEAD"))
			if err != nil {
				return ClassifyGitError("symbolic-ref", branch, err)
			}
			head, err := c.runner.Run(ctx, c.builder.Build(repoPath, true, false, "rev-parse", "--verify", "HEAD"))
			if err != nil {
				return ClassifyGitError("rev-parse", head, err)
			}
			if branch.ExitCode != 0 || head.ExitCode != 0 || strings.TrimSpace(string(branch.Stdout)) != "refs/heads/"+expected.Branch || strings.TrimSpace(string(head.Stdout)) != expected.SHA {
				return domain.NewVersionConflictError(errcodes.GitCommitTargetChanged, "The amend target changed. Review the current branch and commit.")
			}
			return nil
		}
	}
	res, err := c.runCheckedWrite(ctx, repoPath, strings.NewReader(trimmed), check, "commit", "--amend", "--file=-")
	if err != nil || res.ExitCode != 0 {
		var appErr *domain.AppError
		if errors.As(err, &appErr) {
			return "", err
		}
		return "", ClassifyGitError("amend", res, err)
	}
	return c.headSHA(context.WithoutCancel(ctx), repoPath)
}

// FixupCommitMessage formats the subject line matching `git commit --fixup=<sha>`.
func FixupCommitMessage(targetSummary string) string {
	return "fixup! " + strings.TrimSpace(targetSummary)
}

// CreateFixupCommit creates a `fixup!` commit targeting targetSHA if reachable and non-merge.
func (c *GitClient) CreateFixupCommit(ctx context.Context, repoPath, targetSHA string) (string, error) {
	if !c.CanCommit(ctx, repoPath) || c.isMergeHeadPresent(ctx, repoPath) {
		return "", domain.NewProtocolError(
			errcodes.GitPullOperationInProgress,
			"Finish or abort the current Git operation before creating a fixup commit.",
		)
	}
	if !c.hasHeadCommit(ctx, repoPath) {
		return "", domain.NewProtocolError(errcodes.GitHeadUnborn, "HEAD has no commits yet")
	}

	// Verify target commit exists and inspect its parents.
	catRes, err := c.RunRead(ctx, repoPath, "rev-list", "--parents", "-n", "1", targetSHA, "--")
	if err != nil || catRes.ExitCode != 0 {
		return "", domain.NewProtocolErrorWith(
			errcodes.GitCommitNotFound,
			fmt.Sprintf("commit not found: %s", targetSHA),
			domain.ErrorParam{Key: "oid", Value: targetSHA},
		)
	}
	fields := strings.Fields(strings.TrimSpace(string(catRes.Stdout)))
	if len(fields) == 0 {
		return "", domain.NewProtocolErrorWith(
			errcodes.GitCommitNotFound,
			fmt.Sprintf("commit not found: %s", targetSHA),
			domain.ErrorParam{Key: "oid", Value: targetSHA},
		)
	}
	resolvedTarget := fields[0]
	// Format from rev-list --parents: "<sha> [<parent1> <parent2>...]" -> >2 fields means merge commit.
	if len(fields) > 2 {
		return "", domain.NewProtocolError(
			errcodes.GitFixupMergeCommit,
			"cannot create a fixup commit targeting a merge commit",
		)
	}

	ancRes, err := c.RunRead(ctx, repoPath, "merge-base", "--is-ancestor", resolvedTarget, "HEAD")
	if err != nil || ancRes.ExitCode != 0 {
		return "", domain.NewProtocolError(
			errcodes.GitFixupUnreachable,
			"fixup target commit is not reachable from HEAD",
		)
	}

	if !c.hasStagedChanges(ctx, repoPath) {
		return "", domain.NewProtocolError(errcodes.GitNothingToCommit, "nothing to commit")
	}

	res, err := c.RunWrite(ctx, repoPath, "commit", "--fixup="+resolvedTarget)
	if err != nil || res.ExitCode != 0 {
		return "", ClassifyGitError("commit", res, err)
	}
	return c.headSHA(context.WithoutCancel(ctx), repoPath)
}

// Reset moves the checked-out branch to oid using mode ("soft", "mixed", or "hard").
func (c *GitClient) Reset(ctx context.Context, repoPath, oid, mode string) error {
	var flag string
	switch strings.ToLower(strings.TrimSpace(mode)) {
	case "soft":
		flag = "--soft"
	case "mixed":
		flag = "--mixed"
	case "hard", "":
		flag = "--hard"
	default:
		return domain.NewProtocolErrorWith(
			errcodes.GitResetDetachedHead,
			fmt.Sprintf("unsupported reset mode: %s", mode),
		)
	}

	catRes, err := c.RunRead(ctx, repoPath, "cat-file", "-t", oid)
	if err != nil || catRes.ExitCode != 0 || strings.TrimSpace(string(catRes.Stdout)) != "commit" {
		return domain.NewProtocolErrorWith(
			errcodes.GitCommitNotFound,
			fmt.Sprintf("commit not found: %s", oid),
			domain.ErrorParam{Key: "oid", Value: oid},
		)
	}
	symRes, err := c.RunRead(ctx, repoPath, "symbolic-ref", "-q", "HEAD")
	if err != nil || symRes.ExitCode != 0 {
		return domain.NewProtocolError(
			errcodes.GitResetDetachedHead,
			"detached HEAD — checkout a branch before resetting",
		)
	}

	res, err := c.RunWrite(ctx, repoPath, "reset", flag, oid)
	if err != nil || res.ExitCode != 0 {
		return ClassifyGitError("reset", res, err)
	}
	return nil
}

// ResetHeadHard moves the checked-out branch to oid and resets index + worktree.
func (c *GitClient) ResetHeadHard(ctx context.Context, repoPath, oid string) error {
	return c.Reset(ctx, repoPath, oid, "hard")
}

func (c *GitClient) isMergeHeadPresent(ctx context.Context, repoPath string) bool {
	gitDir, err := c.GitDir(ctx, repoPath)
	if err != nil {
		return false
	}
	_, statErr := os.Stat(filepath.Join(gitDir, "MERGE_HEAD"))
	return statErr == nil
}

func (c *GitClient) hasStagedChanges(ctx context.Context, repoPath string) bool {
	if c.hasHeadCommit(ctx, repoPath) {
		res, err := c.RunRead(ctx, repoPath, "diff", "--cached", "--quiet")
		return err == nil && res.ExitCode == 1
	}
	res, err := c.RunRead(ctx, repoPath, "diff", "--cached", "--quiet", EmptyTreeOID)
	return err == nil && res.ExitCode == 1
}

func (c *GitClient) headSHA(ctx context.Context, repoPath string) (string, error) {
	res, err := c.RunRead(ctx, repoPath, "rev-parse", "HEAD")
	if err != nil || res.ExitCode != 0 {
		return "", ClassifyGitError("rev-parse", res, err)
	}
	return strings.TrimSpace(string(res.Stdout)), nil
}
