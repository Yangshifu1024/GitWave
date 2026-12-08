package storage

import (
	"context"
	"database/sql"
	"path/filepath"
	"reflect"
	"sync"
	"testing"
)

func openRawMemory(t *testing.T) *sql.DB {
	t.Helper()
	db, err := sql.Open("sqlite", ":memory:")
	if err != nil {
		t.Fatalf("open in-memory sqlite: %v", err)
	}
	db.SetMaxOpenConns(1)
	t.Cleanup(func() { _ = db.Close() })
	return db
}

func TestApplyCreatesWorkspacesAndReposTables(t *testing.T) {
	db := openRawMemory(t)
	if err := Apply(context.Background(), db); err != nil {
		t.Fatalf("Apply: %v", err)
	}

	rows, err := db.Query("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
	if err != nil {
		t.Fatalf("query tables: %v", err)
	}
	defer func() { _ = rows.Close() }()

	tables := make(map[string]bool)
	for rows.Next() {
		var name string
		if err := rows.Scan(&name); err != nil {
			t.Fatalf("scan: %v", err)
		}
		tables[name] = true
	}
	for _, want := range []string{"workspaces", "repos", "schema_version", "app_settings"} {
		if !tables[want] {
			t.Fatalf("missing table %q (got %v)", want, tables)
		}
	}
}

func TestApplyIsIdempotent(t *testing.T) {
	db := openRawMemory(t)
	ctx := context.Background()
	if err := Apply(ctx, db); err != nil {
		t.Fatalf("first Apply: %v", err)
	}
	if err := Apply(ctx, db); err != nil {
		t.Fatalf("second Apply: %v", err)
	}
}

func TestApplyRecordsVersionsInSchemaVersion(t *testing.T) {
	db := openRawMemory(t)
	if err := Apply(context.Background(), db); err != nil {
		t.Fatalf("Apply: %v", err)
	}
	rows, err := db.Query("SELECT version FROM schema_version ORDER BY version")
	if err != nil {
		t.Fatalf("query: %v", err)
	}
	defer func() { _ = rows.Close() }()

	var versions []int64
	for rows.Next() {
		var v int64
		if err := rows.Scan(&v); err != nil {
			t.Fatalf("scan: %v", err)
		}
		versions = append(versions, v)
	}
	if !reflect.DeepEqual(versions, []int64{1, 2, 3, 4}) {
		t.Fatalf("versions = %v, want [1 2 3 4]", versions)
	}
}

func TestMigration2AddsReposStatusColumns(t *testing.T) {
	db := openRawMemory(t)
	if err := Apply(context.Background(), db); err != nil {
		t.Fatalf("Apply: %v", err)
	}
	if _, err := db.Exec(
		`INSERT INTO workspaces (id, name, settings_json, created_at, updated_at)
		 VALUES ('ws-1', 'X', '{}', 1, 1)`,
	); err != nil {
		t.Fatalf("insert ws: %v", err)
	}
	if _, err := db.Exec(
		`INSERT INTO repos (id, workspace_id, path, added_at)
		 VALUES ('r-1', 'ws-1', '/tmp', 1)`,
	); err != nil {
		t.Fatalf("insert repo: %v", err)
	}
	var status string
	var missingAt sql.NullInt64
	if err := db.QueryRow("SELECT status, missing_at FROM repos WHERE id = 'r-1'").Scan(&status, &missingAt); err != nil {
		t.Fatalf("query repo: %v", err)
	}
	if status != "active" || missingAt.Valid {
		t.Fatalf("status=%q missingAt=%v, want active/NULL", status, missingAt)
	}
}

func TestMigration3BackfillsPositionByAddedAt(t *testing.T) {
	db := openRawMemory(t)
	ctx := context.Background()

	if _, err := db.Exec("CREATE TABLE IF NOT EXISTS schema_version (version INTEGER PRIMARY KEY NOT NULL)"); err != nil {
		t.Fatalf("create schema_version: %v", err)
	}
	for _, m := range builtinMigrations {
		if m.version > 2 {
			continue
		}
		raw, err := migrationFS.ReadFile(m.file)
		if err != nil {
			t.Fatalf("read %s: %v", m.file, err)
		}
		if _, err := db.Exec(string(raw)); err != nil {
			t.Fatalf("exec %s: %v", m.file, err)
		}
		if _, err := db.Exec("INSERT INTO schema_version (version) VALUES (?)", m.version); err != nil {
			t.Fatalf("insert version: %v", err)
		}
	}

	if _, err := db.Exec(
		`INSERT INTO workspaces (id, name, settings_json, created_at, updated_at)
		 VALUES ('ws-1', 'X', '{}', 1, 1)`,
	); err != nil {
		t.Fatalf("insert ws: %v", err)
	}

	items := []struct {
		id      string
		addedAt int64
	}{
		{"r-2", 2000},
		{"r-1", 1000},
		{"r-4", 1000},
		{"r-3", 3000},
	}
	for _, item := range items {
		if _, err := db.Exec(
			"INSERT INTO repos (id, workspace_id, path, added_at) VALUES (?, 'ws-1', '/tmp', ?)",
			item.id, item.addedAt,
		); err != nil {
			t.Fatalf("insert repo %s: %v", item.id, err)
		}
	}

	if err := Apply(ctx, db); err != nil {
		t.Fatalf("Apply v3: %v", err)
	}

	rows, err := db.Query("SELECT id FROM repos WHERE workspace_id = 'ws-1' ORDER BY position")
	if err != nil {
		t.Fatalf("query ordered: %v", err)
	}
	defer func() { _ = rows.Close() }()

	var ordered []string
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			t.Fatalf("scan: %v", err)
		}
		ordered = append(ordered, id)
	}
	want := []string{"r-1", "r-4", "r-2", "r-3"}
	if !reflect.DeepEqual(ordered, want) {
		t.Fatalf("ordered = %v, want %v", ordered, want)
	}
}

func TestApplySkipsUnknownFutureVersions(t *testing.T) {
	db := openRawMemory(t)
	ctx := context.Background()
	if err := Apply(ctx, db); err != nil {
		t.Fatalf("initial Apply: %v", err)
	}
	if _, err := db.Exec("INSERT INTO schema_version (version) VALUES (99)"); err != nil {
		t.Fatalf("insert future version: %v", err)
	}
	if err := Apply(ctx, db); err != nil {
		t.Fatalf("Apply with future version must not fail: %v", err)
	}
}

func TestConcurrentApplyOnFileDB(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "state.db")

	var wg sync.WaitGroup
	errs := make(chan error, 2)
	for range 2 {
		wg.Add(1)
		go func() {
			defer wg.Done()
			db, err := OpenAt(dbPath)
			if err != nil {
				errs <- err
				return
			}
			_ = db.Close()
		}()
	}
	wg.Wait()
	close(errs)
	for err := range errs {
		if err != nil {
			t.Fatalf("concurrent OpenAt failed: %v", err)
		}
	}
}
