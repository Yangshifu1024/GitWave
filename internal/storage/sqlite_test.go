package storage

import (
	"database/sql"
	"path/filepath"
	"strings"
	"testing"
)

func TestInMemoryConnectionWorks(t *testing.T) {
	db, err := sql.Open("sqlite", ":memory:")
	if err != nil {
		t.Fatalf("open in-memory sqlite: %v", err)
	}
	defer func() { _ = db.Close() }()

	var version string
	if err := db.QueryRow("SELECT sqlite_version()").Scan(&version); err != nil {
		t.Fatalf("query version: %v", err)
	}
	if version == "" {
		t.Fatal("expected non-empty sqlite_version")
	}
}

func TestStateDirResolvesUnderHome(t *testing.T) {
	dir, err := StateDir()
	if err != nil {
		t.Fatalf("StateDir: %v", err)
	}
	if !strings.HasSuffix(dir, filepath.Join("", "GitWave")) {
		t.Fatalf("expected dir ending in GitWave, got %q", dir)
	}
}
