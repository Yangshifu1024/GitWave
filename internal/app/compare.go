package app

import (
	"context"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
)

func (a *AppContext) CompareRefs(ctx context.Context, workspaceID, repoID, base, target string, threeDot bool) (gitcli.RefComparison, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.RefComparison{}, err
	}
	return a.Git.CompareRefs(ctx, repoPath, base, target, threeDot)
}

func (a *AppContext) ComparisonPatch(ctx context.Context, workspaceID, repoID, base, target string, file domain.FileSummary) (gitcli.DiffPreview, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.DiffPreview{}, err
	}
	return a.Git.ComparisonPatch(ctx, repoPath, base, target, file)
}

func (a *AppContext) FileHistory(ctx context.Context, workspaceID, repoID, path, head string, offset int) (gitcli.FileHistoryPage, error) {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.FileHistoryPage{}, err
	}
	return a.Git.FileHistory(ctx, repoPath, path, head, offset)
}
