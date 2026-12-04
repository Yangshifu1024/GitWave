//! Workspace storage for stable, isolated preview, and read-only replay profiles.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Context as _;
use gitwave_core::application::{AppContext, get_workspace, list_workspaces};
use gitwave_core::domain::workspace::{RepoRef, RepoStatus, Workspace};
use gitwave_core::infrastructure::git::git2_adapter::open_local;
pub(crate) use gitwave_core::infrastructure::persistence::desktop_files::prepare_private_database;
use gitwave_core::infrastructure::persistence::{
    SqliteAppSettingsRepo, SqliteWorkspaceRepo, sqlite,
};
use rusqlite::{Connection, OpenFlags};

pub struct Catalog {
    pub context: AppContext,
    pub workspaces: Vec<Workspace>,
    pub editable: bool,
    pub database: PathBuf,
}

pub fn open(path: &Path) -> anyhow::Result<Catalog> {
    let path = path.canonicalize()?;
    let connection = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let settings = SqliteAppSettingsRepo::open_in_memory()?;
    load(connection, settings, path)
}

pub fn open_profile() -> anyhow::Result<(Catalog, PathBuf)> {
    open_profile_at(&preview_directory()?, &stable_directory()?)
}

fn preview_directory() -> anyhow::Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .context("Locate local preview data")?
        .join("GitWave-GPUI-Preview"))
}

pub fn open_stable_profile() -> anyhow::Result<(Catalog, PathBuf)> {
    open_stable_profile_at(&stable_directory()?, &preview_directory()?)
}

fn open_stable_profile_at(stable: &Path, preview: &Path) -> anyhow::Result<(Catalog, PathBuf)> {
    let database = stable.join("state.db");
    prepare_private_database(&database, Some(preview), &[])?;
    open_editable(database)
}

pub(crate) fn stable_directory() -> anyhow::Result<PathBuf> {
    Ok(dirs::data_dir()
        .context("Locate stable GitWave data")?
        .join("GitWave"))
}

pub(crate) fn preferences_path() -> anyhow::Result<PathBuf> {
    Ok(dirs::config_local_dir()
        .context("Locate preview preferences")?
        .join("GitWave-GPUI-Preview")
        .join("layout.db"))
}

pub(crate) fn stable_preferences_path() -> anyhow::Result<PathBuf> {
    Ok(dirs::config_local_dir()
        .context("Locate stable GPUI preferences")?
        .join("GitWave")
        .join("layout-gpui.db"))
}

fn open_profile_at(preview: &Path, stable: &Path) -> anyhow::Result<(Catalog, PathBuf)> {
    let database = preview.join("state.db");
    prepare_private_database(&database, Some(stable), &[])?;
    open_editable(database)
}

fn open_editable(database: PathBuf) -> anyhow::Result<(Catalog, PathBuf)> {
    let connection = sqlite::open_at(&database)?;
    let settings = SqliteAppSettingsRepo::open_at(&database)?;
    Ok((load(connection, settings, database.clone())?, database))
}

pub(crate) fn workspace_export_files(catalog: &Path) -> anyhow::Result<[PathBuf; 6]> {
    Ok([
        catalog.to_path_buf(),
        stable_directory()?.join("state.db"),
        preview_directory()?.join("state.db"),
        dirs::data_local_dir()
            .context("Locate NSH preview data")?
            .join("GitWave-NSH-Preview/state.db"),
        preferences_path()?,
        stable_preferences_path()?,
    ])
}

fn load(
    connection: Connection,
    settings: SqliteAppSettingsRepo,
    database: PathBuf,
) -> anyhow::Result<Catalog> {
    let editable = !connection.is_readonly("main")?;
    let context = AppContext::new(
        Arc::new(Mutex::new(SqliteWorkspaceRepo::new(connection))),
        Arc::new(Mutex::new(settings)),
    );
    let workspaces = list_workspaces(&context)?
        .into_iter()
        .map(|summary| get_workspace(&context, summary.id))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Catalog {
        context,
        workspaces,
        editable,
        database,
    })
}

/// Check the same on-disk condition as list_repos without writing to the supplied catalog.
pub fn repo_status(path: &str) -> RepoStatus {
    if open_local(Path::new(path)).is_ok() {
        RepoStatus::Active
    } else {
        RepoStatus::Missing
    }
}

