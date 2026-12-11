package storage

import (
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

func freshWorkspaceRepo(t *testing.T) *SQLiteWorkspaceRepo {
	t.Helper()
	db, err := OpenInMemory()
	if err != nil {
		t.Fatalf("OpenInMemory: %v", err)
	}
	t.Cleanup(func() { _ = db.Close() })
	return NewSQLiteWorkspaceRepo(db)
}

func sampleWS(id, name string) domain.Workspace {
	return domain.Workspace{
		ID:        id,
		Name:      name,
		Repos:     []domain.RepoRef{},
		Settings:  domain.DefaultWorkspaceSettings(),
		CreatedAt: 1000,
		UpdatedAt: 1000,
	}
}

func sampleRepo(wsID, id, path string) domain.RepoRef {
	return domain.RepoRef{
		ID:          id,
		WorkspaceID: wsID,
		Path:        path,
		Status:      domain.RepoStatusActive,
		AddedAt:     1000,
	}
}

func assertAppErrCategory(t *testing.T, err error, want string) {
	t.Helper()
	if err == nil {
		t.Fatalf("expected error with category %q, got nil", want)
	}
	var appErr *domain.AppError
	if !errors.As(err, &appErr) {
		t.Fatalf("expected *domain.AppError, got %T (%v)", err, err)
	}
	if appErr.Category() != want {
		t.Fatalf("category = %q, want %q (err=%v)", appErr.Category(), want, err)
	}
}

func TestCreateThenGetRoundtrip(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	ws := sampleWS("ws-1", "Default")
	if err := repo.Create(ctx, ws); err != nil {
		t.Fatalf("Create: %v", err)
	}
	loaded, err := repo.Get(ctx, "ws-1")
	if err != nil || loaded == nil {
		t.Fatalf("Get: (%+v, %v)", loaded, err)
	}
	if loaded.ID != "ws-1" || loaded.Name != "Default" || loaded.CreatedAt != 1000 || loaded.UpdatedAt != 1000 {
		t.Fatalf("unexpected loaded: %+v", loaded)
	}
}

func TestListSummariesOrdersByUpdatedAtDesc(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	if err := repo.Create(ctx, sampleWS("a", "A")); err != nil {
		t.Fatalf("Create a: %v", err)
	}
	if err := repo.Create(ctx, sampleWS("b", "B")); err != nil {
		t.Fatalf("Create b: %v", err)
	}
	// Ensure a gets a strictly newer timestamp even within the same second.
	if _, err := repo.db.Exec("UPDATE workspaces SET updated_at = 2000 WHERE id = 'a'"); err != nil {
		t.Fatalf("update timestamp: %v", err)
	}
	list, err := repo.ListSummaries(ctx)
	if err != nil {
		t.Fatalf("ListSummaries: %v", err)
	}
	if len(list) != 2 || list[0].ID != "a" || list[1].ID != "b" {
		t.Fatalf("unexpected order: %+v", list)
	}
}

func TestRenameMissingWorkspaceErrorsProtocol(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	_, err := repo.Rename(context.Background(), "nope", "x")
	assertAppErrCategory(t, err, "Protocol")
}

func TestDeleteWorkspaceCascadesRepos(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	if err := repo.Create(ctx, sampleWS("ws-1", "Default")); err != nil {
		t.Fatalf("Create: %v", err)
	}
	if err := repo.AddRepo(ctx, sampleRepo("ws-1", "r-1", "/tmp")); err != nil {
		t.Fatalf("AddRepo: %v", err)
	}
	if err := repo.Delete(ctx, "ws-1"); err != nil {
		t.Fatalf("Delete: %v", err)
	}
	var count int64
	if err := repo.db.QueryRow("SELECT COUNT(*) FROM repos").Scan(&count); err != nil {
		t.Fatalf("count: %v", err)
	}
	if count != 0 {
		t.Fatalf("expected 0 repos after cascade delete, got %d", count)
	}
}

func TestSetActiveRepoUpdatesField(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	if err := repo.Create(ctx, sampleWS("ws-1", "Default")); err != nil {
		t.Fatalf("Create: %v", err)
	}
	r1 := "r-1"
	if err := repo.SetActiveRepo(ctx, "ws-1", &r1); err != nil {
		t.Fatalf("SetActiveRepo r-1: %v", err)
	}
	ws, err := repo.Get(ctx, "ws-1")
	if err != nil || ws.LastActiveRepoID == nil || *ws.LastActiveRepoID != "r-1" {
		t.Fatalf("got %+v (err=%v)", ws, err)
	}
	if err := repo.SetActiveRepo(ctx, "ws-1", nil); err != nil {
		t.Fatalf("SetActiveRepo nil: %v", err)
	}
	ws, err = repo.Get(ctx, "ws-1")
	if err != nil || ws.LastActiveRepoID != nil {
		t.Fatalf("expected nil last_active_repo_id, got %+v", ws)
	}
}

func TestWorkspaceSummaryOmitsSettings(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	if err := repo.Create(ctx, sampleWS("ws-1", "Default")); err != nil {
		t.Fatalf("Create: %v", err)
	}
	summaries, err := repo.ListSummaries(ctx)
	if err != nil {
		t.Fatalf("ListSummaries: %v", err)
	}
	if len(summaries) != 1 || summaries[0].ID != "ws-1" || summaries[0].Name != "Default" {
		t.Fatalf("unexpected summaries: %+v", summaries)
	}
}

func TestAddRepoThenListRepos(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	if err := repo.Create(ctx, sampleWS("ws-1", "Default")); err != nil {
		t.Fatalf("Create: %v", err)
	}
	if err := repo.AddRepo(ctx, sampleRepo("ws-1", "r-1", "/tmp/x")); err != nil {
		t.Fatalf("AddRepo 1: %v", err)
	}
	if err := repo.AddRepo(ctx, sampleRepo("ws-1", "r-2", "/tmp/y")); err != nil {
		t.Fatalf("AddRepo 2: %v", err)
	}
	repos, err := repo.ListRepos(ctx, "ws-1")
	if err != nil {
		t.Fatalf("ListRepos: %v", err)
	}
	if len(repos) != 2 || repos[0].ID != "r-1" || repos[1].ID != "r-2" || repos[0].WorkspaceID != "ws-1" || repos[0].Path != "/tmp/x" {
		t.Fatalf("unexpected repos: %+v", repos)
	}
}

func TestGetWorkspacePopulatesRepos(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	if err := repo.Create(ctx, sampleWS("ws-1", "Default")); err != nil {
		t.Fatalf("Create: %v", err)
	}
	if err := repo.AddRepo(ctx, sampleRepo("ws-1", "r-1", "/tmp")); err != nil {
		t.Fatalf("AddRepo: %v", err)
	}
	ws, err := repo.Get(ctx, "ws-1")
	if err != nil || len(ws.Repos) != 1 || ws.Repos[0].ID != "r-1" {
		t.Fatalf("unexpected ws: %+v (err=%v)", ws, err)
	}
}

func TestRemoveRepoDeletesRowAndClearsItsActiveSelection(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	if err := repo.Create(ctx, sampleWS("ws-1", "Default")); err != nil {
		t.Fatalf("Create: %v", err)
	}
	_ = repo.AddRepo(ctx, sampleRepo("ws-1", "r-1", "/tmp"))
	_ = repo.AddRepo(ctx, sampleRepo("ws-1", "r-2", "/var"))
	r2 := "r-2"
	_ = repo.SetActiveRepo(ctx, "ws-1", &r2)

	if err := repo.RemoveRepo(ctx, "ws-1", "r-1"); err != nil {
		t.Fatalf("RemoveRepo r-1: %v", err)
	}
	ws, _ := repo.Get(ctx, "ws-1")
	if ws.LastActiveRepoID == nil || *ws.LastActiveRepoID != "r-2" {
		t.Fatalf("expected active repo r-2, got %v", ws.LastActiveRepoID)
	}
	if err := repo.RemoveRepo(ctx, "ws-1", "r-2"); err != nil {
		t.Fatalf("RemoveRepo r-2: %v", err)
	}
	repos, _ := repo.ListRepos(ctx, "ws-1")
	ws, _ = repo.Get(ctx, "ws-1")
	if len(repos) != 0 || ws.LastActiveRepoID != nil {
		t.Fatalf("expected empty repos and nil active repo, got len=%d active=%v", len(repos), ws.LastActiveRepoID)
	}
}

func TestRepositoryOfflineOverrideCanBeClearedWithoutReplacingOtherSettings(t *testing.T) {
	db := freshWorkspaceRepo(t)
	ctx := context.Background()
	_ = db.Create(ctx, sampleWS("one", "One"))
	_ = db.Create(ctx, sampleWS("two", "Two"))

	dark := "dark"
	custom := sampleRepo("one", "custom", "/custom")
	override := domain.DefaultWorkspaceSettings()
	override.ThemeOverride = &dark
	custom.SettingsOverride = &override

	if err := db.AddRepo(ctx, custom); err != nil {
		t.Fatalf("AddRepo custom: %v", err)
	}
	if err := db.AddRepo(ctx, sampleRepo("one", "plain", "/plain")); err != nil {
		t.Fatalf("AddRepo plain: %v", err)
	}
	if _, err := db.db.Exec(
		"UPDATE repos SET settings_override_json = json_set(settings_override_json, '$.future_preference', 42) WHERE id = 'custom'",
	); err != nil {
		t.Fatalf("inject future_preference: %v", err)
	}

	if err := db.SetRepoOffline(ctx, "two", "custom", true); err == nil {
		t.Fatal("expected error for wrong workspace")
	}
	for _, id := range []string{"custom", "plain"} {
		if err := db.SetRepoOffline(ctx, "one", id, true); err != nil {
			t.Fatalf("SetRepoOffline true %s: %v", id, err)
		}
	}

	loaded, err := db.Get(ctx, "one")
	if err != nil {
		t.Fatalf("Get: %v", err)
	}
	for _, r := range loaded.Repos {
		if r.SettingsOverride == nil || !r.SettingsOverride.AIOffline {
			t.Fatalf("expected ai_offline=true on %s, got %+v", r.ID, r.SettingsOverride)
		}
	}
	if loaded.Settings.AIOffline {
		t.Fatal("workspace-level ai_offline should remain false")
	}

	for _, id := range []string{"custom", "plain"} {
		if err := db.SetRepoOffline(ctx, "one", id, false); err != nil {
			t.Fatalf("SetRepoOffline false %s: %v", id, err)
		}
	}

	loaded, err = db.Get(ctx, "one")
	if err != nil {
		t.Fatalf("Get after clear: %v", err)
	}
	var preserved int64
	if err := db.db.QueryRow(
		"SELECT json_extract(settings_override_json, '$.future_preference') FROM repos WHERE id = 'custom'",
	).Scan(&preserved); err != nil || preserved != 42 {
		t.Fatalf("future_preference = %d (err=%v), want 42", preserved, err)
	}
	for _, r := range loaded.Repos {
		switch r.ID {
		case "custom":
			if !reflect.DeepEqual(r.SettingsOverride, custom.SettingsOverride) {
				t.Fatalf("custom override mismatch: %+v vs %+v", r.SettingsOverride, custom.SettingsOverride)
			}
		case "plain":
			if r.SettingsOverride != nil {
				t.Fatalf("plain override should reset to nil, got %+v", r.SettingsOverride)
			}
		}
	}
}

func TestRemoveRepoWrongWorkspaceErrors(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	_ = repo.Create(ctx, sampleWS("ws-1", "Default"))
	_ = repo.Create(ctx, sampleWS("ws-2", "Other"))
	_ = repo.AddRepo(ctx, sampleRepo("ws-1", "r-1", "/tmp"))

	err := repo.RemoveRepo(ctx, "ws-2", "r-1")
	assertAppErrCategory(t, err, "Protocol")
	repos, _ := repo.ListRepos(ctx, "ws-1")
	if len(repos) != 1 {
		t.Fatalf("expected repo still present, got %d", len(repos))
	}
}

func TestMarkRepoMissingFlipsStatus(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	_ = repo.Create(ctx, sampleWS("ws-1", "Default"))
	_ = repo.AddRepo(ctx, sampleRepo("ws-1", "r-1", "/tmp"))

	if err := repo.MarkRepoMissing(ctx, "ws-1", "r-1"); err != nil {
		t.Fatalf("MarkRepoMissing: %v", err)
	}
	ws, _ := repo.Get(ctx, "ws-1")
	r := ws.Repos[0]
	if r.Status != domain.RepoStatusMissing || r.MissingSince == nil {
		t.Fatalf("unexpected repo: %+v", r)
	}
}

func TestRelinkRepoRestoresActiveStatus(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	_ = repo.Create(ctx, sampleWS("ws-1", "Default"))
	_ = repo.AddRepo(ctx, sampleRepo("ws-1", "r-1", "/old"))
	_ = repo.MarkRepoMissing(ctx, "ws-1", "r-1")

	if err := repo.RelinkRepo(ctx, "ws-1", "r-1", "/new"); err != nil {
		t.Fatalf("RelinkRepo: %v", err)
	}
	repos, _ := repo.ListRepos(ctx, "ws-1")
	r := repos[0]
	if r.Path != "/new" || r.Status != domain.RepoStatusActive || r.MissingSince != nil {
		t.Fatalf("unexpected repo after relink: %+v", r)
	}
}

func TestAddRepoForMissingWorkspaceViolatesFK(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	err := repo.AddRepo(context.Background(), sampleRepo("nonexistent", "r-1", "/tmp"))
	assertAppErrCategory(t, err, "Unknown")
}

func TestReorderReposPersistsNewOrder(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	_ = repo.Create(ctx, sampleWS("ws-1", "Default"))
	for _, id := range []string{"r-1", "r-2", "r-3"} {
		_ = repo.AddRepo(ctx, sampleRepo("ws-1", id, "/tmp"))
	}
	if err := repo.ReorderRepos(ctx, "ws-1", []string{"r-3", "r-1", "r-2"}); err != nil {
		t.Fatalf("ReorderRepos: %v", err)
	}
	repos, _ := repo.ListRepos(ctx, "ws-1")
	var ids []string
	for _, r := range repos {
		ids = append(ids, r.ID)
	}
	if !reflect.DeepEqual(ids, []string{"r-3", "r-1", "r-2"}) {
		t.Fatalf("ids = %v, want [r-3 r-1 r-2]", ids)
	}
}

func TestReorderReposRejectsIncompleteOrForeignIDs(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	_ = repo.Create(ctx, sampleWS("ws-1", "Default"))
	_ = repo.AddRepo(ctx, sampleRepo("ws-1", "r-1", "/tmp/x"))
	_ = repo.AddRepo(ctx, sampleRepo("ws-1", "r-2", "/tmp/y"))

	err := repo.ReorderRepos(ctx, "ws-1", []string{"r-1"})
	assertAppErrCategory(t, err, "Protocol")

	err = repo.ReorderRepos(ctx, "ws-1", []string{"r-1", "r-9"})
	assertAppErrCategory(t, err, "Protocol")

	repos, _ := repo.ListRepos(ctx, "ws-1")
	var ids []string
	for _, r := range repos {
		ids = append(ids, r.ID)
	}
	if !reflect.DeepEqual(ids, []string{"r-1", "r-2"}) {
		t.Fatalf("order changed after failed reorder: %v", ids)
	}
}

func TestAddRepoAfterReorderAppendsToEnd(t *testing.T) {
	repo := freshWorkspaceRepo(t)
	ctx := context.Background()
	_ = repo.Create(ctx, sampleWS("ws-1", "Default"))
	_ = repo.AddRepo(ctx, sampleRepo("ws-1", "r-1", "/tmp/x"))
	_ = repo.AddRepo(ctx, sampleRepo("ws-1", "r-2", "/tmp/y"))
	_ = repo.ReorderRepos(ctx, "ws-1", []string{"r-2", "r-1"})
	_ = repo.AddRepo(ctx, sampleRepo("ws-1", "r-3", "/tmp/z"))

	repos, _ := repo.ListRepos(ctx, "ws-1")
	var ids []string
	for _, r := range repos {
		ids = append(ids, r.ID)
	}
	if !reflect.DeepEqual(ids, []string{"r-2", "r-1", "r-3"}) {
		t.Fatalf("ids = %v, want [r-2 r-1 r-3]", ids)
	}
}

func TestOpensRustV174StateDBFixtureLosslessly(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "state.db")

	// Simulate an existing Rust v1.7.4 state.db with schema v1..v4, legacy_reflog,
	// missing repo, custom position ordering, and app_settings entries.
	raw, err := sql.Open("sqlite", dbPath)
	if err != nil {
		t.Fatalf("open raw sqlite: %v", err)
	}
	if _, err := raw.Exec(`
		CREATE TABLE schema_version (version INTEGER PRIMARY KEY NOT NULL);
		INSERT INTO schema_version (version) VALUES (1), (2), (3), (4);
		CREATE TABLE workspaces (
			id TEXT PRIMARY KEY NOT NULL,
			name TEXT NOT NULL,
			settings_json TEXT NOT NULL DEFAULT '{}',
			last_active_repo_id TEXT,
			created_at INTEGER NOT NULL,
			updated_at INTEGER NOT NULL
		);
		CREATE TABLE repos (
			id TEXT PRIMARY KEY NOT NULL,
			workspace_id TEXT NOT NULL,
			path TEXT NOT NULL,
			nickname TEXT,
			settings_override_json TEXT,
			added_at INTEGER NOT NULL,
			status TEXT NOT NULL DEFAULT 'active',
			missing_at INTEGER,
			position INTEGER NOT NULL DEFAULT 0,
			FOREIGN KEY (workspace_id) REFERENCES workspaces(id) ON DELETE CASCADE
		);
		CREATE TABLE app_settings (
			key TEXT PRIMARY KEY NOT NULL,
			value_json TEXT NOT NULL,
			updated_at INTEGER NOT NULL
		);
		INSERT INTO workspaces (id, name, settings_json, last_active_repo_id, created_at, updated_at)
		VALUES (
			'ws-rust',
			'Rust Workspace',
			'{"ai_provider":"openai","prompt_templates":{"commit":"msg","reflog":"keep me"}}',
			'r-b',
			1700000000,
			1700000100
		);
		INSERT INTO repos (id, workspace_id, path, nickname, settings_override_json, added_at, status, missing_at, position)
		VALUES
			('r-a', 'ws-rust', '/missing/repo', 'Gone', NULL, 100, 'missing', 1700000050, 1),
			('r-b', 'ws-rust', '/active/repo', NULL, '{"ai_offline":true,"prompt_templates":{}}', 200, 'active', NULL, 0);
		INSERT INTO app_settings (key, value_json, updated_at)
		VALUES
			('gitwave-theme', '"dark"', 1700000100),
			('nsh.shortcuts', '["mod+1","mod+2","mod+shift+s","mod+k"]', 1700000100);
	`); err != nil {
		_ = raw.Close()
		t.Fatalf("seed v1.7.4 fixture: %v", err)
	}
	_ = raw.Close()

	db, err := OpenAt(dbPath)
	if err != nil {
		t.Fatalf("OpenAt v1.7.4 fixture: %v", err)
	}
	defer func() { _ = db.Close() }()

	ctx := context.Background()
	wsRepo := NewSQLiteWorkspaceRepo(db)
	settingsRepo := NewSQLiteAppSettingsRepo(db)

	ws, err := wsRepo.Get(ctx, "ws-rust")
	if err != nil || ws == nil {
		t.Fatalf("Get ws-rust: (%+v, %v)", ws, err)
	}
	if ws.Settings.PromptTemplates.LegacyReflog == nil || *ws.Settings.PromptTemplates.LegacyReflog != "keep me" {
		t.Fatalf("legacy_reflog lost: %+v", ws.Settings.PromptTemplates)
	}
	if len(ws.Repos) != 2 || ws.Repos[0].ID != "r-b" || ws.Repos[1].ID != "r-a" {
		t.Fatalf("repo position ordering not preserved: %+v", ws.Repos)
	}
	if ws.Repos[1].Status != domain.RepoStatusMissing || ws.Repos[1].MissingSince == nil || *ws.Repos[1].MissingSince != 1700000050 {
		t.Fatalf("missing repo metadata mismatch: %+v", ws.Repos[1])
	}
	if ws.Repos[0].SettingsOverride == nil || !ws.Repos[0].SettingsOverride.AIOffline {
		t.Fatalf("repo override lost: %+v", ws.Repos[0].SettingsOverride)
	}

	theme, ok, err := settingsRepo.Get(ctx, domain.AppearanceKey)
	if err != nil || !ok || theme != `"dark"` {
		t.Fatalf("theme = (%q, %v, %v)", theme, ok, err)
	}
}

