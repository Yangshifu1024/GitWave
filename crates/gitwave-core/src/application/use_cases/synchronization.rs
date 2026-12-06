//! Remote configuration and serialized workspace synchronization.

use super::repositories::{list_repos, open_workspace_repo};
use super::AppContext;
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::workspace::{RepoStatus, WorkspaceFetchSummary};
use crate::infrastructure::git::credentials::InlineAuth;
use crate::infrastructure::git::remote::{
    add_remote as infra_add_remote, fetch as infra_fetch,
    list_remote_details as infra_list_remote_details, list_remotes as infra_list_remotes,
    pull_with_options as infra_pull_with_options, push_with_options as infra_push_with_options,
    remove_remote as infra_remove_remote, rename_remote as infra_rename_remote,
    set_remote_push_url as infra_set_remote_push_url, set_remote_url as infra_set_remote_url,
    CancelFlag, PullOptions, PushOutcome, PushRequest, RemoteInfo, SyncProgress,
};
use gitwave_git::backend as git2;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Remotes with URLs (M1).
pub fn list_remote_details(ctx: &AppContext, workspace_id: &str) -> Result<Vec<RemoteInfo>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_list_remote_details(&repo)
}

/// `git remote add` (errors when the name already exists).
pub fn add_remote(ctx: &AppContext, workspace_id: &str, name: &str, url: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_add_remote(&repo, name, url)
}

/// `git remote set-url`.
pub fn set_remote_url(ctx: &AppContext, workspace_id: &str, name: &str, url: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_set_remote_url(&repo, name, url)
}

/// `git remote set-url --push`.
pub fn set_remote_push_url(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    url: Option<String>,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_set_remote_push_url(&repo, name, url.as_deref())
}

/// `git remote rename`.
pub fn rename_remote(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    new_name: &str,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_rename_remote(&repo, name, new_name)
}

/// `git remote remove`.
pub fn remove_remote(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_remove_remote(&repo, name)
}

