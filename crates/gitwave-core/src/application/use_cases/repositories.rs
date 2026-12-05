//! Repository registration, workspace selection and linked worktrees.

use super::synchronization::workspace_sync_lock;
use super::workspaces::{new_repo_id, now_unix};
use super::AppContext;
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::workspace::{AddRepoFailure, AddReposSummary, RepoRef, RepoStatus};
use crate::domain::worktree::WorktreeInfo;
use crate::infrastructure::git::credentials::{
    CredentialStorageOutcome, CredentialStorageSlot, InlineAuth,
};
use crate::infrastructure::git::remote::CancelFlag;
use crate::infrastructure::git::repo_adapter::PreparedCloneDestination;
use crate::infrastructure::git::worktree::{
    add_worktree as infra_add_worktree, list_worktrees as infra_list_worktrees,
    remove_worktree as infra_remove_worktree,
};
use gitwave_git::backend as git2;
use std::collections::HashSet;
use std::path::PathBuf;

pub fn init_repo(ctx: &AppContext, workspace_id: String, path: String) -> Result<RepoRef> {
    let p = PathBuf::from(&path);
    crate::infrastructure::git::repo_adapter::init(&p)?;
    register_repository(ctx, workspace_id, path)
}

pub fn clone_repo(
    ctx: &AppContext,
    workspace_id: String,
    url: String,
    dest_path: String,
    replace_dest: bool,
    on_progress: Option<
        Box<dyn Fn(crate::infrastructure::git::repo_adapter::CloneProgress) + Send>,
    >,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
) -> Result<RepoRef> {
    let dest = PathBuf::from(&dest_path);
    // Never delete a non-empty directory on the caller's word alone: the
    // first attempt (replace_dest=false) stops with CLONE_DEST_NOT_EMPTY so
    // the UI can ask for explicit confirmation; only the confirmed retry
    // clears. An empty pre-existing dir is harmless either way.
    let dest_nonempty =
        dest.exists() && std::fs::read_dir(&dest).is_ok_and(|mut it| it.next().is_some());
    if dest_nonempty && !replace_dest {
        return Err(AppError::protocol_with(
            codes::usecases::CLONE_DEST_NOT_EMPTY,
            format!("clone destination is not empty: {dest_path}"),
            &[("path", dest_path.clone())],
        ));
    }
    if replace_dest && dest.exists() {
        std::fs::remove_dir_all(&dest).map_err(|e| {
            AppError::unknown_with(
                codes::usecases::CLONE_DEST_CLEAR_FAILED,
                format!("failed to clear dest for retry: {e}"),
                &[("error", e.to_string())],
            )
        })?;
    }
    crate::infrastructure::git::repo_adapter::clone_remote(
        &url,
        &dest,
        on_progress,
        cancel,
        auth.as_ref(),
    )?;
    register_repository(ctx, workspace_id, dest_path)
}

/// Capture the destination once after the user submits a staged clone.
pub fn prepare_staged_clone_destination(
    destination: String,
    cancel: &CancelFlag,
) -> Result<PreparedCloneDestination> {
    PreparedCloneDestination::prepare(destination, cancel)
}

pub struct StagedClone {
    pub repo: RepoRef,
    pub retained_previous: Option<PathBuf>,
}

/// Clone to a previously captured destination, rechecking it before transfer.
pub fn clone_repo_staged(
    ctx: &AppContext,
    workspace_id: String,
    url: String,
    destination: &PreparedCloneDestination,
    on_progress: Option<
        Box<dyn Fn(crate::infrastructure::git::repo_adapter::CloneProgress) + Send>,
    >,
    cancel: CancelFlag,
    auth: Option<InlineAuth>,
) -> (Result<StagedClone>, Option<CredentialStorageOutcome>) {
    let storage = CredentialStorageSlot::new();
    let result = crate::infrastructure::git::repo_adapter::clone_to_destination(
        &url,
        destination,
        on_progress,
        cancel,
        auth.as_ref(),
        storage.clone(),
    )
    .and_then(|retained_previous| {
        let repo = register_repository(ctx, workspace_id, destination.requested().to_owned())
            .map_err(|error| match &retained_previous {
                Some(path) => AppError::protocol_with(
                    codes::usecases::CLONE_CATALOG_FAILED_WITH_PREVIOUS,
                    format!("cloned repository could not be registered: {error}"),
                    &[
                        ("path", path.display().to_string()),
                        ("error", error.to_string()),
                    ],
                ),
                None => error,
            })?;
        Ok(StagedClone {
            repo,
            retained_previous,
        })
    });
    (result, storage.take())
}

fn register_repository(ctx: &AppContext, workspace_id: String, path: String) -> Result<RepoRef> {
    let repo = RepoRef {
        id: new_repo_id(),
        workspace_id,
        path,
        nickname: None,
        settings_override: None,
        status: RepoStatus::Active,
        missing_since: None,
        added_at: now_unix(),
    };
    ctx.workspace_repo().add_repo(&repo)?;
    Ok(repo)
}

