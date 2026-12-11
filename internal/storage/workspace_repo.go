package storage

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"strings"
	"time"

	"github.com/Yangshifu1024/GitWave/internal/domain"
	"github.com/Yangshifu1024/GitWave/internal/domain/errcodes"
)

// WorkspaceRepository defines persistence operations for Workspaces and their RepoRefs.
type WorkspaceRepository interface {
	Create(ctx context.Context, ws domain.Workspace) error
	Get(ctx context.Context, id string) (*domain.Workspace, error)
	ListSummaries(ctx context.Context) ([]domain.WorkspaceSummary, error)
	Rename(ctx context.Context, id, newName string) (int64, error)
	Delete(ctx context.Context, id string) error
	SetActiveRepo(ctx context.Context, workspaceID string, repoID *string) error
	UpdateSettings(ctx context.Context, id string, settings domain.WorkspaceSettings) error
	SetRepoOffline(ctx context.Context, workspaceID, repoID string, offline bool) error

	AddRepo(ctx context.Context, repo domain.RepoRef) error
	RemoveRepo(ctx context.Context, workspaceID, repoID string) error
	ListRepos(ctx context.Context, workspaceID string) ([]domain.RepoRef, error)
	RepoPath(ctx context.Context, workspaceID, repoID string) (string, error)
	MarkRepoMissing(ctx context.Context, workspaceID, repoID string) error
	RelinkRepo(ctx context.Context, workspaceID, repoID, newPath string) error
	UpdateRepoNickname(ctx context.Context, workspaceID, repoID string, nickname *string) error
	ReorderRepos(ctx context.Context, workspaceID string, repoIDs []string) error
}

// SQLiteWorkspaceRepo implements WorkspaceRepository backed by SQLite.
type SQLiteWorkspaceRepo struct {
	db *sql.DB
}

// NewSQLiteWorkspaceRepo wraps an opened SQLite *sql.DB as a WorkspaceRepository.
func NewSQLiteWorkspaceRepo(db *sql.DB) *SQLiteWorkspaceRepo {
	return &SQLiteWorkspaceRepo{db: db}
}

// DB exposes the underlying *sql.DB for lifecycle management and test inspection.
func (r *SQLiteWorkspaceRepo) DB() *sql.DB {
	return r.db
}

// Close closes the underlying database connection.
func (r *SQLiteWorkspaceRepo) Close() error {
	if r.db == nil {
		return nil
	}
	return r.db.Close()
}

func (r *SQLiteWorkspaceRepo) Create(ctx context.Context, ws domain.Workspace) error {
	settingsJSON, err := json.Marshal(ws.Settings)
	if err != nil {
		return mapSerdeErr(err)
	}
	_, err = r.db.ExecContext(
		ctx,
		`INSERT INTO workspaces (id, name, settings_json, last_active_repo_id, created_at, updated_at)
		 VALUES (?, ?, ?, ?, ?, ?)`,
		ws.ID,
		ws.Name,
		string(settingsJSON),
		nullableString(ws.LastActiveRepoID),
		ws.CreatedAt,
		ws.UpdatedAt,
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	return nil
}

func (r *SQLiteWorkspaceRepo) Get(ctx context.Context, id string) (*domain.Workspace, error) {
	row := r.db.QueryRowContext(
		ctx,
		`SELECT id, name, settings_json, last_active_repo_id, created_at, updated_at
		 FROM workspaces WHERE id = ?`,
		id,
	)
	var (
		wsID             string
		name             string
		settingsJSON     string
		lastActiveRepoID sql.NullString
		createdAt        int64
		updatedAt        int64
	)
	err := row.Scan(&wsID, &name, &settingsJSON, &lastActiveRepoID, &createdAt, &updatedAt)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, mapSQLiteErr(err)
	}

	var settings domain.WorkspaceSettings
	if err := json.Unmarshal([]byte(settingsJSON), &settings); err != nil {
		return nil, mapSerdeErr(err)
	}
	if settings.AIFailover == nil {
		settings.AIFailover = []domain.AIProviderConfig{}
	}

	repos, err := r.ListRepos(ctx, wsID)
	if err != nil {
		return nil, err
	}

	return &domain.Workspace{
		ID:               wsID,
		Name:             name,
		Repos:            repos,
		Settings:         settings,
		LastActiveRepoID: nullStringPtr(lastActiveRepoID),
		CreatedAt:        createdAt,
		UpdatedAt:        updatedAt,
	}, nil
}

