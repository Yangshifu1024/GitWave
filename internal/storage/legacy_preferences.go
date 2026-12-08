package storage

import (
	"context"
	"database/sql"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"

	"github.com/Yangshifu1024/GitWave/internal/domain"
)

const (
	importedLegacyKey           = "nsh.gpui_preferences_imported"
	importedLegacyAppearanceKey = "nsh.gpui_appearance_imported"
)

func legacyPreferencePaths() []string {
	dir, ok := resolveLocalConfigDir()
	if !ok {
		return nil
	}
	return []string{
		filepath.Join(dir, "GitWave", "layout-gpui.db"),
		filepath.Join(dir, "GitWave-GPUI-Preview", "layout.db"),
	}
}

func seedLegacyPreferences(
	settings *SQLiteAppSettingsRepo,
	workspaces WorkspaceRepository,
	workspaceKey string,
) error {
	ctx := context.Background()
	_, previouslyImported, err := settings.Get(ctx, importedLegacyKey)
	if err != nil {
		return err
	}
	_, importedAppearance, err := settings.Get(ctx, importedLegacyAppearanceKey)
	if err != nil {
		return err
	}
	if previouslyImported && importedAppearance {
		return nil
	}

	for _, candidate := range legacyPreferencePaths() {
		info, statErr := os.Stat(candidate)
		if statErr == nil && !info.IsDir() {
			return seedLegacyFromFile(ctx, settings, workspaces, workspaceKey, candidate, previouslyImported)
		}
	}
	return nil
}