pub fn add_local_repo(ctx: &AppContext, workspace_id: String, path: String) -> Result<RepoRef> {
    let p = PathBuf::from(&path);
    let _repo = crate::infrastructure::git::git2_adapter::open_local(&p)?;
    register_repository(ctx, workspace_id, path)
}

/// Canonical form used for batch-add duplicate detection: the resolved path
/// when it exists (Windows lowercased, since its filesystem is
/// case-insensitive), otherwise the raw string.
fn normalize_repo_path(path: &str) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
    let text = resolved.to_string_lossy().to_string();
    #[cfg(windows)]
    let text = text.to_lowercase();
    text
}

/// Add several local repos to a workspace at once, best-effort. Each path is
/// validated and inserted independently: duplicates (already in the workspace
/// or repeated within `paths`) are skipped, invalid paths are reported, and
/// every valid one is added in iteration order. A single bad path never fails
/// the batch.
pub fn add_local_repos(
    ctx: &AppContext,
    workspace_id: &str,
    paths: Vec<String>,
) -> Result<AddReposSummary> {
    let mut seen: HashSet<String> = ctx
        .workspace_repo()
        .list_repos(workspace_id)?
        .iter()
        .map(|r| normalize_repo_path(&r.path))
        .collect();

    let mut summary = AddReposSummary::default();
    for path in paths {
        let normalized = normalize_repo_path(&path);
        if seen.contains(&normalized) {
            summary.skipped.push(path);
            continue;
        }
        if let Err(e) = crate::infrastructure::git::git2_adapter::open_local(&PathBuf::from(&path))
        {
            summary.failed.push(AddRepoFailure { path, error: e });
            continue;
        }

        let repo = RepoRef {
            id: new_repo_id(),
            workspace_id: workspace_id.to_string(),
            path,
            nickname: None,
            settings_override: None,
            status: RepoStatus::Active,
            missing_since: None,
            added_at: now_unix(),
        };
        match ctx.workspace_repo().add_repo(&repo) {
            Ok(()) => {
                seen.insert(normalized);
                summary.added.push(repo);
            }
            Err(e) => summary.failed.push(AddRepoFailure {
                path: repo.path,
                error: e,
            }),
        }
    }
    Ok(summary)
}

pub fn remove_repo(ctx: &AppContext, workspace_id: String, repo_id: String) -> Result<()> {
    ctx.workspace_repo().remove_repo(&workspace_id, &repo_id)
}

pub fn relink_repo(
    ctx: &AppContext,
    workspace_id: String,
    repo_id: String,
    new_path: String,
) -> Result<()> {
    let p = PathBuf::from(&new_path);
    let _repo = crate::infrastructure::git::git2_adapter::open_local(&p)?;
    ctx.workspace_repo()
        .relink_repo(&workspace_id, &repo_id, &new_path)
}

pub fn list_repos(ctx: &AppContext, workspace_id: String) -> Result<Vec<RepoRef>> {
    // Sweep filesystem presence so Missing badges stay accurate without a
    // separate background job (W3 acceptance: missing detection on list).
    refresh_repo_presence(ctx, &workspace_id)?;
    ctx.workspace_repo().list_repos(&workspace_id)
}

/// Persist the Repository Tab order (F005). `repo_ids` must be a permutation
/// of the workspace's repos; the persistence layer validates that.
pub fn reorder_repos(ctx: &AppContext, workspace_id: String, repo_ids: Vec<String>) -> Result<()> {
    ctx.workspace_repo().reorder_repos(&workspace_id, &repo_ids)
}

/// Mark Active→Missing when path is gone; Missing→Active when path is a git repo again.
fn refresh_repo_presence(ctx: &AppContext, workspace_id: &str) -> Result<()> {
    let repos = ctx.workspace_repo().list_repos(workspace_id)?;

    for repo in repos {
        let path = PathBuf::from(&repo.path);
        let present = crate::infrastructure::git::git2_adapter::open_local(&path).is_ok();
        match (present, repo.status) {
            (false, RepoStatus::Active) => {
                ctx.workspace_repo()
                    .mark_repo_missing(workspace_id, &repo.id)?;
            }
            (true, RepoStatus::Missing) => {
                // Same path is valid again — flip without requiring a new path from the user.
                ctx.workspace_repo()
                    .relink_repo(workspace_id, &repo.id, &repo.path)?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn active_repo_id(ctx: &AppContext, workspace_id: &str) -> Result<String> {
    let workspaces = ctx.workspace_repo();
    let ws = workspaces.get(workspace_id)?.ok_or_else(|| {
        AppError::protocol_with(
            codes::usecases::WORKSPACE_NOT_FOUND,
            format!("workspace not found: {workspace_id}"),
            &[("id", workspace_id.to_string())],
        )
    })?;
    ws.last_active_repo_id.clone().ok_or_else(|| {
        AppError::protocol(
            codes::usecases::NO_ACTIVE_REPO,
            "no active repo in workspace",
        )
    })
}

pub fn list_worktrees(ctx: &AppContext, workspace_id: &str) -> Result<Vec<WorktreeInfo>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_list_worktrees(&repo)
}

pub fn add_worktree(
    ctx: &AppContext,
    workspace_id: &str,
    name: String,
    path: String,
    branch: String,
    create_branch: bool,
    start_point: Option<String>,
) -> Result<WorktreeInfo> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_add_worktree(
        &repo,
        &name,
        PathBuf::from(path).as_path(),
        &branch,
        create_branch,
        start_point.as_deref(),
    )
}

/// Create a worktree in one repository chosen before the form was submitted.
///
/// `add_worktree` follows the Workspace's active repository at call time. A
/// form that stays open across a repository switch must keep the selection
/// captured when it opened.
pub fn add_worktree_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: String,
    path: String,
    branch: String,
    create_branch: bool,
    start_point: Option<String>,
) -> Result<WorktreeInfo> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_add_worktree(
        &repo,
        &name,
        PathBuf::from(&path).as_path(),
        &branch,
        create_branch,
        start_point.as_deref(),
    )
}

