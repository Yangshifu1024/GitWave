//! Seed NSH settings from a GPUI layout profile when they have no saved value.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension};

use super::super::desktop_preferences::{
    FontPreference, LayoutRatios, APPEARANCE_KEY, AUTO_UPDATE_KEY, DEFAULT_SHORTCUTS, EDITOR_KEY,
    LANGUAGE_KEY, LAYOUT_KEY, REPLY_LANGUAGE_KEY, SHORTCUTS_KEY, TERMINAL_KEY,
};
use crate::infrastructure::{
    ai::sanitize_ai_language,
    persistence::{AppSettingsRepository, SqliteAppSettingsRepo, WorkspaceRepository},
};

const IMPORTED: &str = "nsh.gpui_preferences_imported";
const IMPORTED_APPEARANCE: &str = "nsh.gpui_appearance_imported";

pub(super) fn paths() -> impl Iterator<Item = PathBuf> {
    dirs::config_local_dir().into_iter().flat_map(|directory| {
        [
            directory.join("GitWave/layout-gpui.db"),
            directory.join("GitWave-GPUI-Preview/layout.db"),
        ]
    })
}

pub(super) fn seed(
    settings: &SqliteAppSettingsRepo,
    workspaces: &impl WorkspaceRepository,
    workspace_key: &'static str,
) -> Result<(), Box<dyn std::error::Error>> {
    let previously_imported = settings.get(IMPORTED)?.is_some();
    if previously_imported && settings.get(IMPORTED_APPEARANCE)?.is_some() {
        return Ok(());
    }
    let Some(path) = paths().find(|path| path.is_file()) else {
        return Ok(());
    };
    seed_from_file(
        settings,
        workspaces,
        workspace_key,
        &path,
        previously_imported,
    )
}

fn seed_from_file(
    settings: &SqliteAppSettingsRepo,
    workspaces: &impl WorkspaceRepository,
    workspace_key: &str,
    path: &Path,
    previously_imported: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut values = vec![(IMPORTED_APPEARANCE, "true".to_owned())];
    if !previously_imported {
        values.push((IMPORTED, "true".to_owned()));
    }

    if !previously_imported && table_exists(&db, "splits")? {
        let mut rows = db.prepare("SELECT name, ratio FROM splits")?;
        let ratios = rows
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        if let Some(layout) = LayoutRatios::from_legacy(ratios) {
            values.push((LAYOUT_KEY, serde_json::to_string(&layout)?));
        }
    }
    if table_exists(&db, "appearance")? {
        let mut rows = db.prepare("SELECT name, value FROM appearance")?;
        for pair in rows.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (key, value) = pair?;
            if let Some(preference) = FontPreference::ALL
                .into_iter()
                .find(|pref| pref.key() == key)
            {
                values.push((
                    preference.key(),
                    serde_json::json!(preference.normalize(&value)).to_string(),
                ));
            }
            if previously_imported {
                continue;
            }
            match key.as_str() {
                APPEARANCE_KEY if matches!(value.as_str(), "system" | "light" | "dark") => {
                    values.push((APPEARANCE_KEY, serde_json::json!(value).to_string()))
                }
                LANGUAGE_KEY if matches!(value.as_str(), "system" | "en" | "zh-CN") => {
                    values.push((LANGUAGE_KEY, serde_json::json!(value).to_string()))
                }
                REPLY_LANGUAGE_KEY => {
                    if let Some(language) = sanitize_ai_language(Some(&value)) {
                        values.push((REPLY_LANGUAGE_KEY, serde_json::json!(language).to_string()));
                    }
                }
                "gitwave-auto-update" if matches!(value.as_str(), "true" | "false") => {
                    values.push((AUTO_UPDATE_KEY, value))
                }
                "gitwave.palette-shortcut" => {
                    let chord = value.to_ascii_lowercase();
                    if matches!(chord.as_str(), "mod+k" | "mod+shift+k" | "mod+alt+k") {
                        let mut shortcuts = DEFAULT_SHORTCUTS;
                        shortcuts[3] = &chord;
                        values.push((SHORTCUTS_KEY, serde_json::to_string(&shortcuts)?));
                    }
                }
                _ => {}
            }
        }
    }
    if !previously_imported && table_exists(&db, "external_tools")? {
        let mut rows = db.prepare("SELECT kind, tool FROM external_tools")?;
        for pair in rows.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (kind, tool) = pair?;
            let key = match kind.as_str() {
                "terminal" => TERMINAL_KEY,
                "editor" => EDITOR_KEY,
                _ => continue,
            };
            if !tool.trim().is_empty() {
                values.push((key, serde_json::json!(tool).to_string()));
            }
        }
    }
    if !previously_imported
        && let Some(selected) = active_workspace(&db)?
        && workspaces.get(&selected)?.is_some()
    {
        values.push((workspace_key, serde_json::json!(selected).to_string()));
    }
    let repo_selections = if !previously_imported && table_exists(&db, "workspace_history")? {
        let mut history =
            db.prepare("SELECT workspace, repo FROM workspace_history WHERE repo IS NOT NULL")?;
        history
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        Vec::new()
    };
    settings.seed_defaults(&values, workspace_key, &repo_selections)?;
    Ok(())
}

