//! Private preview settings. Only this database receives UI preference writes.
use crate::{data, external_tool_picker::Kind as ExternalTool, split::Divider};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::mpsc,
    thread,
};

enum Change {
    Split(Divider, f32),
    Selection(String, Option<String>),
    ForgetWorkspace(String),
    ForgetRepo(String, String),
    ExternalTool(ExternalTool, String),
    Appearance(String, String),
    ForgetAppearance(String),
}

struct Writer {
    sender: Option<mpsc::Sender<Change>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Default)]
pub struct Preferences {
    pub ratios: HashMap<Divider, f32>,
    pub last_workspace: Option<String>,
    last_repos: HashMap<String, Option<String>>,
    external_tools: HashMap<ExternalTool, String>,
    appearance: HashMap<String, String>,
    /// Keys the user cleared. A later WebView export must not fill them again.
    appearance_cleared: HashSet<String>,
    selection_owned: bool,
    writer: Option<Writer>,
}

impl Preferences {
    pub fn load(catalog: &Path, stable_profile: bool) -> Result<Self> {
        let preview = data::preferences_path()?;
        let stable = data::stable_preferences_path()?;
        if stable_profile {
            Self::open(&stable, None, &[catalog, &preview])
        } else {
            Self::open(
                &preview,
                Some(&data::stable_directory()?),
                &[catalog, &stable],
            )
        }
    }

