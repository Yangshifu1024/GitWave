package app

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/google/uuid"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/gitcli"
)

// InitRepo initializes a new local Git repository and attaches it to workspaceID.
func (a *AppContext) InitRepo(ctx context.Context, workspaceID, path string) (domain.RepoRef, error) {
	if _, err := a.GetWorkspace(ctx, workspaceID); err != nil {
		return domain.RepoRef{}, err
	}
	if err := a.Git.InitRepo(ctx, path); err != nil {
		return domain.RepoRef{}, err
	}
	added, err := a.AddLocalRepos(ctx, workspaceID, []string{path})
	if err != nil || len(added) == 0 {
		return domain.RepoRef{}, err
	}
	return added[0], nil
}

// AddLocalRepos validates local Git repositories, deduplicates against existing workspace entries, and persists them.
func (a *AppContext) AddLocalRepos(ctx context.Context, workspaceID string, paths []string) ([]domain.RepoRef, error) {
	ws, err := a.GetWorkspace(ctx, workspaceID)
	if err != nil {
		return nil, err
	}

	existingByPath := make(map[string]bool, len(ws.Repos))
	for _, r := range ws.Repos {
		existingByPath[canonicalRepoPath(r.Path)] = true
	}

	var added []domain.RepoRef
	now := time.Now().Unix()
	for _, p := range paths {
		clean := canonicalRepoPath(p)
		if existingByPath[clean] {
			continue
		}
		if _, err := a.Git.GitDir(ctx, clean); err != nil {
			return nil, domain.NewProtocolErrorWith(
				errcodes.UsecaseRepoOpenFailed,
				err.Error(),
				domain.ErrorParam{Key: "path", Value: p},
				domain.ErrorParam{Key: "error", Value: err.Error()},
			).WithCause(err)
		}

		repo := domain.RepoRef{
			ID:          uuid.NewString(),
			WorkspaceID: workspaceID,
			Path:        clean,
			Status:      domain.RepoStatusActive,
			AddedAt:     now,
		}
		if err := a.Workspaces.AddRepo(ctx, repo); err != nil {
			return nil, err
		}
		existingByPath[clean] = true
		added = append(added, repo)
	}

	if len(added) > 0 && (ws.LastActiveRepoID == nil || *ws.LastActiveRepoID == "") {
		firstID := added[0].ID
		_ = a.Workspaces.SetActiveRepo(ctx, workspaceID, &firstID)
	}
	if added == nil {
		return []domain.RepoRef{}, nil
	}
	return added, nil
}

// RemoveRepo removes a repository reference from a workspace and closes its cached Git pool.
func (a *AppContext) RemoveRepo(ctx context.Context, workspaceID, repoID string) error {
	repoPath, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID)
	if err == nil && a.Git != nil && a.Git.CatFile() != nil {
		a.Git.CatFile().CloseRepo(repoPath)
	}
	return a.Workspaces.RemoveRepo(ctx, workspaceID, repoID)
}

// RelinkRepo updates the local path of a missing repository after verifying it is a valid Git tree.
func (a *AppContext) RelinkRepo(ctx context.Context, workspaceID, repoID, newPath string) error {
	if _, err := a.Workspaces.RepoPath(ctx, workspaceID, repoID); err != nil {
		return err
	}
	clean := canonicalRepoPath(newPath)
	if _, err := a.Git.GitDir(ctx, clean); err != nil {
		return domain.NewProtocolErrorWith(
			errcodes.UsecaseRepoOpenFailed,
			err.Error(),
			domain.ErrorParam{Key: "path", Value: newPath},
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	return a.Workspaces.RelinkRepo(ctx, workspaceID, repoID, clean)
}

// MarkRepoMissing marks a repo as missing in storage.
func (a *AppContext) MarkRepoMissing(ctx context.Context, workspaceID, repoID string) error {
	return a.Workspaces.MarkRepoMissing(ctx, workspaceID, repoID)
}

// ReorderRepos persists the sidebar repository order for workspaceID.
func (a *AppContext) ReorderRepos(ctx context.Context, workspaceID string, orderedIDs []string) error {
	return a.Workspaces.ReorderRepos(ctx, workspaceID, orderedIDs)
}

// UpdateRepoNickname updates or clears the optional nickname for a repository in a workspace.
func (a *AppContext) UpdateRepoNickname(ctx context.Context, workspaceID, repoID string, nickname *string) error {
	return a.Workspaces.UpdateRepoNickname(ctx, workspaceID, repoID, nickname)
}

// SetRepoOffline toggles per-repo AI offline mode override.
func (a *AppContext) SetRepoOffline(ctx context.Context, workspaceID, repoID string, offline bool) error {
	return a.Workspaces.SetRepoOffline(ctx, workspaceID, repoID, offline)
}

// CloneRepoStaged clones remoteURL atomically to destDir and attaches it to workspaceID.
func (a *AppContext) CloneRepoStaged(ctx context.Context, workspaceID, remoteURL, destDir string, opts gitcli.CloneOptions) (domain.RepoRef, error) {
	if _, err := a.GetWorkspace(ctx, workspaceID); err != nil {
		return domain.RepoRef{}, err
	}
	if err := a.Git.CloneRepoStaged(ctx, remoteURL, destDir, opts); err != nil {
		return domain.RepoRef{}, err
	}
	added, err := a.AddLocalRepos(ctx, workspaceID, []string{destDir})
	if err != nil {
		return domain.RepoRef{}, err
	}
	if len(added) == 0 {
		ws, _ := a.GetWorkspace(ctx, workspaceID)
		clean := canonicalRepoPath(destDir)
		for _, r := range ws.Repos {
			if canonicalRepoPath(r.Path) == clean {
				return r, nil
			}
		}
	}
	return added[0], nil
}

// DetectMissingRepos checks each repo in workspaceID on disk and marks missing paths accordingly.
func (a *AppContext) DetectMissingRepos(ctx context.Context, workspaceID string) ([]domain.RepoRef, error) {
	ws, err := a.GetWorkspace(ctx, workspaceID)
	if err != nil {
		return nil, err
	}
	for i := range ws.Repos {
		r := &ws.Repos[i]
		info, statErr := os.Stat(r.Path)
		valid := statErr == nil && info.IsDir()
		if valid {
			if _, gitErr := a.Git.GitDir(ctx, r.Path); gitErr != nil {
				valid = false
			}
		}
		if !valid && r.Status == domain.RepoStatusActive {
			_ = a.Workspaces.MarkRepoMissing(ctx, workspaceID, r.ID)
			r.Status = domain.RepoStatusMissing
		}
	}
	return ws.Repos, nil
}

func canonicalRepoPath(p string) string {
	clean := filepath.Clean(strings.TrimSpace(p))
	if abs, err := filepath.Abs(clean); err == nil {
		clean = abs
	}
	if eval, err := filepath.EvalSymlinks(clean); err == nil {
		clean = eval
	}
	return clean
}