pub fn remove_worktree(ctx: &AppContext, workspace_id: &str, name: String) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_remove_worktree(&repo, &name)
}

pub fn list_worktrees_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
) -> Result<Vec<WorktreeInfo>> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_list_worktrees(&repo)
}

/// Register a checkout from the selected repository, reusing an existing
/// workspace entry when the same worktree was already added.
pub fn register_worktree_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    selected: &WorktreeInfo,
) -> Result<RepoRef> {
    let workspace = workspace_sync_lock(workspace_id);
    let _guard = workspace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let changed = || {
        AppError::version_conflict(
            "git.worktree_target_changed",
            "The worktree changed. Review the updated worktree list.",
        )
    };
    let source = ctx.open_repo(&selected_repo_path(ctx, workspace_id, repo_id)?)?;
    let worktree = infra_list_worktrees(&source)?
        .into_iter()
        .find(|tree| tree.name == selected.name && tree.path == selected.path)
        .ok_or_else(changed)?;
    let checkout = ctx.open_repo(&worktree.path)?;
    if normalize_repo_path(&source.commondir().to_string_lossy())
        != normalize_repo_path(&checkout.commondir().to_string_lossy())
    {
        return Err(changed());
    }
    let path = normalize_repo_path(&worktree.path);
    if let Some(existing) = list_repos(ctx, workspace_id.to_owned())?
        .into_iter()
        .find(|repo| repo.status == RepoStatus::Active && normalize_repo_path(&repo.path) == path)
    {
        return Ok(existing);
    }
    add_local_repo(ctx, workspace_id.to_owned(), worktree.path)
}

pub fn remove_worktree_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: String,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_remove_worktree(&repo, &name)
}

pub(super) fn workspace_repo_path(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
) -> Result<String> {
    match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id),
        None => active_repo_path(ctx, workspace_id),
    }
}

pub(super) fn open_workspace_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
) -> Result<git2::Repository> {
    ctx.open_repo(&workspace_repo_path(ctx, workspace_id, repo_id)?)
}

/// Resolve an explicit repository, rather than a mutable active selection.
pub fn selected_repo_path(ctx: &AppContext, workspace_id: &str, repo_id: &str) -> Result<String> {
    let workspaces = ctx.workspace_repo();
    workspaces
        .list_repos(workspace_id)?
        .into_iter()
        .find(|repo| repo.id == repo_id)
        .map(|repo| repo.path)
        .ok_or_else(|| {
            AppError::protocol_with(
                codes::usecases::REPO_NOT_FOUND,
                "repository not in workspace",
                &[("id", repo_id.to_string())],
            )
        })
}

/// Look up the active repo path for a workspace.
fn active_repo_path(ctx: &AppContext, workspace_id: &str) -> Result<String> {
    let workspaces = ctx.workspace_repo();
    let ws = workspaces.get(workspace_id).and_then(|opt| {
        opt.ok_or_else(|| {
            AppError::protocol_with(
                codes::usecases::WORKSPACE_NOT_FOUND,
                format!("workspace not found: {workspace_id}"),
                &[("id", workspace_id.to_string())],
            )
        })
    })?;
    let repo_id = ws.last_active_repo_id.as_ref().ok_or_else(|| {
        AppError::protocol(
            codes::usecases::NO_ACTIVE_REPO,
            "no active repo in workspace",
        )
    })?;
    let repos = workspaces.list_repos(workspace_id)?;
    let repo = repos
        .iter()
        .find(|r| r.id.as_str() == repo_id)
        .ok_or_else(|| {
            AppError::protocol_with(
                codes::usecases::REPO_NOT_FOUND,
                format!("repo not found: {repo_id}"),
                &[("id", repo_id.to_string())],
            )
        })?;
    Ok(repo.path.clone())
}
