package gitcli

import (
	"context"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// MergeKind classifies the outcome or preview of a branch merge.
type MergeKind string

const (
	MergeKindFastForward MergeKind = "fast_forward"
	MergeKindMergeCommit MergeKind = "merge_commit"
	MergeKindUpToDate    MergeKind = "up_to_date"
	MergeKindConflicts   MergeKind = "conflicts"
)

// MergePreviewResult describes what merging a branch would produce without modifying the worktree.
type MergePreviewResult struct {
	Kind      MergeKind `json:"kind"`
	Conflicts []string  `json:"conflicts"`
}

// MergeResult describes the completed or conflicted outcome of MergeBranch.
type MergeResult struct {
	Kind      MergeKind `json:"kind"`
	CommitSHA string    `json:"commit_sha,omitempty"`
	Conflicts []string  `json:"conflicts"`
}

// MergePreview predicts merge outcome and conflict paths without touching index or worktree.
func (c *GitClient) MergePreview(ctx context.Context, repoPath, branch string) (MergePreviewResult, error) {
	if strings.TrimSpace(branch) == "" {
		return MergePreviewResult{}, domain.NewProtocolError(errcodes.GitRefNoName, "branch name cannot be empty")
	}

	// Check if branch is already an ancestor of HEAD -> up to date.
	upRes, err := c.RunRead(ctx, repoPath, "merge-base", "--is-ancestor", branch, "HEAD")
	if err == nil && upRes.ExitCode == 0 {
		return MergePreviewResult{Kind: MergeKindUpToDate, Conflicts: []string{}}, nil
	}

	// Check if HEAD is ancestor of branch -> fast-forward.
	ffRes, err := c.RunRead(ctx, repoPath, "merge-base", "--is-ancestor", "HEAD", branch)
	if err == nil && ffRes.ExitCode == 0 {
		return MergePreviewResult{Kind: MergeKindFastForward, Conflicts: []string{}}, nil
	}

	mtRes, err := c.RunRead(ctx, repoPath, "merge-tree", "--write-tree", "--name-only", "--no-messages", "HEAD", branch)
	if err != nil {
		return MergePreviewResult{}, ClassifyGitError("merge-tree", mtRes, err)
	}
	if mtRes.ExitCode == 0 {
		return MergePreviewResult{Kind: MergeKindMergeCommit, Conflicts: []string{}}, nil
	}
	if mtRes.ExitCode == 1 {
		conflicts := parseMergeTreeWriteTreeConflicts(string(mtRes.Stdout))
		return MergePreviewResult{Kind: MergeKindConflicts, Conflicts: conflicts}, nil
	}

	// Fallback for Git 2.32..2.37 lacking `merge-tree --write-tree`.
	mbRes, mbErr := c.RunRead(ctx, repoPath, "merge-base", "HEAD", branch)
	if mbErr != nil || mbRes.ExitCode != 0 {
		return MergePreviewResult{}, ClassifyGitError("merge-base", mbRes, mbErr)
	}
	baseOID := strings.TrimSpace(string(mbRes.Stdout))
	legacyRes, legacyErr := c.RunRead(ctx, repoPath, "merge-tree", baseOID, "HEAD", branch)
	if legacyErr != nil || legacyRes.ExitCode != 0 {
		return MergePreviewResult{}, ClassifyGitError("merge-tree", legacyRes, legacyErr)
	}
	if strings.Contains(string(legacyRes.Stdout), "<<<<<<<") {
		return MergePreviewResult{Kind: MergeKindConflicts, Conflicts: []string{}}, nil
	}
	return MergePreviewResult{Kind: MergeKindMergeCommit, Conflicts: []string{}}, nil
}

func parseMergeTreeWriteTreeConflicts(stdout string) []string {
	lines := strings.Split(strings.ReplaceAll(stdout, "\r\n", "\n"), "\n")
	// Format: line 0 is tree OID, lines 1..N before blank line are conflicted paths.
	conflicts := []string{}
	for i := 1; i < len(lines); i++ {
		line := strings.TrimSpace(lines[i])
		if line == "" {
			break
		}
		conflicts = append(conflicts, line)
	}
	return conflicts
}

// MergeBranch merges branch into HEAD (`git merge [--no-ff] --no-edit <branch>`).
func (c *GitClient) MergeBranch(ctx context.Context, repoPath, branch string, noFF bool) (MergeResult, error) {
	if strings.TrimSpace(branch) == "" {
		return MergeResult{}, domain.NewProtocolError(errcodes.GitRefNoName, "branch name cannot be empty")
	}
	if c.IsMergeInProgress(ctx, repoPath) || IsRebaseInProgressDir(ctx, c, repoPath) {
		return MergeResult{}, domain.NewProtocolError(
			errcodes.GitMergeBlocked,
			"Finish the current Git operation before merging.",
		)
	}

	preHead, _ := c.headSHA(ctx, repoPath)
	upRes, upErr := c.RunRead(ctx, repoPath, "merge-base", "--is-ancestor", branch, "HEAD")
	alreadyUpToDate := upErr == nil && upRes.ExitCode == 0

	args := []string{"merge", "--no-edit"}
	if noFF {
		args = append(args, "--no-ff")
	}
	args = append(args, branch)

	res, err := c.RunWrite(ctx, repoPath, args...)
	if err != nil {
		return MergeResult{}, ClassifyGitError("merge", res, err)
	}
	if res.ExitCode != 0 {
		if err := c.rollbackSigningFailure(ctx, repoPath, "merge", res); err != nil {
			return MergeResult{}, err
		}
		if c.IsMergeInProgress(ctx, repoPath) {
			files, listErr := c.ListConflicts(ctx, repoPath)
			if listErr != nil {
				return MergeResult{}, listErr
			}
			paths := make([]string, 0, len(files))
			for _, f := range files {
				paths = append(paths, f.Path)
			}
			return MergeResult{Kind: MergeKindConflicts, Conflicts: paths}, nil
		}
		return MergeResult{}, ClassifyGitError("merge", res, err)
	}

	if alreadyUpToDate && !noFF {
		return MergeResult{Kind: MergeKindUpToDate, CommitSHA: preHead, Conflicts: []string{}}, nil
	}
	newHead, err := c.headSHA(ctx, repoPath)
	if err != nil {
		return MergeResult{}, err
	}
	kind := MergeKindMergeCommit
	if !noFF {
		// Check if HEAD has 1 parent (fast-forward) or 2+ parents (merge commit).
		pRes, pErr := c.RunRead(ctx, repoPath, "rev-list", "--parents", "-n", "1", newHead)
		if pErr == nil && pRes.ExitCode == 0 && len(strings.Fields(string(pRes.Stdout))) <= 2 {
			kind = MergeKindFastForward
		}
	}
	return MergeResult{Kind: kind, CommitSHA: newHead, Conflicts: []string{}}, nil
}

func IsRebaseInProgressDir(ctx context.Context, c *GitClient, repoPath string) bool {
	return c.IsRebaseInProgress(ctx, repoPath)
}
