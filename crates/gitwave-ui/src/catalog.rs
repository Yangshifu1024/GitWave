use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gitwave_core::application::use_cases::add_local_repos;
use gitwave_core::application::{AppContext, create_workspace, get_workspace, list_workspaces};
use gitwave_core::domain::branch::BranchInfo;
use gitwave_core::domain::error::{AppError, Result};
use gitwave_core::domain::error_codes::infra;
use gitwave_core::domain::history::{CommitDetails, CommitPage};
use gitwave_core::domain::workspace::Workspace;
use gitwave_core::infrastructure::git::{diff_preview, git2_adapter, history};
use gitwave_core::infrastructure::persistence::{
    AppSettingsRepository, SqliteAppSettingsRepo, SqliteWorkspaceRepo, sqlite,
};

const PAGE_SIZE: u32 = 200;
const ACTIVE_WORKSPACE: &str = "nsh.active_workspace";

pub(crate) fn open_catalog() -> Result<(AppContext, Vec<Workspace>, Option<String>)> {
    let directory = dirs::data_local_dir()
        .ok_or_else(|| {
            AppError::permission(
                infra::DATA_DIR_RESOLVE,
                "Could not locate the preview data directory",
            )
        })?
        .join("GitWave-NSH-Preview");
    std::fs::create_dir_all(&directory).map_err(|error| {
        AppError::permission(
            infra::DATA_DIR_CREATE,
            format!("Create {}: {error}", directory.display()),
        )
    })?;
    let database = directory.join("state.db");
    let context = AppContext::new(
        Arc::new(Mutex::new(SqliteWorkspaceRepo::new(sqlite::open_at(
            &database,
        )?))),
        Arc::new(Mutex::new(SqliteAppSettingsRepo::open_at(&database)?)),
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

pub(crate) fn save_active_workspace(context: &AppContext, id: &str) -> Result<()> {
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

pub(crate) fn add_repository(
    context: &AppContext,
    workspace: Option<String>,
    path: PathBuf,
) -> Result<(Workspace, Option<String>)> {
    // Validate before creating a workspace so dismissing or rejecting a bad path
    // does not leave an empty workspace behind.
    git2_adapter::open_local(&path)?;
    let workspace = match workspace {
        Some(workspace) => workspace,
        None => create_workspace(context, "Waves".into())?.id,
    };
    let summary = add_local_repos(
        context,
        &workspace,
        vec![path.to_string_lossy().into_owned()],
    )?;
    if let Some(failure) = summary.failed.into_iter().next() {
        return Err(failure.error);
    }
    let repository = summary
        .added
        .into_iter()
        .next()
        .map(|repository| repository.id);
    Ok((get_workspace(context, workspace)?, repository))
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
