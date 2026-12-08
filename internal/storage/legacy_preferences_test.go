package storage

import (
	"context"
	"database/sql"
	"encoding/json"
	"path/filepath"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func TestImportsLegacyDefaultsAndSelectionsWithoutReplacingSavedValues(t *testing.T) {
	dir := t.TempDir()
	statePath := filepath.Join(dir, "state.db")

	wsDB, err := OpenAt(statePath)
	if err != nil {
		t.Fatalf("OpenAt: %v", err)
	}
	defer func() { _ = wsDB.Close() }()

	workspaces := NewSQLiteWorkspaceRepo(wsDB)
	settings, err := OpenAppSettingsAt(statePath)
	if err != nil {
		t.Fatalf("OpenAppSettingsAt: %v", err)
	}
	defer func() { _ = settings.Close() }()

	ctx := context.Background()
	if err := workspaces.Create(ctx, domain.Workspace{
		ID:        "waves",
		Name:      "Waves",
		Repos:     []domain.RepoRef{},
		Settings:  domain.DefaultWorkspaceSettings(),
		CreatedAt: 1,
		UpdatedAt: 1,
	}); err != nil {
		t.Fatalf("Create ws: %v", err)
	}
	if err := workspaces.AddRepo(ctx, domain.RepoRef{
		ID:          "example",
		WorkspaceID: "waves",
		Path:        "example",
		Status:      domain.RepoStatusActive,
		AddedAt:     1,
	}); err != nil {
		t.Fatalf("AddRepo: %v", err)
	}
	if err := settings.Set(ctx, domain.AppearanceKey, `"dark"`); err != nil {
		t.Fatalf("Set theme: %v", err)
	}

	legacyPath := filepath.Join(dir, "layout-gpui.db")
	legacyDB, err := sql.Open("sqlite", legacyPath)
	if err != nil {
		t.Fatalf("open legacy: %v", err)
	}
	if _, err := legacyDB.Exec(`
		CREATE TABLE splits (name TEXT, ratio REAL);
		INSERT INTO splits VALUES ('navigator', 90);
		CREATE TABLE appearance (name TEXT, value TEXT);
		INSERT INTO appearance VALUES ('gitwave-theme', 'light'),
			('gitwave-font-mono-size', ' 26 ');
		CREATE TABLE workspace_selection (singleton INTEGER, workspace TEXT);
		INSERT INTO workspace_selection VALUES (1, 'waves');
		CREATE TABLE workspace_history (workspace TEXT, repo TEXT, visit INTEGER);
		INSERT INTO workspace_history VALUES ('waves', 'example', 1);
	`); err != nil {
		_ = legacyDB.Close()
		t.Fatalf("seed legacy db: %v", err)
	}
	_ = legacyDB.Close()

	if err := seedLegacyFromFile(ctx, settings, workspaces, ActiveWorkspaceKey, legacyPath, false); err != nil {
		t.Fatalf("seedLegacyFromFile: %v", err)
	}

	mustGet := func(key string) string {
		t.Helper()
		val, ok, err := settings.Get(ctx, key)
		if err != nil || !ok {
			t.Fatalf("Get(%q) = (%q, %v, %v)", key, val, ok, err)
		}
		return val
	}

	if got := mustGet(domain.AppearanceKey); got != `"dark"` {
		t.Fatalf("appearance = %s, want \"dark\"", got)
	}
	if got := mustGet(domain.FontMonoSize.Key()); got != `"20"` {
		t.Fatalf("mono size = %s, want \"20\"", got)
	}
	if got := mustGet(ActiveWorkspaceKey); got != `"waves"` {
		t.Fatalf("active ws = %s, want \"waves\"", got)
	}
	if got := mustGet(importedLegacyKey); got != "true" {
		t.Fatalf("imported = %s, want true", got)
	}
	if got := mustGet(importedLegacyAppearanceKey); got != "true" {
		t.Fatalf("imported appearance = %s, want true", got)
	}

	var ratios domain.LayoutRatios
	if err := json.Unmarshal([]byte(mustGet(domain.LayoutKey)), &ratios); err != nil {
		t.Fatalf("unmarshal layout: %v", err)
	}
	if got := ratios.Get(domain.DividerNavigator); got != 0.32 {
		t.Fatalf("navigator ratio = %v, want 0.32", got)
	}
	ws, err := workspaces.Get(ctx, "waves")
	if err != nil || ws == nil || ws.LastActiveRepoID == nil || *ws.LastActiveRepoID != "example" {
		t.Fatalf("expected last_active_repo_id=example, got %+v (err=%v)", ws, err)
	}
}

func TestProfileFromEnv(t *testing.T) {
	t.Setenv("GITWAVE_PROFILE", "dev")
	if got := ProfileFromEnv(); got != ProfileDev {
		t.Fatalf("got %v, want ProfileDev", got)
	}
	t.Setenv("GITWAVE_PROFILE", "preview")
	if got := ProfileFromEnv(); got != ProfilePreview {
		t.Fatalf("got %v, want ProfilePreview", got)
	}
	t.Setenv("GITWAVE_PROFILE", "")
	if got := ProfileFromEnv(); got != ProfileStable {
		t.Fatalf("got %v, want ProfileStable", got)
	}
}
