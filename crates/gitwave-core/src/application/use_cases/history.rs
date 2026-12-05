//! Repository history, diffs, blame and health queries.

use super::repositories::{open_workspace_repo, selected_repo_path};
use super::AppContext;
use crate::domain::blame::BlameLine;
use crate::domain::diff::FileDiff;
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::history::{CommitDetails, CommitSummary};
use crate::infrastructure::git::blame::blame_file as infra_blame_file;
use crate::infrastructure::git::diff::{
    diff_commit_vs_parent as infra_diff_commit_vs_parent,
    diff_index_to_head as infra_diff_index_to_head, diff_paths as infra_diff_paths,
    diff_workdir_to_index as infra_diff_workdir_to_index,
    read_file_content as infra_read_file_content, DiffSummary,
};
use crate::infrastructure::git::health::{collect_health as infra_collect_health, HealthReport};
use crate::infrastructure::git::history::{
    commit_details as infra_commit_details, commit_log as infra_commit_log,
};
use crate::infrastructure::git::reflog::{list_reflog as infra_list_reflog, ReflogEntry};
use gitwave_git::backend as git2;

/// Get the commit log for the active repo in a workspace.
pub fn get_commit_log(
    ctx: &AppContext,
    workspace_id: &str,
    max: u32,
    filter: Option<String>,
) -> Result<Vec<CommitSummary>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_commit_log(&repo, max, filter.as_deref())
}

/// Get the working-copy diff. Staged files are tagged `staged: true` (index vs HEAD);
/// unstaged files are tagged `staged: false` (worktree vs index). Same path can appear twice.
pub fn get_workdir_diff(ctx: &AppContext, workspace_id: &str) -> Result<DiffSummary> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    let unstaged = infra_diff_workdir_to_index(&repo)?.mark_staged(false);
    let staged = infra_diff_index_to_head(&repo)?.mark_staged(true);
    Ok(staged.merge(unstaged))
}

/// Get diff between a commit and its parent.
pub fn get_commit_diff(
    ctx: &AppContext,
    workspace_id: &str,
    commit_oid: &str,
) -> Result<DiffSummary> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    let oid = git2::Oid::from_str(commit_oid).map_err(|e| {
        AppError::protocol_with(
            codes::usecases::COMMIT_OID_INVALID,
            format!("invalid commit OID: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    infra_diff_commit_vs_parent(&repo, oid)
}

/// Full details for one commit (inspector header): message, author, files.
pub fn get_commit_details(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    commit_oid: &str,
) -> Result<CommitDetails> {
    let repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_commit_details(&repo, commit_oid)
}

/// Get diff between two commits for a specific file path.
pub fn get_file_diff(
    ctx: &AppContext,
    workspace_id: &str,
    from_oid: &str,
    to_oid: &str,
) -> Result<Vec<FileDiff>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    let from = git2::Oid::from_str(from_oid).map_err(|e| {
        AppError::protocol_with(
            codes::usecases::FILE_DIFF_FROM_OID_INVALID,
            format!("invalid from OID: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    let to = git2::Oid::from_str(to_oid).map_err(|e| {
        AppError::protocol_with(
            codes::usecases::FILE_DIFF_TO_OID_INVALID,
            format!("invalid to OID: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    infra_diff_paths(&repo, from, to)
}

/// Image diff versions larger than this show a "too large" placeholder.
pub const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;

/// Read image bytes from the selected repository. An OID selects a committed
/// or staged blob. Pass `None` for unstaged contents because libgit2 can
/// compute a working-tree OID without storing the blob.
pub fn get_image_bytes_at(
    ctx: &AppContext,
    repo_path: &str,
    path: &str,
    oid: Option<&str>,
) -> Result<Vec<u8>> {
    let repo = ctx.open_repo(repo_path)?;
    let oid = oid.map(git2::Oid::from_str).transpose().map_err(|e| {
        AppError::protocol_with(
            codes::usecases::IMAGE_OID_INVALID,
            format!("invalid image OID: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    infra_read_file_content(&repo, path, oid, MAX_IMAGE_BYTES)
}

/// Get blame lines for a file in the active repo.
pub fn get_blame(ctx: &AppContext, workspace_id: &str, path: &str) -> Result<Vec<BlameLine>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_blame_file(&repo, path)
}

/// Full reflog of `reference` (HEAD or branch shorthand), newest first.
/// Read-only foundation for the M2 recovery UI.
pub fn list_reflog(
    ctx: &AppContext,
    workspace_id: &str,
    reference: Option<String>,
) -> Result<Vec<ReflogEntry>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_list_reflog(&repo, reference.as_deref().unwrap_or("HEAD"))
}

pub fn list_reflog_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    reference: &str,
) -> Result<Vec<crate::infrastructure::git::reflog::ReflogEntry>> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_list_reflog(&repo, reference)
}

/// Deterministic repo health metrics (M3).
pub fn get_health(ctx: &AppContext, workspace_id: &str) -> Result<HealthReport> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_collect_health(&repo, 30)
}

pub fn get_diff_preview(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    request: &DiffPreviewRequest,
) -> Result<crate::infrastructure::git::diff_preview::DiffPreview> {
    let repo = ctx.open_repo(&selected_repo_path(ctx, workspace_id, repo_id)?)?;
    crate::infrastructure::git::diff_preview::preview(
        &repo,
        request.path.as_deref(),
        request.staged,
        request.commit_oid.as_deref(),
        request.stash_oid.as_deref(),
        request.expanded,
    )
}

#[derive(serde::Deserialize)]
pub struct DiffPreviewRequest {
    pub path: Option<String>,
    pub staged: Option<bool>,
    pub commit_oid: Option<String>,
    pub stash_oid: Option<String>,
    #[serde(default)]
    pub expanded: bool,
}

pub fn get_commit_page(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    limit: u32,
    filter: Option<&str>,
    cursor: Option<&str>,
) -> Result<crate::domain::history::CommitPage> {
    let repo = ctx.open_repo(&selected_repo_path(ctx, workspace_id, repo_id)?)?;
    crate::infrastructure::git::history::commit_log_page(&repo, limit, filter, cursor)
}
