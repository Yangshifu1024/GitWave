use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gitwave_core::application::use_cases::add_local_repos;
use gitwave_core::application::{AppContext, create_workspace, get_workspace, list_workspaces};
use gitwave_core::domain::branch::BranchInfo;
use gitwave_core::domain::error::{AppError, Result};
use gitwave_core::domain::error_codes::infra;
use gitwave_core::domain::history::{CommitDetails, CommitPage};
use gitwave_core::domain::workspace::{AddRepoFailure, AddReposSummary, Workspace};
use gitwave_core::infrastructure::git::{diff_preview, git2_adapter, history};
use gitwave_core::infrastructure::persistence::{
    AppSettingsRepository, SqliteAppSettingsRepo, SqliteWorkspaceRepo,
    desktop_files::prepare_private_database, sqlite,
};

const PAGE_SIZE: u32 = 200;
const ACTIVE_WORKSPACE: &str = "nsh.active_workspace";

pub(crate) fn open_catalog() -> Result<(AppContext, Vec<Workspace>, Option<String>)> {
    let directory = preview_directory().ok_or_else(|| {
        AppError::permission(
            infra::DATA_DIR_RESOLVE,
            "Could not locate the preview data directory",
        )
    })?;
    let database = directory.join("state.db");
    let stable = stable_directory();
    let legacy = legacy_profile_files();
    let legacy_files = legacy.iter().map(PathBuf::as_path).collect::<Vec<_>>();
    prepare_private_database(&database, stable.as_deref(), &legacy_files).map_err(|error| {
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
    let workspaces = catalog_workspaces(&context)?;
    let active = context
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(ACTIVE_WORKSPACE)?
        .and_then(|value| serde_json::from_str::<String>(&value).ok())
        .filter(|id| workspaces.iter().any(|workspace| &workspace.id == id));
    Ok((context, workspaces, active))
}

pub(crate) fn preview_directory() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("GitWave-NSH-Preview"))
}

fn stable_directory() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("GitWave"))
}

fn legacy_profile_files() -> Vec<PathBuf> {
    stable_directory()
        .map(|directory| directory.join("state.db"))
        .into_iter()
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

pub(crate) fn workspace_export_files() -> Option<Vec<PathBuf>> {
    let mut files = legacy_profile_files();
    files.push(preview_directory()?.join("state.db"));
    Some(files)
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
