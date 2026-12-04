use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gitwave_core::application::use_cases::add_local_repos;
use gitwave_core::application::{AppContext, create_workspace, get_workspace, list_workspaces};
use gitwave_core::domain::branch::BranchInfo;
use gitwave_core::domain::error::{AppError, Result};
use gitwave_core::domain::error_codes::infra;
use gitwave_core::domain::history::{CommitDetails, CommitPage};
use gitwave_core::domain::workspace::{AddRepoFailure, AddReposSummary, Workspace};
use gitwave_core::infrastructure::git::{diff_preview, git2_adapter, history, tag};
use gitwave_core::infrastructure::persistence::{
    AppSettingsRepository, SqliteAppSettingsRepo, SqliteWorkspaceRepo,
    desktop_files::prepare_private_database, sqlite,
};

const PAGE_SIZE: u32 = 200;
const ACTIVE_WORKSPACE: &str = "nsh.active_workspace";

#[derive(Clone, Copy)]
pub(crate) enum Profile {
    Stable,
    Preview,
}

impl Profile {
    pub(crate) fn current() -> Self {
        match nsh_core::element::app_info() {
            Some(info) if !info.development => Self::Stable,
            _ => Self::Preview,
        }
    }

    pub(crate) fn directory(self) -> Option<PathBuf> {
        match self {
            Self::Stable => Some(dirs::data_dir()?.join("GitWave")),
            Self::Preview => Some(dirs::data_local_dir()?.join("GitWave-NSH-Preview")),
        }
    }
}

pub(crate) fn open_catalog(
    profile: Profile,
) -> Result<(AppContext, Vec<Workspace>, Option<String>)> {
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
    let profiles = profile_files();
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
    if let Err(error) = crate::legacy_preferences::seed(&settings, &repositories, ACTIVE_WORKSPACE)
    {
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
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(ACTIVE_WORKSPACE)?
        .and_then(|value| serde_json::from_str::<String>(&value).ok())
        .filter(|id| workspaces.iter().any(|workspace| &workspace.id == id));
    gitwave_core::application::ai_settings::seed_global_settings(
        &context,
        &workspaces,
        active.as_deref(),
    )?;
    Ok((context, workspaces, active))
}

fn profile_files() -> Vec<PathBuf> {
    [Profile::Stable, Profile::Preview]
        .into_iter()
        .filter_map(Profile::directory)
        .map(|directory| directory.join("state.db"))
        .chain(
            dirs::data_local_dir().map(|directory| directory.join("GitWave-GPUI-Preview/state.db")),
        )
        .chain(dirs::config_local_dir().into_iter().flat_map(|config| {
            [
                config.join("GitWave/layout-gpui.db"),
                config.join("GitWave-GPUI-Preview/layout.db"),
            ]
        }))
        .collect()
}

pub(crate) fn workspace_export_files() -> Vec<PathBuf> {
    profile_files()
}

pub(crate) fn save_active_workspace(context: &AppContext, id: Option<&str>) -> Result<()> {
    context
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .set(ACTIVE_WORKSPACE, &serde_json::Value::from(id).to_string())
}

fn catalog_workspaces(context: &AppContext) -> Result<Vec<Workspace>> {
    list_workspaces(context)?
        .into_iter()
        .map(|workspace| get_workspace(context, workspace.id))
        .collect()
}

pub(crate) fn add_repositories(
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
pub(crate) struct SidebarResources {
    pub(crate) tags: Option<Vec<SidebarTag>>,
    pub(crate) has_submodules: Option<bool>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SidebarTag {
    pub(crate) name: String,
    pub(crate) sha: String,
}

pub(crate) fn load_resources(path: &Path) -> Result<SidebarResources> {
    let repository = git2_adapter::open_local(path)?;
    Ok(SidebarResources {
        tags: tag::list_tags(&repository).ok().map(|tags| {
            tags.into_iter()
                .map(|tag| SidebarTag {
                    name: tag.name,
                    sha: tag.sha,
                })
                .collect()
        }),
        has_submodules: repository
            .submodules()
            .map(|modules| !modules.is_empty())
            .ok(),
    })
}

pub(crate) fn load_repository(path: &Path) -> Result<(CommitPage, Vec<BranchInfo>)> {
    let repository = git2_adapter::open_local(path)?;
    Ok((
        history::commit_log_page(&repository, PAGE_SIZE, None, None)?,
        history::list_branches(&repository)?,
    ))
}

pub(crate) fn load_more(path: &Path, cursor: &str) -> Result<CommitPage> {
    let repository = git2_adapter::open_local(path)?;
    history::commit_log_page(&repository, PAGE_SIZE, None, Some(cursor))
}

pub(crate) fn load_commit(path: &Path, sha: &str) -> Result<CommitDetails> {
    let repository = git2_adapter::open_local(path)?;
    history::commit_details(&repository, sha)
}

pub(crate) fn load_diff(path: &Path, sha: &str, file: &str) -> Result<diff_preview::DiffPreview> {
    let repository = git2_adapter::open_local(path)?;
    diff_preview::preview(&repository, Some(file), None, Some(sha), None, false)
}
