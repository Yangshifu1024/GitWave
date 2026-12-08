//go:build unix

package storage

import (
	"os"
	"path/filepath"
	"testing"
)

func TestLockDownSetsOwnerOnlyPermissions(t *testing.T) {
	dir := t.TempDir()
	dbPath := filepath.Join(dir, "state.db")
	walPath := filepath.Join(dir, "state.db-wal")

	for _, p := range []string{dbPath, walPath} {
		if err := os.WriteFile(p, []byte("x"), 0o644); err != nil {
			t.Fatalf("write %s: %v", p, err)
		}
		if err := os.Chmod(p, 0o644); err != nil {
			t.Fatalf("chmod %s: %v", p, err)
		}
	}

	lockDownDBFiles(dbPath)

	for _, p := range []string{dbPath, walPath} {
		info, err := os.Stat(p)
		if err != nil {
			t.Fatalf("stat %s: %v", p, err)
		}
		mode := info.Mode().Perm()
		if mode != 0o600 {
			t.Fatalf("%s mode = %04o, want 0600", p, mode)
		}
	}
}