func seedLegacyFromFile(
	ctx context.Context,
	settings *SQLiteAppSettingsRepo,
	workspaces WorkspaceRepository,
	workspaceKey string,
	path string,
	previouslyImported bool,
) error {
	dsn := "file:" + filepath.ToSlash(path) + "?mode=ro"
	db, err := sql.Open("sqlite", dsn)
	if err != nil {
		return err
	}
	defer func() { _ = db.Close() }()
	db.SetMaxOpenConns(1)

	values := []SettingEntry{{Key: importedLegacyAppearanceKey, ValueJSON: "true"}}
	if !previouslyImported {
		values = append(values, SettingEntry{Key: importedLegacyKey, ValueJSON: "true"})
	}

	if !previouslyImported {
		hasSplits, err := legacyTableExists(ctx, db, "splits")
		if err != nil {
			return err
		}
		if hasSplits {
			rows, err := db.QueryContext(ctx, "SELECT name, ratio FROM splits")
			if err != nil {
				return err
			}
			var ratios []domain.LegacyRatioEntry
			for rows.Next() {
				var name string
				var pct float32
				if err := rows.Scan(&name, &pct); err != nil {
					_ = rows.Close()
					return err
				}
				ratios = append(ratios, domain.LegacyRatioEntry{Name: name, Percent: pct})
			}
			if err := rows.Err(); err != nil {
				_ = rows.Close()
				return err
			}
			_ = rows.Close()
			if layout := domain.LayoutRatiosFromLegacy(ratios); layout != nil {
				raw, err := json.Marshal(layout)
				if err != nil {
					return err
				}
				values = append(values, SettingEntry{Key: domain.LayoutKey, ValueJSON: string(raw)})
			}
		}
	}

	hasAppearance, err := legacyTableExists(ctx, db, "appearance")
	if err != nil {
		return err
	}
	if hasAppearance {
		rows, err := db.QueryContext(ctx, "SELECT name, value FROM appearance")
		if err != nil {
			return err
		}
		type kv struct{ k, v string }
		var pairs []kv
		for rows.Next() {
			var k, v string
			if err := rows.Scan(&k, &v); err != nil {
				_ = rows.Close()
				return err
			}
			pairs = append(pairs, kv{k, v})
		}
		if err := rows.Err(); err != nil {
			_ = rows.Close()
			return err
		}
		_ = rows.Close()

		for _, pair := range pairs {
			for _, pref := range domain.AllFontPreferences {
				if pref.Key() == pair.k {
					normJSON, err := json.Marshal(pref.Normalize(pair.v))
					if err != nil {
						return err
					}
					values = append(values, SettingEntry{Key: pref.Key(), ValueJSON: string(normJSON)})
					break
				}
			}
			if previouslyImported {
				continue
			}
			switch pair.k {
			case domain.AppearanceKey:
				if pair.v == "system" || pair.v == "light" || pair.v == "dark" {
					raw, _ := json.Marshal(pair.v)
					values = append(values, SettingEntry{Key: domain.AppearanceKey, ValueJSON: string(raw)})
				}
			case domain.LanguageKey:
				if pair.v == "system" || pair.v == "en" || pair.v == "zh-CN" {
					raw, _ := json.Marshal(pair.v)
					values = append(values, SettingEntry{Key: domain.LanguageKey, ValueJSON: string(raw)})
				}
			case domain.ReplyLanguageKey:
				v := pair.v
				if lang, ok := domain.SanitizeAILanguage(&v); ok {
					raw, _ := json.Marshal(lang)
					values = append(values, SettingEntry{Key: domain.ReplyLanguageKey, ValueJSON: string(raw)})
				}
			case "gitwave-auto-update":
				if pair.v == "true" || pair.v == "false" {
					values = append(values, SettingEntry{Key: domain.AutoUpdateKey, ValueJSON: pair.v})
				}
			case "gitwave.palette-shortcut":
				chord := strings.ToLower(pair.v)
				if chord == "mod+k" || chord == "mod+shift+k" || chord == "mod+alt+k" {
					shortcuts := domain.DefaultShortcuts
					shortcuts[3] = chord
					raw, _ := json.Marshal(shortcuts)
					values = append(values, SettingEntry{Key: domain.ShortcutsKey, ValueJSON: string(raw)})
				}
			}
		}
	}

	if !previouslyImported {
		hasExtTools, err := legacyTableExists(ctx, db, "external_tools")
		if err != nil {
			return err
		}
		if hasExtTools {
			rows, err := db.QueryContext(ctx, "SELECT kind, tool FROM external_tools")
			if err != nil {
				return err
			}
			for rows.Next() {
				var kind, tool string
				if err := rows.Scan(&kind, &tool); err != nil {
					_ = rows.Close()
					return err
				}
				var key string
				switch kind {
				case "terminal":
					key = domain.TerminalKey
				case "editor":
					key = domain.EditorKey
				default:
					continue
				}
				if strings.TrimSpace(tool) != "" {
					raw, _ := json.Marshal(tool)
					values = append(values, SettingEntry{Key: key, ValueJSON: string(raw)})
				}
			}
			if err := rows.Err(); err != nil {
				_ = rows.Close()
				return err
			}
			_ = rows.Close()
		}

		selected, ok, err := legacyActiveWorkspace(ctx, db)
		if err != nil {
			return err
		}
		if ok {
			ws, err := workspaces.Get(ctx, selected)
			if err != nil {
				return err
			}
			if ws != nil {
				raw, _ := json.Marshal(selected)
				values = append(values, SettingEntry{Key: workspaceKey, ValueJSON: string(raw)})
			}
		}
	}

	var repoSelections []RepoSelection
	if !previouslyImported {
		hasHistory, err := legacyTableExists(ctx, db, "workspace_history")
		if err != nil {
			return err
		}
		if hasHistory {
			rows, err := db.QueryContext(ctx, "SELECT workspace, repo FROM workspace_history WHERE repo IS NOT NULL")
			if err != nil {
				return err
			}
			for rows.Next() {
				var wsID, repoID string
				if err := rows.Scan(&wsID, &repoID); err != nil {
					_ = rows.Close()
					return err
				}
				repoSelections = append(repoSelections, RepoSelection{WorkspaceID: wsID, RepoID: repoID})
			}
			if err := rows.Err(); err != nil {
				_ = rows.Close()
				return err
			}
			_ = rows.Close()
		}
	}

	return settings.SeedDefaults(ctx, values, workspaceKey, repoSelections)
}

func legacyTableExists(ctx context.Context, db *sql.DB, name string) (bool, error) {
	var exists int
	err := db.QueryRowContext(
		ctx,
		"SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?)",
		name,
	).Scan(&exists)
	if err != nil {
		return false, err
	}
	return exists != 0, nil
}

func legacyActiveWorkspace(ctx context.Context, db *sql.DB) (string, bool, error) {
	hasSel, err := legacyTableExists(ctx, db, "workspace_selection")
	if err != nil {
		return "", false, err
	}
	if hasSel {
		var ws sql.NullString
		err := db.QueryRowContext(ctx, "SELECT workspace FROM workspace_selection WHERE singleton = 1").Scan(&ws)
		if err == sql.ErrNoRows {
			return "", false, nil
		}
		if err != nil {
			return "", false, err
		}
		if ws.Valid {
			return ws.String, true, nil
		}
		return "", false, nil
	}

	hasHistory, err := legacyTableExists(ctx, db, "workspace_history")
	if err != nil {
		return "", false, err
	}
	if hasHistory {
		var ws string
		err := db.QueryRowContext(ctx, "SELECT workspace FROM workspace_history ORDER BY visit DESC LIMIT 1").Scan(&ws)
		if err == sql.ErrNoRows {
			return "", false, nil
		}
		if err != nil {
			return "", false, err
		}
		return ws, true, nil
	}
	return "", false, nil
}