/// Per-workspace sync mutex: fetch, pull, push and remote-branch deletes all
/// touch the same remote/index/worktree, so they serialize here. (Auto-refresh
/// and a manual fetch can also overlap; and two concurrent credential prompts
/// for the same remote would each pop the helper — the credential fill gate
/// only dedups within a single operation.)
pub(in crate::application) fn workspace_sync_lock(workspace_id: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    locks
        .entry(workspace_id.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

#[allow(clippy::too_many_arguments)]
pub fn fetch(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    remote: Option<String>,
    on_progress: Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
    request_id: &str,
) -> Result<()> {
    let sync_lock = workspace_sync_lock(workspace_id);
    let _serialized = sync_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    fetch_repo_remotes(&repo, remote, on_progress, cancel, auth, request_id)
}

/// Fetch a single repo's remote(s). `remote = None` fans out to every
/// configured remote, best-effort: each is attempted even if one fails and
/// the first error wins. Cancellation and auth failures stop the batch
/// immediately. Callers must already hold the workspace sync lock.
fn fetch_repo_remotes(
    repo: &git2::Repository,
    remote: Option<String>,
    on_progress: Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
    request_id: &str,
) -> Result<()> {
    let Some(remote) = remote else {
        // No name given means "fetch every configured remote" (toolbar
        // Fetch, command palette and auto-refresh all pass None). Each
        // remote is attempted even if one fails; the first error wins.
        let names = infra_list_remotes(repo)?;
        // The progress closure is not Clone; share it behind a Mutex and
        // re-box per remote so transfer events keep flowing for each fetch.
        // (Arc<Mutex<_>> is Send+Sync, so the per-remote wrapper stays Send.)
        let shared = on_progress.map(|f| Arc::new(Mutex::new(f)));
        let mut first_err: Option<AppError> = None;
        for name in names {
            let cb = shared.clone().map(|f| {
                Box::new(move |p: SyncProgress| {
                    (f.lock().unwrap_or_else(std::sync::PoisonError::into_inner))(p);
                }) as Box<dyn Fn(SyncProgress) + Send>
            });
            if let Err(e) = infra_fetch(
                repo,
                &name,
                crate::infrastructure::git::remote::SyncOperation::Fetch,
                cb,
                cancel.clone(),
                auth.as_ref(),
                request_id,
            ) {
                // A cancelled operation must not grind through the remaining
                // remotes — the user asked for the whole fetch to stop.
                if cancel
                    .as_deref()
                    .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
                {
                    return Err(e);
                }
                // Same for auth failures: credentials are host-scoped, so
                // stop the batch and name the remote that challenged (the
                // error carries it) — the F012 retry targets it alone.
                if e.code() == codes::git::FETCH_AUTH_FAILED {
                    return Err(e);
                }
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
        return match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        };
    };
    infra_fetch(
        repo,
        &remote,
        crate::infrastructure::git::remote::SyncOperation::Fetch,
        on_progress,
        cancel,
        auth.as_ref(),
        request_id,
    )
}

/// Fetch every present repository in a workspace (auto-refresh). Best-effort:
/// a repo that fails to open or fetch is counted and skipped, the rest keep
/// going. Serialized under the workspace sync lock. Cancellation stops the
/// sweep at the next repo boundary. Callers must not hold the lock.
///
/// `summary.total` counts the repos actually attempted (== succeeded +
/// failed); `Missing` repos never enter the sweep.
pub fn fetch_workspace_repos(
    ctx: &AppContext,
    workspace_id: &str,
    on_progress: Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
    request_id: &str,
) -> Result<WorkspaceFetchSummary> {
    fetch_workspace_repos_impl(
        ctx,
        workspace_id,
        on_progress,
        cancel,
        auth,
        request_id,
        true,
    )
}

/// Fetch the workspace referenced by a read-only catalog. Check presence on
/// disk without writing repository status back to that catalog.
pub fn fetch_workspace_repos_read_only(
    ctx: &AppContext,
    workspace_id: &str,
    cancel: Option<CancelFlag>,
    request_id: &str,
) -> Result<WorkspaceFetchSummary> {
    fetch_workspace_repos_impl(ctx, workspace_id, None, cancel, None, request_id, false)
}

fn fetch_workspace_repos_impl(
    ctx: &AppContext,
    workspace_id: &str,
    on_progress: Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
    request_id: &str,
    persist_presence: bool,
) -> Result<WorkspaceFetchSummary> {
    let sync_lock = workspace_sync_lock(workspace_id);
    let _serialized = sync_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let repos = if persist_presence {
        list_repos(ctx, workspace_id.to_owned())?
    } else {
        ctx.workspace_repo().list_repos(workspace_id)?
    };

    // The progress closure is not Clone; share it and re-box per repo.
    let shared = on_progress.map(|f| Arc::new(Mutex::new(f)));
    let mut summary = WorkspaceFetchSummary::default();

    for repo_ref in repos {
        if cancel
            .as_deref()
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
        {
            break;
        }
        let present = if persist_presence {
            repo_ref.status != RepoStatus::Missing
        } else {
            crate::infrastructure::git::git2_adapter::open_local(std::path::Path::new(
                &repo_ref.path,
            ))
            .is_ok()
        };
        if !present {
            continue;
        }
        match ctx.open_repo(&repo_ref.path) {
            Ok(repo) => {
                let cb = shared.clone().map(|f| {
                    Box::new(move |p: SyncProgress| {
                        (f.lock().unwrap_or_else(std::sync::PoisonError::into_inner))(p);
                    }) as Box<dyn Fn(SyncProgress) + Send>
                });
                match fetch_repo_remotes(&repo, None, cb, cancel.clone(), auth.clone(), request_id)
                {
                    Ok(()) => summary.succeeded += 1,
                    Err(error) => {
                        tracing::warn!(
                            repo_id = %repo_ref.id,
                            code = error.code(),
                            category = error.category(),
                            "workspace auto-refresh fetch failed"
                        );
                        summary.failed += 1;
                    }
                }
            }
            // A path that no longer opens (removed between the presence sweep
            // and now) is a failure, not a crash — keep sweeping.
            Err(error) => {
                tracing::warn!(
                    repo_id = %repo_ref.id,
                    code = error.code(),
                    category = error.category(),
                    "workspace auto-refresh open failed"
                );
                summary.failed += 1;
            }
        }
    }
    summary.total = summary.succeeded + summary.failed;
    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
pub fn pull(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    remote: Option<String>,
    options: PullOptions,
    on_progress: Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
    request_id: &str,
) -> Result<()> {
    let sync_lock = workspace_sync_lock(workspace_id);
    let _serialized = sync_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_pull_with_options(
        &mut repo,
        remote.as_deref().unwrap_or("origin"),
        options,
        on_progress,
        cancel,
        auth.as_ref(),
        request_id,
    )
}

pub fn list_remotes(ctx: &AppContext, workspace_id: &str) -> Result<Vec<String>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_list_remotes(&repo)
}

#[allow(clippy::too_many_arguments)]
pub fn push(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    remote: Option<String>,
    options: PushRequest,
    on_progress: Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
    request_id: &str,
) -> Result<PushOutcome> {
    let sync_lock = workspace_sync_lock(workspace_id);
    let _serialized = sync_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let repo = open_workspace_repo(ctx, workspace_id, repo_id)?;
    infra_push_with_options(
        &repo,
        remote.as_deref().unwrap_or("origin"),
        options,
        &on_progress,
        cancel,
        auth.as_ref(),
        request_id,
    )
}
