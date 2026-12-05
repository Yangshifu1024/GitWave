//! Desktop database paths, connection setup, and legacy profile import.

use std::path::PathBuf;

use gitwave_domain::error::{AppError, Result};
use gitwave_domain::error_codes::infra;

use crate::desktop_files::prepare_private_database;
use crate::{SqliteAppSettingsRepo, SqliteWorkspaceRepo, sqlite};

mod legacy_preferences;

pub const ACTIVE_WORKSPACE: &str = "nsh.active_workspace";

#[derive(Clone, Copy)]
pub enum Profile {
    Stable,
    Preview,
}

impl Profile {
    pub fn directory(self) -> Option<PathBuf> {
        match self {
            Self::Stable => Some(dirs::data_dir()?.join("GitWave")),
            Self::Preview => Some(dirs::data_local_dir()?.join("GitWave-NSH-Preview")),
        }
    }
}

/// Two connections sharing one protected state database.
pub struct ProfileStorage {
    pub repositories: SqliteWorkspaceRepo,
    pub settings: SqliteAppSettingsRepo,
}

pub fn open_profile(profile: Profile) -> Result<ProfileStorage> {
    let directory = profile.directory().ok_or_else(|| {
        AppError::permission(
            infra::DATA_DIR_RESOLVE,
            "Could not locate the GitWave data directory",
        )
    })?;
    let database = directory.join("state.db");
    let sibling = match profile {
        Profile::Stable => Profile::Preview,
        Profile::Preview => Profile::Stable,
    }
    .directory();
    let profiles = workspace_export_files();
    let other_files = profiles
        .iter()
        .filter(|path| **path != database)
        .map(PathBuf::as_path)
        .collect::<Vec<_>>();
    prepare_private_database(&database, sibling.as_deref(), &other_files).map_err(|error| {
        AppError::permission(
            infra::DATA_DIR_CREATE,
            format!("Create {}: {error}", directory.display()),
        )
    })?;
    let repositories = SqliteWorkspaceRepo::new(sqlite::open_at(&database)?);
    let settings = SqliteAppSettingsRepo::open_at(&database)?;
    if let Err(error) = legacy_preferences::seed(&settings, &repositories, ACTIVE_WORKSPACE) {
        eprintln!("Import GPUI profile preferences: {error}");
    }
    Ok(ProfileStorage {
        repositories,
        settings,
    })
}

/// Files that workspace exports must never overwrite, including legacy profiles.
pub fn workspace_export_files() -> Vec<PathBuf> {
    [Profile::Stable, Profile::Preview]
        .into_iter()
        .filter_map(Profile::directory)
        .map(|directory| directory.join("state.db"))
        .chain(
            dirs::data_local_dir().map(|directory| directory.join("GitWave-GPUI-Preview/state.db")),
        )
        .chain(legacy_preferences::paths())
        .collect()
}
