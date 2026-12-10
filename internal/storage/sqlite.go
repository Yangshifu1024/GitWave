package storage

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"time"

	"modernc.org/sqlite"
	"modernc.org/sqlite/lib"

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
	return OpenAtContext(context.Background(), path)
}

// OpenAtContext opens and migrates a caller-selected database using ctx.
// A nil context is equivalent to context.Background().
func OpenAtContext(ctx context.Context, path string) (*sql.DB, error) {
	ctx = contextOrBackground(ctx)
	if err := ctx.Err(); err != nil {
		return nil, err
	}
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

	if err := configureConn(ctx, db, true); err != nil {
		_ = db.Close()
		return nil, err
	}
	if err := Apply(ctx, db); err != nil {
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

	if err := configureConn(context.Background(), db, false); err != nil {
		_ = db.Close()
		return nil, err
	}
	if err := Apply(context.Background(), db); err != nil {
		_ = db.Close()
		return nil, err
	}
	return db, nil
}

func configureConn(ctx context.Context, db *sql.DB, enableWAL bool) error {
	ctx = contextOrBackground(ctx)
	if err := ctx.Err(); err != nil {
		return err
	}
	if _, err := db.ExecContext(ctx, "PRAGMA busy_timeout = 5000"); err != nil {
		return mapSQLiteErr(err)
	}
	if enableWAL {
		err := retrySQLiteBusy(ctx, func(ctx context.Context) error {
			_, execErr := db.ExecContext(ctx, "PRAGMA journal_mode = WAL")
			return execErr
		})
		if err != nil {
			if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
				return err
			}
			return mapSQLiteErr(err)
		}
	}
	if _, err := db.ExecContext(ctx, "PRAGMA foreign_keys = ON"); err != nil {
		return mapSQLiteErr(err)
	}
	return nil
}

// retrySQLiteBusy runs op until it succeeds, the error is not SQLITE_BUSY,
// the attempt budget is spent, or ctx ends. A cancelled context returns ctx.Err
// and does not sleep through the remaining attempts.
func retrySQLiteBusy(ctx context.Context, op func(context.Context) error) error {
	ctx = contextOrBackground(ctx)
	const maxAttempts = 20
	var err error
	for attempt := range maxAttempts {
		if err = ctx.Err(); err != nil {
			return err
		}
		err = op(ctx)
		if err == nil {
			return nil
		}
		if ctxErr := ctx.Err(); ctxErr != nil {
			return ctxErr
		}
		if !isSQLiteBusy(err) || attempt == maxAttempts-1 {
			return err
		}
		if err = waitSQLiteRetry(ctx, time.Duration(attempt+1)*15*time.Millisecond); err != nil {
			return err
		}
	}
	return err
}

// waitSQLiteRetry waits for delay, or returns ctx.Err when the context ends first.
func waitSQLiteRetry(ctx context.Context, delay time.Duration) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	timer := time.NewTimer(delay)
	defer timer.Stop()
	select {
	case <-ctx.Done():
	case <-timer.C:
	}
	return ctx.Err()
}

func contextOrBackground(ctx context.Context) context.Context {
	if ctx == nil {
		return context.Background()
	}
	return ctx
}

// isSQLiteBusy reports whether err is SQLITE_BUSY, including extended codes
// such as SQLITE_BUSY_TIMEOUT. The primary code is the low 8 bits.
func isSQLiteBusy(err error) bool {
	var sqliteErr *sqlite.Error
	if !errors.As(err, &sqliteErr) {
		return false
	}
	return sqliteErr.Code()&0xff == sqlite3.SQLITE_BUSY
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