func TestUpdateRepoNickname(t *testing.T) {
	db := freshWorkspaceRepo(t)
	ctx := context.Background()
	_ = db.Create(ctx, sampleWS("ws-nick", "Nick WS"))
	_ = db.AddRepo(ctx, sampleRepo("ws-nick", "r-1", "/tmp/nick"))

	nick := "  My Repo  "
	if err := db.UpdateRepoNickname(ctx, "ws-nick", "r-1", &nick); err != nil {
		t.Fatalf("UpdateRepoNickname set: %v", err)
	}
	repos, _ := db.ListRepos(ctx, "ws-nick")
	if len(repos) != 1 || repos[0].Nickname == nil || *repos[0].Nickname != "My Repo" {
		t.Fatalf("expected trimmed nickname, got %+v", repos)
	}

	empty := "   "
	if err := db.UpdateRepoNickname(ctx, "ws-nick", "r-1", &empty); err != nil {
		t.Fatalf("UpdateRepoNickname clear: %v", err)
	}
	repos, _ = db.ListRepos(ctx, "ws-nick")
	if len(repos) != 1 || repos[0].Nickname != nil {
		t.Fatalf("expected nil nickname when cleared, got %+v", repos)
	}
}

func TestRepoPathScopedAndCurrentWithoutLoadingSettings(t *testing.T) {
	ctx := context.Background()
	store := freshWorkspaceRepo(t)
	for _, id := range []string{"w", "other"} {
		if err := store.Create(ctx, sampleWS(id, id)); err != nil {
			t.Fatal(err)
		}
	}
	if err := store.AddRepo(ctx, sampleRepo("w", "r", "/first")); err != nil {
		t.Fatal(err)
	}
	if _, err := store.DB().Exec("UPDATE workspaces SET settings_json='invalid'"); err != nil {
		t.Fatal(err)
	}
	if got, err := store.RepoPath(ctx, "w", "r"); got != "/first" || err != nil {
		t.Fatal(got, err)
	}
	if _, err := store.RepoPath(ctx, "other", "r"); err == nil {
		t.Fatal("foreign repository accepted")
	}
	if err := store.RelinkRepo(ctx, "w", "r", "/second"); err != nil {
		t.Fatal(err)
	}
	if got, err := store.RepoPath(ctx, "w", "r"); got != "/second" || err != nil {
		t.Fatal(got, err)
	}
	if err := store.RemoveRepo(ctx, "w", "r"); err != nil {
		t.Fatal(err)
	}
	if _, err := store.RepoPath(ctx, "w", "r"); err == nil {
		t.Fatal("removed repository resolved")
	}
}
