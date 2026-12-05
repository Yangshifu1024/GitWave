//! Open desktop profiles and load the workbench's workspace and repository catalog.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::{
    create_workspace, get_workspace, list_workspaces, use_cases::add_local_repos, AppContext,
};
use crate::domain::branch::BranchInfo;
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes::infra;
use crate::domain::history::{CommitDetails, CommitPage};
use crate::domain::workspace::{AddRepoFailure, AddReposSummary, Workspace};
use crate::infrastructure::git::{diff_preview, git2_adapter, history, tag};
use crate::infrastructure::persistence::{
    desktop_files::prepare_private_database, sqlite, SqliteAppSettingsRepo, SqliteWorkspaceRepo,
};

mod legacy_preferences;

const PAGE_SIZE: u32 = 200;
const ACTIVE_WORKSPACE: &str = "nsh.active_workspace";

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

pub fn open_catalog(profile: Profile) -> Result<(AppContext, Vec<Workspace>, Option<String>)> {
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
    let context = AppContext::new(
        Arc::new(Mutex::new(repositories)),
        Arc::new(Mutex::new(settings)),
    );
    let context = match profile {
        Profile::Stable => context,
        Profile::Preview => context.with_preview_ai_keys(),
    };
    let workspaces = catalog_workspaces(&context)?;
    let active = context
        .app_setting(ACTIVE_WORKSPACE)?
        .and_then(|value| serde_json::from_str::<String>(&value).ok())
        .filter(|id| workspaces.iter().any(|workspace| &workspace.id == id));
    super::ai_settings::seed_global_settings(&context, &workspaces, active.as_deref())?;
    Ok((context, workspaces, active))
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

pub fn save_active_workspace(context: &AppContext, id: Option<&str>) -> Result<()> {
    context.set_app_setting(ACTIVE_WORKSPACE, &serde_json::Value::from(id).to_string())
}

fn catalog_workspaces(context: &AppContext) -> Result<Vec<Workspace>> {
    list_workspaces(context)?
        .into_iter()
        .map(|workspace| get_workspace(context, workspace.id))
        .collect()
}

pub fn add_repositories(
    context: &AppContext,
    workspace: Option<String>,
    paths: Vec<PathBuf>,
) -> Result<(Option<Workspace>, AddReposSummary)> {
    let mut paths: Vec<_> = paths
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let mut failed = Vec::new();
    let workspace = match workspace {
        Some(workspace) => workspace,
        None => {
            // Do not create a workspace when every submitted folder is invalid.
            paths.retain(|path| match git2_adapter::open_local(Path::new(path)) {
                Ok(_) => true,
                Err(error) => {
                    failed.push(AddRepoFailure {
                        path: path.clone(),
                        error,
                    });
                    false
                }
            });
            if paths.is_empty() {
                return Ok((
                    None,
                    AddReposSummary {
                        failed,
                        ..Default::default()
                    },
                ));
            }
            create_workspace(context, "Waves".into())?.id
        }
    };
    let mut summary = add_local_repos(context, &workspace, paths)?;
    summary.failed.splice(..0, failed);
    let workspace = if summary.added.is_empty() {
        None
    } else {
        Some(get_workspace(context, workspace)?)
    };
    Ok((workspace, summary))
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct SidebarResources {
    pub tags: Option<Vec<tag::TagInfo>>,
}

pub fn load_resources(path: &Path) -> Result<SidebarResources> {
    let repository = git2_adapter::open_local(path)?;
    Ok(SidebarResources {
        tags: tag::list_tags(&repository).ok(),
    })
}

pub fn load_repository(path: &Path) -> Result<(CommitPage, Vec<BranchInfo>)> {
    let repository = git2_adapter::open_local(path)?;
    Ok((
        history::commit_log_page(&repository, PAGE_SIZE, None, None)?,
        history::list_branches(&repository)?,
    ))
}

pub fn load_more(path: &Path, cursor: &str) -> Result<CommitPage> {
    let repository = git2_adapter::open_local(path)?;
    history::commit_log_page(&repository, PAGE_SIZE, None, Some(cursor))
}

pub fn load_commit(path: &Path, sha: &str) -> Result<CommitDetails> {
    let repository = git2_adapter::open_local(path)?;
    history::commit_details(&repository, sha)
}

pub fn load_diff(path: &Path, sha: &str, file: &str) -> Result<diff_preview::DiffPreview> {
    let repository = git2_adapter::open_local(path)?;
    diff_preview::preview(&repository, Some(file), None, Some(sha), None, false)
}