    fn open(path: &Path, stable: Option<&Path>, protected_databases: &[&Path]) -> Result<Self> {
        data::prepare_private_database(path, stable, protected_databases)?;
        let mut db = Connection::open(path)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS splits(name TEXT PRIMARY KEY, ratio REAL NOT NULL);
             CREATE TABLE IF NOT EXISTS workspace_history(
                 visit INTEGER PRIMARY KEY, workspace TEXT NOT NULL UNIQUE, repo TEXT
             );
             CREATE TABLE IF NOT EXISTS workspace_selection(
                 singleton INTEGER PRIMARY KEY CHECK (singleton = 1), workspace TEXT
             );
             INSERT OR IGNORE INTO workspace_selection(singleton, workspace)
                 VALUES (1, (SELECT workspace FROM workspace_history ORDER BY visit DESC LIMIT 1));
             CREATE TABLE IF NOT EXISTS external_tools(kind TEXT PRIMARY KEY, tool TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS preference_flags(name TEXT PRIMARY KEY, value INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS appearance(name TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS appearance_cleared(name TEXT PRIMARY KEY);",
        )?;
        let mut prefs = Self::default();
        {
            let mut query = db.prepare("SELECT name, ratio FROM splits")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                if let Some(id) = Divider::from_key(row.get_ref(0)?.as_str()?) {
                    prefs.ratios.insert(id, id.clamp(row.get(1)?));
                }
            }
        }
        {
            prefs.last_workspace = db.query_row(
                "SELECT workspace FROM workspace_selection WHERE singleton = 1",
                [],
                |row| row.get(0),
            )?;
            let mut query = db.prepare("SELECT workspace, repo FROM workspace_history")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let workspace: String = row.get(0)?;
                prefs.last_repos.insert(workspace, row.get(1)?);
            }
        }
        let stored_selection = db
            .query_row(
                "SELECT value FROM preference_flags WHERE name = 'selection_owned'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some_and(|value| value != 0);
        prefs.selection_owned =
            stored_selection || prefs.last_workspace.is_some() || !prefs.last_repos.is_empty();
        if prefs.selection_owned && !stored_selection {
            db.execute(
                "INSERT INTO preference_flags(name, value) VALUES('selection_owned', 1)",
                [],
            )?;
        }
        {
            let mut query = db.prepare("SELECT kind, tool FROM external_tools")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                if let Some(kind) = ExternalTool::from_key(row.get_ref(0)?.as_str()?) {
                    prefs.external_tools.insert(kind, row.get(1)?);
                }
            }
        }
        {
            let mut query = db.prepare("SELECT name, value FROM appearance")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                prefs
                    .appearance
                    .insert(row.get::<_, String>(0)?, row.get(1)?);
            }
        }
        {
            let mut query = db.prepare("SELECT name FROM appearance_cleared")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(0)?;
                if !prefs.appearance.contains_key(&name) {
                    prefs.appearance_cleared.insert(name);
                }
            }
        }

        let (sender, changes) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("preview preferences".into())
            .spawn(move || {
                while let Ok(first) = changes.recv() {
                    let mut ratios = HashMap::new();
                    for change in std::iter::once(first).chain(changes.try_iter()) {
                        match change {
                            Change::Split(id, ratio) => {
                                ratios.insert(id, ratio);
                            }
                            Change::Selection(workspace, repo) => {
                                if let Err(error) = save_selection(&mut db, workspace, repo) {
                                    eprintln!("Save preview selection: {error}");
                                }
                            }
                            Change::ForgetWorkspace(workspace) => {
                                if let Err(error) = forget_workspace(&mut db, workspace) {
                                    eprintln!("Forget preview workspace: {error}");
                                }
                            }
                            Change::ForgetRepo(workspace, repo) => {
                                if let Err(error) = forget_repo(&mut db, workspace, repo) {
                                    eprintln!("Forget preview repository: {error}");
                                }
                            }
                            Change::ExternalTool(kind, tool) => {
                                if let Err(error) = db.execute(
                                    "INSERT INTO external_tools(kind,tool) VALUES(?1,?2)
                                 ON CONFLICT(kind) DO UPDATE SET tool=excluded.tool",
                                    (kind.key(), tool),
                                ) {
                                    eprintln!("Save preview external tool: {error}");
                                }
                            }
                            Change::Appearance(name, value) => {
                                if let Err(error) = db.execute(
                                    "INSERT INTO appearance(name,value) VALUES(?1,?2)
                                 ON CONFLICT(name) DO UPDATE SET value=excluded.value",
                                    (&name, value),
                                ) {
                                    eprintln!("Save preview appearance: {error}");
                                }
                                if let Err(error) = db.execute(
                                    "DELETE FROM appearance_cleared WHERE name=?1",
                                    (&name,),
                                ) {
                                    eprintln!("Drop cleared appearance: {error}");
                                }
                            }
                            Change::ForgetAppearance(name) => {
                                if let Err(error) =
                                    db.execute("DELETE FROM appearance WHERE name=?1", (&name,))
                                {
                                    eprintln!("Clear preview appearance: {error}");
                                }
                                if let Err(error) = db.execute(
                                    "INSERT OR IGNORE INTO appearance_cleared(name) VALUES(?1)",
                                    (&name,),
                                ) {
                                    eprintln!("Remember cleared appearance: {error}");
                                }
                            }
                        }
                    }
                    for (id, value) in ratios {
                        if let Err(error) = db.execute(
                            "INSERT INTO splits(name,ratio) VALUES(?1,?2)
                         ON CONFLICT(name) DO UPDATE SET ratio=excluded.ratio",
                            (id.key(), value),
                        ) {
                            eprintln!("Save preview divider: {error}");
                        }
                    }
                }
            })?;
        prefs.writer = Some(Writer {
            sender: Some(sender),
            worker: Some(worker),
        });
        Ok(prefs)
    }

    fn send(&self, update: Change) {
        if let Some(sender) = self.writer.as_ref().and_then(|w| w.sender.as_ref()) {
            let _ = sender.send(update);
        }
    }

    pub fn set_ratio(&mut self, id: Divider, ratio: f32) {
        self.ratios.insert(id, ratio);
        self.send(Change::Split(id, ratio));
    }

    /// The Changes file list | diff separator. A saved split wins. Otherwise
    /// the working-copy ratio (the old modal's left pane) sizes that same
    /// separator, clamped to the live splitter.
    pub(crate) fn divider_ratio(&self, id: Divider) -> f32 {
        if let Some(saved) = self.ratios.get(&id).copied() {
            return id.clamp(saved);
        }
        if id == Divider::ChangesFiles
            && let Some(value) = self
                .appearance("gitwave.workingCopy.ratio")
                .and_then(|text| text.parse::<f32>().ok())
                .filter(|value| value.is_finite())
        {
            return id.clamp(value);
        }
        id.default()
    }

    pub(crate) fn sync_working_copy_ratio(&mut self, ratio: f32) {
        let value = Divider::ChangesFiles.clamp(ratio);
        self.remember_appearance("gitwave.workingCopy.ratio", value.to_string());
    }

    pub fn last_repo(&self, workspace: &str) -> Option<&str> {
        self.last_repos.get(workspace)?.as_deref()
    }

    pub(crate) fn restore_repo<'a>(
        &'a self,
        workspace: &str,
        original: Option<&'a str>,
    ) -> Option<&'a str> {
        self.last_repos
            .get(workspace)
            .map_or(original, Option::as_deref)
    }

    pub(crate) fn external_tool(&self, kind: ExternalTool) -> Option<&str> {
        self.external_tools.get(&kind).map(String::as_str)
    }

    pub(crate) fn remember_external_tool(&mut self, kind: ExternalTool, id: String) {
        if self.external_tool(kind) == Some(&id) {
            return;
        }
        self.external_tools.insert(kind, id.clone());
        self.send(Change::ExternalTool(kind, id));
    }

    pub(crate) fn appearance(&self, name: &str) -> Option<&str> {
        self.appearance.get(name).map(String::as_str)
    }

    pub(crate) fn apply_launch(&self, cx: &gpui_kit::App) {
        crate::commit_header::use_stored_ui_language(self.appearance("gitwave.language"));
        use_ai_language(self.appearance("gitwave.aiLanguage"));
        crate::fonts::use_stored_mono(self.appearance("gitwave-font-mono"));
        crate::fonts::use_stored_mono_size(self.appearance("gitwave-font-mono-size"));
        crate::palette::use_stored(self.appearance("gitwave-palette"));
        crate::palette::use_theme(self.appearance("gitwave-theme"), cx);
    }

    pub(crate) fn set_theme(&mut self, theme: &str) {
        if !matches!(theme, "light" | "dark" | "system") {
            return;
        }
        self.remember_appearance("gitwave-theme", theme.to_owned());
    }

    pub(crate) fn set_color_palette(&mut self, palette: &str) {
        if !matches!(palette, "native-blue" | "tide") {
            return;
        }
        self.remember_appearance("gitwave-palette", palette.to_owned());
    }

    pub(crate) fn set_ui_language(&mut self, language: &str) {
        if !matches!(language, "en" | "zh-CN") {
            return;
        }
        self.remember_appearance("gitwave.language", language.to_owned());
    }

    pub(crate) fn set_ai_language(&mut self, language: &str) {
        let Some(language) = gitwave_core::infrastructure::ai::sanitize_ai_language(Some(language))
        else {
            return;
        };
        self.remember_appearance("gitwave.aiLanguage", language.to_owned());
    }

    pub(crate) fn write_font(&mut self, key: &str, raw: &str) {
        if !matches!(
            key,
            "gitwave-font-sans"
                | "gitwave-font-mono"
                | "gitwave-font-sans-size"
                | "gitwave-font-mono-size"
        ) {
            return;
        }
        match appearance_value(key, raw) {
            Some(value) => self.remember_appearance(key, value),
            None => self.clear_appearance(key),
        }
    }

    pub(crate) fn clear_appearance(&mut self, name: &str) {
        if self.appearance.remove(name).is_none() {
            return;
        }
        self.appearance_cleared.insert(name.to_owned());
        self.send(Change::ForgetAppearance(name.to_owned()));
    }

    pub(crate) fn set_palette_shortcut(&mut self, chord: &str) {
        let Some(chord) = palette_chord(chord) else {
            return;
        };
        self.remember_appearance("gitwave.palette-shortcut", chord.to_owned());
    }

    fn remember_appearance(&mut self, name: &str, value: String) {
        self.appearance_cleared.remove(name);
        if self.appearance(name) == Some(&value) {
            return;
        }
        self.appearance.insert(name.to_owned(), value.clone());
        self.send(Change::Appearance(name.to_owned(), value));
    }

    pub fn remember(&mut self, workspace: &str, repo: Option<&str>) {
        self.selection_owned = true;
        if self.last_workspace.as_deref() == Some(workspace) && self.last_repo(workspace) == repo {
            return;
        }
        self.last_workspace = Some(workspace.to_owned());
        self.last_repos
            .insert(workspace.to_owned(), repo.map(str::to_owned));
        self.send(Change::Selection(
            workspace.to_owned(),
            repo.map(str::to_owned),
        ));
    }

    pub(crate) fn forget_workspace(&mut self, workspace: &str) {
        self.selection_owned = true;
        self.last_repos.remove(workspace);
        if self.last_workspace.as_deref() == Some(workspace) {
            self.last_workspace = None;
        }
        self.send(Change::ForgetWorkspace(workspace.to_owned()));
    }

    /// Fill missing preview settings from an exported WebView `localStorage` object.
    /// A value the preview already has stays. A key the user cleared stays empty,
    /// even when this export still contains it. Once a workspace selection has been
    /// stored or cleared, a later export cannot replace that repository or restore
    /// the cleared workspace. Keys outside the allowlist are ignored.
    pub(crate) fn import_webview_json(&mut self, text: &str) -> Result<WebviewImport> {
        let value: serde_json::Value = serde_json::from_str(text)?;
        let entries = value
            .as_object()
            .context("WebView preference export must be a JSON object")?;
        let mut report = WebviewImport::default();
        let mut strings = HashMap::new();
        for (key, value) in entries {
            match value.as_str() {
                Some(text) => {
                    strings.insert(key.clone(), text.to_owned());
                }
                None => report.skipped += 1,
            }
        }
        self.import_webview_entries(strings, &mut report);
        Ok(report)
    }

    /// Read `webview-preferences.json` beside the preview layout database.
    /// Missing file imports nothing.
    pub(crate) fn import_saved_webview_export(&mut self) -> Result<Option<WebviewImport>> {
        let export = data::preferences_path()?.with_file_name("webview-preferences.json");
        if !export.is_file() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&export)
            .with_context(|| format!("Read WebView preferences {}", export.display()))?;
        self.import_webview_json(&text).map(Some)
    }

    fn import_webview_entries(
        &mut self,
        entries: HashMap<String, String>,
        report: &mut WebviewImport,
    ) {
        for kind in [ExternalTool::Terminal, ExternalTool::Editor] {
            let key = format!("gitwave.externalTool.{}", kind.key());
            let Some(raw) = entries.get(&key) else {
                continue;
            };
            let Some(id) = filled(raw) else {
                report.skipped += 1;
                continue;
            };
            if self.external_tool(kind).is_some() {
                report.kept += 1;
            } else {
                self.remember_external_tool(kind, id.to_owned());
                report.applied += 1;
            }
        }
        for divider in Divider::all() {
            let key = format!("gitwave.split.{}", divider.key());
            let Some(raw) = entries.get(&key) else {
                continue;
            };
            let Some(ratio) = filled(raw).and_then(|text| text.parse::<f32>().ok()) else {
                report.skipped += 1;
                continue;
            };
            if !ratio.is_finite() {
                report.skipped += 1;
                continue;
            }
            if self.ratios.contains_key(&divider) {
                report.kept += 1;
            } else {
                self.set_ratio(divider, divider.clamp(ratio));
                report.applied += 1;
            }
        }
        for key in APPEARANCE {
            let Some(raw) = entries.get(key) else {
                continue;
            };
            let Some(value) = appearance_value(key, raw) else {
                report.skipped += 1;
                continue;
            };
            if self.appearance.contains_key(key) || self.appearance_cleared.contains(key) {
                report.kept += 1;
            } else {
                self.remember_appearance(key, value);
                report.applied += 1;
            }
        }
        let workspace_key = entries.get("gitwave.lastActiveWorkspaceId");
        let repo_key = entries.get("gitwave.lastActiveRepoId");
        let imported_workspace = workspace_key.and_then(|value| filled(value));
        let imported_repo = repo_key.and_then(|value| filled(value));
        if self.selection_owned {
            if workspace_key.is_some() {
                report.kept += 1;
            }
            if imported_repo.is_some() {
                report.kept += 1;
            } else if repo_key.is_some() {
                report.skipped += 1;
            }
        } else if let Some(workspace) = imported_workspace {
            self.remember(workspace, imported_repo);
            report.applied += 1;
            if imported_repo.is_some() {
                report.applied += 1;
            } else if repo_key.is_some() {
                report.skipped += 1;
            }
        } else {
            if workspace_key.is_some() {
                report.skipped += 1;
            }
            if repo_key.is_some() {
                report.skipped += 1;
            }
        }
        for key in entries.keys() {
            if !webview_key_allowed(key) {
                report.skipped += 1;
            }
        }
    }

    pub(crate) fn forget_repo(&mut self, workspace: &str, repo: &str) {
        if let Some(saved) = self.last_repos.get_mut(workspace)
            && saved.as_deref() == Some(repo)
        {
            self.selection_owned = true;
            *saved = None;
            self.send(Change::ForgetRepo(workspace.to_owned(), repo.to_owned()));
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WebviewImport {
    pub applied: u32,
    pub kept: u32,
    pub skipped: u32,
}

const APPEARANCE: [&str; 13] = [
    "gitwave-theme",
    "gitwave.language",
    "gitwave.aiLanguage",
    "gitwave-font-sans",
    "gitwave-font-mono",
    "gitwave-font-sans-size",
    "gitwave-font-mono-size",
    "gitwave-auto-refresh",
    "gitwave-auto-refresh-interval",
    "gitwave-palette",
    "gitwave-auto-update",
    "gitwave.palette-shortcut",
    "gitwave.workingCopy.ratio",
];

fn appearance_value(key: &str, raw: &str) -> Option<String> {
    let value = filled(raw)?;
    match key {
        "gitwave-theme" => matches!(value, "light" | "dark" | "system").then(|| value.to_owned()),
        "gitwave.language" => matches!(value, "en" | "zh-CN").then(|| value.to_owned()),
        "gitwave.aiLanguage" => {
            matches!(value, "en" | "zh" | "ja" | "ko").then(|| value.to_owned())
        }
        "gitwave-palette" => matches!(value, "native-blue" | "tide").then(|| value.to_owned()),
        "gitwave-auto-refresh" | "gitwave-auto-update" => {
            matches!(value, "true" | "false").then(|| value.to_owned())
        }
        "gitwave-auto-refresh-interval" => {
            refresh_minutes(value).map(|minutes| minutes.to_string())
        }
        "gitwave-font-sans" | "gitwave-font-mono" => {
            let cleaned = sanitize_font_list(value);
            (!cleaned.is_empty()).then_some(cleaned)
        }
        "gitwave-font-sans-size" => leading_size(value, 12, 20),
        "gitwave-font-mono-size" => leading_size(value, 10, 20),
        "gitwave.workingCopy.ratio" => {
            let ratio = value
                .parse::<f32>()
                .ok()
                .filter(|ratio| ratio.is_finite())?;
            Some(ratio.clamp(25., 65.).to_string())
        }
        "gitwave.palette-shortcut" => palette_chord(value).map(str::to_owned),
        _ => None,
    }
}

fn refresh_minutes(raw: &str) -> Option<u32> {
    let number = raw
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())?;
    Some(number.round().clamp(1., 1440.) as u32)
}

fn leading_size(raw: &str, min: i32, max: i32) -> Option<String> {
    let mut digits = raw;
    if let Some(rest) = digits.strip_prefix('+') {
        digits = rest;
    }
    let end = digits
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(digits.len());
    let value = digits[..end].parse::<i32>().ok()?;
    Some(value.clamp(min, max).to_string())
}

fn sanitize_font_list(input: &str) -> String {
    input
        .split(',')
        .filter_map(|segment| {
            let cleaned: String = segment.chars().filter(|ch| !forbidden_font(*ch)).collect();
            let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
            (!collapsed.is_empty()).then_some(collapsed)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn forbidden_font(ch: char) -> bool {
    matches!(ch, '"' | '\'' | '\\' | ';' | '{' | '}' | '<' | '>')
        || ch == '\u{2028}'
        || ch == '\u{2029}'
        || ch.is_control()
}

pub(crate) fn stored_palette_chord(raw: Option<&str>) -> &'static str {
    match raw.and_then(palette_chord) {
        Some("Mod+Shift+K") => "Mod+Shift+K",
        Some("Mod+Alt+K") => "Mod+Alt+K",
        _ => "Mod+K",
    }
}

fn palette_chord(raw: &str) -> Option<&str> {
    const CHORDS: [&str; 3] = ["Mod+K", "Mod+Shift+K", "Mod+Alt+K"];
    if let Some(chord) = CHORDS.iter().copied().find(|chord| *chord == raw) {
        return Some(chord);
    }
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let chord = value.get("state")?.get("chord")?.as_str()?;
    CHORDS.iter().copied().find(|item| *item == chord)
}

static AI_LANGUAGE: std::sync::RwLock<&'static str> = std::sync::RwLock::new("en");

pub(crate) fn reply_language(stored: Option<&str>) -> &'static str {
    gitwave_core::infrastructure::ai::sanitize_ai_language(stored).unwrap_or("en")
}

pub(crate) fn use_ai_language(stored: Option<&str>) {
    *AI_LANGUAGE
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = reply_language(stored);
}

pub(crate) fn ai_language() -> &'static str {
    *AI_LANGUAGE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn filled(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()).then_some(value)
}

fn webview_key_allowed(key: &str) -> bool {
    gitwave_core::application::webview_preferences::is_migration_key(key)
}

fn save_selection(
    db: &mut Connection,
    workspace: String,
    repo: Option<String>,
) -> rusqlite::Result<()> {
    let transaction = db.transaction()?;
    transaction.execute(
        "INSERT OR REPLACE INTO workspace_history(workspace,repo) VALUES(?1,?2)",
        (&workspace, repo),
    )?;
    transaction.execute(
        "UPDATE workspace_selection SET workspace = ?1 WHERE singleton = 1",
        [&workspace],
    )?;
    own_selection(&transaction)?;
    transaction.commit()
}

fn forget_workspace(db: &mut Connection, workspace: String) -> rusqlite::Result<()> {
    let transaction = db.transaction()?;
    transaction.execute(
        "DELETE FROM workspace_history WHERE workspace = ?1",
        [&workspace],
    )?;
    transaction.execute(
        "UPDATE workspace_selection SET workspace = NULL WHERE singleton = 1 AND workspace = ?1",
        [&workspace],
    )?;
    own_selection(&transaction)?;
    transaction.commit()
}

fn forget_repo(db: &mut Connection, workspace: String, repo: String) -> rusqlite::Result<()> {
    let transaction = db.transaction()?;
    transaction.execute(
        "UPDATE workspace_history SET repo = NULL WHERE workspace = ?1 AND repo = ?2",
        (&workspace, &repo),
    )?;
    own_selection(&transaction)?;
    transaction.commit()
}

fn own_selection(db: &Connection) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO preference_flags(name, value) VALUES('selection_owned', 1)
         ON CONFLICT(name) DO NOTHING",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_preferences_cannot_alias_the_same_file() {
        let temp = tempfile::tempdir().unwrap();
        let catalog = temp.path().join("state.db");
        Connection::open(&catalog)
            .unwrap()
            .execute_batch("CREATE TABLE workspaces(id TEXT);")
            .unwrap();
        let original = std::fs::read(&catalog).unwrap();
        let alias = temp.path().join("layout.db");
        std::fs::hard_link(&catalog, &alias).unwrap();
        assert!(Preferences::open(&catalog, None, &[&catalog]).is_err());
        assert!(Preferences::open(&alias, None, &[&catalog]).is_err());
        assert_eq!(std::fs::read(&catalog).unwrap(), original);
    }

    #[test]
    fn an_existing_layout_profile_retains_ratios_and_starts_with_no_selection() {
        let tmp = tempfile::tempdir().unwrap();
        let catalog = tmp.path().join("catalog.db");
        std::fs::File::create(&catalog).unwrap();
        let path = tmp.path().join("layout.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE splits(name TEXT PRIMARY KEY, ratio REAL NOT NULL);
            INSERT INTO splits VALUES('history-details',100);",
        )
        .unwrap();
        drop(db);
        let mut state = Preferences::open(&path, None, &[&catalog]).unwrap();
        assert_eq!(state.ratios[&Divider::History], 72.);
        assert_eq!(state.last_workspace, None);
        assert_eq!(state.external_tool(ExternalTool::Terminal), None);
        state.set_ratio(Divider::Files, 35.);
        state.remember("replay", Some("atlas"));
        state.remember("observatory", Some("comet"));
        state.remember("replay", Some("beacon"));
        state.remember_external_tool(ExternalTool::Terminal, "gnome-terminal".to_owned());
        state.remember_external_tool(ExternalTool::Editor, "vscode".to_owned());
        state.remember_external_tool(ExternalTool::Terminal, "konsole".to_owned());
        drop(state);
        let mut next = Preferences::open(&path, None, &[&catalog]).unwrap();
        assert_eq!(next.ratios[&Divider::Files], 35.);
        assert_eq!(next.last_workspace.as_deref(), Some("replay"));
        assert_eq!(next.last_repo("replay"), Some("beacon"));
        assert_eq!(next.last_repo("observatory"), Some("comet"));
        assert_eq!(next.external_tool(ExternalTool::Terminal), Some("konsole"));
        assert_eq!(next.external_tool(ExternalTool::Editor), Some("vscode"));
        next.remember("empty", None);
        drop(next);
        assert_eq!(
            Preferences::open(&path, None, &[&catalog])
                .unwrap()
                .last_workspace
                .as_deref(),
            Some("empty")
        );
    }

    #[test]
    fn removing_the_active_workspace_keeps_other_repo_choices_and_restores_no_selection() {
        let root = tempfile::tempdir().unwrap();
        let catalog = root.path().join("catalog.db");
        std::fs::File::create(&catalog).unwrap();
        let layout = root.path().join("layout.db");
        Connection::open(&layout).unwrap().execute_batch(
            "CREATE TABLE workspace_history(visit INTEGER PRIMARY KEY, workspace TEXT NOT NULL UNIQUE, repo TEXT);
             INSERT INTO workspace_history(workspace,repo) VALUES('other','beacon'),('removed','atlas');",
        ).unwrap();
        let mut prefs = Preferences::open(&layout, None, &[&catalog]).unwrap();
        assert_eq!(prefs.last_workspace.as_deref(), Some("removed"));
        prefs.forget_workspace("removed");
        drop(prefs);

        let prefs = Preferences::open(&layout, None, &[&catalog]).unwrap();
        assert_eq!(prefs.last_workspace, None);
        assert_eq!(prefs.last_repo("other"), Some("beacon"));
        assert_eq!(prefs.last_repo("removed"), None);
    }

    #[test]
    fn forgetting_a_repository_keeps_the_current_workspace_and_newer_selections() {
        let root = tempfile::tempdir().unwrap();
        let catalog = root.path().join("catalog.db");
        std::fs::File::create(&catalog).unwrap();
        let layout = root.path().join("layout.db");
        let mut prefs = Preferences::open(&layout, None, &[&catalog]).unwrap();
        prefs.remember("earlier", Some("removed"));
        prefs.remember("current", Some("selected"));
        prefs.forget_repo("earlier", "removed");
        prefs.forget_repo("current", "older");
        drop(prefs);

        let prefs = Preferences::open(&layout, None, &[&catalog]).unwrap();
        assert_eq!(prefs.last_workspace.as_deref(), Some("current"));
        assert_eq!(prefs.last_repo("earlier"), None);
        assert_eq!(
            prefs.restore_repo("earlier", Some("old-catalog-selection")),
            None
        );
        assert_eq!(prefs.last_repo("current"), Some("selected"));
    }

    #[test]
    fn opens_no_preferences_file_or_sidecar_that_aliases_stable_data() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("GitWave");
        std::fs::create_dir(&stable).unwrap();
        let state = stable.join("state.db");
        Connection::open(&state)
            .unwrap()
            .execute_batch("CREATE TABLE workspaces(id TEXT);")
            .unwrap();
        let before = std::fs::read(&state).unwrap();
        let catalog = root.path().join("copied.db");
        std::fs::File::create(&catalog).unwrap();
        let layout = root.path().join("layout.db");
        let journal = root.path().join("layout.db-journal");
        for alias in [layout.clone(), journal] {
            std::fs::hard_link(&state, &alias).unwrap();
            assert!(Preferences::open(&layout, Some(&stable), &[&catalog]).is_err());
            assert_eq!(std::fs::read(&state).unwrap(), before);
            std::fs::remove_file(&alias).unwrap();
        }
    }

    #[test]
    fn webview_import_fills_missing_preview_settings_and_leaves_stable_data() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("GitWave");
        std::fs::create_dir(&stable).unwrap();
        let state = stable.join("state.db");
        Connection::open(&state)
            .unwrap()
            .execute_batch(
                "CREATE TABLE workspaces(id TEXT); INSERT INTO workspaces VALUES('kept');",
            )
            .unwrap();
        let stable_bytes = std::fs::read(&state).unwrap();
        let catalog = root.path().join("copied.db");
        std::fs::write(&catalog, &stable_bytes).unwrap();
        let layout = root.path().join("layout.db");
        let export = r#"{
            "gitwave.lastActiveWorkspaceId": " replay ",
            "gitwave.lastActiveRepoId": "atlas",
            "gitwave.externalTool.terminal": "gnome-terminal",
            "gitwave.externalTool.editor": " ",
            "gitwave.split.history-details": "100",
            "gitwave.split.navigator": "nope",
            "gitwave-theme": "dark",
            "gitwave.aiLanguage": "zh-CN",
            "not-a-string": 1
        }"#;
        let mut prefs = Preferences::open(&layout, Some(&stable), &[&catalog]).unwrap();
        let first = prefs.import_webview_json(export).unwrap();
        assert_eq!(first.applied, 5);
        assert_eq!(first.kept, 0);
        assert_eq!(prefs.appearance("gitwave-theme"), Some("dark"));
        assert!(prefs.appearance("gitwave.aiLanguage").is_none());
        assert_eq!(prefs.last_workspace.as_deref(), Some("replay"));
        assert_eq!(prefs.last_repo("replay"), Some("atlas"));
        assert_eq!(
            prefs.external_tool(ExternalTool::Terminal),
            Some("gnome-terminal")
        );
        assert_eq!(prefs.external_tool(ExternalTool::Editor), None);
        assert_eq!(prefs.ratios[&Divider::History], 72.);
        assert!(!prefs.ratios.contains_key(&Divider::Navigator));
        prefs.remember("current", Some("beacon"));
        prefs.remember_external_tool(ExternalTool::Editor, "vscode".to_owned());
        let second = prefs.import_webview_json(export).unwrap();
        assert_eq!(second.applied, 0);
        assert_eq!(prefs.last_workspace.as_deref(), Some("current"));
        assert_eq!(prefs.last_repo("current"), Some("beacon"));
        assert_eq!(prefs.external_tool(ExternalTool::Editor), Some("vscode"));
        assert_eq!(
            prefs.external_tool(ExternalTool::Terminal),
            Some("gnome-terminal")
        );
        drop(prefs);
        let reopened = Preferences::open(&layout, Some(&stable), &[&catalog]).unwrap();
        assert_eq!(reopened.last_workspace.as_deref(), Some("current"));
        assert_eq!(reopened.ratios[&Divider::History], 72.);
        assert_eq!(std::fs::read(&state).unwrap(), stable_bytes);
        assert_eq!(std::fs::read(&catalog).unwrap(), stable_bytes);
    }

    #[test]
    fn reply_language_uses_the_stored_choice_or_english() {
        assert_eq!(reply_language(Some("zh")), "zh");
        assert_eq!(reply_language(Some("ja")), "ja");
        assert_eq!(reply_language(Some("zh-CN")), "en");
        assert_eq!(reply_language(None), "en");
    }

    #[test]
    fn a_repo_without_a_workspace_is_not_imported() {
        let root = tempfile::tempdir().unwrap();
        let catalog = root.path().join("catalog.db");
        std::fs::File::create(&catalog).unwrap();
        let layout = root.path().join("layout.db");
        let mut prefs = Preferences::open(&layout, None, &[&catalog]).unwrap();
        let report = prefs
            .import_webview_json(r#"{"gitwave.lastActiveRepoId":"atlas"}"#)
            .unwrap();
        assert_eq!(report.applied, 0);
        assert_eq!(report.skipped, 1);
        assert_eq!(prefs.last_workspace, None);
    }

    #[test]
    fn import_does_not_restore_a_cleared_workspace_or_forgotten_repository() {
        let root = tempfile::tempdir().unwrap();
        let catalog = root.path().join("catalog.db");
        std::fs::File::create(&catalog).unwrap();
        let layout = root.path().join("layout.db");
        let export = r#"{
            "gitwave.lastActiveWorkspaceId": "removed",
            "gitwave.lastActiveRepoId": "atlas"
        }"#;
        let mut prefs = Preferences::open(&layout, None, &[&catalog]).unwrap();
        prefs.remember("kept", Some("beacon"));
        prefs.remember("removed", Some("atlas"));
        prefs.forget_workspace("removed");
        let replaced = prefs
            .import_webview_json(
                r#"{"gitwave.lastActiveWorkspaceId":"kept","gitwave.lastActiveRepoId":"atlas"}"#,
            )
            .unwrap();
        assert_eq!(replaced.applied, 0);
        assert!(prefs.last_workspace.is_none());
        assert_eq!(prefs.last_repo("kept"), Some("beacon"));
        assert!(!prefs.last_repos.contains_key("removed"));
        prefs.remember("kept", Some("beacon"));
        prefs.forget_repo("kept", "beacon");
        let refilled = prefs
            .import_webview_json(
                r#"{"gitwave.lastActiveWorkspaceId":"kept","gitwave.lastActiveRepoId":"atlas"}"#,
            )
            .unwrap();
        assert_eq!(refilled.applied, 0);
        assert_eq!(prefs.last_workspace.as_deref(), Some("kept"));
        assert!(prefs.last_repos.contains_key("kept"));
        assert_eq!(prefs.last_repo("kept"), None);
        drop(prefs);

        let mut reopened = Preferences::open(&layout, None, &[&catalog]).unwrap();
        let again = reopened.import_webview_json(export).unwrap();
        assert_eq!(again.applied, 0);
        assert_eq!(reopened.last_workspace.as_deref(), Some("kept"));
        assert_eq!(reopened.last_repo("kept"), None);
        assert!(!reopened.last_repos.contains_key("removed"));
    }

    #[test]
    fn appearance_import_fills_missing_values_and_keeps_a_later_choice() {
        let root = tempfile::tempdir().unwrap();
        let catalog = root.path().join("catalog.db");
        std::fs::File::create(&catalog).unwrap();
        let layout = root.path().join("layout.db");
        let export = r#"{
            "gitwave-theme": "dark",
            "gitwave.language": "zh-CN",
            "gitwave.aiLanguage": "zh-CN",
            "gitwave-font-sans": " Inter , \"Roboto\" ",
            "gitwave-font-mono": ";",
            "gitwave-font-sans-size": "16.7",
            "gitwave-font-mono-size": "99",
            "gitwave-auto-refresh": "true",
            "gitwave-auto-refresh-interval": "1500",
            "gitwave-palette": "tide",
            "gitwave-auto-update": "false",
            "gitwave.palette-shortcut": "{\"state\":{\"chord\":\"Mod+Shift+K\"},\"version\":0}",
            "gitwave.workingCopy.ratio": "90"
        }"#;
        let mut prefs = Preferences::open(&layout, None, &[&catalog]).unwrap();
        prefs.remember_appearance("gitwave-theme", "light".to_owned());
        let report = prefs.import_webview_json(export).unwrap();
        assert_eq!(report.applied, 10);
        assert_eq!(prefs.appearance("gitwave-theme"), Some("light"));
        assert_eq!(prefs.appearance("gitwave.language"), Some("zh-CN"));
        assert!(prefs.appearance("gitwave.aiLanguage").is_none());
        assert_eq!(prefs.appearance("gitwave-font-sans"), Some("Inter, Roboto"));
        assert!(prefs.appearance("gitwave-font-mono").is_none());
        assert_eq!(prefs.appearance("gitwave-font-sans-size"), Some("16"));
        assert_eq!(prefs.appearance("gitwave-font-mono-size"), Some("20"));
        assert_eq!(prefs.appearance("gitwave-auto-refresh"), Some("true"));
        assert_eq!(
            prefs.appearance("gitwave-auto-refresh-interval"),
            Some("1440")
        );
        assert_eq!(prefs.appearance("gitwave-palette"), Some("tide"));
        assert_eq!(prefs.appearance("gitwave-auto-update"), Some("false"));
        assert_eq!(
            prefs.appearance("gitwave.palette-shortcut"),
            Some("Mod+Shift+K")
        );
        assert_eq!(prefs.appearance("gitwave.workingCopy.ratio"), Some("65"));
        assert_eq!(prefs.divider_ratio(Divider::ChangesFiles), 58.);
        drop(prefs);

        let reopened = Preferences::open(&layout, None, &[&catalog]).unwrap();
        assert_eq!(reopened.appearance("gitwave-theme"), Some("light"));
        assert_eq!(reopened.appearance("gitwave.language"), Some("zh-CN"));
        assert_eq!(reopened.appearance("gitwave-auto-refresh"), Some("true"));
    }

    #[test]
    fn imported_refresh_and_update_fill_missing_runtime_settings() {
        use gitwave_core::infrastructure::persistence::{
            AppSettingsRepository, SqliteAppSettingsRepo,
        };

        let root = tempfile::tempdir().unwrap();
        let catalog = root.path().join("catalog.db");
        std::fs::File::create(&catalog).unwrap();
        let layout = root.path().join("layout.db");
        let mut prefs = Preferences::open(&layout, None, &[&catalog]).unwrap();
        prefs
            .import_webview_json(
                r#"{
                    "gitwave-auto-refresh": "true",
                    "gitwave-auto-refresh-interval": "7",
                    "gitwave-auto-update": "false"
                }"#,
            )
            .unwrap();
        let settings = SqliteAppSettingsRepo::open_in_memory().unwrap();
        crate::auto_refresh::import_if_absent(&settings, &prefs).unwrap();
        crate::update_check::import_if_absent(&settings, &prefs).unwrap();
        let refresh: serde_json::Value =
            serde_json::from_str(&settings.get("auto_refresh").unwrap().unwrap()).unwrap();
        assert_eq!(refresh["enabled"], true);
        assert_eq!(refresh["interval_minutes"], 7);
        assert_eq!(
            settings.get("auto_update").unwrap().as_deref(),
            Some("false")
        );
        settings
            .set("auto_refresh", r#"{"enabled":false,"interval_minutes":1}"#)
            .unwrap();
        settings.set("auto_update", "true").unwrap();
        crate::auto_refresh::import_if_absent(&settings, &prefs).unwrap();
        crate::update_check::import_if_absent(&settings, &prefs).unwrap();
        let refresh: serde_json::Value =
            serde_json::from_str(&settings.get("auto_refresh").unwrap().unwrap()).unwrap();
        assert_eq!(refresh["enabled"], false);
        assert_eq!(refresh["interval_minutes"], 1);
        assert_eq!(
            settings.get("auto_update").unwrap().as_deref(),
            Some("true")
        );
    }

    #[test]
    fn a_blank_font_size_clears_the_saved_value() {
        let root = tempfile::tempdir().unwrap();
        let catalog = root.path().join("catalog.db");
        std::fs::File::create(&catalog).unwrap();
        let layout = root.path().join("layout.db");
        let mut prefs = Preferences::open(&layout, None, &[&catalog]).unwrap();
        prefs.write_font("gitwave-font-sans-size", "20.4");
        assert_eq!(prefs.appearance("gitwave-font-sans-size"), Some("20"));
        prefs.write_font("gitwave-font-sans", " Ubuntu Mono ");
        assert_eq!(prefs.appearance("gitwave-font-sans"), Some("Ubuntu Mono"));
        prefs.write_font("gitwave-font-sans-size", "");
        assert!(prefs.appearance("gitwave-font-sans-size").is_none());
        prefs.write_font("gitwave-theme", "dark");
        assert!(prefs.appearance("gitwave-theme").is_none());
        drop(prefs);
        let reopened = Preferences::open(&layout, None, &[&catalog]).unwrap();
        assert!(reopened.appearance("gitwave-font-sans-size").is_none());
        assert_eq!(
            reopened.appearance("gitwave-font-sans"),
            Some("Ubuntu Mono")
        );
    }

    #[test]
    fn a_cleared_font_is_not_restored_from_the_webview_export() {
        let root = tempfile::tempdir().unwrap();
        let catalog = root.path().join("catalog.db");
        std::fs::File::create(&catalog).unwrap();
        let layout = root.path().join("layout.db");
        let export = r#"{
            "gitwave-font-sans-size": "18",
            "gitwave-font-mono": "Menlo"
        }"#;
        let mut prefs = Preferences::open(&layout, None, &[&catalog]).unwrap();
        let first = prefs.import_webview_json(export).unwrap();
        assert_eq!(first.applied, 2);
        assert_eq!(prefs.appearance("gitwave-font-sans-size"), Some("18"));
        prefs.write_font("gitwave-font-sans-size", "");
        assert!(prefs.appearance("gitwave-font-sans-size").is_none());
        let again = prefs.import_webview_json(export).unwrap();
        assert_eq!(again.applied, 0);
        assert!(prefs.appearance("gitwave-font-sans-size").is_none());
        assert_eq!(prefs.appearance("gitwave-font-mono"), Some("Menlo"));
        drop(prefs);

        let mut reopened = Preferences::open(&layout, None, &[&catalog]).unwrap();
        assert!(reopened.appearance("gitwave-font-sans-size").is_none());
        let third = reopened.import_webview_json(export).unwrap();
        assert_eq!(third.applied, 0);
        assert!(reopened.appearance("gitwave-font-sans-size").is_none());
        assert_eq!(reopened.appearance("gitwave-font-mono"), Some("Menlo"));
        let sans = reopened
            .import_webview_json(r#"{"gitwave-font-sans":"Inter"}"#)
            .unwrap();
        assert_eq!(sans.applied, 1);
        assert_eq!(reopened.appearance("gitwave-font-sans"), Some("Inter"));
        reopened.write_font("gitwave-font-sans-size", "14");
        assert_eq!(reopened.appearance("gitwave-font-sans-size"), Some("14"));
        drop(reopened);

        let cleared: i64 = rusqlite::Connection::open(&layout)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM appearance_cleared WHERE name = 'gitwave-font-sans-size'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(cleared, 0);
        let mut restored = Preferences::open(&layout, None, &[&catalog]).unwrap();
        let kept = restored.import_webview_json(export).unwrap();
        assert_eq!(kept.applied, 0);
        assert_eq!(restored.appearance("gitwave-font-sans-size"), Some("14"));
    }

    #[test]
    fn working_copy_ratio_sizes_the_changes_split_until_that_split_is_saved() {
        let mut prefs = Preferences::default();
        assert_eq!(prefs.divider_ratio(Divider::ChangesFiles), 36.);
        prefs.remember_appearance("gitwave.workingCopy.ratio", "50".to_owned());
        assert_eq!(prefs.divider_ratio(Divider::ChangesFiles), 50.);
        assert_eq!(prefs.divider_ratio(Divider::History), 42.);
        prefs.remember_appearance("gitwave.workingCopy.ratio", "90".to_owned());
        assert_eq!(prefs.divider_ratio(Divider::ChangesFiles), 58.);
        prefs.set_ratio(Divider::ChangesFiles, 32.);
        assert_eq!(prefs.divider_ratio(Divider::ChangesFiles), 32.);
        prefs.sync_working_copy_ratio(32.);
        assert_eq!(prefs.appearance("gitwave.workingCopy.ratio"), Some("32"));
    }
}
