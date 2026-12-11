package app

import (
	"context"
	"fmt"
	"os"
	"path/filepath"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
	"github.com/Yangshifu1024/GitWave/internal/infra/githubpr"
)

func (a *AppContext) ListWorktrees(ctx context.Context, workspaceID, repoID string) ([]domain.WorktreeInfo, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListWorktrees(ctx, repo.Path)
}

func (a *AppContext) AddWorktree(ctx context.Context, workspaceID, repoID, wtPath, branch string, createBranch bool) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.AddWorktree(ctx, repo.Path, wtPath, branch, createBranch)
	})
}

func (a *AppContext) RemoveWorktree(ctx context.Context, workspaceID, repoID, nameOrPath string, force bool) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.RemoveWorktree(ctx, repo.Path, nameOrPath, force)
	})
}

func (a *AppContext) ListSubmodules(ctx context.Context, workspaceID, repoID string) ([]gitcli.SubmoduleInfo, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListSubmodules(ctx, repo.Path)
}

func (a *AppContext) InitSubmodule(ctx context.Context, workspaceID, repoID, name string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.InitSubmodule(ctx, repo.Path, name)
	})
}

func (a *AppContext) UpdateSubmodule(ctx context.Context, workspaceID, repoID, name string, recursive bool) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.UpdateSubmodule(ctx, repo.Path, name, recursive)
	})
}

func (a *AppContext) AddSubmodule(ctx context.Context, workspaceID, repoID, remoteURL, relPath, branch string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.AddSubmodule(ctx, repo.Path, remoteURL, relPath, branch)
	})
}

func (a *AppContext) DeinitSubmodule(ctx context.Context, workspaceID, repoID, name string, force bool) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.DeinitSubmodule(ctx, repo.Path, name, force)
	})
}

func (a *AppContext) GetLfsStatus(ctx context.Context, workspaceID, repoID string) (domain.LfsStatus, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return domain.LfsStatus{}, err
	}
	return a.Git.LfsStatus(ctx, repo.Path)
}

func (a *AppContext) LfsInstall(ctx context.Context, workspaceID, repoID string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.LfsInstall(ctx, repo.Path)
	})
}

func (a *AppContext) LfsTrack(ctx context.Context, workspaceID, repoID, pattern string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.LfsTrack(ctx, repo.Path, pattern)
	})
}

func (a *AppContext) LfsUntrack(ctx context.Context, workspaceID, repoID, pattern string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.LfsUntrack(ctx, repo.Path, pattern)
	})
}

func (a *AppContext) ReadGitignore(ctx context.Context, workspaceID, repoID string) (string, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	workdir, err := a.Git.Workdir(ctx, repo.Path)
	if err != nil {
		return "", err
	}
	data, readErr := os.ReadFile(filepath.Join(workdir, ".gitignore"))
	if readErr != nil {
		if os.IsNotExist(readErr) {
			return "", nil
		}
		return "", domain.NewUnknownError(errcodes.UsecaseGitignoreReadFailed, readErr.Error()).WithCause(readErr)
	}
	return string(data), nil
}

func (a *AppContext) WriteGitignore(ctx context.Context, workspaceID, repoID, content string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	workdir, err := a.Git.Workdir(ctx, repo.Path)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		if writeErr := os.WriteFile(filepath.Join(workdir, ".gitignore"), []byte(content), 0o644); writeErr != nil {
			return domain.NewUnknownError(errcodes.UsecaseGitignoreWriteFailed, writeErr.Error()).WithCause(writeErr)
		}
		return nil
	})
}

func (a *AppContext) ListHooks(ctx context.Context, workspaceID, repoID string) ([]domain.HookInfo, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return nil, err
	}
	return a.Git.ListHooks(ctx, repo.Path)
}

func (a *AppContext) ReadHook(ctx context.Context, workspaceID, repoID, name string) (string, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	return a.Git.ReadHook(ctx, repo.Path, name)
}

func (a *AppContext) WriteHook(ctx context.Context, workspaceID, repoID, name, content string) error {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return err
	}
	return a.runWithWatcherSuppressed(func() error {
		return a.Git.WriteHook(ctx, repo.Path, name, content)
	})
}

// GetGitHubPRTarget resolves the GitHub remote owner/repo and base/head branches for repoID.
func (a *AppContext) GetGitHubPRTarget(ctx context.Context, workspaceID, repoID string) (githubpr.PRTarget, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return githubpr.PRTarget{}, err
	}
	remotes, err := a.Git.ListRemoteDetails(ctx, repo.Path)
	if err != nil {
		return githubpr.PRTarget{}, err
	}
	var host, owner, repoName string
	found := false
	for _, r := range remotes {
		if r.Name == "origin" {
			if h, o, rn, ok := githubpr.ParseRemoteURL(r.URL); ok {
				host, owner, repoName, found = h, o, rn, true
				break
			}
		}
	}
	if !found {
		for _, r := range remotes {
			if h, o, rn, ok := githubpr.ParseRemoteURL(r.URL); ok {
				host, owner, repoName, found = h, o, rn, true
				break
			}
		}
	}
	if !found {
		return githubpr.PRTarget{}, domain.NewProtocolError(errcodes.GitHubOrigin, "no GitHub remote found")
	}

	wc, err := a.Git.Status(ctx, repo.Path, repo.ID)
	if err != nil {
		return githubpr.PRTarget{}, err
	}
	if wc.Branch == "(detached)" || wc.Branch == "(unborn)" || wc.Branch == "" {
		return githubpr.PRTarget{}, domain.NewProtocolError(errcodes.GitHubDetached, "check out a branch before creating a PR")
	}
	base := a.Git.PRBaseBranch(ctx, repo.Path)
	if base == "" {
		base = "main"
	}
	return githubpr.PRTarget{
		Host:       host,
		Owner:      owner,
		Repo:       repoName,
		BaseBranch: base,
		HeadBranch: wc.Branch,
	}, nil
}

// CreateGitHubPR publishes a PR via `gh` CLI or returns the pre-filled compare URL as fallback.
func (a *AppContext) CreateGitHubPR(ctx context.Context, workspaceID, repoID, base, head, title, body string, draft, useBrowserFallback bool) (string, error) {
	_, repo, err := a.resolveRepo(ctx, workspaceID, repoID)
	if err != nil {
		return "", err
	}
	urlStr, err := githubpr.CreatePRWithGH(ctx, a.Git.Runner(), repo.Path, base, head, title, body, draft)
	if err == nil {
		return urlStr, nil
	}
	if !useBrowserFallback {
		return "", err
	}
	target, tErr := a.GetGitHubPRTarget(ctx, workspaceID, repoID)
	if tErr != nil {
		return "", fmt.Errorf("%w (fallback failed: %w)", err, tErr)
	}
	target.BaseBranch = base
	target.HeadBranch = head
	compare := githubpr.CompareURL(target, title, body)
	if openErr := a.ExtTools.OpenURL(compare); openErr != nil {
		return "", openErr
	}
	return compare, nil
}
