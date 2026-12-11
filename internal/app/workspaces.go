package app

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"strings"
	"time"

	"github.com/google/uuid"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
	"github.com/Yangshifu1024/GitWave/internal/storage"
)

// ListWorkspaces returns summaries of all stored Workspaces ordered by updated_at DESC.
func (a *AppContext) ListWorkspaces(ctx context.Context) ([]domain.WorkspaceSummary, error) {
	return a.Workspaces.ListSummaries(ctx)
}

// GetWorkspace loads a Workspace and its attached repositories.
func (a *AppContext) GetWorkspace(ctx context.Context, id string) (*domain.Workspace, error) {
	ws, err := a.Workspaces.Get(ctx, id)
	if err != nil {
		return nil, err
	}
	if ws == nil {
		return nil, domain.NewProtocolErrorWith(
			errcodes.UsecaseWorkspaceNotFound,
			fmt.Sprintf("workspace not found: %s", id),
			domain.ErrorParam{Key: "id", Value: id},
		)
	}
	return ws, nil
}

// CreateWorkspace creates a new Workspace with a non-empty trimmed name.
func (a *AppContext) CreateWorkspace(ctx context.Context, name string) (domain.Workspace, error) {
	trimmed := strings.TrimSpace(name)
	if trimmed == "" {
		return domain.Workspace{}, domain.NewProtocolError(
			errcodes.UsecaseWorkspaceNameEmpty,
			"workspace name cannot be empty",
		)
	}
	now := time.Now().Unix()
	ws := domain.Workspace{
		ID:        uuid.NewString(),
		Name:      trimmed,
		Repos:     []domain.RepoRef{},
		Settings:  domain.DefaultWorkspaceSettings(),
		CreatedAt: now,
		UpdatedAt: now,
	}
	if err := a.Workspaces.Create(ctx, ws); err != nil {
		return domain.Workspace{}, err
	}
	return ws, nil
}

// RenameWorkspace updates a Workspace's display name after validating it is non-empty.
func (a *AppContext) RenameWorkspace(ctx context.Context, id, newName string) (domain.RenamedWorkspace, error) {
	trimmed := strings.TrimSpace(newName)
	if trimmed == "" {
		return domain.RenamedWorkspace{}, domain.NewProtocolError(
			errcodes.UsecaseWorkspaceNameEmpty,
			"workspace name cannot be empty",
		)
	}
	updatedAt, err := a.Workspaces.Rename(ctx, id, trimmed)
	if err != nil {
		return domain.RenamedWorkspace{}, err
	}
	return domain.RenamedWorkspace{
		ID:        id,
		Name:      trimmed,
		UpdatedAt: updatedAt,
	}, nil
}

// DeleteWorkspace removes a Workspace and cascades to its RepoRef rows.
func (a *AppContext) DeleteWorkspace(ctx context.Context, id string) error {
	return a.Workspaces.Delete(ctx, id)
}

// SetActiveRepo sets the active repository ID on a Workspace.
func (a *AppContext) SetActiveRepo(ctx context.Context, workspaceID string, repoID *string) error {
	if repoID != nil && *repoID != "" {
		if _, err := a.Workspaces.RepoPath(ctx, workspaceID, *repoID); err != nil {
			return err
		}
	}
	return a.Workspaces.SetActiveRepo(ctx, workspaceID, repoID)
}

// UpdateWorkspaceSettings updates shared settings on a Workspace.
func (a *AppContext) UpdateWorkspaceSettings(ctx context.Context, id string, settings domain.WorkspaceSettings) error {
	if settings.AIFailover == nil {
		settings.AIFailover = []domain.AIProviderConfig{}
	}
	return a.Workspaces.UpdateSettings(ctx, id, settings)
}

type workspaceTransferEnvelope struct {
	Version   int              `json:"version"`
	Workspace domain.Workspace `json:"workspace"`
}

const currentTransferVersion = 1

// ExportWorkspaceFile atomically exports a Workspace to destPath.
func (a *AppContext) ExportWorkspaceFile(ctx context.Context, workspaceID, destPath string) error {
	ws, err := a.GetWorkspace(ctx, workspaceID)
	if err != nil {
		return err
	}
	payloadBytes, err := json.MarshalIndent(workspaceTransferEnvelope{
		Version:   currentTransferVersion,
		Workspace: *ws,
	}, "", "  ")
	if err != nil {
		return domain.NewUnknownError(errcodes.UsecaseTransferSerializeFailed, err.Error()).WithCause(err)
	}

	exp, err := storage.PrepareWorkspaceExport(destPath, storage.WorkspaceExportFiles())
	if err != nil {
		return domain.NewProtocolError(errcodes.UsecaseTransferWriteFailed, err.Error()).WithCause(err)
	}
	if err := exp.Publish(string(payloadBytes) + "\n"); err != nil {
		return domain.NewUnknownError(errcodes.UsecaseTransferWriteFailed, err.Error()).WithCause(err)
	}
	return nil
}

// ImportWorkspaceFile imports a Workspace from a transfer JSON file with fresh IDs.
func (a *AppContext) ImportWorkspaceFile(ctx context.Context, srcPath string) (domain.Workspace, error) {
	raw, err := os.ReadFile(srcPath)
	if err != nil {
		return domain.Workspace{}, domain.NewProtocolError(errcodes.UsecaseTransferReadFailed, err.Error()).WithCause(err)
	}
	var env workspaceTransferEnvelope
	if err := json.Unmarshal(raw, &env); err != nil {
		return domain.Workspace{}, domain.NewProtocolError(errcodes.UsecaseTransferInvalid, err.Error()).WithCause(err)
	}
	if env.Version != currentTransferVersion {
		return domain.Workspace{}, domain.NewProtocolError(
			errcodes.UsecaseTransferVersionUnsupported,
			fmt.Sprintf("unsupported transfer version %d", env.Version),
		)
	}
	name := strings.TrimSpace(env.Workspace.Name)
	if name == "" {
		return domain.Workspace{}, domain.NewProtocolError(errcodes.UsecaseTransferInvalid, "workspace name is empty")
	}

	now := time.Now().Unix()
	newWS := domain.Workspace{
		ID:        uuid.NewString(),
		Name:      name,
		Repos:     []domain.RepoRef{},
		Settings:  env.Workspace.Settings,
		CreatedAt: now,
		UpdatedAt: now,
	}
	if newWS.Settings.AIFailover == nil {
		newWS.Settings.AIFailover = []domain.AIProviderConfig{}
	}
	if err := a.Workspaces.Create(ctx, newWS); err != nil {
		return domain.Workspace{}, err
	}

	for _, r := range env.Workspace.Repos {
		newRepo := domain.RepoRef{
			ID:               uuid.NewString(),
			WorkspaceID:      newWS.ID,
			Path:             r.Path,
			Nickname:         r.Nickname,
			SettingsOverride: r.SettingsOverride,
			Status:           domain.RepoStatusActive,
			AddedAt:          now,
		}
		if err := a.Workspaces.AddRepo(ctx, newRepo); err != nil {
			return domain.Workspace{}, err
		}
	}

	loaded, err := a.Workspaces.Get(ctx, newWS.ID)
	if err != nil || loaded == nil {
		return domain.Workspace{}, domain.NewUnknownError(errcodes.UsecaseTransferWorkspaceVanished, "imported workspace vanished")
	}
	return *loaded, nil
}
