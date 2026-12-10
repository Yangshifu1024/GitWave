package storage

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// ActiveWorkspaceKey is the app_settings key tracking the selected workspace ID.
const ActiveWorkspaceKey = "nsh.active_workspace"

// Profile selects the isolated database directory for Stable, Preview, or Dev runs.
type Profile int

const (
	ProfileStable Profile = iota
	ProfilePreview
	ProfileDev
)

// ProfileFromEnv resolves the active Profile from GITWAVE_PROFILE ("dev", "preview", or default stable).
func ProfileFromEnv() Profile {
	switch strings.ToLower(strings.TrimSpace(os.Getenv("GITWAVE_PROFILE"))) {
	case "dev":
		return ProfileDev
	case "preview":
		return ProfilePreview
	default:
		return ProfileStable
	}
}

// Directory returns the profile's root data directory, or ("", false) if unavailable.
func (p Profile) Directory() (string, bool) {
	switch p {
	case ProfileStable:
		base, ok := resolveDataDir()
		if !ok {
			return "", false
		}
		return filepath.Join(base, "GitWave"), true
	case ProfilePreview:
		base, ok := resolveLocalDataDir()
		if !ok {
			return "", false
		}
		return filepath.Join(base, "GitWave-NSH-Preview"), true
	case ProfileDev:
		base, ok := resolveLocalDataDir()
		if !ok {
			return "", false
		}
		return filepath.Join(base, "GitWave-Dev"), true
	default:
		return "", false
	}
}

// ProfileStorage bundles two connections sharing one protected state database.
type ProfileStorage struct {
	Repositories *SQLiteWorkspaceRepo
	Settings     *SQLiteAppSettingsRepo
}

// Close closes both underlying database handles.
func (p *ProfileStorage) Close() error {
	if p == nil {
		return nil
	}
	var firstErr error
	if p.Repositories != nil {
		if err := p.Repositories.Close(); err != nil && firstErr == nil {
			firstErr = err
		}
	}
	if p.Settings != nil {
		if err := p.Settings.Close(); err != nil && firstErr == nil {
			firstErr = err
		}
	}
	return firstErr
}

// OpenProfile opens the protected state.db for profile.
func OpenProfile(profile Profile) (*ProfileStorage, error) {
	return OpenProfileContext(context.Background(), profile)
}

// OpenProfileContext opens both connections for profile using ctx.
// A nil context is equivalent to context.Background().
func OpenProfileContext(ctx context.Context, profile Profile) (*ProfileStorage, error) {
	ctx = contextOrBackground(ctx)
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	dir, ok := profile.Directory()
	if !ok {
		return nil, domain.NewPermissionError(
			errcodes.PersistDataDirResolve,
			"Could not locate the GitWave data directory",
		)
	}
	database := filepath.Join(dir, "state.db")

	var siblingDir string
	switch profile {
	case ProfileStable:
		siblingDir, _ = ProfilePreview.Directory()
	case ProfilePreview:
		siblingDir, _ = ProfileStable.Directory()
	}

	var otherFiles []string
	for _, p := range WorkspaceExportFiles() {
		if p != database {
			otherFiles = append(otherFiles, p)
		}
	}
	if err := PreparePrivateDatabase(database, siblingDir, otherFiles); err != nil {
		return nil, domain.NewPermissionErrorWith(
			errcodes.PersistDataDirCreate,
			fmt.Sprintf("Create %s: %v", dir, err),
			domain.ErrorParam{Key: "dir", Value: dir},
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}

	wsDB, err := OpenAtContext(ctx, database)
	if err != nil {
		return nil, err
	}
	repositories := NewSQLiteWorkspaceRepo(wsDB)
	settingsDB, err := OpenAtContext(ctx, database)
	if err != nil {
		_ = repositories.Close()
		return nil, err
	}

	return &ProfileStorage{
		Repositories: repositories,
		Settings:     NewSQLiteAppSettingsRepo(settingsDB),
	}, nil
}

// WorkspaceExportFiles returns all protected database paths that workspace exports must never overwrite.
func WorkspaceExportFiles() []string {
	var files []string
	for _, p := range []Profile{ProfileStable, ProfilePreview, ProfileDev} {
		if dir, ok := p.Directory(); ok {
			files = append(files, filepath.Join(dir, "state.db"))
		}
	}
	return files
}