fn table_exists(db: &Connection, name: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [name],
        |row| row.get(0),
    )
}

fn active_workspace(db: &Connection) -> rusqlite::Result<Option<String>> {
    if table_exists(db, "workspace_selection")? {
        return Ok(db
            .query_row(
                "SELECT workspace FROM workspace_selection WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .optional()?
            .flatten());
    }
    if table_exists(db, "workspace_history")? {
        return db
            .query_row(
                "SELECT workspace FROM workspace_history ORDER BY visit DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional();
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        application::{catalog::ACTIVE_WORKSPACE, desktop_preferences::LayoutDivider},
        domain::workspace::{RepoRef, RepoStatus, Workspace},
        infrastructure::persistence::{sqlite, SqliteWorkspaceRepo},
    };

    #[test]
    fn imports_legacy_defaults_and_selections_without_replacing_saved_values() {
        let directory = tempfile::tempdir().expect("private test directory");
        let state = directory.path().join("state.db");
        let workspaces =
            SqliteWorkspaceRepo::new(sqlite::open_at(&state).expect("workspace store"));
        let settings = SqliteAppSettingsRepo::open_at(&state).expect("settings store");
        workspaces
            .create(&Workspace {
                id: "waves".into(),
                name: "Waves".into(),
                repos: Vec::new(),
                settings: Default::default(),
                last_active_repo_id: None,
                created_at: 1,
                updated_at: 1,
            })
            .expect("workspace");
        workspaces
            .add_repo(&RepoRef {
                id: "example".into(),
                workspace_id: "waves".into(),
                path: "example".into(),
                nickname: None,
                settings_override: None,
                status: RepoStatus::Active,
                missing_since: None,
                added_at: 1,
            })
            .expect("repository");
        settings
            .set(APPEARANCE_KEY, r#""dark""#)
            .expect("saved theme");

        let legacy = directory.path().join("layout-gpui.db");
        Connection::open(&legacy)
            .expect("legacy database")
            .execute_batch(
                "CREATE TABLE splits (name TEXT, ratio REAL);
                 INSERT INTO splits VALUES ('navigator', 90);
                 CREATE TABLE appearance (name TEXT, value TEXT);
                 INSERT INTO appearance VALUES ('gitwave-theme', 'light'),
                     ('gitwave-font-mono-size', ' 26 ');
                 CREATE TABLE workspace_selection (singleton INTEGER, workspace TEXT);
                 INSERT INTO workspace_selection VALUES (1, 'waves');
                 CREATE TABLE workspace_history (workspace TEXT, repo TEXT, visit INTEGER);
                 INSERT INTO workspace_history VALUES ('waves', 'example', 1);",
            )
            .expect("legacy profile fixture");

        seed_from_file(&settings, &workspaces, ACTIVE_WORKSPACE, &legacy, false)
            .expect("import profile");
        let get = |key| {
            settings
                .get(key)
                .expect("read setting")
                .expect("setting exists")
        };
        assert_eq!(get(APPEARANCE_KEY), r#""dark""#);
        assert_eq!(get(FontPreference::MonoSize.key()), r#""20""#);
        assert_eq!(get(ACTIVE_WORKSPACE), r#""waves""#);
        assert_eq!(get(IMPORTED), "true");
        assert_eq!(get(IMPORTED_APPEARANCE), "true");

        let ratios: LayoutRatios = serde_json::from_str(&get(LAYOUT_KEY)).expect("layout JSON");
        assert_eq!(ratios.get(LayoutDivider::Navigator), 0.32);
        assert_eq!(
            workspaces
                .get("waves")
                .expect("read workspace")
                .expect("workspace exists")
                .last_active_repo_id
                .as_deref(),
            Some("example")
        );
    }
}
