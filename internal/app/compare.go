package app

import (
	"context"
	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
)

func (a *AppContext) CompareRefs(ctx context.Context, workspaceID, repoID, base, target string, threeDot bool) (gitcli.RefComparison, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.RefComparison{}, err
	}
	return a.Git.CompareRefs(ctx, repo.Path, base, target, threeDot)
}

func (a *AppContext) ComparisonPatch(ctx context.Context, workspaceID, repoID, base, target string, file domain.FileSummary) (gitcli.DiffPreview, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.DiffPreview{}, err
	}
	return a.Git.ComparisonPatch(ctx, repo.Path, base, target, file)
}

func (a *AppContext) FileHistory(ctx context.Context, workspaceID, repoID, path, head string, offset int) (gitcli.FileHistoryPage, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return gitcli.FileHistoryPage{}, err
	}
	return a.Git.FileHistory(ctx, repo.Path, path, head, offset)
}
