package app

import (
	"context"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
)

// GetCommitLog fetches up to max commits with graph lane indices assigned.
func (a *AppContext) GetCommitLog(ctx context.Context, workspaceID, repoID string, max int, filter string) ([]domain.CommitSummary, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.CommitLog(ctx, repoPath, max, filter)
}

// GetCommitPage fetches a cursor-paginated page of commits.
func (a *AppContext) GetCommitPage(ctx context.Context, workspaceID, repoID string, opts gitcli.HistoryPageOptions) (domain.CommitPage, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return domain.CommitPage{}, err
	}
	return a.Git.CommitLogPage(ctx, repoPath, opts)
}

// VerifyCommitSignature checks the signature on one selected commit.
func (a *AppContext) VerifyCommitSignature(ctx context.Context, workspaceID, repoID, sha string) (*domain.CommitSignature, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.VerifyCommitSignature(ctx, repoPath, sha)
}

// GetCommitDetails loads full commit message and file change summaries for sha.
func (a *AppContext) GetCommitDetails(ctx context.Context, workspaceID, repoID, sha string) (domain.CommitDetails, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return domain.CommitDetails{}, err
	}
	return a.Git.CommitDetails(ctx, repoPath, sha)
}

// GetWorkdirDiff computes the unstaged workdir-to-index diff summary.
func (a *AppContext) GetWorkdirDiff(ctx context.Context, workspaceID, repoID string) (gitcli.DiffSummary, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.DiffSummary{}, err
	}
	return a.Git.DiffWorkdirToIndex(ctx, repoPath)
}

// GetStagedDiff computes the staged index-to-HEAD diff summary.
func (a *AppContext) GetStagedDiff(ctx context.Context, workspaceID, repoID string) (gitcli.DiffSummary, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.DiffSummary{}, err
	}
	return a.Git.DiffIndexToHead(ctx, repoPath)
}

// GetCommitDiff computes the commit-vs-parent diff summary for sha.
func (a *AppContext) GetCommitDiff(ctx context.Context, workspaceID, repoID, sha string) (gitcli.DiffSummary, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.DiffSummary{}, err
	}
	return a.Git.DiffCommitVsParent(ctx, repoPath, sha)
}

// GetFileDiff diffs two commits fromOID -> toOID.
func (a *AppContext) GetFileDiff(ctx context.Context, workspaceID, repoID, fromOID, toOID string) ([]domain.FileDiff, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.DiffPaths(ctx, repoPath, fromOID, toOID)
}

// GetDiffPreview loads a bounded diff preview (or metadata list when opts.Path == nil).
func (a *AppContext) GetDiffPreview(ctx context.Context, workspaceID, repoID string, opts gitcli.PreviewOptions) (gitcli.DiffPreview, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.DiffPreview{}, err
	}
	return a.Git.Preview(ctx, repoPath, opts)
}

// ReadBlobAt reads a blob at `<rev>:<relPath>` (e.g. for Image Diff or full context).
func (a *AppContext) ReadBlobAt(ctx context.Context, workspaceID, repoID, rev, relPath string, maxBytes int64) ([]byte, bool, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, false, err
	}
	return a.Git.ReadFileAt(ctx, repoPath, rev, relPath, maxBytes)
}

// GetBlame returns line-by-line blame metadata for relPath.
func (a *AppContext) GetBlame(ctx context.Context, workspaceID, repoID, relPath string) ([]domain.BlameLine, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.BlameFile(ctx, repoPath, relPath)
}

// GetHealth computes repository object storage health, stale branches, and large blobs.
func (a *AppContext) GetHealth(ctx context.Context, workspaceID, repoID string, staleDays int) (gitcli.HealthReport, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.HealthReport{}, err
	}
	return a.Git.CollectHealth(ctx, repoPath, staleDays)
}
