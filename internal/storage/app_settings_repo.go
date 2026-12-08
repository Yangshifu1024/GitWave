package storage

import (
	"context"
	"database/sql"
	"time"
)

// AppSettingsRepository defines flat key -> JSON-blob persistence for app-wide settings.
type AppSettingsRepository interface {
	Get(ctx context.Context, key string) (valueJSON string, ok bool, err error)
	Set(ctx context.Context, key, valueJSON string) error
	SetDefault(ctx context.Context, key, valueJSON string) error
	CompareAndSet(ctx context.Context, key string, expected *string, valueJSON string) (bool, error)
	Delete(ctx context.Context, key string) error
}

// SettingEntry represents one key/value_json pair for bulk default seeding.
type SettingEntry struct {
	Key       string
	ValueJSON string
}

// RepoSelection maps a workspace ID to its legacy active repo ID for profile seeding.
type RepoSelection struct {
	WorkspaceID string
	RepoID      string
}

// SQLiteAppSettingsRepo implements AppSettingsRepository backed by SQLite.
type SQLiteAppSettingsRepo struct {
	db *sql.DB
}

// NewSQLiteAppSettingsRepo wraps an opened SQLite *sql.DB as an AppSettingsRepository.
func NewSQLiteAppSettingsRepo(db *sql.DB) *SQLiteAppSettingsRepo {
	return &SQLiteAppSettingsRepo{db: db}
}

// OpenAppSettings opens a dedicated connection to <state_dir>/state.db.
func OpenAppSettings() (*SQLiteAppSettingsRepo, error) {
	db, err := Open()
	if err != nil {
		return nil, err
	}
	return &SQLiteAppSettingsRepo{db: db}, nil
}

// OpenAppSettingsAt opens application settings in a caller-selected GitWave state database.
func OpenAppSettingsAt(path string) (*SQLiteAppSettingsRepo, error) {
	db, err := OpenAt(path)
	if err != nil {
		return nil, err
	}
	return &SQLiteAppSettingsRepo{db: db}, nil
}

// OpenAppSettingsInMemory creates an in-memory AppSettingsRepository for tests and fallbacks.
func OpenAppSettingsInMemory() (*SQLiteAppSettingsRepo, error) {
	db, err := OpenInMemory()
	if err != nil {
		return nil, err
	}
	return &SQLiteAppSettingsRepo{db: db}, nil
}

// Close closes the underlying database connection.
func (r *SQLiteAppSettingsRepo) Close() error {
	if r.db == nil {
		return nil
	}
	return r.db.Close()
}

func (r *SQLiteAppSettingsRepo) Get(ctx context.Context, key string) (string, bool, error) {
	var val string
	err := r.db.QueryRowContext(ctx, "SELECT value_json FROM app_settings WHERE key = ?", key).Scan(&val)
	if err == sql.ErrNoRows {
		return "", false, nil
	}
	if err != nil {
		return "", false, mapSQLiteErr(err)
	}
	return val, true, nil
}

func (r *SQLiteAppSettingsRepo) Set(ctx context.Context, key, valueJSON string) error {
	_, err := r.db.ExecContext(
		ctx,
		`INSERT INTO app_settings (key, value_json, updated_at) VALUES (?, ?, ?)
		 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json,
		 updated_at = excluded.updated_at`,
		key, valueJSON, time.Now().Unix(),
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	return nil
}

func (r *SQLiteAppSettingsRepo) SetDefault(ctx context.Context, key, valueJSON string) error {
	_, err := r.db.ExecContext(
		ctx,
		`INSERT INTO app_settings(key, value_json, updated_at) VALUES(?, ?, ?)
		 ON CONFLICT(key) DO NOTHING`,
		key, valueJSON, time.Now().Unix(),
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	return nil
}

func (r *SQLiteAppSettingsRepo) CompareAndSet(ctx context.Context, key string, expected *string, valueJSON string) (bool, error) {
	updatedAt := time.Now().Unix()
	var (
		res sql.Result
		err error
	)
	if expected != nil {
		res, err = r.db.ExecContext(
			ctx,
			`UPDATE app_settings SET value_json = ?, updated_at = ?
			 WHERE key = ? AND value_json = ?`,
			valueJSON, updatedAt, key, *expected,
		)
	} else {
		res, err = r.db.ExecContext(
			ctx,
			`INSERT INTO app_settings(key, value_json, updated_at) VALUES(?, ?, ?)
			 ON CONFLICT(key) DO NOTHING`,
			key, valueJSON, updatedAt,
		)
	}
	if err != nil {
		return false, mapSQLiteErr(err)
	}
	rows, err := res.RowsAffected()
	if err != nil {
		return false, mapSQLiteErr(err)
	}
	return rows == 1, nil
}

func (r *SQLiteAppSettingsRepo) Delete(ctx context.Context, key string) error {
	_, err := r.db.ExecContext(ctx, "DELETE FROM app_settings WHERE key = ?", key)
	if err != nil {
		return mapSQLiteErr(err)
	}
	return nil
}

// SeedDefaults installs compatible profile settings without overwriting newer user choices.
func (r *SQLiteAppSettingsRepo) SeedDefaults(
	ctx context.Context,
	values []SettingEntry,
	workspaceKey string,
	repoSelections []RepoSelection,
) error {
	tx, err := r.db.BeginTx(ctx, nil)
	if err != nil {
		return mapSQLiteErr(err)
	}
	defer func() { _ = tx.Rollback() }()

	updatedAt := time.Now().Unix()
	if len(repoSelections) > 0 {
		stmt, err := tx.PrepareContext(
			ctx,
			`UPDATE workspaces SET last_active_repo_id = ?, updated_at = ?
			 WHERE id = ? AND EXISTS (SELECT 1 FROM repos WHERE id = ? AND workspace_id = ?)
			 AND NOT EXISTS (SELECT 1 FROM app_settings WHERE key = ?)`,
		)
		if err != nil {
			return mapSQLiteErr(err)
		}
		defer func() { _ = stmt.Close() }()

		for _, sel := range repoSelections {
			if _, err := stmt.ExecContext(ctx, sel.RepoID, updatedAt, sel.WorkspaceID, sel.RepoID, sel.WorkspaceID, workspaceKey); err != nil {
				return mapSQLiteErr(err)
			}
		}
	}

	ins, err := tx.PrepareContext(
		ctx,
		`INSERT INTO app_settings(key, value_json, updated_at) VALUES(?, ?, ?)
		 ON CONFLICT(key) DO NOTHING`,
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	defer func() { _ = ins.Close() }()

	for _, entry := range values {
		if _, err := ins.ExecContext(ctx, entry.Key, entry.ValueJSON, updatedAt); err != nil {
			return mapSQLiteErr(err)
		}
	}

	if err := tx.Commit(); err != nil {
		return mapSQLiteErr(err)
	}
	return nil
}
