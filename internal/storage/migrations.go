package storage

import (
	"context"
	"database/sql"
	"embed"
	"fmt"
	"log/slog"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

//go:embed migrations/*.sql
var migrationFS embed.FS

type migrationDef struct {
	version int64
	name    string
	file    string
}

var builtinMigrations = []migrationDef{
	{version: 1, name: "workspaces-repos", file: "migrations/0001-workspaces-repos.sql"},
	{version: 2, name: "repos-status-and-missing", file: "migrations/0002-repos-status.sql"},
	{version: 3, name: "repos-position", file: "migrations/0003-repos-position.sql"},
	{version: 4, name: "app-settings", file: "migrations/0004-app-settings.sql"},
}

// Apply runs any pending built-in schema migrations inside a single BEGIN IMMEDIATE transaction.
// It is idempotent and safely skips unknown higher versions to support downgrade runs.
// A nil context is equivalent to context.Background().
func Apply(ctx context.Context, db *sql.DB) error {
	ctx = contextOrBackground(ctx)
	conn, err := db.Conn(ctx)
	if err != nil {
		return mapMigrationErr(err)
	}
	defer func() { _ = conn.Close() }()

	if _, err := conn.ExecContext(ctx, "BEGIN IMMEDIATE"); err != nil {
		return mapMigrationErr(err)
	}
	committed := false
	defer func() {
		if !committed {
			// Release the transaction before returning the connection to the pool,
			// including when cancellation caused the migration to fail.
			_, _ = conn.ExecContext(context.WithoutCancel(ctx), "ROLLBACK")
		}
	}()
	if err := applyInner(ctx, conn); err != nil {
		return err
	}
	if _, err := conn.ExecContext(ctx, "COMMIT"); err != nil {
		return mapMigrationErr(err)
	}
	committed = true
	return nil
}

func applyInner(ctx context.Context, conn *sql.Conn) error {
	if _, err := conn.ExecContext(
		ctx,
		"CREATE TABLE IF NOT EXISTS schema_version (version INTEGER PRIMARY KEY NOT NULL)",
	); err != nil {
		return mapMigrationErr(err)
	}

	rows, err := conn.QueryContext(ctx, "SELECT version FROM schema_version")
	if err != nil {
		return mapMigrationErr(err)
	}
	applied := make(map[int64]struct{})
	var maxApplied int64
	hasApplied := false
	for rows.Next() {
		var v int64
		if scanErr := rows.Scan(&v); scanErr != nil {
			slog.Warn("skipping unreadable schema_version row", "error", scanErr)
			continue
		}
		applied[v] = struct{}{}
		if !hasApplied || v > maxApplied {
			maxApplied = v
			hasApplied = true
		}
	}
	if err := rows.Err(); err != nil {
		_ = rows.Close()
		return mapMigrationErr(err)
	}
	_ = rows.Close()

	var latestKnown int64
	if len(builtinMigrations) > 0 {
		latestKnown = builtinMigrations[len(builtinMigrations)-1].version
	}
	if hasApplied && maxApplied > latestKnown {
		slog.Warn(
			"database is newer than this binary; unknown migrations will be skipped",
			"applied", maxApplied,
			"latest_known", latestKnown,
		)
	}

	for _, m := range builtinMigrations {
		if _, ok := applied[m.version]; ok {
			continue
		}
		rawSQL, err := migrationFS.ReadFile(m.file)
		if err != nil {
			return mapMigrationErr(err)
		}
		if _, err := conn.ExecContext(ctx, string(rawSQL)); err != nil {
			return mapMigrationErr(err)
		}
		if _, err := conn.ExecContext(ctx, "INSERT INTO schema_version (version) VALUES (?)", m.version); err != nil {
			return mapMigrationErr(err)
		}
		slog.Info("applied migration", "version", m.version, "name", m.name)
	}
	return nil
}

func mapMigrationErr(err error) error {
	return domain.NewUnknownErrorWith(
		errcodes.PersistMigrationFailed,
		fmt.Sprintf("sqlite migration: %v", err),
		domain.ErrorParam{Key: "error", Value: err.Error()},
	).WithCause(err)
}