func (r *SQLiteWorkspaceRepo) ListSummaries(ctx context.Context) ([]domain.WorkspaceSummary, error) {
	rows, err := r.db.QueryContext(
		ctx,
		`SELECT id, name, last_active_repo_id, updated_at
		 FROM workspaces ORDER BY updated_at DESC`,
	)
	if err != nil {
		return nil, mapSQLiteErr(err)
	}
	defer func() { _ = rows.Close() }()

	summaries := []domain.WorkspaceSummary{}
	for rows.Next() {
		var (
			id               string
			name             string
			lastActiveRepoID sql.NullString
			updatedAt        int64
		)
		if scanErr := rows.Scan(&id, &name, &lastActiveRepoID, &updatedAt); scanErr != nil {
			slog.Warn("skipping unreadable workspace row", "error", scanErr)
			continue
		}
		summaries = append(summaries, domain.WorkspaceSummary{
			ID:               id,
			Name:             name,
			LastActiveRepoID: nullStringPtr(lastActiveRepoID),
			UpdatedAt:        updatedAt,
		})
	}
	if err := rows.Err(); err != nil {
		return nil, mapSQLiteErr(err)
	}
	return summaries, nil
}

func (r *SQLiteWorkspaceRepo) Rename(ctx context.Context, id, newName string) (int64, error) {
	updatedAt := time.Now().Unix()
	res, err := r.db.ExecContext(
		ctx,
		"UPDATE workspaces SET name = ?, updated_at = ? WHERE id = ?",
		newName, updatedAt, id,
	)
	if err != nil {
		return 0, mapSQLiteErr(err)
	}
	affected, err := res.RowsAffected()
	if err != nil {
		return 0, mapSQLiteErr(err)
	}
	if affected == 0 {
		return 0, workspaceNotFoundErr(id)
	}
	return updatedAt, nil
}

func (r *SQLiteWorkspaceRepo) Delete(ctx context.Context, id string) error {
	res, err := r.db.ExecContext(ctx, "DELETE FROM workspaces WHERE id = ?", id)
	if err != nil {
		return mapSQLiteErr(err)
	}
	affected, err := res.RowsAffected()
	if err != nil {
		return mapSQLiteErr(err)
	}
	if affected == 0 {
		return workspaceNotFoundErr(id)
	}
	return nil
}

