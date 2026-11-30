//! Private preview settings. Only this database receives UI preference writes.
use crate::{data, external_tool_picker::Kind as ExternalTool, split::Divider};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension};
use std::{collections::HashMap, path::Path, sync::mpsc, thread};

enum Change {
    Split(Divider, f32),
    Selection(String, Option<String>),
    ForgetWorkspace(String),
    ForgetRepo(String, String),
    ExternalTool(ExternalTool, String),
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
    selection_owned: bool,
    writer: Option<Writer>,
}

impl Preferences {
    pub fn load(catalog: &Path) -> Result<Self> {
        Self::open(
            &data::preferences_path()?,
            catalog,
            Some(&data::stable_directory()?),
        )
    }

    fn open(path: &Path, catalog: &Path, stable: Option<&Path>) -> Result<Self> {
        data::prepare_private_database(path, stable, Some(catalog))?;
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
             CREATE TABLE IF NOT EXISTS preference_flags(name TEXT PRIMARY KEY, value INTEGER NOT NULL);",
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
    /// A value the preview already has stays. Once a workspace selection has been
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
        assert!(Preferences::open(&catalog, &catalog, None).is_err());
        assert!(Preferences::open(&alias, &catalog, None).is_err());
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
        let mut state = Preferences::open(&path, &catalog, None).unwrap();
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
        let mut next = Preferences::open(&path, &catalog, None).unwrap();
        assert_eq!(next.ratios[&Divider::Files], 35.);
        assert_eq!(next.last_workspace.as_deref(), Some("replay"));
        assert_eq!(next.last_repo("replay"), Some("beacon"));
        assert_eq!(next.last_repo("observatory"), Some("comet"));
        assert_eq!(next.external_tool(ExternalTool::Terminal), Some("konsole"));
        assert_eq!(next.external_tool(ExternalTool::Editor), Some("vscode"));
        next.remember("empty", None);
        drop(next);
        assert_eq!(
            Preferences::open(&path, &catalog, None)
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
        let mut prefs = Preferences::open(&layout, &catalog, None).unwrap();
        assert_eq!(prefs.last_workspace.as_deref(), Some("removed"));
        prefs.forget_workspace("removed");
        drop(prefs);

        let prefs = Preferences::open(&layout, &catalog, None).unwrap();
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
        let mut prefs = Preferences::open(&layout, &catalog, None).unwrap();
        prefs.remember("earlier", Some("removed"));
        prefs.remember("current", Some("selected"));
        prefs.forget_repo("earlier", "removed");
        prefs.forget_repo("current", "older");
        drop(prefs);

        let prefs = Preferences::open(&layout, &catalog, None).unwrap();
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
            assert!(Preferences::open(&layout, &catalog, Some(&stable)).is_err());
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
        let mut prefs = Preferences::open(&layout, &catalog, Some(&stable)).unwrap();
        let first = prefs.import_webview_json(export).unwrap();
        assert_eq!(first.applied, 4);
        assert_eq!(first.kept, 0);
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
        let reopened = Preferences::open(&layout, &catalog, Some(&stable)).unwrap();
        assert_eq!(reopened.last_workspace.as_deref(), Some("current"));
        assert_eq!(reopened.ratios[&Divider::History], 72.);
        assert_eq!(std::fs::read(&state).unwrap(), stable_bytes);
        assert_eq!(std::fs::read(&catalog).unwrap(), stable_bytes);
    }

    #[test]
    fn a_repo_without_a_workspace_is_not_imported() {
        let root = tempfile::tempdir().unwrap();
        let catalog = root.path().join("catalog.db");
        std::fs::File::create(&catalog).unwrap();
        let layout = root.path().join("layout.db");
        let mut prefs = Preferences::open(&layout, &catalog, None).unwrap();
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
        let mut prefs = Preferences::open(&layout, &catalog, None).unwrap();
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

        let mut reopened = Preferences::open(&layout, &catalog, None).unwrap();
        let again = reopened.import_webview_json(export).unwrap();
        assert_eq!(again.applied, 0);
        assert_eq!(reopened.last_workspace.as_deref(), Some("kept"));
        assert_eq!(reopened.last_repo("kept"), None);
        assert!(!reopened.last_repos.contains_key("removed"));
    }
}
