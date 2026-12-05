//! Create a local branch from the commit shown when the menu action was chosen.
use gitwave_git::backend::Oid;
use gitwave_git::git2_adapter::raw_git_error;

use super::use_cases::{selected_repo_path, workspace_sync_lock, AppContext};
use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git::CREATE_BRANCH_CHANGED,
    },
    infrastructure::git::branch::create_branch_if_absent,
};

#[derive(Debug)]
pub struct CreatePlan {
    workspace: String,
    repo_id: String,
    path: String,
    tip: Oid,
}

pub fn prepare_create(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    tip: &str,
) -> Result<CreatePlan> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let tip = repo
        .find_commit(Oid::from_str(tip).map_err(raw_git_error)?)
        .map_err(raw_git_error)?
        .id();
    Ok(CreatePlan {
        workspace: workspace.to_owned(),
        repo_id: repo_id.to_owned(),
        path,
        tip,
    })
}

pub fn create_prepared(ctx: &AppContext, plan: &CreatePlan, name: &str) -> Result<()> {
    let workspace = workspace_sync_lock(&plan.workspace);
    let _guard = workspace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if selected_repo_path(ctx, &plan.workspace, &plan.repo_id)? != plan.path {
        return Err(AppError::protocol(
            CREATE_BRANCH_CHANGED,
            "The repository changed after the branch creation was prepared.",
        ));
    }
    let repo = ctx.open_repo(&plan.path)?;
    create_branch_if_absent(&repo, name, plan.tip)
}
