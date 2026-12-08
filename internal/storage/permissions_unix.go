//go:build unix

package storage

import (
	"log/slog"
	"os"
)

// lockDownDBFiles restricts state.db and its SQLite sidecars to owner-only (0600) on Unix.
func lockDownDBFiles(path string) {
	for _, suffix := range []string{"", "-wal", "-shm", "-journal"} {
		target := path + suffix
		if _, err := os.Stat(target); err != nil {
			continue
		}
		if err := os.Chmod(target, 0o600); err != nil {
			slog.Warn("chmod 0600 failed", "path", target, "error", err)
		}
	}
}