func (r *SQLiteWorkspaceRepo) SetActiveRepo(ctx context.Context, workspaceID string, repoID *string) error {
	res, err := r.db.ExecContext(
		ctx,
		"UPDATE workspaces SET last_active_repo_id = ?, updated_at = ? WHERE id = ?",
		nullableString(repoID), time.Now().Unix(), workspaceID,
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	affected, err := res.RowsAffected()
	if err != nil {
		return mapSQLiteErr(err)
	}
	if affected == 0 {
		return workspaceNotFoundErr(workspaceID)
	}
	return nil
}

func (r *SQLiteWorkspaceRepo) UpdateSettings(ctx context.Context, id string, settings domain.WorkspaceSettings) error {
	settingsJSON, err := json.Marshal(settings)
	if err != nil {
		return mapSerdeErr(err)
	}
	res, err := r.db.ExecContext(
		ctx,
		"UPDATE workspaces SET settings_json = ?, updated_at = ? WHERE id = ?",
		string(settingsJSON), time.Now().Unix(), id,
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	affected, err := res.RowsAffected()
	if err != nil {
		return mapSQLiteErr(err)
	}
	if affected == 0 {
		return workspaceNotFoundErr(id)
	}
	return nil
}

func (r *SQLiteWorkspaceRepo) SetRepoOffline(ctx context.Context, workspaceID, repoID string, offline bool) error {
	defaultsBytes, err := json.Marshal(domain.DefaultWorkspaceSettings())
	if err != nil {
		return mapSerdeErr(err)
	}
	defaults := string(defaultsBytes)
	offlineLiteral := "false"
	if offline {
		offlineLiteral = "true"
	}
	res, err := r.db.ExecContext(
		ctx,
		`UPDATE repos SET settings_override_json = NULLIF(
			json_set(COALESCE(settings_override_json, ?), '$.ai_offline', json(?)), ?
		) WHERE workspace_id = ? AND id = ?`,
		defaults, offlineLiteral, defaults, workspaceID, repoID,
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	affected, err := res.RowsAffected()
	if err != nil {
		return mapSQLiteErr(err)
	}
	if affected == 0 {
		return repoNotFoundInWSErr(workspaceID, repoID, "Repository not found")
	}
	return nil
}

func (r *SQLiteWorkspaceRepo) AddRepo(ctx context.Context, repo domain.RepoRef) error {
	var overrideJSON sql.NullString
	if repo.SettingsOverride != nil {
		raw, err := json.Marshal(repo.SettingsOverride)
		if err != nil {
			return mapSerdeErr(err)
		}
		overrideJSON = sql.NullString{String: string(raw), Valid: true}
	}
	statusStr := repoStatusToDB(repo.Status)
	_, err := r.db.ExecContext(
		ctx,
		`INSERT INTO repos
		 (id, workspace_id, path, nickname, settings_override_json, status, missing_at, added_at, position)
		 VALUES (?, ?, ?, ?, ?, ?, ?, ?,
		         (SELECT COALESCE(MAX(position), -1) + 1 FROM repos WHERE workspace_id = ?))`,
		repo.ID,
		repo.WorkspaceID,
		repo.Path,
		nullableString(repo.Nickname),
		overrideJSON,
		statusStr,
		nullableInt64(repo.MissingSince),
		repo.AddedAt,
		repo.WorkspaceID,
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	return nil
}

func (r *SQLiteWorkspaceRepo) RemoveRepo(ctx context.Context, workspaceID, repoID string) error {
	tx, err := r.db.BeginTx(ctx, nil)
	if err != nil {
		return mapSQLiteErr(err)
	}
	defer func() { _ = tx.Rollback() }()

	res, err := tx.ExecContext(
		ctx,
		"DELETE FROM repos WHERE id = ? AND workspace_id = ?",
		repoID, workspaceID,
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	affected, err := res.RowsAffected()
	if err != nil {
		return mapSQLiteErr(err)
	}
	if affected == 0 {
		return repoNotFoundInWSErr(workspaceID, repoID, fmt.Sprintf("repo not found: %s in workspace %s", repoID, workspaceID))
	}

	if _, err := tx.ExecContext(
		ctx,
		`UPDATE workspaces SET last_active_repo_id = NULL
		 WHERE id = ? AND last_active_repo_id = ?`,
		workspaceID, repoID,
	); err != nil {
		return mapSQLiteErr(err)
	}

	if err := tx.Commit(); err != nil {
		return mapSQLiteErr(err)
	}
	return nil
}

// RepoPath resolves the current path in one indexed query. A LEFT JOIN distinguishes
// a missing workspace from a missing or foreign repository without loading settings.
func (r *SQLiteWorkspaceRepo) RepoPath(ctx context.Context, workspaceID, repoID string) (string, error) {
	var path sql.NullString
	err := r.db.QueryRowContext(ctx, `SELECT r.path FROM workspaces w LEFT JOIN repos r
		ON r.workspace_id = w.id AND r.id = ? WHERE w.id = ?`, repoID, workspaceID).Scan(&path)
	if err == sql.ErrNoRows {
		return "", domain.NewProtocolErrorWith(errcodes.UsecaseWorkspaceNotFound, fmt.Sprintf("workspace not found: %s", workspaceID), domain.ErrorParam{Key: "id", Value: workspaceID})
	}
	if err != nil {
		return "", mapSQLiteErr(err)
	}
	if !path.Valid {
		return "", domain.NewProtocolErrorWith(errcodes.UsecaseRepoNotFound, fmt.Sprintf("repo not found: %s", repoID), domain.ErrorParam{Key: "repo_id", Value: repoID})
	}
	return path.String, nil
}

func (r *SQLiteWorkspaceRepo) ListRepos(ctx context.Context, workspaceID string) ([]domain.RepoRef, error) {
	rows, err := r.db.QueryContext(
		ctx,
		`SELECT id, workspace_id, path, nickname, settings_override_json,
		        status, missing_at, added_at
		 FROM repos WHERE workspace_id = ? ORDER BY position, added_at`,
		workspaceID,
	)
	if err != nil {
		return nil, mapSQLiteErr(err)
	}
	defer func() { _ = rows.Close() }()

	repos := []domain.RepoRef{}
	for rows.Next() {
		var (
			id           string
			wsID         string
			path         string
			nickname     sql.NullString
			overrideJSON sql.NullString
			statusStr    string
			missingAt    sql.NullInt64
			addedAt      int64
		)
		if scanErr := rows.Scan(&id, &wsID, &path, &nickname, &overrideJSON, &statusStr, &missingAt, &addedAt); scanErr != nil {
			slog.Warn("skipping unreadable repo row", "error", scanErr)
			continue
		}

		var status domain.RepoStatus
		switch statusStr {
		case "missing":
			status = domain.RepoStatusMissing
		case "active":
			status = domain.RepoStatusActive
		default:
			slog.Warn("unknown repo status; treating as Active", "repo_id", id, "status", statusStr)
			status = domain.RepoStatusActive
		}

		var override *domain.WorkspaceSettings
		if overrideJSON.Valid {
			var parsed domain.WorkspaceSettings
			if err := json.Unmarshal([]byte(overrideJSON.String), &parsed); err != nil {
				slog.Warn("skipping unreadable repo settings_override_json", "repo_id", id, "error", err)
				continue
			}
			if parsed.AIFailover == nil {
				parsed.AIFailover = []domain.AIProviderConfig{}
			}
			override = &parsed
		}

		repos = append(repos, domain.RepoRef{
			ID:               id,
			WorkspaceID:      wsID,
			Path:             path,
			Nickname:         nullStringPtr(nickname),
			SettingsOverride: override,
			Status:           status,
			MissingSince:     nullInt64Ptr(missingAt),
			AddedAt:          addedAt,
		})
	}
	if err := rows.Err(); err != nil {
		return nil, mapSQLiteErr(err)
	}
	return repos, nil
}

func (r *SQLiteWorkspaceRepo) MarkRepoMissing(ctx context.Context, workspaceID, repoID string) error {
	res, err := r.db.ExecContext(
		ctx,
		`UPDATE repos SET status = 'missing', missing_at = ?
		 WHERE id = ? AND workspace_id = ?`,
		time.Now().Unix(), repoID, workspaceID,
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	affected, err := res.RowsAffected()
	if err != nil {
		return mapSQLiteErr(err)
	}
	if affected == 0 {
		return repoNotFoundErr(repoID)
	}
	return nil
}

func (r *SQLiteWorkspaceRepo) RelinkRepo(ctx context.Context, workspaceID, repoID, newPath string) error {
	res, err := r.db.ExecContext(
		ctx,
		`UPDATE repos SET path = ?, status = 'active', missing_at = NULL
		 WHERE id = ? AND workspace_id = ?`,
		newPath, repoID, workspaceID,
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	affected, err := res.RowsAffected()
	if err != nil {
		return mapSQLiteErr(err)
	}
	if affected == 0 {
		return repoNotFoundErr(repoID)
	}
	return nil
}

// UpdateRepoNickname updates or clears a repository's optional display nickname.
func (r *SQLiteWorkspaceRepo) UpdateRepoNickname(ctx context.Context, workspaceID, repoID string, nickname *string) error {
	var clean *string
	if nickname != nil {
		trimmed := strings.TrimSpace(*nickname)
		if trimmed != "" {
			clean = &trimmed
		}
	}
	res, err := r.db.ExecContext(
		ctx,
		`UPDATE repos SET nickname = ? WHERE id = ? AND workspace_id = ?`,
		nullableString(clean), repoID, workspaceID,
	)
	if err != nil {
		return mapSQLiteErr(err)
	}
	affected, err := res.RowsAffected()
	if err != nil {
		return mapSQLiteErr(err)
	}
	if affected == 0 {
		return repoNotFoundInWSErr(workspaceID, repoID, "Repository not found")
	}
	return nil
}

func (r *SQLiteWorkspaceRepo) ReorderRepos(ctx context.Context, workspaceID string, repoIDs []string) error {
	current, err := r.ListRepos(ctx, workspaceID)
	if err != nil {
		return err
	}
	if !isExactPermutation(current, repoIDs) {
		return domain.NewProtocolErrorWith(
			errcodes.PersistReorderMismatch,
			fmt.Sprintf("reorder ids do not match repos of workspace %s", workspaceID),
			domain.ErrorParam{Key: "workspace_id", Value: workspaceID},
		)
	}

	tx, err := r.db.BeginTx(ctx, nil)
	if err != nil {
		return mapSQLiteErr(err)
	}
	defer func() { _ = tx.Rollback() }()

	for idx, repoID := range repoIDs {
		res, err := tx.ExecContext(
			ctx,
			"UPDATE repos SET position = ? WHERE id = ? AND workspace_id = ?",
			int64(idx), repoID, workspaceID,
		)
		if err != nil {
			return mapSQLiteErr(err)
		}
		affected, err := res.RowsAffected()
		if err != nil {
			return mapSQLiteErr(err)
		}
		if affected == 0 {
			return repoNotFoundErr(repoID)
		}
	}
	if err := tx.Commit(); err != nil {
		return mapSQLiteErr(err)
	}
	return nil
}

func isExactPermutation(current []domain.RepoRef, repoIDs []string) bool {
	if len(current) != len(repoIDs) {
		return false
	}
	seen := make(map[string]struct{}, len(repoIDs))
	for _, id := range repoIDs {
		if _, dup := seen[id]; dup {
			return false
		}
		seen[id] = struct{}{}
	}
	for _, r := range current {
		if _, ok := seen[r.ID]; !ok {
			return false
		}
	}
	return true
}

func repoStatusToDB(status domain.RepoStatus) string {
	if status == domain.RepoStatusMissing {
		return "missing"
	}
	return "active"
}

func nullableString(p *string) sql.NullString {
	if p == nil {
		return sql.NullString{}
	}
	return sql.NullString{String: *p, Valid: true}
}

func nullStringPtr(n sql.NullString) *string {
	if !n.Valid {
		return nil
	}
	v := n.String
	return &v
}

func nullableInt64(p *int64) sql.NullInt64 {
	if p == nil {
		return sql.NullInt64{}
	}
	return sql.NullInt64{Int64: *p, Valid: true}
}

func nullInt64Ptr(n sql.NullInt64) *int64 {
	if !n.Valid {
		return nil
	}
	v := n.Int64
	return &v
}

func workspaceNotFoundErr(id string) error {
	return domain.NewProtocolErrorWith(
		errcodes.PersistWorkspaceNotFound,
		fmt.Sprintf("workspace not found: %s", id),
		domain.ErrorParam{Key: "id", Value: id},
	)
}

func repoNotFoundErr(repoID string) error {
	return domain.NewProtocolErrorWith(
		errcodes.PersistRepoNotFound,
		fmt.Sprintf("repo not found: %s", repoID),
		domain.ErrorParam{Key: "repo_id", Value: repoID},
	)
}

func repoNotFoundInWSErr(workspaceID, repoID, message string) error {
	return domain.NewProtocolErrorWith(
		errcodes.PersistRepoNotFoundInWS,
		message,
		domain.ErrorParam{Key: "repo_id", Value: repoID},
		domain.ErrorParam{Key: "workspace_id", Value: workspaceID},
	)
}
