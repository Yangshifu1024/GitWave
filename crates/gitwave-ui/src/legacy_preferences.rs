//! Seed NSH settings from a GPUI layout profile when they have no saved value.

use gitwave_core::infrastructure::{
    ai::sanitize_ai_language,
    persistence::{AppSettingsRepository, SqliteAppSettingsRepo, WorkspaceRepository},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::{
    ai_preview::REPLY_LANGUAGE_KEY,
    appearance::Preference,
    external_tools::Tool,
    layout::{self, Ratios},
    locale,
    settings::{APPEARANCE_KEY, AUTO_UPDATE_KEY, DEFAULT_SHORTCUTS, SHORTCUTS_KEY},
};

const IMPORTED: &str = "nsh.gpui_preferences_imported";

pub(crate) fn seed(
    settings: &SqliteAppSettingsRepo,
    workspaces: &impl WorkspaceRepository,
    workspace_key: &'static str,
) -> Result<(), Box<dyn std::error::Error>> {
    let previously_imported = settings.get(IMPORTED)?.is_some();
    const IMPORTED_APPEARANCE: &str = "nsh.gpui_appearance_imported";
    if previously_imported && settings.get(IMPORTED_APPEARANCE)?.is_some() {
        return Ok(());
    }
    let Some(config) = dirs::config_local_dir() else {
        return Ok(());
    };
    let Some(path) = [
        config.join("GitWave/layout-gpui.db"),
        config.join("GitWave-GPUI-Preview/layout.db"),
    ]
    .into_iter()
    .find(|path| path.is_file()) else {
        return Ok(());
    };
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
        if let Some(layout) = Ratios::from_legacy(ratios) {
            values.push((layout::KEY, serde_json::to_string(&layout)?));
        }
    }
    if table_exists(&db, "appearance")? {
        let mut rows = db.prepare("SELECT name, value FROM appearance")?;
        for pair in rows.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (key, value) = pair?;
            if let Some(preference) = Preference::ALL.into_iter().find(|pref| pref.key() == key) {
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
                locale::LANGUAGE_KEY if matches!(value.as_str(), "system" | "en" | "zh-CN") => {
                    values.push((locale::LANGUAGE_KEY, serde_json::json!(value).to_string()))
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
                "terminal" => Tool::Terminal.key(),
                "editor" => Tool::Editor.key(),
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
