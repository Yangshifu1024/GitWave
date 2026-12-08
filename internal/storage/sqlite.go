package storage

import (
	"context"
	"database/sql"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"time"

	_ "modernc.org/sqlite"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// StateDir resolves and creates the platform-specific GitWave state directory.
//
// macOS: ~/Library/Application Support/GitWave
// Linux: $XDG_DATA_HOME/GitWave (or ~/.local/share/GitWave)
// Windows: %APPDATA%\GitWave
func StateDir() (string, error) {
	base, ok := resolveDataDir()
	if !ok {
		return "", domain.NewPermissionError(
			errcodes.PersistDataDirResolve,
			"could not resolve user data directory",
		)
	}
	dir := filepath.Join(base, "GitWave")
	if err := ensureDir(dir); err != nil {
		return "", err
	}
	return dir, nil
}

func resolveDataDir() (string, bool) {
	switch runtime.GOOS {
	case "darwin":
		home, err := os.UserHomeDir()
		if err != nil || home == "" {
			return "", false
		}
		return filepath.Join(home, "Library", "Application Support"), true
	case "windows":
		if dir := os.Getenv("APPDATA"); dir != "" {
			return dir, true
		}
		dir, err := os.UserConfigDir()
		if err != nil || dir == "" {
			return "", false
		}
		return dir, true
	default:
		if dir := os.Getenv("XDG_DATA_HOME"); dir != "" {
			return dir, true
		}
		home, err := os.UserHomeDir()
		if err != nil || home == "" {
			return "", false
		}
		return filepath.Join(home, ".local", "share"), true
	}
}

func resolveLocalDataDir() (string, bool) {
	switch runtime.GOOS {
	case "windows":
		if dir := os.Getenv("LOCALAPPDATA"); dir != "" {
			return dir, true
		}
		return resolveDataDir()
	default:
		return resolveDataDir()
	}
}

func resolveLocalConfigDir() (string, bool) {
	switch runtime.GOOS {
	case "darwin":
		return resolveDataDir()
	case "windows":
		return resolveLocalDataDir()
	default:
		if dir := os.Getenv("XDG_CONFIG_HOME"); dir != "" {
			return dir, true
		}
		home, err := os.UserHomeDir()
		if err != nil || home == "" {
			return "", false
		}
		return filepath.Join(home, ".config"), true
	}
}

func ensureDir(dir string) error {
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return domain.NewPermissionErrorWith(
			errcodes.PersistDataDirCreate,
			fmt.Sprintf("create %s: %v", dir, err),
			domain.ErrorParam{Key: "dir", Value: dir},
			domain.ErrorParam{Key: "error", Value: err.Error()},
		).WithCause(err)
	}
	return nil
}

// Open opens <state_dir>/state.db, configures PRAGMAs, runs migrations, and locks down file permissions.
func Open() (*sql.DB, error) {
	dir, err := StateDir()
	if err != nil {
		return nil, err
	}
	return OpenAt(filepath.Join(dir, "state.db"))
}

// OpenAt opens a caller-selected SQLite state database with WAL, foreign keys, busy_timeout, and migrations.
func OpenAt(path string) (*sql.DB, error) {
	if parent := filepath.Dir(path); parent != "" && parent != "." {
		if err := ensureDir(parent); err != nil {
			return nil, err
		}
	}
	db, err := sql.Open("sqlite", path)
	if err != nil {
		return nil, mapSQLiteErr(err)
	}
	db.SetMaxOpenConns(1)

	if err := configureConn(db, true); err != nil {
		_ = db.Close()
		return nil, err
	}
	if err := Apply(context.Background(), db); err != nil {
		_ = db.Close()
		return nil, err
	}
	lockDownDBFiles(path)
	return db, nil
}

// OpenInMemory opens an isolated in-memory SQLite database with foreign keys and migrations applied.
func OpenInMemory() (*sql.DB, error) {
	db, err := sql.Open("sqlite", ":memory:")
	if err != nil {
		return nil, mapSQLiteErr(err)
	}
	db.SetMaxOpenConns(1)

	if err := configureConn(db, false); err != nil {
		_ = db.Close()
		return nil, err
	}
	if err := Apply(context.Background(), db); err != nil {
		_ = db.Close()
		return nil, err
	}
	return db, nil
}

func configureConn(db *sql.DB, enableWAL bool) error {
	if _, err := db.Exec("PRAGMA busy_timeout = 5000"); err != nil {
		return mapSQLiteErr(err)
	}
	if enableWAL {
		const maxWALAttempts = 20
		for attempt := range maxWALAttempts {
			_, err := db.Exec("PRAGMA journal_mode = WAL")
			if err == nil {
				break
			}
			if !isSQLiteBusy(err) || attempt == maxWALAttempts-1 {
				return mapSQLiteErr(err)
			}
			time.Sleep(time.Duration(attempt+1) * 15 * time.Millisecond)
		}
	}
	if _, err := db.Exec("PRAGMA foreign_keys = ON"); err != nil {
		return mapSQLiteErr(err)
	}
	return nil
}

func isSQLiteBusy(err error) bool {
	if err == nil {
		return false
	}
	msg := err.Error()
	return strings.Contains(msg, "SQLITE_BUSY") || strings.Contains(msg, "database is locked")
}

func mapSQLiteErr(err error) error {
	return domain.NewUnknownErrorWith(
		errcodes.PersistSQLiteError,
		fmt.Sprintf("sqlite: %v", err),
		domain.ErrorParam{Key: "error", Value: err.Error()},
	).WithCause(err)
}

func mapSerdeErr(err error) error {
	return domain.NewUnknownErrorWith(
		errcodes.PersistSerdeError,
		fmt.Sprintf("serde: %v", err),
		domain.ErrorParam{Key: "error", Value: err.Error()},
	).WithCause(err)
}
