//! Load the workbench's workspace and repository catalog.

use std::path::{Path, PathBuf};

use gitwave_storage::profile::ACTIVE_WORKSPACE;

use super::{
    create_workspace, get_workspace, list_workspaces, use_cases::add_local_repos, AppContext,
};
use crate::domain::branch::BranchInfo;
use crate::domain::error::Result;
use crate::domain::history::{CommitDetails, CommitPage, FileSummary};
use crate::domain::workspace::{AddRepoFailure, AddReposSummary, Workspace};
use crate::infrastructure::git::{diff_preview, git2_adapter, history, tag};

const PAGE_SIZE: u32 = 200;

pub fn load_catalog(context: AppContext) -> Result<(AppContext, Vec<Workspace>, Option<String>)> {
    let workspaces = catalog_workspaces(&context)?;
    let active = context
        .app_setting(ACTIVE_WORKSPACE)?
        .and_then(|value| serde_json::from_str::<String>(&value).ok())
        .filter(|id| workspaces.iter().any(|workspace| &workspace.id == id));
    super::ai_settings::seed_global_settings(&context, &workspaces, active.as_deref())?;
    Ok((context, workspaces, active))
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

pub fn load_diff(path: &Path, sha: &str, file: &FileSummary) -> Result<diff_preview::DiffPreview> {
    let repository = git2_adapter::open_local(path)?;
    diff_preview::preview_commit_file(&repository, sha, file)
}
