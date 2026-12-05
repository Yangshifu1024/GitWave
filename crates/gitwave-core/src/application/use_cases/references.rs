//! Branch, tag, checkout, merge and history rewrite operations.

use super::repositories::{active_repo_id, open_workspace_repo};
use super::synchronization::workspace_sync_lock;
use super::AppContext;
use crate::domain::branch::{BranchInfo, CheckoutRemoteOutcome};
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::infrastructure::git::branch::{
    checkout_branch as infra_checkout_branch, checkout_commit as infra_checkout_commit,
    checkout_remote_branch as infra_checkout_remote_branch, create_branch as infra_create_branch,
    delete_branch as infra_delete_branch, rename_branch as infra_rename_branch,
    set_branch_upstream as infra_set_branch_upstream,
};
use crate::infrastructure::git::conflict::{
    abort_merge as infra_abort_merge, get_conflict_sides as infra_get_conflict_sides,
    is_merge_in_progress as infra_merge_in_progress, list_conflicts as infra_list_conflicts,
    resolve_conflict as infra_resolve_conflict, ConflictFile, ConflictSides,
};
use crate::infrastructure::git::credentials::InlineAuth;
use crate::infrastructure::git::history::{
    ahead_behind as infra_ahead_behind, list_branches as infra_list_branches,
};
use crate::infrastructure::git::interactive_rebase::{
    execute_interactive_rebase as infra_execute_irebase,
    interactive_rebase_paused as infra_irebase_paused,
    plan_interactive_rebase as infra_plan_irebase, InteractiveRebaseResult, InteractiveRebaseTodo,
};
use crate::infrastructure::git::merge::{
    merge_branch as infra_merge_branch, merge_preview as infra_merge_preview, MergePreview,
    MergeResult,
};
use crate::infrastructure::git::rebase::{
    finalize_rebase as infra_finalize_rebase, rebase_branch as infra_rebase_branch, RebaseKind,
    RebaseResult,
};
use crate::infrastructure::git::remote::{
    delete_remote_branch as infra_delete_remote_branch, worktree_is_dirty, CancelFlag,
};
use crate::infrastructure::git::revert::{
    cherry_pick_commit as infra_cherry_pick_commit, revert_commit as infra_revert_commit,
};
use crate::infrastructure::git::tag::{
    create_tag as infra_create_tag, delete_tag as infra_delete_tag, list_tags as infra_list_tags,
};
use crate::infrastructure::git::working_copy::reset_head_hard as infra_reset_head_hard;

/// List all branches in the active repo.
pub fn get_branches(ctx: &AppContext, workspace_id: &str) -> Result<Vec<BranchInfo>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_list_branches(&repo)
}

/// Create a new branch in the active repo.
pub fn create_branch(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    from_sha: &str,
) -> Result<BranchInfo> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_create_branch(&repo, name, from_sha, false)?;
    // Re-list to return the full BranchInfo
    let branches = infra_list_branches(&repo)?;
    branches
        .into_iter()
        .find(|b| b.name == name)
        .ok_or_else(|| {
            AppError::unknown_with(
                codes::usecases::BRANCH_NOT_FOUND_AFTER_CREATE,
                format!("branch {} not found after creation", name),
                &[("name", name.to_string())],
            )
        })
}

/// Delete a local branch.
pub fn delete_branch(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_delete_branch(&repo, name)
}

/// Delete `branch` on `remote` (push a bare refspec to the remote).
pub fn delete_remote_branch(
    ctx: &AppContext,
    workspace_id: &str,
    remote: &str,
    branch: &str,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
) -> Result<()> {
    let sync_lock = workspace_sync_lock(workspace_id);
    let _serialized = sync_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_delete_remote_branch(&repo, remote, branch, cancel, auth.as_ref())
}

/// Check out a branch (updates HEAD and working tree).
pub fn checkout_branch(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    force: bool,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_checkout_branch(&repo, name, force)
}

/// Check out a remote-tracking branch DWIM-style (F012): reuse the
/// same-named local branch or create it with upstream tracking, then switch.
pub fn checkout_remote_branch(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    force: bool,
) -> Result<CheckoutRemoteOutcome> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_checkout_remote_branch(&repo, name, force)
}

/// Check out a commit directly (detached HEAD, updates HEAD and working tree).
pub fn checkout_commit(ctx: &AppContext, workspace_id: &str, oid: &str, force: bool) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_checkout_commit(&repo, oid, force)
}

/// Rename a local branch (the ref, plus its upstream tracking relationship).
pub fn rename_branch(
    ctx: &AppContext,
    workspace_id: &str,
    old_name: &str,
    new_name: &str,
    force: bool,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_rename_branch(&repo, old_name, new_name, force)
}

/// Set (or clear) the upstream a local branch tracks, e.g. `origin/main`.
pub fn set_branch_upstream(
    ctx: &AppContext,
    workspace_id: &str,
    branch_name: &str,
    upstream: Option<String>,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_set_branch_upstream(&repo, branch_name, upstream.as_deref())
}

/// Get ahead/behind counts for a branch against its upstream.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AheadBehind {
    pub ahead: u32,
    pub behind: u32,
}

/// Get ahead/behind for a local branch relative to its upstream.
pub fn get_ahead_behind(
    ctx: &AppContext,
    workspace_id: &str,
    branch_name: &str,
) -> Result<AheadBehind> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    let (ahead, behind) = infra_ahead_behind(&repo, branch_name)?;
    Ok(AheadBehind { ahead, behind })
}