pub fn restored_repo(repos: &[RepoRef], target: Option<&str>) -> Option<usize> {
    repos
        .iter()
        .position(|r| r.status == RepoStatus::Active && Some(r.id.as_str()) == target)
        .or_else(|| repos.iter().position(|r| r.status == RepoStatus::Active))
}

pub(crate) fn workspace_index_after_removal(index: usize, removed: usize) -> Option<usize> {
    (index != removed).then_some(index - usize::from(index > removed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitwave_core::application::create_workspace;
    use gitwave_core::infrastructure::persistence::desktop_files::WorkspaceExport;
    use gitwave_core::infrastructure::persistence::{AppSettingsRepository, migrations};
    use std::fs;

    #[test]
    fn restore_uses_stable_ids_and_skips_missing_repositories() {
        let repo = |id: &str, status| RepoRef {
            id: id.into(),
            workspace_id: "ws".into(),
            path: id.into(),
            nickname: None,
            settings_override: None,
            status,
            missing_since: None,
            added_at: 0,
        };
        let repos = [
            repo("lost", RepoStatus::Missing),
            repo("atlas", RepoStatus::Active),
            repo("beacon", RepoStatus::Active),
        ];
        assert_eq!(restored_repo(&repos, Some("beacon")), Some(2));
        for target in [Some("lost"), Some("deleted"), None] {
            assert_eq!(restored_repo(&repos, target), Some(1));
        }
        assert_eq!(restored_repo(&repos[..1], Some("lost")), None);
        assert_eq!(restored_repo(&[], None), None);
    }

    #[test]
    fn opening_a_copy_cannot_create_or_modify_a_workspace_database() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("state.db");
        assert!(open(&path).is_err());
        assert!(!path.exists());

        let connection = Connection::open(&path).unwrap();
        migrations::apply(&connection).unwrap();
        drop(connection);
        let catalog = open(&path).unwrap();
        assert!(catalog.workspaces.is_empty());
        assert!(!catalog.editable);
        assert!(create_workspace(&catalog.context, "unexpected".into()).is_err());
        assert!(open(&path).unwrap().workspaces.is_empty());
    }

    #[test]
    fn preview_profile_persists_workspace_and_settings_separately() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("GitWave");
        let preview = root.path().join("GitWave-GPUI-Preview");
        let stable_database = stable.join("state.db");
        fs::create_dir(&stable).unwrap();
        sqlite::open_at(&stable_database).unwrap();
        let stable_bytes = fs::read(&stable_database).unwrap();

        let (catalog, database) = open_profile_at(&preview, &stable).unwrap();
        assert_eq!(database, preview.join("state.db"));
        assert!(catalog.workspaces.is_empty());
        assert!(catalog.editable);
        let workspace = create_workspace(&catalog.context, "Preview only".into()).unwrap();
        catalog
            .context
            .app_settings
            .lock()
            .unwrap()
            .set("test", "true")
            .unwrap();
        drop(catalog);

        let (catalog, _) = open_profile_at(&preview, &stable).unwrap();
        assert_eq!(catalog.workspaces[0].id, workspace.id);
        assert_eq!(
            catalog
                .context
                .app_settings
                .lock()
                .unwrap()
                .get("test")
                .unwrap()
                .as_deref(),
            Some("true")
        );
        assert_eq!(fs::read(&stable_database).unwrap(), stable_bytes);
    }

    #[test]
    fn stable_profile_reopens_the_legacy_catalog_and_keeps_preview_separate() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("GitWave");
        let preview = root.path().join("GitWave-GPUI-Preview");
        fs::create_dir(&stable).unwrap();
        let database = stable.join("state.db");
        let legacy = AppContext::new(
            Arc::new(Mutex::new(SqliteWorkspaceRepo::new(
                sqlite::open_at(&database).unwrap(),
            ))),
            Arc::new(Mutex::new(
                SqliteAppSettingsRepo::open_at(&database).unwrap(),
            )),
        );
        let workspace = create_workspace(&legacy, "Legacy workspace".into()).unwrap();
        legacy
            .app_settings
            .lock()
            .unwrap()
            .set("auto_update", "false")
            .unwrap();
        drop(legacy);

        let (isolated, preview_database) = open_profile_at(&preview, &stable).unwrap();
        let preview_workspace =
            create_workspace(&isolated.context, "Preview workspace".into()).unwrap();
        drop(isolated);
        let preview_bytes = fs::read(&preview_database).unwrap();

        let (catalog, opened) = open_stable_profile_at(&stable, &preview).unwrap();
        assert_eq!(opened, database);
        assert!(catalog.editable);
        assert_eq!(catalog.workspaces.len(), 1);
        assert_eq!(catalog.workspaces[0].id, workspace.id);
        assert_eq!(
            catalog
                .context
                .app_settings
                .lock()
                .unwrap()
                .get("auto_update")
                .unwrap()
                .as_deref(),
            Some("false")
        );
        let added = create_workspace(&catalog.context, "GPUI workspace".into()).unwrap();
        drop(catalog);

        let rollback = open(&database).unwrap();
        assert!(rollback.workspaces.iter().any(|item| item.id == added.id));
        assert!(
            !rollback
                .workspaces
                .iter()
                .any(|item| item.id == preview_workspace.id)
        );
        assert_eq!(fs::read(&preview_database).unwrap(), preview_bytes);
        assert!(open_stable_profile_at(&preview, &preview).is_err());
    }

    #[test]
    fn preview_profile_rejects_stable_aliases_including_sidecars() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("GitWave");
        let preview = root.path().join("GitWave-GPUI-Preview");
        assert!(open_profile_at(&stable, &stable).is_err());
        assert!(!stable.exists());
        fs::create_dir(&stable).unwrap();
        fs::create_dir(&preview).unwrap();
        let stable_database = stable.join("state.db");
        sqlite::open_at(&stable_database).unwrap();
        let snapshot = fs::read(&stable_database).unwrap();
        for filename in [
            "state.db",
            "state.db-wal",
            "state.db-shm",
            "state.db-journal",
        ] {
            let alias = preview.join(filename);
            fs::hard_link(&stable_database, &alias).unwrap();
            assert!(
                open_profile_at(&preview, &stable).is_err(),
                "{}",
                alias.display()
            );
            assert_eq!(fs::read(&stable_database).unwrap(), snapshot);
            fs::remove_file(alias).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn profile_rejects_links_to_and_from_the_stable_directory() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("GitWave");
        let preview = root.path().join("GitWave-GPUI-Preview");
        symlink(&preview, &stable).unwrap();
        assert!(open_profile_at(&preview, &stable).is_err());
        assert!(!stable.join("state.db").exists());

        fs::remove_file(&stable).unwrap();
        let child = stable.join("logs");
        fs::create_dir_all(&child).unwrap();
        let nested = child.join("preview");
        assert!(open_profile_at(&nested, &stable).is_err());
        assert!(!nested.exists());
        fs::remove_dir(&preview).unwrap();
        symlink(&child, &preview).unwrap();
        assert!(open_profile_at(&preview, &stable).is_err());
        assert!(!child.join("state.db").exists());
    }

    #[cfg(unix)]
    #[test]
    fn protection_resolves_sidecars_of_a_catalog_opened_through_a_symlink() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("actual.db");
        let wal = root.path().join("actual.db-wal");
        let catalog = root.path().join("supplied.db");
        let layout = root.path().join("layout.db");
        fs::File::create(&target).unwrap();
        let contents = b"SQLite sidecar";
        fs::write(&wal, contents).unwrap();
        std::os::unix::fs::symlink(&target, &catalog).unwrap();
        fs::hard_link(&wal, &layout).unwrap();
        assert!(prepare_private_database(&layout, None, &[&catalog]).is_err());
        assert_eq!(fs::read(&wal).unwrap(), contents);
    }

    #[test]
    fn workspace_export_rejects_protected_filenames_and_hardlinks() {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("state.db");
        let settings = folder.path().join("layout.db");
        fs::write(&database, b"catalog fixture").unwrap();
        fs::write(&settings, b"settings fixture").unwrap();
        let alias = folder.path().join("transfer.json");
        fs::hard_link(&settings, &alias).unwrap();
        let protected = [database.clone(), settings];
        for destination in [
            database,
            alias,
            folder.path().join("state.db-wal"),
            folder.path().join("STATE.DB-WAL"),
        ] {
            assert!(WorkspaceExport::prepare(&destination, &protected).is_err());
        }
        let portable = folder.path().join("normal transfer.json");
        assert!(WorkspaceExport::prepare(&portable, &protected).is_ok());
    }
}
