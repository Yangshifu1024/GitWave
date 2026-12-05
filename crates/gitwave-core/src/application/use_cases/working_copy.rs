//! Working-copy edits, partial staging and stash operations.

use super::repositories::{
    active_repo_id, open_workspace_repo, selected_repo_path, workspace_repo_path,
};
use super::synchronization::workspace_sync_lock;
use super::AppContext;
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::stash::{StashAction, StashEntry};
use crate::domain::working_copy::WorkingCopy;
use crate::domain::workspace::{RepoRef, RepoStatus};
use crate::infrastructure::git::diff::DiffSummary;
use crate::infrastructure::git::stash::{
    apply_stash as infra_apply_stash, drop_stash as infra_drop_stash,
    list_stashes as infra_list_stashes, pop_stash as infra_pop_stash,
    save_stash as infra_save_stash, stash_diff as infra_stash_diff,
    update_stash as infra_update_stash,
};
use crate::infrastructure::git::working_copy::{
    amend_commit as infra_amend_commit, commit as infra_commit,
    discard_worktree_changes as infra_discard_worktree_changes, ignore_path as infra_ignore_path,
    stage_all as infra_stage_all, stage_paths as infra_stage_paths, status as infra_wc_status,
    unstage_paths as infra_unstage_paths,
};

pub fn get_working_copy(ctx: &AppContext, workspace_id: &str) -> Result<WorkingCopy> {
    let repo_id = active_repo_id(ctx, workspace_id)?;
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_wc_status(&repo, &repo_id)
}

/// Summary of one repo with uncommitted changes, used by the quit guard.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DirtyRepoSummary {
    pub repo_id: String,
    pub nickname: Option<String>,
    pub path: String,
    pub file_count: usize,
}

/// Check every repo in the workspace for uncommitted changes (staged,
/// unstaged, untracked). Repos that are missing or fail to open/status are
/// skipped — the quit guard must never block on a broken repo.
pub fn get_dirty_repos(ctx: &AppContext, workspace_id: &str) -> Result<Vec<DirtyRepoSummary>> {
    let workspaces = ctx.workspace_repo();
    let ws = workspaces.get(workspace_id)?.ok_or_else(|| {
        AppError::protocol_with(
            codes::usecases::WORKSPACE_NOT_FOUND,
            format!("workspace not found: {workspace_id}"),
            &[("id", workspace_id.to_string())],
        )
    })?;
    let _ = ws;
    let repos = workspaces.list_repos(workspace_id)?;
    drop(workspaces);
    Ok(summarize_dirty_repos(
        ctx,
        repos
            .iter()
            .filter(|repo| repo.status == RepoStatus::Active),
    ))
}

/// Inspect registered paths on disk without reading or updating the catalog.
pub fn summarize_dirty_repos<'a>(
    ctx: &AppContext,
    repos: impl IntoIterator<Item = &'a RepoRef>,
) -> Vec<DirtyRepoSummary> {
    let mut dirty = Vec::new();
    for repo_ref in repos {
        let Ok(repo) = ctx.open_repo(&repo_ref.path) else {
            continue;
        };
        let Ok(wc) = infra_wc_status(&repo, repo_ref.id.as_str()) else {
            continue;
        };
        let file_count = wc.files.len();
        if file_count > 0 {
            dirty.push(DirtyRepoSummary {
                repo_id: repo_ref.id.clone(),
                nickname: repo_ref.nickname.clone(),
                path: repo_ref.path.clone(),
                file_count,
            });
        }
    }
    dirty
}

pub fn stage_files(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    paths: Vec<String>,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_stage_paths(&repo, &paths)
}

pub fn unstage_files(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    paths: Vec<String>,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_unstage_paths(&repo, &paths)
}

pub fn stage_all(ctx: &AppContext, workspace_id: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_stage_all(&repo)
}

pub fn commit(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    message: String,
) -> Result<String> {
    let repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_commit(&repo, &message)
}

/// Amend HEAD for the active repo (user-initiated; rewrites history — the
/// UI must confirm first, P1: never auto-runs).
pub fn amend_commit(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    message: String,
) -> Result<String> {
    let repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_amend_commit(&repo, &message)
}

/// Discard unstaged worktree changes for the given paths (destructive).
pub fn discard_changes(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    paths: Vec<String>,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_discard_worktree_changes(&repo, &paths)
}

/// Append a pattern to the repo-root `.gitignore` (idempotent).
pub fn ignore_path(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    pattern: String,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_ignore_path(&repo, &pattern)
}

pub fn list_stashes(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
) -> Result<Vec<StashEntry>> {
    let mut repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_list_stashes(&mut repo)
}

pub fn save_stash(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    message: Option<String>,
    include_untracked: bool,
) -> Result<String> {
    let repo_path = workspace_repo_path(ctx, workspace_id, repo_id)?;
    // Pull can save and reapply a stash under the same workspace lock.
    let sync_lock = workspace_sync_lock(workspace_id);
    let _serialized = sync_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut repo = ctx.open_repo(&repo_path)?;
    infra_save_stash(&mut repo, message.as_deref(), include_untracked)
}

pub fn apply_stash(ctx: &AppContext, workspace_id: &str, index: u32) -> Result<()> {
    let mut repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_apply_stash(&mut repo, index as usize)
}

pub fn pop_stash(ctx: &AppContext, workspace_id: &str, index: u32) -> Result<()> {
    let mut repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_pop_stash(&mut repo, index as usize)
}

pub fn drop_stash(ctx: &AppContext, workspace_id: &str, index: u32) -> Result<()> {
    let mut repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_drop_stash(&mut repo, index as usize)
}

/// Act on the exact row the user selected. Stash indexes can shift after
/// saving or dropping another entry. Keep the check and the write under the
/// lock used by Save stash and Pull.
pub fn update_stash(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    entry: &StashEntry,
    action: StashAction,
) -> Result<()> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let sync_lock = workspace_sync_lock(workspace_id);
    let _serialized = sync_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut repo = ctx.open_repo(&repo_path)?;
    infra_update_stash(&mut repo, entry, action, None)
}

/// Diff one stash entry. `include_untracked` defaults to `true` (same stance as
/// `cmd_save_stash`): a stash created with `-u` keeps its never-added files in
/// the stash's third parent, so they only become visible with it enabled.
pub fn get_stash_diff(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    oid: &str,
    include_untracked: Option<bool>,
) -> Result<DiffSummary> {
    let repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_stash_diff(&repo, oid, include_untracked.unwrap_or(true))
}