/// Merge a branch into the current HEAD.
pub fn merge_branch(
    ctx: &AppContext,
    workspace_id: &str,
    branch_name: &str,
    no_ff: bool,
) -> Result<MergeResult> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_merge_branch(&repo, branch_name, no_ff)
}

/// Dry-run a merge for the confirmation dialog (no side effects).
pub fn merge_preview(
    ctx: &AppContext,
    workspace_id: &str,
    branch_name: &str,
) -> Result<MergePreview> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_merge_preview(&repo, branch_name)
}

pub fn list_conflicts(ctx: &AppContext, workspace_id: &str) -> Result<Vec<ConflictFile>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_list_conflicts(&repo)
}

pub fn get_conflict_sides(
    ctx: &AppContext,
    workspace_id: &str,
    path: String,
) -> Result<ConflictSides> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_get_conflict_sides(&repo, &path)
}

pub fn resolve_conflict(
    ctx: &AppContext,
    workspace_id: &str,
    path: String,
    content: String,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_resolve_conflict(&repo, &path, &content)
}

pub fn abort_merge(ctx: &AppContext, workspace_id: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_abort_merge(&repo)
}

pub fn merge_in_progress(ctx: &AppContext, workspace_id: &str) -> Result<bool> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    Ok(infra_merge_in_progress(&repo))
}

/// Rebase the current HEAD onto an upstream.
pub fn rebase_branch(ctx: &AppContext, workspace_id: &str, upstream: &str) -> Result<RebaseResult> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    // The in-memory rewrite finalizes with a force checkout — refuse a
    // dirty worktree instead of clobbering local changes (git refuses the
    // same way).
    if worktree_is_dirty(&repo)? {
        return Err(AppError::protocol(
            codes::usecases::REBASE_DIRTY_WORKTREE,
            "rebase needs a clean worktree; commit or stash your changes first",
        ));
    }
    let result = infra_rebase_branch(&repo, upstream)?;
    if result.kind == RebaseKind::Clean {
        // In-memory rebase leaves refs and the workdir untouched; land the
        // rewritten head on the current branch here. Clone keeps `new_head`
        // in the returned result — its contract promises it on Clean.
        let new_head = result.new_head.clone().ok_or_else(|| {
            AppError::protocol(
                codes::usecases::REBASE_NO_NEW_HEAD,
                "rebase finished without a new HEAD",
            )
        })?;
        infra_finalize_rebase(&repo, &new_head)?;
    }
    Ok(result)
}

/// Revert a single commit on the current branch (user-initiated; creates a
/// `Revert "…"` commit — this is the operation's git semantics, not auto-commit).
pub fn revert_commit(ctx: &AppContext, workspace_id: &str, oid: &str) -> Result<String> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_revert_commit(&repo, oid)
}

/// Cherry-pick a single commit onto the current branch.
pub fn cherry_pick_commit(ctx: &AppContext, workspace_id: &str, oid: &str) -> Result<String> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_cherry_pick_commit(&repo, oid)
}

pub fn create_branch_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: &str,
    from_sha: &str,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_create_branch(&repo, name, from_sha, false)
}

pub fn reset_hard_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    oid: &str,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_reset_head_hard(&repo, oid)
}

/// `git reset --hard <oid>` on the current branch — M2 recovery action,
/// always behind an explicit user confirmation upstream (P1).
pub fn reset_hard(ctx: &AppContext, workspace_id: &str, oid: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_reset_head_hard(&repo, oid)
}

/// All tags in the active repo (S3).
pub fn list_tags(
    ctx: &AppContext,
    workspace_id: &str,
) -> Result<Vec<crate::infrastructure::git::tag::TagInfo>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_list_tags(&repo)
}

/// Create a tag on `target_oid` (None = HEAD); `message` makes it annotated.
pub fn create_tag(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    target_oid: Option<String>,
    message: Option<String>,
) -> Result<String> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_create_tag(&repo, name, target_oid.as_deref(), message.as_deref())
}

/// Delete a tag by short name.
pub fn delete_tag(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_delete_tag(&repo, name)
}

pub fn list_tags_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
) -> Result<Vec<crate::infrastructure::git::tag::TagInfo>> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_list_tags(&repo)
}

pub fn delete_tag_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: &str,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_delete_tag(&repo, name)
}

pub fn plan_interactive_rebase(
    ctx: &AppContext,
    workspace_id: &str,
    upstream: &str,
) -> Result<Vec<InteractiveRebaseTodo>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_plan_irebase(&repo, upstream)
}

pub fn execute_interactive_rebase(
    ctx: &AppContext,
    workspace_id: &str,
    upstream: &str,
    todos: Vec<InteractiveRebaseTodo>,
) -> Result<InteractiveRebaseResult> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_execute_irebase(&repo, upstream, &todos)
}

pub fn continue_interactive_rebase(
    ctx: &AppContext,
    workspace_id: &str,
) -> Result<InteractiveRebaseResult> {
    let repo_id = active_repo_id(ctx, workspace_id)?;
    crate::application::branch_checkout::rebase::prepare_paused_rebase(ctx, workspace_id, &repo_id)?
        .continue_rebase(ctx)
}

pub fn abort_interactive_rebase_pause(ctx: &AppContext, workspace_id: &str) -> Result<()> {
    let repo_id = active_repo_id(ctx, workspace_id)?;
    match crate::application::branch_checkout::rebase::prepare_paused_rebase(
        ctx,
        workspace_id,
        &repo_id,
    ) {
        Ok(plan) => plan.discard(ctx),
        Err(error) if error.code() == codes::git::NOT_PAUSED => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn interactive_rebase_paused(ctx: &AppContext, workspace_id: &str) -> Result<bool> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    Ok(infra_irebase_paused(&repo))
}
