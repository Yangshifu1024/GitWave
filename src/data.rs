//! Workspace storage for stable, isolated preview, and read-only replay profiles.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::{fs, io::ErrorKind};

use anyhow::{Context as _, ensure};
use gitwave_core::application::{AppContext, get_workspace, list_workspaces};
use gitwave_core::domain::workspace::{RepoRef, RepoStatus, Workspace};
use gitwave_core::infrastructure::git::git2_adapter::open_local;
use gitwave_core::infrastructure::persistence::{
    SqliteAppSettingsRepo, SqliteWorkspaceRepo, sqlite,
};
use rusqlite::{Connection, OpenFlags};
#[cfg(unix)]
type FileIdentity = (u64, u64);
#[cfg(not(unix))]
type FileIdentity = same_file::Handle;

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

/// Keep the database and its sidecars separate from other profile files.
pub(crate) fn prepare_private_database(
    database: &Path,
    protected_directory: Option<&Path>,
    protected_databases: &[&Path],
) -> anyhow::Result<()> {
    let directory = database
        .parent()
        .context("Locate private database directory")?;
    ensure!(
        Some(directory) != protected_directory,
        "The private directory refers to another GitWave profile"
    );
    check_private_directory(directory, protected_directory)?;
    fs::create_dir_all(directory)?;
    ensure!(
        directory.symlink_metadata()?.is_dir(),
        "The private database directory must be a regular directory"
    );
    check_private_directory(directory, protected_directory)?;

    let mut private = Vec::new();
    for path in sqlite_files(database) {
        if let Some(handle) = file_identity(&path, false)? {
            private.push(handle);
        }
    }
    if private.is_empty() {
        return Ok(());
    }
    for protected in protected_directory
        .map(|directory| directory.join("state.db"))
        .into_iter()
        .chain(protected_databases.iter().map(|path| path.to_path_buf()))
    {
        for path in protected_sqlite_files(&protected)? {
            if let Some(handle) = file_identity(&path, true)? {
                ensure!(
                    !private.contains(&handle),
                    "A private SQLite file aliases protected data"
                );
            }
        }
    }
    Ok(())
}

pub(crate) fn workspace_export_destination(path: &Path, catalog: &Path) -> anyhow::Result<PathBuf> {
    let protected = [
        catalog.to_path_buf(),
        stable_directory()?.join("state.db"),
        preview_directory()?.join("state.db"),
        preferences_path()?,
        stable_preferences_path()?,
    ];
    check_workspace_export_destination(path, &protected)
}

fn check_workspace_export_destination(
    path: &Path,
    databases: &[PathBuf],
) -> anyhow::Result<PathBuf> {
    let destination = with_canonical_parent(path)?;
    let output_directory = destination
        .parent()
        .context("Choose a destination directory")?;
    let output_name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let identity = file_identity(&destination, false)?;
    if identity.is_some() {
        ensure!(
            !destination.symlink_metadata()?.permissions().readonly(),
            "The export file is read-only"
        );
    }
    for database in databases {
        for protected in protected_sqlite_files(database)? {
            let name = match with_canonical_parent(&protected) {
                Ok(name) => name,
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|error| error.kind() == ErrorKind::NotFound) =>
                {
                    continue;
                }
                Err(error) => return Err(error),
            };
            let protected_name = name.file_name().unwrap_or_default().to_string_lossy();
            let protected_directory = name.parent().context("Locate protected data directory")?;
            let reserved = protected_name.eq_ignore_ascii_case(&output_name)
                && (protected_directory == output_directory
                    || same_file::is_same_file(protected_directory, output_directory)?);
            ensure!(!reserved, "The export path is reserved for GitWave data");
            if let Some(identity) = &identity {
                ensure!(
                    file_identity(&name, true)?.as_ref() != Some(identity),
                    "The export path refers to a GitWave database or SQLite sidecar"
                );
            }
        }
    }
    Ok(destination)
}

fn with_canonical_parent(path: &Path) -> anyhow::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let file = absolute.file_name().context("Choose a file path")?;
    let parent = absolute
        .parent()
        .context("Choose a destination directory")?;
    Ok(parent.canonicalize()?.join(file))
}

fn check_private_directory(directory: &Path, protected: Option<&Path>) -> anyhow::Result<()> {
    let Some(protected) = protected else {
        return Ok(());
    };
    let protected = match protected.canonicalize() {
        Ok(protected) => protected,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for ancestor in directory.ancestors() {
        match ancestor.canonicalize() {
            Ok(existing) => {
                ensure!(
                    !existing.starts_with(&protected)
                        && !same_file::is_same_file(&existing, &protected)?,
                    "The private directory refers to another GitWave profile"
                );
                break;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn sqlite_files(database: &Path) -> [PathBuf; 4] {
    ["", "-wal", "-shm", "-journal"].map(|suffix| {
        let mut path = database.as_os_str().to_os_string();
        path.push(suffix);
        PathBuf::from(path)
    })
}

fn protected_sqlite_files(database: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut names = sqlite_files(database).to_vec();
    match database.canonicalize() {
        Ok(path) if path != database => names.extend(sqlite_files(&path)),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(names)
}

fn file_identity(path: &Path, follow_links: bool) -> anyhow::Result<Option<FileIdentity>> {
    let metadata = if follow_links {
        path.metadata()
    } else {
        path.symlink_metadata()
    };
    let metadata = match metadata {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        metadata.is_file(),
        "{} must be a regular file",
        path.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Closing another descriptor for a live SQLite file can release its fcntl locks.
        Ok(Some((metadata.dev(), metadata.ino())))
    }
    #[cfg(not(unix))]
    match same_file::Handle::from_path(path) {
        Ok(handle) => Ok(Some(handle)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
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
    use gitwave_core::infrastructure::persistence::{AppSettingsRepository, migrations};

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
        for alias in sqlite_files(&preview.join("state.db")) {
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
            assert!(check_workspace_export_destination(&destination, &protected).is_err());
        }
        let portable = folder.path().join("normal transfer.json");
        assert!(check_workspace_export_destination(&portable, &protected).is_ok());
    }
}
