//! Application use cases — workspace, repo, SSH, history, diff, blame, and branch.
//!
//! See `docs/tasks/feat-history-graph/plan.md` steps 6-10.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use crate::domain::app_settings::{ProxyMode, ProxySettings};
use crate::domain::blame::BlameLine;
use crate::domain::branch::{BranchInfo, CheckoutRemoteOutcome};
use crate::domain::diff::{DiffLineKind, FileDiff, ImageContent};
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::history::{CommitDetails, CommitSummary, PrCommit};
use crate::domain::hooks::HookInfo;
use crate::domain::lfs::LfsStatus;
use crate::domain::stash::{StashAction, StashEntry};
use crate::domain::working_copy::WorkingCopy;
use crate::domain::workspace::{
    AddRepoFailure, AddReposSummary, RenamedWorkspace, RepoRef, RepoStatus, Workspace,
    WorkspaceFetchSummary, WorkspaceSettings, WorkspaceSummary,
};
use crate::domain::worktree::WorktreeInfo;
use crate::infrastructure::ai::read_ai_rules as infra_read_ai_rules;
use crate::infrastructure::ai::{with_reply_language, PreparedPrompt};

use crate::infrastructure::git::blame::blame_file as infra_blame_file;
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
use crate::infrastructure::git::credentials::{
    CredentialStorageOutcome, CredentialStorageSlot, InlineAuth,
};
use crate::infrastructure::git::diff::{
    diff_commit_vs_parent as infra_diff_commit_vs_parent,
    diff_commit_vs_parent_files as infra_diff_commit_vs_parent_files,
    diff_index_to_head as infra_diff_index_to_head,
    diff_index_to_head_files as infra_diff_index_to_head_files, diff_paths as infra_diff_paths,
    diff_workdir_to_index as infra_diff_workdir_to_index,
    read_file_content as infra_read_file_content, DiffSummary,
};
use crate::infrastructure::git::health::{collect_health as infra_collect_health, HealthReport};
use crate::infrastructure::git::history::{
    ahead_behind as infra_ahead_behind, commit_details as infra_commit_details,
    commit_log as infra_commit_log, commit_recent_messages as infra_commit_recent_messages,
    commits_ahead_of as infra_commits_ahead_of, is_remote_head as infra_is_remote_head,
    list_branches as infra_list_branches, resolve_ref_oid as infra_resolve_ref_oid,
};
use crate::infrastructure::git::hooks::{
    list_hooks as infra_list_hooks, read_hook as infra_read_hook, write_hook as infra_write_hook,
};
use crate::infrastructure::git::interactive_rebase::{
    execute_interactive_rebase as infra_execute_irebase,
    interactive_rebase_paused as infra_irebase_paused,
    plan_interactive_rebase as infra_plan_irebase, InteractiveRebaseResult, InteractiveRebaseTodo,
};
use crate::infrastructure::git::lfs::{
    lfs_available as infra_lfs_available, lfs_install as infra_lfs_install,
    lfs_installed as infra_lfs_installed, list_tracked_patterns as infra_lfs_list_patterns,
    track_pattern as infra_lfs_track, untrack_pattern as infra_lfs_untrack,
};
use crate::infrastructure::git::merge::{
    merge_branch as infra_merge_branch, merge_preview as infra_merge_preview, MergePreview,
    MergeResult,
};
use crate::infrastructure::git::rebase::{
    finalize_rebase as infra_finalize_rebase, rebase_branch as infra_rebase_branch, RebaseKind,
    RebaseResult,
};
use crate::infrastructure::git::reflog::{list_reflog as infra_list_reflog, ReflogEntry};
use crate::infrastructure::git::remote::{
    add_remote as infra_add_remote, list_remote_details as infra_list_remote_details,
    remove_remote as infra_remove_remote, rename_remote as infra_rename_remote,
    set_remote_push_url as infra_set_remote_push_url, set_remote_url as infra_set_remote_url,
    RemoteInfo,
};
use crate::infrastructure::git::remote::{
    delete_remote_branch as infra_delete_remote_branch, fetch as infra_fetch,
    list_remotes as infra_list_remotes, pull_with_options as infra_pull_with_options,
    push_with_options as infra_push_with_options, worktree_is_dirty, CancelFlag, PullOptions,
    PushOutcome, PushRequest, SyncProgress,
};
use crate::infrastructure::git::repo_adapter::PreparedCloneDestination;
use crate::infrastructure::git::revert::{
    cherry_pick_commit as infra_cherry_pick_commit, revert_commit as infra_revert_commit,
};
use crate::infrastructure::git::stash::{
    apply_stash as infra_apply_stash, drop_stash as infra_drop_stash,
    list_stashes as infra_list_stashes, pop_stash as infra_pop_stash,
    save_stash as infra_save_stash, stash_diff as infra_stash_diff,
    update_stash as infra_update_stash,
};
use crate::infrastructure::git::submodule::{
    add_submodule as infra_submodule_add, deinit_submodule as infra_submodule_deinit,
    init_submodule as infra_submodule_init, list_submodules as infra_list_submodules,
    update_submodule as infra_submodule_update,
};
use crate::infrastructure::git::tag::{
    create_tag as infra_create_tag, delete_tag as infra_delete_tag, list_tags as infra_list_tags,
};
use crate::infrastructure::git::working_copy::{
    amend_commit as infra_amend_commit, commit as infra_commit,
    discard_worktree_changes as infra_discard_worktree_changes, ignore_path as infra_ignore_path,
    reset_head_hard as infra_reset_head_hard, stage_all as infra_stage_all,
    stage_paths as infra_stage_paths, status as infra_wc_status,
    unstage_paths as infra_unstage_paths,
};
use crate::infrastructure::git::worktree::{
    add_worktree as infra_add_worktree, list_worktrees as infra_list_worktrees,
    remove_worktree as infra_remove_worktree,
};
use crate::infrastructure::persistence::app_settings_repo::AppSettingsRepository;
use crate::infrastructure::persistence::workspace_repo::WorkspaceRepository;
use crate::infrastructure::persistence::SqliteAppSettingsRepo;
use crate::infrastructure::persistence::SqliteWorkspaceRepo;
use crate::infrastructure::proxy::{
    apply_settings as infra_apply_proxy_settings, normalize_manual_url as infra_normalize_proxy_url,
};
use crate::infrastructure::ssh::keys::{expand_tilde, SshKeyList, SshTestResult};
pub mod ai_preview;
use ai_preview::AiTask;

// ─── AppContext ──────────────────────────────────────────────────────────────

/// Application context — bundles infrastructure adapters and exposes use
/// cases. Held by Tauri as managed state.
#[derive(Clone)]
pub struct AppContext {
    pub workspaces: Arc<Mutex<SqliteWorkspaceRepo>>,
    previews: Arc<Mutex<ai_preview::PreviewStore>>,
    /// App-level global settings (`app_settings` table, F013). Own SQLite
    /// connection — see `SqliteAppSettingsRepo`.
    pub app_settings: Arc<Mutex<SqliteAppSettingsRepo>>,
}

impl AppContext {
    #[must_use]
    pub fn new(
        workspaces: Arc<Mutex<SqliteWorkspaceRepo>>,
        app_settings: Arc<Mutex<SqliteAppSettingsRepo>>,
    ) -> Self {
        Self {
            workspaces,
            previews: Default::default(),
            app_settings,
        }
    }

    /// Open a Repository for the given repo path (no caching — git2::Repository
    /// is !Sync so can't be stored in shared state).
    #[allow(dead_code)]
    pub fn open_repo(&self, repo_path: &str) -> Result<git2::Repository> {
        git2::Repository::open(PathBuf::from(repo_path)).map_err(|e| {
            AppError::unknown_with(
                codes::usecases::REPO_OPEN_FAILED,
                format!("git open: {e}"),
                &[("error", e.to_string())],
            )
        })
    }
}

// ─── Existing workspace/repo/SSH use cases (unchanged) ─────────────────────

fn new_workspace_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("ws-{nanos:x}")
}

fn new_repo_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("r-{nanos:x}")
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ─── Workspace use cases (Sprint 1) ────────────────────────────────────────

pub fn create_workspace(ctx: &AppContext, name: String) -> Result<Workspace> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(AppError::protocol(
            codes::usecases::WORKSPACE_NAME_EMPTY,
            "workspace name cannot be empty",
        ));
    }
    let now = now_unix();
    let ws = Workspace {
        id: new_workspace_id(),
        name: trimmed.to_string(),
        repos: Vec::new(),
        settings: WorkspaceSettings::default(),
        last_active_repo_id: None,
        created_at: now,
        updated_at: now,
    };
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .create(&ws)?;
    Ok(ws)
}

pub fn list_workspaces(ctx: &AppContext) -> Result<Vec<WorkspaceSummary>> {
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .list_summaries()
}

pub fn rename_workspace(
    ctx: &AppContext,
    id: String,
    new_name: String,
) -> Result<RenamedWorkspace> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err(AppError::protocol(
            codes::usecases::WORKSPACE_NAME_EMPTY,
            "workspace name cannot be empty",
        ));
    }
    let updated_at = ctx
        .workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .rename(&id, trimmed)?;
    Ok(RenamedWorkspace {
        id,
        name: trimmed.to_owned(),
        updated_at,
    })
}

pub fn delete_workspace(ctx: &AppContext, id: String) -> Result<()> {
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .delete(&id)
}

pub fn get_workspace(ctx: &AppContext, id: String) -> Result<Workspace> {
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&id)?
        .ok_or_else(|| {
            AppError::protocol_with(
                codes::usecases::WORKSPACE_NOT_FOUND,
                format!("workspace not found: {id}"),
                &[("id", id.clone())],
            )
        })
}

pub fn update_workspace_settings(
    ctx: &AppContext,
    id: String,
    mut settings: WorkspaceSettings,
) -> Result<()> {
    let provider = settings.ai_provider.as_deref().unwrap_or("");
    if !provider.is_empty() && !matches!(provider, "openai" | "anthropic" | "ollama") {
        return Err(AppError::protocol_with(
            codes::usecases::AI_PROVIDER_UNSUPPORTED,
            format!("unsupported ai_provider: {provider}"),
            &[("provider", provider.to_string())],
        ));
    }
    for fb in &settings.ai_failover {
        if !matches!(fb.provider.as_str(), "openai" | "anthropic" | "ollama") {
            return Err(AppError::protocol_with(
                codes::usecases::AI_FAILOVER_PROVIDER_UNSUPPORTED,
                format!("unsupported ai_failover provider: {}", fb.provider),
                &[("provider", fb.provider.clone())],
            ));
        }
    }
    // A blank template means "use the built-in default", not "empty system
    // prompt" — normalize on save so consumers can unwrap directly.
    let templates = &mut settings.prompt_templates;
    for template in [
        &mut templates.commit,
        &mut templates.conflict,
        &mut templates.pr,
    ] {
        if template.as_deref().map(str::trim) == Some("") {
            *template = None;
        }
    }
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .update_settings(&id, &settings)
}

// ─── Proxy settings (F013) ───────────────────────────────────────────────────

/// The `app_settings` key holding the proxy configuration (F013).
const PROXY_SETTINGS_KEY: &str = "proxy";

/// Read the proxy settings; unset / corrupt store entries fall back to the
/// default (follow the system proxy, no manual URL).
pub fn get_proxy_settings(ctx: &AppContext) -> Result<ProxySettings> {
    let raw = ctx
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(PROXY_SETTINGS_KEY)?;
    let Some(raw) = raw else {
        return Ok(ProxySettings::default());
    };
    match serde_json::from_str(&raw) {
        Ok(settings) => Ok(settings),
        Err(e) => {
            tracing::warn!("stored proxy settings unreadable, using defaults: {e}");
            Ok(ProxySettings::default())
        }
    }
}

/// Persist the new settings and publish a snapshot for subsequent operations.
pub fn set_proxy_settings(ctx: &AppContext, settings: ProxySettings) -> Result<ProxySettings> {
    let store = ctx
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let settings = validate_and_store_proxy_settings(&store, settings)?;
    infra_apply_proxy_settings(&settings);
    Ok(settings)
}

/// Tests can validate and persist settings without changing the current proxy.
fn validate_and_store_proxy_settings(
    store: &SqliteAppSettingsRepo,
    mut settings: ProxySettings,
) -> Result<ProxySettings> {
    if matches!(settings.mode, ProxyMode::Manual) {
        let url = settings.manual_url.as_deref().unwrap_or("").trim();
        if url.is_empty() {
            // Manual mode before an address is typed simply means no proxy.
            settings.manual_url = None;
        } else {
            let Some(normalized) = infra_normalize_proxy_url(url) else {
                return Err(AppError::protocol_with(
                    codes::usecases::PROXY_URL_INVALID,
                    format!("invalid manual proxy url: {url:?}"),
                    &[("url", url.to_string())],
                ));
            };
            settings.manual_url = Some(normalized);
        }
    } else if settings.manual_url.as_deref().map(str::trim) == Some("") {
        // A blank URL in system/off mode means "none", not "empty string".
        settings.manual_url = None;
    }

    let json = serde_json::to_string(&settings).map_err(|e| {
        AppError::unknown_with(
            codes::usecases::PROXY_SERIALIZE_FAILED,
            format!("serialize proxy settings: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    store.set(PROXY_SETTINGS_KEY, &json)?;
    Ok(settings)
}

pub fn set_active_repo(
    ctx: &AppContext,
    workspace_id: String,
    repo_id: Option<String>,
) -> Result<()> {
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .set_active_repo(&workspace_id, repo_id.as_deref())
}

pub fn set_repo_ai_offline(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    offline: bool,
) -> Result<()> {
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .set_repo_offline(workspace_id, repo_id, offline)
}

// ─── Repo use cases (Sprint 2) ──────────────────────────────────────────────

pub fn init_repo(ctx: &AppContext, workspace_id: String, path: String) -> Result<RepoRef> {
    let p = PathBuf::from(&path);
    crate::infrastructure::git::repo_adapter::init(&p)?;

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
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .add_repo(&repo)?;
    Ok(repo)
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
    register_cloned_repo(ctx, workspace_id, dest_path)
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
        let repo = register_cloned_repo(ctx, workspace_id, destination.requested().to_owned())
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

fn register_cloned_repo(
    ctx: &AppContext,
    workspace_id: String,
    dest_path: String,
) -> Result<RepoRef> {
    let repo = RepoRef {
        id: new_repo_id(),
        workspace_id,
        path: dest_path,
        nickname: None,
        settings_override: None,
        status: RepoStatus::Active,
        missing_since: None,
        added_at: now_unix(),
    };
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .add_repo(&repo)?;
    Ok(repo)
}

pub fn add_local_repo(ctx: &AppContext, workspace_id: String, path: String) -> Result<RepoRef> {
    let p = PathBuf::from(&path);
    let _repo = crate::infrastructure::git::git2_adapter::open_local(&p)?;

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
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .add_repo(&repo)?;
    Ok(repo)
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
        .workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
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
        match ctx
            .workspaces
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .add_repo(&repo)
        {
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
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove_repo(&workspace_id, &repo_id)
}

pub fn relink_repo(
    ctx: &AppContext,
    workspace_id: String,
    repo_id: String,
    new_path: String,
) -> Result<()> {
    let p = PathBuf::from(&new_path);
    let _repo = crate::infrastructure::git::git2_adapter::open_local(&p)?;
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .relink_repo(&workspace_id, &repo_id, &new_path)
}

pub fn list_repos(ctx: &AppContext, workspace_id: String) -> Result<Vec<RepoRef>> {
    // Sweep filesystem presence so Missing badges stay accurate without a
    // separate background job (W3 acceptance: missing detection on list).
    refresh_repo_presence(ctx, &workspace_id)?;
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .list_repos(&workspace_id)
}

/// Persist the Repository Tab order (F005). `repo_ids` must be a permutation
/// of the workspace's repos; the persistence layer validates that.
pub fn reorder_repos(ctx: &AppContext, workspace_id: String, repo_ids: Vec<String>) -> Result<()> {
    ctx.workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .reorder_repos(&workspace_id, &repo_ids)
}

/// Mark Active→Missing when path is gone; Missing→Active when path is a git repo again.
fn refresh_repo_presence(ctx: &AppContext, workspace_id: &str) -> Result<()> {
    let repos = ctx
        .workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .list_repos(workspace_id)?;

    for repo in repos {
        let path = PathBuf::from(&repo.path);
        let present = crate::infrastructure::git::git2_adapter::open_local(&path).is_ok();
        match (present, repo.status) {
            (false, RepoStatus::Active) => {
                ctx.workspaces
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .mark_repo_missing(workspace_id, &repo.id)?;
            }
            (true, RepoStatus::Missing) => {
                // Same path is valid again — flip without requiring a new path from the user.
                ctx.workspaces
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .relink_repo(workspace_id, &repo.id, &repo.path)?;
            }
            _ => {}
        }
    }
    Ok(())
}

// ─── SSH use cases (Sprint 2) ───────────────────────────────────────────────

pub fn list_ssh_keys() -> Result<SshKeyList> {
    crate::infrastructure::ssh::keys::list_loaded()
}

pub fn add_ssh_key(path: String) -> Result<()> {
    let p = expand_tilde(&path);
    crate::infrastructure::ssh::keys::add(&p)
}

pub fn delete_ssh_key(path: String) -> Result<()> {
    let p = expand_tilde(&path);
    crate::infrastructure::ssh::keys::delete(&p)
}

pub fn test_ssh_connection(host: String, user: String) -> Result<SshTestResult> {
    crate::infrastructure::ssh::keys::test_connection(&host, &user)
}

/// Ask the OS to start the ssh-agent service (Windows only — via one UAC
/// prompt). On other platforms the UI guides the user to a terminal.
pub fn start_ssh_agent_service() -> Result<()> {
    #[cfg(windows)]
    {
        crate::infrastructure::ssh::keys::start_windows_agent_service()
    }
    #[cfg(not(windows))]
    {
        Err(AppError::protocol(
            codes::infra::AGENT_START_FAILED,
            "starting the ssh-agent service is only supported on Windows; \
             on macOS/Linux run eval $(ssh-agent)",
        ))
    }
}

// ─── AI provider (Sprint 4) ─────────────────────────────────────────────────

#[derive(Debug, Clone, serde::Serialize)]
pub struct AiKeyStatus {
    pub provider: String,
    pub has_key: bool,
}

pub fn set_ai_api_key(workspace_id: String, provider: String, api_key: String) -> Result<()> {
    crate::infrastructure::ai::set_api_key(&workspace_id, &provider, &api_key)
}

pub fn clear_ai_api_key(workspace_id: String, provider: String) -> Result<()> {
    crate::infrastructure::ai::clear_api_key(&workspace_id, &provider)
}

pub fn get_ai_key_status(workspace_id: String, provider: String) -> Result<AiKeyStatus> {
    let has_key = crate::infrastructure::ai::has_api_key(&workspace_id, &provider)?;
    Ok(AiKeyStatus { provider, has_key })
}

pub async fn probe_ollama(base_url: Option<String>) -> Result<Vec<String>> {
    // Probes run user-supplied URLs: restrict to loopback so a compromised
    // renderer cannot turn this into an intranet scanner. The check lives at
    // the use-case entry — not in the command wrapper — so no internal or
    // future caller can bypass it with user input.
    if !ollama_probe_allowed(base_url.as_deref()) {
        return Err(AppError::protocol(
            codes::infra::UNSUPPORTED_PROVIDER,
            "ollama probe is limited to localhost",
        ));
    }
    crate::infrastructure::ai::probe_ollama(base_url).await
}

/// Whether an Ollama probe URL stays on loopback. Parsed with the real URL
/// parser — hand-rolled host extraction is bypassable (`http://evil.com#@127.0.0.1`
/// puts the "host" in the fragment while the request goes to evil.com).
fn ollama_probe_allowed(base_url: Option<&str>) -> bool {
    let Some(raw) = base_url else {
        return true;
    };
    let trimmed = raw.trim();
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    reqwest::Url::parse(&with_scheme)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        // `host_str` keeps IPv6 brackets (`[::1]`).
        .is_some_and(|h| h == "localhost" || h == "127.0.0.1" || h == "::1" || h == "[::1]")
}

// ─── AI provider chain (failover) ───────────────────────────────────────────

/// One resolved attempt in the AI provider chain: the workspace primary
/// first, then its configured failover entries in order.
///
/// `Debug` is hand-rolled so `api_key` never reaches logs. Deliberately
/// NOT `Serialize`: this struct must never cross the IPC boundary — only
/// `AiGenerateOutcome` (key-free) is returned to the frontend.
#[derive(Clone)]
pub struct ResolvedAiProvider {
    pub offline: bool,
    pub provider: String,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
}

impl std::fmt::Debug for ResolvedAiProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedAiProvider")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "***"))
            .finish()
    }
}

/// Result of a chain run — the text plus which provider produced it, so
/// the UI can tell the user when a fallback served the request.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AiGenerateOutcome {
    pub text: String,
    pub provider_used: String,
    pub used_fallback: bool,
}

/// Key lookup abstraction so chain resolution is testable without touching
/// the OS keychain; production passes `ai::get_api_key` partially applied.
pub type AiKeyLookup<'a> = dyn Fn(&str) -> Result<Option<String>> + 'a;

pub fn default_ai_model(provider: &str) -> &'static str {
    match provider {
        "anthropic" => "claude-3-5-haiku-latest",
        "ollama" => "llama3.2",
        _ => "gpt-4o-mini",
    }
}

/// Failover policy: only network-level failures (unreachable host, HTTP
/// 429/5xx, rate limits) move to the next provider. Auth failures (401/403,
/// mapped to `Credential` in `provider::http_error`) stop the chain so the
/// root cause surfaces; client errors (400/422 → `Protocol`) stop the chain
/// too — a malformed request would fail the same way elsewhere, and the
/// same-provider retry is skipped as pointless. Content and configuration
/// errors stop as well — the next provider would make the same mistake on
/// the same prompt.
fn should_failover(err: &AppError) -> bool {
    matches!(err, AppError::Network { .. })
}

/// Resolve the primary + failover entries into concrete attempts. Cloud
/// entries whose API key cannot be resolved are skipped (they can never
/// succeed); a missing key on the *primary* is a hard error, matching the
/// pre-failover behavior. Offline mode (PM 1.6) is checked FIRST so a
/// disabled cloud primary cannot shadow a reachable Ollama fallback.
fn resolve_ai_chain(
    settings: &WorkspaceSettings,
    key_lookup: &AiKeyLookup,
) -> Result<Vec<ResolvedAiProvider>> {
    let resolve = |provider: &str,
                   model: &Option<String>,
                   base_url: &Option<String>|
     -> Result<ResolvedAiProvider> {
        Ok(ResolvedAiProvider {
            offline: settings.ai_offline,
            provider: provider.to_string(),
            model: model
                .clone()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| default_ai_model(provider).into()),
            base_url: base_url.clone(),
            api_key: if provider == "ollama" {
                None
            } else {
                key_lookup(provider)?
            },
        })
    };

    let primary = settings
        .ai_provider
        .clone()
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| {
            AppError::protocol(
                codes::usecases::AI_PROVIDER_NOT_CONFIGURED,
                "AI provider not configured for this Workspace",
            )
        })?;

    // Offline mode: keep only loopback Ollama entries, before cloud key checks —
    // demanding a key for a provider the user just disabled is misleading.
    if settings.ai_offline {
        let mut chain = Vec::new();
        if primary == "ollama"
            && crate::infrastructure::ai::provider::offline_ollama_base(
                settings.ai_base_url.clone(),
            )
            .is_ok()
        {
            chain.push(resolve(
                &primary,
                &settings.ai_model,
                &settings.ai_base_url,
            )?);
        }
        for fb in &settings.ai_failover {
            if fb.provider.trim() == "ollama"
                && crate::infrastructure::ai::provider::offline_ollama_base(fb.base_url.clone())
                    .is_ok()
            {
                chain.push(resolve("ollama", &fb.model, &fb.base_url)?);
            }
        }
        if chain.is_empty() {
            return Err(AppError::protocol(
                codes::usecases::AI_OFFLINE_MODE,
                "offline mode requires a loopback Ollama endpoint (configure a local endpoint or disable offline mode in AI settings)",
            ));
        }
        return Ok(chain);
    }

    let head = resolve(&primary, &settings.ai_model, &settings.ai_base_url)?;
    if head.provider != "ollama" && head.api_key.is_none() {
        return Err(AppError::credential_with(
            codes::usecases::AI_API_KEY_MISSING,
            format!("{primary} API key not configured"),
            &[("provider", primary.clone())],
        ));
    }

    let mut chain = vec![head];
    for fb in &settings.ai_failover {
        if fb.provider.trim().is_empty() {
            continue;
        }
        match resolve(&fb.provider, &fb.model, &fb.base_url) {
            Ok(entry) => {
                if entry.provider != "ollama" && entry.api_key.is_none() {
                    continue;
                }
                chain.push(entry);
            }
            // A keychain failure on an optional fallback just drops that
            // entry; the chain still serves the request if it can.
            Err(_) => continue,
        }
    }
    Ok(chain)
}

/// Run the chain in order; the first non-network outcome wins. Network
/// failures walk to the next entry; when the chain is exhausted the last
/// error is raised, with a per-provider summary when several failed.
async fn generate_with_failover(
    chain: Vec<ResolvedAiProvider>,
    prompt: PreparedPrompt,
) -> Result<AiGenerateOutcome> {
    let total = chain.len();
    let mut failures: Vec<String> = Vec::new();
    let mut last_err: Option<AppError> = None;
    for (i, entry) in chain.into_iter().enumerate() {
        tracing::info!(
            provider = %entry.provider,
            model = %entry.model,
            attempt = i + 1,
            total,
            "ai generate"
        );
        let req = crate::infrastructure::ai::AiGenerateRequest {
            offline: entry.offline,
            provider: entry.provider.clone(),
            model: entry.model,
            base_url: entry.base_url,
            api_key: entry.api_key,
            prompt: prompt.clone(),
            // The chain loop above IS the failover — per-request fallbacks
            // stay empty (v0.3's in-request fallback field is unused here).
            fallbacks: Vec::new(),
        };
        match crate::infrastructure::ai::generate_text(req).await {
            Ok(text) => {
                return Ok(AiGenerateOutcome {
                    text,
                    provider_used: entry.provider,
                    used_fallback: i > 0,
                });
            }
            Err(e) if should_failover(&e) => {
                tracing::warn!(provider = %entry.provider, error = %e, "ai provider failed, trying next");
                failures.push(format!("{}: {e}", entry.provider));
                last_err = Some(e);
            }
            // Non-network errors (auth, config, content) stop the chain so
            // the root cause surfaces instead of being masked by later
            // providers' failures.
            Err(e) => return Err(e),
        }
    }
    let last = last_err.expect("resolve_ai_chain never returns an empty chain");
    if failures.len() > 1 {
        Err(AppError::unknown_with(
            codes::usecases::AI_ALL_PROVIDERS_FAILED,
            format!("all providers failed — {}", failures.join("; ")),
            &[("errors", failures.join("; "))],
        ))
    } else {
        Err(last)
    }
}

/// Generate a commit message suggestion from staged/workdir diff + recent commits.
/// Result is always returned for the user to edit — never auto-commits (P1).
pub async fn generate_commit_message(
    ctx: &AppContext,
    workspace_id: String,
    repo_id: Option<String>,
    language: Option<String>,
) -> Result<AiGenerateOutcome> {
    let task = AiTask::CommitMessage { repo_id };
    ai_preview::direct(ctx, &workspace_id, &task, language).await
}

fn prepare_commit_message(
    repo: &git2::Repository,
    settings: WorkspaceSettings,
    language: Option<String>,
) -> Result<PreparedPrompt> {
    let staged = infra_diff_index_to_head(repo)?;
    if staged.files.is_empty() {
        return Err(AppError::protocol(
            codes::usecases::COMMIT_NO_STAGED,
            "no staged changes — stage files before generating a commit message",
        ));
    }
    let recent = infra_commit_log(repo, 8, None)?;

    let mut user = String::new();
    user.push_str("Recent commits (newest first):\n");
    for c in &recent {
        user.push_str(&format!("- {}\n", c.message_summary));
    }
    // Full messages of the branch's last 3 commits so the model can mirror
    // the repo's actual style (language, body formatting).
    user.push_str("\nLast 3 commit messages on this branch (style reference):\n");
    for msg in infra_commit_recent_messages(repo, 3)? {
        user.push_str("---\n");
        user.push_str(&msg);
        user.push_str("\n---\n");
    }
    user.push_str("\nStaged changes:\n");
    append_diff_summary(&mut user, &staged);

    // The model must see WHAT changed, not just which files — file names
    // alone make it hallucinate plausible-sounding but wrong subjects (the
    // Aug 2026 "word wrap toggle" incident). Capped so huge diffs cannot
    // blow the context.
    let staged_files = ai_safe_diff_files(repo, infra_diff_index_to_head_files(repo)?);
    user.push_str("\nStaged diff (unified format, may be truncated):\n");
    append_diff_patch(&mut user, &staged_files, 12_000);

    let system = with_reply_language(
        with_repo_rules(
            settings.prompt_templates.commit.unwrap_or_else(|| {
                "You write concise git commit messages. Output ONLY the message text. \
                 Prefer conventional commits (type: summary). First line <= 72 chars. \
                 Base the message strictly on the provided staged diff — do not invent \
                 changes that are not visible in it. \
                 Do not wrap in markdown fences."
                    .into()
            }),
            repo.workdir().and_then(infra_read_ai_rules),
        ),
        language.as_deref(),
    );
    Ok(PreparedPrompt::new(&system, &user))
}

/// Append the repo's `.gitwave/AI.md` (when present) to a system prompt so
/// per-repo conventions ride along with every AI request.
fn with_repo_rules(system: String, rules: Option<String>) -> String {
    match rules {
        Some(rules) if !rules.trim().is_empty() => format!(
            "{system}\n\nRepository AI rules (from .gitwave/AI.md — they refine the \
             guidance above for this repository):\n{rules}"
        ),
        _ => system,
    }
}

/// Report the active repo's per-repo AI rules content so the settings UI
/// can show whether rules are in effect. `None` when absent.
pub fn get_repo_ai_rules(ctx: &AppContext, workspace_id: &str) -> Result<Option<String>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    Ok(repo.workdir().and_then(infra_read_ai_rules))
}

fn append_diff_summary(buf: &mut String, diff: &DiffSummary) {
    if diff.files.is_empty() {
        buf.push_str("(none)\n");
        return;
    }
    for f in &diff.files {
        buf.push_str(&format!(
            "- {} (+{} -{})\n",
            f.path, f.additions, f.deletions
        ));
    }
}

/// Render the staged files as unified-diff text, stopping at `budget`
/// characters. Files without hunks (binary / mode-only) are skipped — the
/// summary section already lists them.
fn append_diff_patch(buf: &mut String, files: &[FileDiff], budget: usize) {
    let mut written = 0usize;
    let mut truncated = false;
    'outer: for file in files {
        if file.hunks.is_empty() {
            continue;
        }
        if written + file.path.len() * 2 + 16 > budget {
            truncated = true;
            break;
        }
        buf.push_str(&format!("\n--- a/{}\n+++ b/{}\n", file.path, file.path));
        written += file.path.len() * 2 + 16;
        for hunk in &file.hunks {
            let header = format!(
                "@@ -{},{} +{},{} @@\n",
                hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
            );
            if written + header.len() > budget {
                truncated = true;
                break 'outer;
            }
            buf.push_str(&header);
            written += header.len();
            for line in &hunk.lines {
                let sign = match line.kind {
                    DiffLineKind::Added => '+',
                    DiffLineKind::Removed => '-',
                    DiffLineKind::Context => ' ',
                };
                if written + line.content.len() + 1 > budget {
                    truncated = true;
                    break 'outer;
                }
                buf.push(sign);
                buf.push_str(&line.content);
                buf.push('\n');
                written += line.content.len() + 1;
            }
        }
    }
    if truncated {
        buf.push_str("\n[diff truncated due to size]\n");
    }
}

/// Do not send any hunk from a file whose old OR new full blob contains
/// private-key material, even when the changed hunk omits its delimiters.
/// AI patches only come from committed/index blobs. An unreadable blob is
/// excluded conservatively rather than falling back to unverified hunks.
fn ai_safe_diff_files(repo: &git2::Repository, mut files: Vec<FileDiff>) -> Vec<FileDiff> {
    files.retain(|file| {
        [&file.old_sha, &file.new_sha].iter().all(|sha| {
            sha.as_deref().is_none_or(|sha| {
                git2::Oid::from_str(sha)
                    .ok()
                    .and_then(|oid| repo.find_blob(oid).ok())
                    .is_some_and(|blob| {
                        !crate::infrastructure::ai::scrubber::contains_private_key(blob.content())
                    })
            })
        })
    });
    files
}

// ─── History use cases (Sprint 3) ───────────────────────────────────────────

/// Get the commit log for the active repo in a workspace.
pub fn get_commit_log(
    ctx: &AppContext,
    workspace_id: &str,
    max: u32,
    filter: Option<String>,
) -> Result<Vec<CommitSummary>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_commit_log(&repo, max, filter.as_deref())
}

/// Get the working-copy diff. Staged files are tagged `staged: true` (index vs HEAD);
/// unstaged files are tagged `staged: false` (worktree vs index). Same path can appear twice.
pub fn get_workdir_diff(ctx: &AppContext, workspace_id: &str) -> Result<DiffSummary> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let repo = ctx.open_repo(&repo_path)?;
    infra_commit_details(&repo, commit_oid)
}

/// Get diff between two commits for a specific file path.
pub fn get_file_diff(
    ctx: &AppContext,
    workspace_id: &str,
    from_oid: &str,
    to_oid: &str,
) -> Result<Vec<FileDiff>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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

/// Upper bound for image diff previews (F016): larger versions surface a
/// "too large" placeholder instead of streaming tens of MB through IPC.
pub const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;

/// Raw bytes of one file version for the image diff view, base64-encoded:
/// `oid` selects a committed / index version, `None` reads the working-tree
/// file (an unstaged delta's new OID is a "ghost" hash libgit2 never wrote
/// to the ODB, so it cannot be looked up).
pub fn get_image_content(
    ctx: &AppContext,
    workspace_id: &str,
    path: &str,
    oid: Option<&str>,
) -> Result<ImageContent> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    get_image_content_at(ctx, &repo_path, path, oid)
}

pub fn get_image_content_at(
    ctx: &AppContext,
    repo_path: &str,
    path: &str,
    oid: Option<&str>,
) -> Result<ImageContent> {
    let bytes = get_image_bytes_at(ctx, repo_path, path, oid)?;
    let size = bytes.len() as u64;
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(ImageContent {
        base64: encoded,
        size,
    })
}

/// Read image bytes for an explicitly selected repository without JSON encoding.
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_blame_file(&repo, path)
}

// ─── Branch use cases (Sprint 3) ────────────────────────────────────────────

/// List all branches in the active repo.
pub fn get_branches(ctx: &AppContext, workspace_id: &str) -> Result<Vec<BranchInfo>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_list_branches(&repo)
}

/// Create a new branch in the active repo.
pub fn create_branch(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    from_sha: &str,
) -> Result<BranchInfo> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_delete_remote_branch(&repo, remote, branch, cancel, auth.as_ref())
}

/// Check out a branch (updates HEAD and working tree).
pub fn checkout_branch(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    force: bool,
) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_checkout_remote_branch(&repo, name, force)
}

/// Check out a commit directly (detached HEAD, updates HEAD and working tree).
pub fn checkout_commit(ctx: &AppContext, workspace_id: &str, oid: &str, force: bool) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_rename_branch(&repo, old_name, new_name, force)
}

/// Set (or clear) the upstream a local branch tracks, e.g. `origin/main`.
pub fn set_branch_upstream(
    ctx: &AppContext,
    workspace_id: &str,
    branch_name: &str,
    upstream: Option<String>,
) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_merge_branch(&repo, branch_name, no_ff)
}

/// Dry-run a merge for the confirmation dialog (no side effects).
pub fn merge_preview(
    ctx: &AppContext,
    workspace_id: &str,
    branch_name: &str,
) -> Result<MergePreview> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_merge_preview(&repo, branch_name)
}

pub fn list_conflicts(ctx: &AppContext, workspace_id: &str) -> Result<Vec<ConflictFile>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_list_conflicts(&repo)
}

pub fn get_conflict_sides(
    ctx: &AppContext,
    workspace_id: &str,
    path: String,
) -> Result<ConflictSides> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_get_conflict_sides(&repo, &path)
}

pub fn resolve_conflict(
    ctx: &AppContext,
    workspace_id: &str,
    path: String,
    content: String,
) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_resolve_conflict(&repo, &path, &content)
}

pub fn abort_merge(ctx: &AppContext, workspace_id: &str) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_abort_merge(&repo)
}

pub fn merge_in_progress(ctx: &AppContext, workspace_id: &str) -> Result<bool> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    Ok(infra_merge_in_progress(&repo))
}

/// AI explains a conflict — never writes the resolution (P1).
pub async fn explain_conflict(
    ctx: &AppContext,
    workspace_id: String,
    repo_id: Option<String>,
    path: String,
    language: Option<String>,
) -> Result<AiGenerateOutcome> {
    let task = AiTask::Conflict { path, repo_id };
    ai_preview::direct(ctx, &workspace_id, &task, language).await
}

fn prepare_conflict(
    repo: &git2::Repository,
    settings: WorkspaceSettings,
    sides: ConflictSides,
    language: Option<String>,
) -> PreparedPrompt {
    let rules = repo.workdir().and_then(infra_read_ai_rules);
    let system = with_reply_language(
        with_repo_rules(
            settings.prompt_templates.conflict.unwrap_or_else(|| {
                "You explain git merge conflicts for a human developer. \
             Describe what each side intends and suggest a resolution approach. \
             Do NOT output a full rewritten file unless asked. \
             Clearly state this is advice only — the user must apply changes."
                    .into()
            }),
            rules,
        ),
        language.as_deref(),
    );
    let user = format!(
        "Conflict in `{}`\n\n=== BASE ===\n{}\n\n=== OURS ===\n{}\n\n=== THEIRS ===\n{}\n",
        sides.path,
        sides.base.as_deref().unwrap_or("(missing)"),
        sides.ours.as_deref().unwrap_or("(missing)"),
        sides.theirs.as_deref().unwrap_or("(missing)"),
    );
    PreparedPrompt::new(&system, &user)
}

// ─── AI PR description ──────────────────────────────────────────────────────

/// Generated PR title + markdown body, plus which provider served it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PrDescriptionOutcome {
    pub title: String,
    pub body: String,
    pub provider_used: String,
    pub used_fallback: bool,
}

pub const DEFAULT_PR_SYSTEM: &str =
    "You write pull request titles and descriptions for a human reviewer. \
The FIRST line of your output is the PR title: plain text, at most 72 characters, no prefix. \
After the title leave one blank line, then write the description in markdown: a short summary \
paragraph, bullet points for the notable changes, and a short 'Testing' section. \
Base everything strictly on the provided commits and diff — do not invent changes. \
Do not wrap the output in markdown fences.";

fn default_pr_base(repo: &git2::Repository) -> Result<String> {
    if let Some(base) = crate::infrastructure::git::branch::pr_base(repo) {
        return Ok(base);
    }
    Err(AppError::protocol(
        codes::usecases::PR_NO_BASE_BRANCH,
        "no base branch found (tried origin/main, origin/master, main, master) — \
         pick a base branch explicitly",
    ))
}

/// Split raw model output into title (first line) + markdown body.
fn split_pr_text(text: &str) -> (String, String) {
    let text = text.trim();
    match text.split_once('\n') {
        Some((title, rest)) => (title.trim().to_string(), rest.trim().to_string()),
        None => (text.to_string(), String::new()),
    }
}

/// Assemble the user prompt: branch segment commits + combined diff.
fn build_pr_user_prompt(
    branch: &str,
    base: &str,
    commits: &[PrCommit],
    files: &[FileDiff],
) -> String {
    let mut user = format!(
        "Branch: {branch}\nBase: {base}\n\nCommits ({}):\n",
        commits.len()
    );
    for c in commits {
        let short = &c.sha[..c.sha.len().min(7)];
        user.push_str(&format!("- {short} {}\n", c.subject));
    }
    user.push_str("\nFull commit messages of the branch (style reference):\n");
    for c in commits.iter().take(5) {
        user.push_str("---\n");
        user.push_str(&c.message_full);
        user.push_str("\n---\n");
    }
    user.push_str("\nCombined diff of the branch (unified format, may be truncated):\n");
    append_diff_patch(&mut user, files, 12_000);
    user
}

/// AI-generated PR description for the active branch vs `base` (default:
/// first existing of origin/main, origin/master, main, master). Never
/// creates a PR (P1) — output is copy-ready text for the user.
pub async fn generate_pr_description(
    ctx: &AppContext,
    workspace_id: String,
    base: Option<String>,
    language: Option<String>,
) -> Result<PrDescriptionOutcome> {
    let task = AiTask::Pr { base };
    let outcome = ai_preview::direct(ctx, &workspace_id, &task, language).await?;
    Ok(pr_description(outcome))
}

fn pr_description(outcome: AiGenerateOutcome) -> PrDescriptionOutcome {
    let (title, body) = split_pr_text(&outcome.text);
    PrDescriptionOutcome {
        title,
        body,
        provider_used: outcome.provider_used,
        used_fallback: outcome.used_fallback,
    }
}

fn prepare_pr(
    repo: &git2::Repository,
    settings: WorkspaceSettings,
    base: Option<String>,
    language: Option<String>,
) -> Result<PreparedPrompt> {
    let (user, system) = {
        let head = match repo.head() {
            Ok(head) => head.peel_to_commit().map_err(AppError::from)?,
            Err(e) if e.code() == git2::ErrorCode::UnbornBranch => {
                return Err(AppError::protocol(
                    codes::usecases::PR_NO_COMMITS_YET,
                    "repository has no commits yet — nothing to describe",
                ));
            }
            Err(e) => return Err(AppError::from(e)),
        };
        let branch = repo
            .head()
            .ok()
            .and_then(|h| h.shorthand().ok().map(str::to_string))
            .unwrap_or_else(|| "HEAD (detached)".to_string());

        let base_name = match base.filter(|b| !b.trim().is_empty()) {
            Some(b) => b,
            None => default_pr_base(repo)?,
        };
        let base_oid = infra_resolve_ref_oid(repo, &base_name)?;
        let merge_base = repo.merge_base(base_oid, head.id()).map_err(|_| {
            AppError::protocol_with(
                codes::usecases::PR_NO_COMMON_ANCESTOR,
                format!("no common ancestor between HEAD and {base_name}"),
                &[("base_name", base_name.clone())],
            )
        })?;
        let commits = infra_commits_ahead_of(repo, merge_base, head.id(), 30)?;
        if commits.is_empty() {
            return Err(AppError::protocol_with(
                codes::usecases::PR_NO_COMMITS_AHEAD,
                format!("no commits ahead of {base_name} — nothing to describe"),
                &[("base_name", base_name.clone())],
            ));
        }
        let files = ai_safe_diff_files(repo, infra_diff_paths(repo, merge_base, head.id())?);

        let user = build_pr_user_prompt(&branch, &base_name, &commits, &files);
        let system = with_reply_language(
            with_repo_rules(
                settings
                    .prompt_templates
                    .pr
                    .clone()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| DEFAULT_PR_SYSTEM.to_string()),
                repo.workdir().and_then(infra_read_ai_rules),
            ),
            language.as_deref(),
        );
        (user, system)
    };
    Ok(PreparedPrompt::new(&system, &user))
}

// ─── AI history explain ─────────────────────────────────────────────────────

pub const DEFAULT_EXPLAIN_SYSTEM: &str = "You explain git commits for a human developer. \
Describe what changed and why it likely matters: start from the commit message, then the diff. \
Keep it under 200 words, plain prose or short bullets. If the diff contradicts the message, \
say so. Base everything strictly on the provided data.";

/// Assemble the explain prompt: full message + changed-file summary + patch.
fn build_explain_user_prompt(
    message_full: &str,
    summary: &DiffSummary,
    files: &[FileDiff],
) -> String {
    let mut user = format!("Commit message:\n{message_full}\n\nChanged files:\n");
    append_diff_summary(&mut user, summary);
    user.push_str("\nDiff (unified format, may be truncated):\n");
    append_diff_patch(&mut user, files, 12_000);
    user
}

/// AI explanation of a single commit — read-only advice, nothing is
/// applied to the repository (P1).
pub async fn explain_commit(
    ctx: &AppContext,
    workspace_id: String,
    sha: String,
    language: Option<String>,
) -> Result<AiGenerateOutcome> {
    let task = AiTask::Commit { sha };
    ai_preview::direct(ctx, &workspace_id, &task, language).await
}

fn prepare_commit(
    repo: &git2::Repository,
    sha: String,
    language: Option<String>,
) -> Result<PreparedPrompt> {
    let (user, system) = {
        let oid = infra_resolve_ref_oid(repo, &sha)?;
        let details = infra_commit_details(repo, &sha)?;
        let summary = infra_diff_commit_vs_parent(repo, oid)?;
        let files = ai_safe_diff_files(repo, infra_diff_commit_vs_parent_files(repo, oid)?);
        let user = build_explain_user_prompt(&details.message_full, &summary, &files);
        let system = with_reply_language(
            with_repo_rules(
                DEFAULT_EXPLAIN_SYSTEM.to_string(),
                repo.workdir().and_then(infra_read_ai_rules),
            ),
            language.as_deref(),
        );
        (user, system)
    };
    Ok(PreparedPrompt::new(&system, &user))
}

// ─── AI command palette (Cmd+K) ─────────────────────────────────────────────

/// One AI-proposed palette action. Mutating actions carry
/// `requires_confirm = true` and the UI must not execute them without an
/// explicit user confirmation (P1). commit / push / merge / rebase are not
/// in the whitelist at all and are rejected server-side.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PaletteIntent {
    pub action: String,
    pub params: serde_json::Value,
    pub explanation: String,
    pub requires_confirm: bool,
}

/// Actions the palette may execute without further confirmation (read-only
/// navigation or dialogs).
pub const PALETTE_ACTIONS_IMMEDIATE: [&str; 3] = ["explain_commit", "locate_commit", "none"];
/// Actions that only run after the user confirms the intent card.
pub const PALETTE_ACTIONS_CONFIRM: [&str; 5] = [
    "create_branch",
    "checkout_branch",
    "create_tag",
    "stash_changes",
    "fetch_remotes",
];

pub const PALETTE_SYSTEM: &str = "You convert a user request into exactly ONE GitWave UI action. \
Respond with ONLY a JSON object, no prose, no markdown fences: \
{\"action\": \"...\", \"params\": {...}, \"explanation\": \"one short sentence\"}. \
Allowed actions and their params:
- explain_commit {\"sha\": string} — AI explains what a commit changed
- locate_commit {\"sha\": string} — scroll the history graph to a commit
- create_branch {\"name\": string, \"from\": string (optional sha or branch)}
- checkout_branch {\"name\": string}
- create_tag {\"name\": string, \"sha\": string (optional, defaults to current tip)}
- stash_changes {\"message\": string (optional)}
- fetch_remotes {}
- none {} — when nothing matches
Pick shas from the provided recent commits when possible. Mutating actions are shown to the \
user for confirmation first, so prefer the closest matching action over refusing. \
Never invent actions outside this list.";

fn strip_json_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    let Some(without_open) = trimmed.strip_prefix("```") else {
        return trimmed;
    };
    // Drop an optional language tag on the opening fence line.
    let body = without_open
        .split_once('\n')
        .map(|(_, rest)| rest)
        .unwrap_or(without_open);
    body.trim()
        .strip_suffix("```")
        .map(str::trim)
        .unwrap_or(body.trim())
}

/// Tolerant parse + whitelist validation of the model's JSON output.
/// Invalid shapes and non-whitelisted actions are hard errors — the palette
/// shows them as AI errors instead of executing anything.
fn parse_palette_intent(raw: &str) -> Result<PaletteIntent> {
    let text = strip_json_fences(raw);
    let (start, end) = match (text.find('{'), text.rfind('}')) {
        (Some(s), Some(e)) if e > s => (s, e),
        _ => {
            return Err(AppError::protocol(
                codes::usecases::PALETTE_NO_JSON,
                "AI did not return a JSON action — try rephrasing the request",
            ));
        }
    };
    let value: serde_json::Value = serde_json::from_str(&text[start..=end]).map_err(|_| {
        AppError::protocol(
            codes::usecases::PALETTE_MALFORMED_JSON,
            "AI returned malformed JSON — try again",
        )
    })?;

    let action = value["action"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let explanation = value["explanation"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    let params = if value["params"].is_object() {
        value["params"].clone()
    } else {
        serde_json::json!({})
    };

    let whitelisted = PALETTE_ACTIONS_IMMEDIATE.contains(&action.as_str())
        || PALETTE_ACTIONS_CONFIRM.contains(&action.as_str());
    if !whitelisted {
        let hinted = if action.is_empty() {
            "empty action".to_string()
        } else {
            format!("unsupported action: {action}")
        };
        return Err(AppError::protocol_with(
            codes::usecases::PALETTE_ACTION_FORBIDDEN,
            format!("{hinted} — commit, push, merge and rebase are never palette-driven (P1)"),
            &[("hinted", hinted)],
        ));
    }

    let require_str = |key: &str| -> Result<String> {
        params[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                AppError::protocol_with(
                    codes::usecases::PALETTE_PARAM_MISSING,
                    format!("AI action \"{action}\" is missing \"{key}\""),
                    &[("action", action.clone()), ("key", key.to_string())],
                )
            })
    };
    match action.as_str() {
        "explain_commit" | "locate_commit" => {
            require_str("sha")?;
        }
        "create_branch" | "checkout_branch" | "create_tag" => {
            require_str("name")?;
        }
        _ => {}
    }

    Ok(PaletteIntent {
        requires_confirm: PALETTE_ACTIONS_CONFIRM.contains(&action.as_str()),
        action,
        params,
        explanation,
    })
}

/// Repository context snapshot fed to the palette prompt: enough for the
/// model to resolve branch / tag / sha references, small enough to stay
/// cheap. Read-only assembly — no working-tree access.
#[derive(serde::Serialize)]
struct PaletteContext {
    current_branch: String,
    local_branches: Vec<String>,
    remote_branches: Vec<String>,
    tags: Vec<String>,
    repos: Vec<PaletteRepo>,
    recent_commits: Vec<PaletteCommit>,
}

#[derive(serde::Serialize)]
struct PaletteRepo {
    id: String,
    name: String,
}

#[derive(serde::Serialize)]
struct PaletteCommit {
    sha: String,
    subject: String,
}

/// Interpret a natural-language request as a whitelisted palette action.
/// The AI only *proposes* — execution (with confirmation for mutating
/// actions) stays in the frontend.
pub async fn ai_palette_intent(
    ctx: &AppContext,
    workspace_id: String,
    query: String,
) -> Result<PaletteIntent> {
    let task = AiTask::Palette { query };
    let outcome = ai_preview::direct(ctx, &workspace_id, &task, None).await?;
    parse_palette_intent(&outcome.text)
}

fn prepare_palette(
    repo: &git2::Repository,
    repos: Vec<RepoRef>,
    query: String,
) -> Result<PreparedPrompt> {
    if query.trim().is_empty() {
        return Err(AppError::protocol(
            codes::usecases::PALETTE_EMPTY_REQUEST,
            "empty palette request",
        ));
    }

    let repos = repos
        .into_iter()
        .map(|r| PaletteRepo {
            id: r.id,
            name: r.nickname.unwrap_or(r.path),
        })
        .collect();
    let tags = infra_list_tags(repo)?
        .into_iter()
        .take(20)
        .map(|t| t.name)
        .collect();

    let (current_branch, local_branches, remote_branches, recent_commits, rules) = {
        let current_branch = repo
            .head()
            .ok()
            .and_then(|h| h.shorthand().ok().map(str::to_string))
            .unwrap_or_else(|| "HEAD (detached)".to_string());
        let mut local = Vec::new();
        let mut remote = Vec::new();
        if let Ok(branches) = repo.branches(None) {
            for item in branches.flatten() {
                let (branch, kind) = item;
                let Some(name) = branch.name().ok().flatten() else {
                    continue;
                };
                if matches!(kind, git2::BranchType::Remote) && infra_is_remote_head(name) {
                    continue;
                }
                match kind {
                    git2::BranchType::Local if local.len() < 20 => local.push(name.to_string()),
                    git2::BranchType::Remote if remote.len() < 15 => remote.push(name.to_string()),
                    _ => {}
                }
            }
        }
        let recent_commits = infra_commit_log(repo, 15, None)?
            .into_iter()
            .map(|c| PaletteCommit {
                sha: c.sha,
                subject: c.message_summary,
            })
            .collect();
        let rules = repo.workdir().and_then(infra_read_ai_rules);
        (current_branch, local, remote, recent_commits, rules)
    };

    let snapshot = PaletteContext {
        current_branch,
        local_branches,
        remote_branches,
        tags,
        repos,
        recent_commits,
    };
    let user = format!(
        "Repository context:\n{}\n\nUser request: {}",
        serde_json::to_string_pretty(&snapshot).map_err(|e| {
            AppError::unknown_with(
                codes::usecases::PALETTE_CONTEXT_SERIALIZE_FAILED,
                format!("palette context: {e}"),
                &[("error", e.to_string())],
            )
        })?,
        query.trim()
    );
    let system = with_repo_rules(PALETTE_SYSTEM.to_string(), rules);
    Ok(PreparedPrompt::new(&system, &user))
}

/// Commit subject for a reflog position, or a placeholder when the oid
/// is zero/unresolvable (branch creation, pruned commits).
fn subject_of(repo: &git2::Repository, oid: &str) -> String {
    git2::Oid::from_str(oid)
        .ok()
        .and_then(|o| repo.find_commit(o).ok())
        .and_then(|c| c.summary().ok().flatten().map(str::to_string))
        .unwrap_or_else(|| "(not resolvable — maybe zero oid or pruned)".into())
}

/// Rebase the current HEAD onto an upstream.
pub fn rebase_branch(ctx: &AppContext, workspace_id: &str, upstream: &str) -> Result<RebaseResult> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_revert_commit(&repo, oid)
}

/// Cherry-pick a single commit onto the current branch.
pub fn cherry_pick_commit(ctx: &AppContext, workspace_id: &str, oid: &str) -> Result<String> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_cherry_pick_commit(&repo, oid)
}

/// Remotes with URLs (M1).
pub fn list_remote_details(ctx: &AppContext, workspace_id: &str) -> Result<Vec<RemoteInfo>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_list_remote_details(&repo)
}

/// `git remote add` (errors when the name already exists).
pub fn add_remote(ctx: &AppContext, workspace_id: &str, name: &str, url: &str) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_add_remote(&repo, name, url)
}

/// `git remote set-url`.
pub fn set_remote_url(ctx: &AppContext, workspace_id: &str, name: &str, url: &str) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_set_remote_url(&repo, name, url)
}

/// `git remote set-url --push`.
pub fn set_remote_push_url(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    url: Option<String>,
) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_set_remote_push_url(&repo, name, url.as_deref())
}

/// `git remote rename`.
pub fn rename_remote(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    new_name: &str,
) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_rename_remote(&repo, name, new_name)
}

/// `git remote remove`.
pub fn remove_remote(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_remove_remote(&repo, name)
}

/// Full reflog of `reference` (HEAD or branch shorthand), newest first.
/// Read-only foundation for the M2 recovery UI.
pub fn list_reflog(
    ctx: &AppContext,
    workspace_id: &str,
    reference: Option<String>,
) -> Result<Vec<ReflogEntry>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_list_reflog(&repo, reference.as_deref().unwrap_or("HEAD"))
}

pub fn list_reflog_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    reference: &str,
) -> Result<Vec<crate::infrastructure::git::reflog::ReflogEntry>> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_list_reflog(&repo, reference)
}

pub fn create_branch_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: &str,
    from_sha: &str,
) -> Result<()> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_create_branch(&repo, name, from_sha, false)
}

pub fn reset_hard_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    oid: &str,
) -> Result<()> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_reset_head_hard(&repo, oid)
}

/// Deterministic repo health metrics (M3).
pub fn get_health(ctx: &AppContext, workspace_id: &str) -> Result<HealthReport> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_collect_health(&repo, 30)
}

/// AI summary of the health report (advice only, P1).
pub async fn explain_health(
    ctx: &AppContext,
    workspace_id: String,
    language: Option<String>,
) -> Result<String> {
    let task = AiTask::Health;
    let outcome = ai_preview::direct(ctx, &workspace_id, &task, language).await?;
    Ok(outcome.text)
}

fn prepare_health(
    repo: &git2::Repository,
    settings: WorkspaceSettings,
    language: Option<String>,
) -> Result<PreparedPrompt> {
    let report = infra_collect_health(repo, 30)?;
    let user = format!(
        "Repo health metrics (JSON):
{}

Write a short health assessment:          what looks fine, what needs attention, and the single most          valuable next action. Plain text, no markdown fences.",
        serde_json::to_string_pretty(&report).map_err(|e| {
            AppError::unknown_with(
                codes::usecases::HEALTH_SERIALIZE_FAILED,
                format!("serialize report: {e}"),
                &[("error", e.to_string())],
            )
        })?,
    );
    let system = with_reply_language(
        settings.prompt_templates.health.clone().unwrap_or_else(|| {
            "You are a repository health assistant. You receive deterministic          metrics about a git repository and summarize them for a developer.          Advice only — you never execute anything."
                .into()
        }),
        language.as_deref(),
    );
    Ok(PreparedPrompt::new(&system, &user))
}

/// `git reset --hard <oid>` on the current branch — M2 recovery action,
/// always behind an explicit user confirmation upstream (P1).
pub fn reset_hard(ctx: &AppContext, workspace_id: &str, oid: &str) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_reset_head_hard(&repo, oid)
}

/// AI explanation of a reflog event + recovery advice (advice only, P1).
pub async fn explain_reflog(
    ctx: &AppContext,
    workspace_id: String,
    old_oid: String,
    new_oid: String,
    action: String,
    message: String,
    language: Option<String>,
) -> Result<String> {
    let task = AiTask::Reflog {
        old_oid,
        new_oid,
        action,
        message,
    };
    let outcome = ai_preview::direct(ctx, &workspace_id, &task, language).await?;
    Ok(outcome.text)
}

fn prepare_reflog(
    repo: &git2::Repository,
    settings: WorkspaceSettings,
    old_oid: String,
    new_oid: String,
    action: String,
    message: String,
    language: Option<String>,
) -> Result<PreparedPrompt> {
    let old_subject = subject_of(repo, &old_oid);
    let new_subject = subject_of(repo, &new_oid);

    let system = with_reply_language(
        settings.prompt_templates.reflog.clone().unwrap_or_else(|| {
            "You are a git recovery assistant. A single reflog entry is provided.          In 2-4 sentences: explain what happened to the branch, then give one          concrete recovery recommendation (create a recovery branch at a sha,          git reset --hard, or checkout). Advice only — you never execute          anything. Do not wrap in markdown fences."
                .into()
        }),
        language.as_deref(),
    );
    let user = format!(
        "Reflog entry\nAction: {action}\nMessage: {message}\n\nPrevious position: {old}\n  ({old_subject})\n\nNew position: {new}\n  ({new_subject})\n",
        old = old_oid,
        new = new_oid,
    );
    Ok(PreparedPrompt::new(&system, &user))
}

/// All tags in the active repo (S3).
pub fn list_tags(
    ctx: &AppContext,
    workspace_id: &str,
) -> Result<Vec<crate::infrastructure::git::tag::TagInfo>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_create_tag(&repo, name, target_oid.as_deref(), message.as_deref())
}

/// Delete a tag by short name.
pub fn delete_tag(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_delete_tag(&repo, name)
}

pub fn list_tags_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
) -> Result<Vec<crate::infrastructure::git::tag::TagInfo>> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_list_tags(&repo)
}

pub fn delete_tag_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: &str,
) -> Result<()> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_delete_tag(&repo, name)
}

/// List submodules of the active repo (S1).
pub fn list_submodules(
    ctx: &AppContext,
    workspace_id: &str,
) -> Result<Vec<crate::infrastructure::git::submodule::SubmoduleInfo>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_list_submodules(&repo)
}

/// `git submodule init <name>`.
pub fn init_submodule(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_submodule_init(&repo, name)
}

/// `git submodule update --init <name>` (clone + checkout the worktree);
/// with `recursive`, also update nested submodules of its worktree.
pub fn update_submodule(
    ctx: &AppContext,
    workspace_id: &str,
    name: &str,
    recursive: bool,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_submodule_update(&repo, name, recursive, cancel, auth.as_ref())
}

/// `git submodule add <url> <path>` — clones and stages the gitlink +
/// `.gitmodules` entry. Staged only; the user commits via the normal flow.
pub fn add_submodule(
    ctx: &AppContext,
    workspace_id: &str,
    url: String,
    path: String,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_submodule_add(&repo, &url, &path, cancel, auth.as_ref())
}

/// `git submodule deinit <name>` — unregisters from `.git/config`. Milder
/// than git's version: the submodule worktree is left untouched (nothing
/// is deleted); the entry stays in `.gitmodules` and the index.
pub fn deinit_submodule(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_submodule_deinit(&repo, name)
}

pub fn list_submodules_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
) -> Result<Vec<crate::infrastructure::git::submodule::SubmoduleInfo>> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_list_submodules(&repo)
}

pub fn init_submodule_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: &str,
) -> Result<()> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_submodule_init(&repo, name)
}

pub fn update_submodule_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: &str,
    recursive: bool,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
) -> Result<()> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_submodule_update(&repo, name, recursive, cancel, auth.as_ref())
}

pub fn add_submodule_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    url: String,
    path: String,
    cancel: Option<CancelFlag>,
    auth: Option<InlineAuth>,
) -> Result<()> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_submodule_add(&repo, &url, &path, cancel, auth.as_ref())
}

pub fn deinit_submodule_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: &str,
) -> Result<()> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_submodule_deinit(&repo, name)
}

// ─── Git LFS use cases ──────────────────────────────────────────────────────

/// Snapshot of the active repo's LFS state (binary available, local filters
/// wired, tracked patterns).
pub fn lfs_status(ctx: &AppContext, workspace_id: &str) -> Result<LfsStatus> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    Ok(LfsStatus {
        available: infra_lfs_available(),
        installed: infra_lfs_installed(&repo)?,
        patterns: infra_lfs_list_patterns(&repo)?,
    })
}

/// Wire LFS filters into the active repository (`git lfs install --local`).
/// Requires a `git lfs` binary on PATH.
pub fn lfs_install(ctx: &AppContext, workspace_id: &str) -> Result<String> {
    if !infra_lfs_available() {
        return Err(AppError::protocol(
            codes::usecases::LFS_NOT_INSTALLED,
            "git lfs is not installed — install Git LFS (https://git-lfs.com) and restart GitWave",
        ));
    }
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_lfs_install(&repo)
}

/// Track a path pattern with LFS (appends to `.gitattributes`).
pub fn lfs_track(ctx: &AppContext, workspace_id: &str, pattern: String) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_lfs_track(&repo, &pattern)
}

/// Stop tracking a pattern with LFS (removes the `.gitattributes` line).
pub fn lfs_untrack(ctx: &AppContext, workspace_id: &str, pattern: &str) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_lfs_untrack(&repo, pattern)
}

/// Read the repo-root `.gitignore` (empty string when absent) — S2 editor.
pub fn get_gitignore(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
) -> Result<String> {
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let path = std::path::Path::new(&repo_path).join(".gitignore");
    match std::fs::read_to_string(&path) {
        Ok(content) => Ok(content),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(AppError::unknown_with(
            codes::usecases::GITIGNORE_READ_FAILED,
            format!("read .gitignore: {e}"),
            &[("error", e.to_string())],
        )),
    }
}

// ─── Git hooks editor ───────────────────────────────────────────────────────

/// The known client-side hooks with presence markers. GitWave edits hooks;
/// it never executes them (P1).
pub fn list_hooks(ctx: &AppContext, workspace_id: &str) -> Result<Vec<HookInfo>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_list_hooks(&repo)
}

/// Read a hook's script (empty when the hook does not exist yet).
pub fn get_hook(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<String> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_read_hook(&repo, name)
}

/// Write a hook script (on unix it is made executable).
pub fn save_hook(ctx: &AppContext, workspace_id: &str, name: &str, content: String) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_write_hook(&repo, name, &content)
}

/// Overwrite the repo-root `.gitignore` (S2 editor). Trailing newline is
/// normalized on so appended ignore patterns from the UI keep working.
pub fn write_gitignore(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    content: &str,
) -> Result<()> {
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let path = std::path::Path::new(&repo_path).join(".gitignore");
    let normalized = if content.ends_with('\n') || content.is_empty() {
        content.to_string()
    } else {
        format!("{content}\n")
    };
    std::fs::write(&path, normalized).map_err(|e| {
        AppError::unknown_with(
            codes::usecases::GITIGNORE_WRITE_FAILED,
            format!("write .gitignore: {e}"),
            &[("error", e.to_string())],
        )
    })
}

/// Payload shape of a `.gitwave-workspace.json` transfer file (S6).
#[derive(serde::Serialize, serde::Deserialize)]
pub struct WorkspaceTransfer {
    pub version: u32,
    pub name: String,
    /// Repo filesystem paths. Keys/API keys are intentionally excluded —
    /// secrets never leave the machine through import/export.
    pub repos: Vec<String>,
}

/// Export a workspace (name + repo paths) as a transfer JSON file (S6).
pub fn export_workspace(ctx: &AppContext, workspace_id: &str, dest_path: &str) -> Result<String> {
    let json = workspace_export_json(ctx, workspace_id)?;
    std::fs::write(dest_path, json).map_err(|e| {
        AppError::unknown_with(
            codes::usecases::TRANSFER_WRITE_FAILED,
            format!("write transfer file: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    Ok(dest_path.to_string())
}

/// Serialize the shared transfer payload for a desktop file publisher.
pub fn workspace_export_json(ctx: &AppContext, workspace_id: &str) -> Result<String> {
    let ws = get_workspace(ctx, workspace_id.to_string())?;
    let transfer = WorkspaceTransfer {
        version: 1,
        name: ws.name.clone(),
        repos: ws.repos.iter().map(|r| r.path.clone()).collect(),
    };
    serde_json::to_string_pretty(&transfer).map_err(|e| {
        AppError::unknown_with(
            codes::usecases::TRANSFER_SERIALIZE_FAILED,
            format!("serialize workspace: {e}"),
            &[("error", e.to_string())],
        )
    })
}

/// Import a transfer JSON file: creates a new workspace and re-adds every
/// repo path that currently exists on disk. Missing paths are skipped and
/// reported so the user can relink them later (W3 relink covers that).
pub fn import_workspace(
    ctx: &AppContext,
    src_path: &str,
    new_name: Option<String>,
) -> Result<WorkspaceSummary> {
    let workspace = import_workspace_with_repos(ctx, src_path, new_name)?;
    Ok(WorkspaceSummary {
        id: workspace.id,
        name: workspace.name,
        last_active_repo_id: workspace.last_active_repo_id,
        updated_at: workspace.updated_at,
    })
}

/// Import a transfer file and return the workspace plus the repository rows it saved.
pub fn import_workspace_with_repos(
    ctx: &AppContext,
    src_path: &str,
    new_name: Option<String>,
) -> Result<Workspace> {
    let raw = read_workspace_transfer(src_path).map_err(|e| {
        AppError::unknown_with(
            codes::usecases::TRANSFER_READ_FAILED,
            format!("read transfer file: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    let transfer: WorkspaceTransfer = serde_json::from_str(&raw).map_err(|e| {
        AppError::protocol_with(
            codes::usecases::TRANSFER_INVALID,
            format!("invalid transfer file: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    if transfer.version != 1 {
        return Err(AppError::protocol_with(
            codes::usecases::TRANSFER_VERSION_UNSUPPORTED,
            format!("unsupported transfer file version: {}", transfer.version),
            &[("version", transfer.version.to_string())],
        ));
    }
    let name = new_name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or(transfer.name.clone());
    let mut ws = create_workspace(ctx, name)?;

    let mut missing = 0usize;
    for path in transfer.repos {
        if std::path::Path::new(&path).join(".git").exists()
            && let Ok(repo) = add_local_repo(ctx, ws.id.clone(), path)
        {
            ws.repos.push(repo);
            continue;
        }
        missing += 1;
    }
    if missing > 0 {
        eprintln!("workspace import skipped {missing} missing repo path(s)");
    }
    Ok(ws)
}

fn read_workspace_transfer(path: &str) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind, Read};

    const MAX_TRANSFER_BYTES: u64 = 64 * 1024 * 1024;
    let too_large = || {
        Error::new(
            ErrorKind::InvalidData,
            "The workspace transfer exceeds 64 MiB",
        )
    };
    let require_file = |metadata: std::fs::Metadata| {
        if metadata.is_file() {
            Ok(())
        } else {
            Err(Error::new(
                ErrorKind::InvalidInput,
                "The transfer must be a regular file",
            ))
        }
    };
    require_file(std::fs::metadata(path)?)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    // A path replaced by a FIFO between stat and open must not block the dialog.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    let length = metadata.len();
    require_file(metadata)?;
    if length > MAX_TRANSFER_BYTES {
        return Err(too_large());
    }
    let mut text = String::new();
    file.take(MAX_TRANSFER_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_TRANSFER_BYTES {
        return Err(too_large());
    }
    Ok(text)
}

pub fn plan_interactive_rebase(
    ctx: &AppContext,
    workspace_id: &str,
    upstream: &str,
) -> Result<Vec<InteractiveRebaseTodo>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_plan_irebase(&repo, upstream)
}

pub fn execute_interactive_rebase(
    ctx: &AppContext,
    workspace_id: &str,
    upstream: &str,
    todos: Vec<InteractiveRebaseTodo>,
) -> Result<InteractiveRebaseResult> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_execute_irebase(&repo, upstream, &todos)
}

pub fn continue_interactive_rebase(
    ctx: &AppContext,
    workspace_id: &str,
) -> Result<InteractiveRebaseResult> {
    let repo_id = active_repo_id(ctx, workspace_id)?;
    super::branch_checkout::rebase::prepare_paused_rebase(ctx, workspace_id, &repo_id)?
        .continue_rebase(ctx)
}

pub fn abort_interactive_rebase_pause(ctx: &AppContext, workspace_id: &str) -> Result<()> {
    let repo_id = active_repo_id(ctx, workspace_id)?;
    match super::branch_checkout::rebase::prepare_paused_rebase(ctx, workspace_id, &repo_id) {
        Ok(plan) => plan.discard(ctx),
        Err(error) if error.code() == codes::git::NOT_PAUSED => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn interactive_rebase_paused(ctx: &AppContext, workspace_id: &str) -> Result<bool> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    Ok(infra_irebase_paused(&repo))
}

// ─── Working copy (Sprint 4) ────────────────────────────────────────────────

fn active_repo_id(ctx: &AppContext, workspace_id: &str) -> Result<String> {
    let workspaces = ctx
        .workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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

pub fn get_working_copy(ctx: &AppContext, workspace_id: &str) -> Result<WorkingCopy> {
    let repo_id = active_repo_id(ctx, workspace_id)?;
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let workspaces = ctx
        .workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let repo = ctx.open_repo(&repo_path)?;
    infra_stage_paths(&repo, &paths)
}

pub fn unstage_files(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    paths: Vec<String>,
) -> Result<()> {
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let repo = ctx.open_repo(&repo_path)?;
    infra_unstage_paths(&repo, &paths)
}

pub fn stage_all(ctx: &AppContext, workspace_id: &str) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_stage_all(&repo)
}

pub fn commit(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    message: String,
) -> Result<String> {
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let repo = ctx.open_repo(&repo_path)?;
    infra_amend_commit(&repo, &message)
}

/// Discard unstaged worktree changes for the given paths (destructive).
pub fn discard_changes(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    paths: Vec<String>,
) -> Result<()> {
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let repo = ctx.open_repo(&repo_path)?;
    infra_discard_worktree_changes(&repo, &paths)
}

/// Append a pattern to the repo-root `.gitignore` (idempotent).
pub fn ignore_path(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    pattern: String,
) -> Result<()> {
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let repo = ctx.open_repo(&repo_path)?;
    infra_ignore_path(&repo, &pattern)
}

/// Per-workspace sync mutex: fetch, pull, push and remote-branch deletes all
/// touch the same remote/index/worktree, so they serialize here. (Auto-refresh
/// and a manual fetch can also overlap; and two concurrent credential prompts
/// for the same remote would each pop the helper — the credential fill gate
/// only dedups within a single operation.)
pub(super) fn workspace_sync_lock(workspace_id: &str) -> Arc<Mutex<()>> {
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
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let repo = ctx.open_repo(&repo_path)?;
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
        ctx.workspaces
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .list_repos(workspace_id)?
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
                    Err(_) => summary.failed += 1,
                }
            }
            // A path that no longer opens (removed between the presence sweep
            // and now) is a failure, not a crash — keep sweeping.
            Err(_) => summary.failed += 1,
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
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let mut repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let repo = ctx.open_repo(&repo_path)?;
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

// ─── Stash (Sprint 5) ───────────────────────────────────────────────────────

pub fn list_stashes(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
) -> Result<Vec<StashEntry>> {
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let mut repo = ctx.open_repo(&repo_path)?;
    infra_list_stashes(&mut repo)
}

pub fn save_stash(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
    message: Option<String>,
    include_untracked: bool,
) -> Result<String> {
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    // Pull can save and reapply a stash under the same workspace lock.
    let sync_lock = workspace_sync_lock(workspace_id);
    let _serialized = sync_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut repo = ctx.open_repo(&repo_path)?;
    infra_save_stash(&mut repo, message.as_deref(), include_untracked)
}

pub fn apply_stash(ctx: &AppContext, workspace_id: &str, index: u32) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let mut repo = ctx.open_repo(&repo_path)?;
    infra_apply_stash(&mut repo, index as usize)
}

pub fn pop_stash(ctx: &AppContext, workspace_id: &str, index: u32) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let mut repo = ctx.open_repo(&repo_path)?;
    infra_pop_stash(&mut repo, index as usize)
}

pub fn drop_stash(ctx: &AppContext, workspace_id: &str, index: u32) -> Result<()> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let mut repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = match repo_id {
        Some(id) => selected_repo_path(ctx, workspace_id, id)?,
        None => active_repo_path(ctx, workspace_id)?,
    };
    let repo = ctx.open_repo(&repo_path)?;
    infra_stash_diff(&repo, oid, include_untracked.unwrap_or(true))
}

// ─── Worktree (Sprint 5) ────────────────────────────────────────────────────

pub fn list_worktrees(ctx: &AppContext, workspace_id: &str) -> Result<Vec<WorktreeInfo>> {
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = active_repo_path(ctx, workspace_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_remove_worktree(&repo, &name)
}

pub fn list_worktrees_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
) -> Result<Vec<WorktreeInfo>> {
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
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
    let repo_path = selected_repo_path(ctx, workspace_id, repo_id)?;
    let repo = ctx.open_repo(&repo_path)?;
    infra_remove_worktree(&repo, &name)
}

// ─── Helper ─────────────────────────────────────────────────────────────────

/// Resolve an explicit repository, rather than a mutable active selection.
pub fn selected_repo_path(ctx: &AppContext, workspace_id: &str, repo_id: &str) -> Result<String> {
    let workspaces = ctx
        .workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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

/// Scan one first-parent page for a path in the explicitly selected repository.
pub fn get_path_history_page(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    start: &str,
    path: &str,
) -> Result<crate::infrastructure::git::path_history::Page> {
    let root = selected_repo_path(ctx, workspace_id, repo_id)?;
    crate::infrastructure::git::path_history::page(
        &ctx.open_repo(&root)?,
        git2::Oid::from_str(start)?,
        std::path::Path::new(path),
    )
}

pub fn get_diff_preview(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    request: &DiffPreviewRequest,
) -> Result<crate::infrastructure::git::diff_preview::DiffPreview> {
    let repo = ctx.open_repo(&selected_repo_path(ctx, workspace_id, repo_id)?)?;
    if let Some([base, tip]) = &request.compare {
        return crate::infrastructure::git::diff_preview::compare(
            &repo,
            git2::Oid::from_str(base)?,
            git2::Oid::from_str(tip)?,
            request.path.as_deref(),
            request.expanded,
        );
    }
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
    pub compare: Option<[String; 2]>,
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

/// Look up the active repo path for a workspace.
fn active_repo_path(ctx: &AppContext, workspace_id: &str) -> Result<String> {
    let workspaces = ctx
        .workspaces
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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

#[cfg(test)]
mod tests {
    mod history_remote_transport;
    mod preview_transport;

    use super::*;
    use crate::domain::diff::{DiffHunk, DiffLine};
    use crate::infrastructure::persistence::migrations;
    use rusqlite::Connection;
    use std::fs;

    #[test]
    fn proxy_settings_unset_falls_back_to_default() {
        let ctx = fresh_ctx();
        assert_eq!(
            get_proxy_settings(&ctx).expect("get"),
            ProxySettings::default()
        );
    }

    #[test]
    fn proxy_settings_manual_url_is_normalized_and_persisted() {
        let ctx = fresh_ctx();
        let stored = validate_and_store_proxy_settings(
            &ctx.app_settings.lock().unwrap(),
            ProxySettings {
                mode: ProxyMode::Manual,
                manual_url: Some(" 127.0.0.1:7890 ".to_string()),
            },
        )
        .expect("manual with valid url");
        assert_eq!(stored.manual_url.as_deref(), Some("http://127.0.0.1:7890"));
        assert_eq!(get_proxy_settings(&ctx).expect("get"), stored);
    }

    #[test]
    fn proxy_settings_manual_rejects_unusable_url() {
        let ctx = fresh_ctx();
        let err = validate_and_store_proxy_settings(
            &ctx.app_settings.lock().unwrap(),
            ProxySettings {
                mode: ProxyMode::Manual,
                manual_url: Some("ftp://proxy:21".to_string()),
            },
        )
        .expect_err("manual with ftp url must be rejected");
        assert_eq!(err.code(), codes::usecases::PROXY_URL_INVALID);
    }

    #[test]
    fn proxy_settings_manual_with_blank_url_means_no_proxy() {
        let ctx = fresh_ctx();
        let stored = validate_and_store_proxy_settings(
            &ctx.app_settings.lock().unwrap(),
            ProxySettings {
                mode: ProxyMode::Manual,
                manual_url: Some("   ".to_string()),
            },
        )
        .expect("manual with blank url is allowed");
        assert_eq!(stored.manual_url, None);
    }

    #[test]
    fn proxy_settings_off_keeps_stored_url_but_system_blanks_it() {
        let ctx = fresh_ctx();
        let stored = validate_and_store_proxy_settings(
            &ctx.app_settings.lock().unwrap(),
            ProxySettings {
                mode: ProxyMode::Off,
                manual_url: Some("http://127.0.0.1:7890".to_string()),
            },
        )
        .expect("off keeps the url");
        assert_eq!(stored.manual_url.as_deref(), Some("http://127.0.0.1:7890"));

        let stored = validate_and_store_proxy_settings(
            &ctx.app_settings.lock().unwrap(),
            ProxySettings {
                mode: ProxyMode::System,
                manual_url: Some("  ".to_string()),
            },
        )
        .expect("system with blank url");
        assert_eq!(stored.manual_url, None);
    }

    #[test]
    fn workspace_fetch_lock_is_per_workspace() {
        let a1 = workspace_sync_lock("ws-lock-a");
        let a2 = workspace_sync_lock("ws-lock-a");
        let b = workspace_sync_lock("ws-lock-b");
        assert!(Arc::ptr_eq(&a1, &a2), "same workspace must share one lock");
        assert!(!Arc::ptr_eq(&a1, &b), "workspaces must not share locks");
    }

    fn patch_fixture(long_content: Option<String>) -> Vec<FileDiff> {
        let content = long_content.unwrap_or_else(|| "new".into());
        vec![FileDiff {
            path: "a.txt".into(),
            old_sha: None,
            new_sha: None,
            additions: 1,
            deletions: 1,
            hunks: vec![DiffHunk {
                old_start: 1,
                old_lines: 2,
                new_start: 1,
                new_lines: 2,
                lines: vec![
                    DiffLine {
                        kind: DiffLineKind::Context,
                        content: "keep".into(),
                        old_line_no: Some(1),
                        new_line_no: Some(1),
                    },
                    DiffLine {
                        kind: DiffLineKind::Removed,
                        content: "old".into(),
                        old_line_no: Some(2),
                        new_line_no: None,
                    },
                    DiffLine {
                        kind: DiffLineKind::Added,
                        content,
                        old_line_no: None,
                        new_line_no: Some(2),
                    },
                ],
            }],
            staged: None,
            untracked: None,
        }]
    }

    #[test]
    fn diff_patch_renders_unified_lines() {
        let mut buf = String::new();
        append_diff_patch(&mut buf, &patch_fixture(None), 10_000);
        assert!(buf.contains("--- a/a.txt\n+++ b/a.txt\n"));
        assert!(buf.contains("@@ -1,2 +1,2 @@\n"));
        assert!(buf.contains("\n keep\n") && buf.contains("\n-old\n") && buf.contains("\n+new\n"));
        assert!(!buf.contains("truncated"));
    }

    #[test]
    fn diff_patch_truncates_at_budget() {
        let mut buf = String::new();
        append_diff_patch(&mut buf, &patch_fixture(Some("x".repeat(500))), 40);
        assert!(buf.contains("[diff truncated due to size]"));
        assert!(buf.len() < 500, "budget must bound output: {}", buf.len());
    }

    #[test]
    fn ai_patch_excludes_body_only_changes_using_both_full_blobs() {
        let path = std::env::temp_dir().join(format!(
            "gitwave-ai-key-blobs-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = git2::Repository::init(&path).unwrap();
        let key = repo.blob(b"-----BEGIN OPENSSH PRIVATE KEY-----\nveryShort\n-----END OPENSSH PRIVATE KEY-----\n").unwrap().to_string();
        let plain = repo.blob(b"ordinary text\n").unwrap().to_string();
        for (old, new) in [
            (Some(key.clone()), Some(plain.clone())),
            (Some(plain.clone()), Some(key.clone())),
            (None, Some(key)),
            (
                Some("0000000000000000000000000000000000000001".into()),
                Some(plain.clone()),
            ),
        ] {
            let mut files = patch_fixture(Some("tiny".into()));
            files[0].old_sha = old;
            files[0].new_sha = new;
            assert!(ai_safe_diff_files(&repo, files).is_empty());
        }
        let mut ordinary = patch_fixture(None);
        ordinary[0].new_sha = Some(plain);
        assert_eq!(ai_safe_diff_files(&repo, ordinary).len(), 1);
        drop(repo);
        cleanup(&path);
    }

    // ── AI provider chain ──

    use crate::domain::workspace::AiProviderConfig;

    fn chain_settings(
        primary: Option<&str>,
        failover: Vec<AiProviderConfig>,
        offline: bool,
    ) -> WorkspaceSettings {
        WorkspaceSettings {
            ai_provider: primary.map(str::to_string),
            ai_failover: failover,
            ai_offline: offline,
            ..WorkspaceSettings::default()
        }
    }

    fn key_lookup_for(
        keys: &[(&str, Option<&str>)],
    ) -> impl Fn(&str) -> Result<Option<String>> + use<> {
        let keys: std::collections::HashMap<String, Option<String>> = keys
            .iter()
            .map(|(p, k)| (p.to_string(), k.map(str::to_string)))
            .collect();
        move |provider: &str| {
            keys.get(provider).cloned().ok_or_else(|| {
                AppError::unknown(
                    codes::usecases::TEST_KEYCHAIN_UNAVAILABLE,
                    "keychain unavailable",
                )
            })
        }
    }

    #[test]
    fn failover_policy_only_walks_network_errors() {
        assert!(should_failover(&AppError::network(
            codes::usecases::TEST_NETWORK,
            "timeout",
        )));
        assert!(!should_failover(&AppError::protocol(
            codes::usecases::TEST_PROTOCOL,
            "bad prompt",
        )));
        assert!(!should_failover(&AppError::credential(
            codes::usecases::TEST_CREDENTIAL,
            "no key",
        )));
        assert!(!should_failover(&AppError::unknown(
            codes::usecases::TEST_UNKNOWN,
            "empty content",
        )));
    }

    #[test]
    fn repo_rules_are_appended_only_when_present() {
        let base = "Base prompt.".to_string();
        assert_eq!(with_repo_rules(base.clone(), None), base);
        assert_eq!(with_repo_rules(base.clone(), Some("   ".into())), base);
        let with = with_repo_rules(base, Some("Keep subjects short.".into()));
        assert!(with.starts_with("Base prompt."));
        assert!(with.contains(".gitwave/AI.md"));
        assert!(with.contains("Keep subjects short."));
    }

    #[test]
    fn split_pr_text_separates_title_and_body() {
        let (title, body) = split_pr_text("feat: add LFS support\n\nSummary.\n- item");
        assert_eq!(title, "feat: add LFS support");
        assert_eq!(body, "Summary.\n- item");
        let (title, body) = split_pr_text("  title only  ");
        assert_eq!(title, "title only");
        assert_eq!(body, "");
        let (title, body) = split_pr_text("\n\ntitle\n");
        assert_eq!(title, "title");
        assert_eq!(body, "");
    }

    #[test]
    fn pr_user_prompt_lists_commits_and_diff() {
        let commits = vec![PrCommit {
            sha: "1234567890abcdef".into(),
            subject: "feat: a".into(),
            message_full: "feat: a\n\nbody".into(),
        }];
        let prompt =
            build_pr_user_prompt("feature/x", "origin/main", &commits, &patch_fixture(None));
        assert!(prompt.contains("Branch: feature/x"));
        assert!(prompt.contains("Base: origin/main"));
        assert!(prompt.contains("Commits (1):"));
        assert!(prompt.contains("- 1234567 feat: a"));
        assert!(
            prompt.contains("feat: a\n\nbody"),
            "style reference included"
        );
        assert!(prompt.contains("--- a/a.txt"), "diff patch included");
    }

    #[test]
    fn explain_prompt_carries_message_files_and_patch() {
        let summary = DiffSummary {
            files: vec![],
            total_additions: 0,
            total_deletions: 0,
        };
        let prompt = build_explain_user_prompt("feat: a\n\nbody", &summary, &patch_fixture(None));
        assert!(prompt.starts_with("Commit message:\nfeat: a\n\nbody\n"));
        assert!(prompt.contains("Changed files:"));
        assert!(prompt.contains("(none)"));
        assert!(prompt.contains("--- a/a.txt"));
    }

    #[test]
    fn palette_intent_parses_tolerantly() {
        let intent = parse_palette_intent(
            "```json\n{\"action\": \"create_branch\", \"params\": {\"name\": \"fix/auth\"}, \
             \"explanation\": \"create a branch\"}\n```",
        )
        .expect("fenced json");
        assert_eq!(intent.action, "create_branch");
        assert!(intent.requires_confirm);
        assert_eq!(intent.params["name"], "fix/auth");

        let intent =
            parse_palette_intent("Sure! {\"action\":\"locate_commit\",\"params\":{\"sha\":\"abc1234\"},\"explanation\":\"jump\"}")
                .expect("prose-wrapped json");
        assert!(!intent.requires_confirm);
        assert_eq!(intent.params["sha"], "abc1234");

        // Missing params object defaults to {} for param-less actions.
        let intent =
            parse_palette_intent("{\"action\":\"fetch_remotes\",\"explanation\":\"fetch\"}")
                .expect("no params");
        assert_eq!(intent.action, "fetch_remotes");
    }

    #[test]
    fn palette_intent_rejects_non_whitelisted_and_malformed() {
        // P1: commit / push / merge / rebase are never palette-driven.
        for action in ["commit", "push", "merge", "rebase", "force_push"] {
            let raw = format!("{{\"action\":\"{action}\",\"params\":{{}},\"explanation\":\"x\"}}");
            let err = parse_palette_intent(&raw).expect_err(action);
            assert!(err.to_string().contains("unsupported action"), "{err}");
        }
        assert!(parse_palette_intent("no json here").is_err());
        assert!(parse_palette_intent("{\"action\":\"locate_commit\"}").is_err());
        let err = parse_palette_intent(
            "{\"action\":\"explain_commit\",\"params\":{},\"explanation\":\"x\"}",
        )
        .expect_err("missing sha");
        assert!(err.to_string().contains("missing \"sha\""), "{err}");
    }

    #[test]
    fn ai_chain_preserves_explicit_models() {
        let settings = WorkspaceSettings {
            ai_provider: Some("anthropic".into()),
            ai_model: Some("claude-custom".into()),
            ..chain_settings(None, vec![], false)
        };
        let lookup = key_lookup_for(&[("anthropic", Some("k"))]);
        let chain = resolve_ai_chain(&settings, &lookup).expect("chain");
        assert_eq!(chain[0].model, "claude-custom");
    }

    #[test]
    fn ai_chain_primary_without_key_is_a_hard_error() {
        let settings = chain_settings(Some("openai"), vec![], false);
        // openai is known to the keychain but has no stored key.
        let lookup = key_lookup_for(&[("openai", None)]);
        let err = resolve_ai_chain(&settings, &lookup).expect_err("no key");
        assert!(matches!(err, AppError::Credential { .. }), "got: {err:?}");
    }

    #[test]
    fn ai_chain_requires_primary_provider() {
        let settings = chain_settings(None, vec![], false);
        let lookup = key_lookup_for(&[]);
        let err = resolve_ai_chain(&settings, &lookup).expect_err("no provider");
        assert!(
            err.to_string().contains("AI provider not configured"),
            "got: {err}"
        );
    }

    #[test]
    fn ai_chain_offline_keeps_only_ollama() {
        let settings = chain_settings(
            Some("openai"),
            vec![AiProviderConfig {
                provider: "ollama".into(),
                model: None,
                base_url: None,
            }],
            true,
        );
        let lookup = key_lookup_for(&[("openai", Some("sk-test"))]);
        let chain = resolve_ai_chain(&settings, &lookup).expect("chain");
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].provider, "ollama");

        let cloud_only = chain_settings(Some("openai"), vec![], true);
        let err = resolve_ai_chain(&cloud_only, &lookup).expect_err("offline");
        assert!(err.to_string().contains("offline mode"), "got: {err}");
    }

    #[test]
    fn ai_chain_offline_does_not_demand_cloud_key() {
        // Offline + cloud primary without a stored key must still reach the
        // Ollama fallback — the user disabled cloud calls on purpose.
        let settings = chain_settings(
            Some("openai"),
            vec![AiProviderConfig {
                provider: "ollama".into(),
                model: None,
                base_url: None,
            }],
            true,
        );
        let lookup = key_lookup_for(&[("openai", None)]);
        let chain = resolve_ai_chain(&settings, &lookup).expect("chain reaches ollama");
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].provider, "ollama");
    }

    #[test]
    fn ai_chain_offline_skips_remote_primary_and_fallback() {
        let mut settings = chain_settings(
            Some("ollama"),
            vec![
                AiProviderConfig {
                    provider: "ollama".into(),
                    model: None,
                    base_url: Some("https://remote.example".into()),
                },
                AiProviderConfig {
                    provider: "ollama".into(),
                    model: None,
                    base_url: None,
                },
            ],
            true,
        );
        settings.ai_base_url = Some("http://192.168.1.20:11434".into());
        let lookup = key_lookup_for(&[]);
        let chain = resolve_ai_chain(&settings, &lookup).unwrap();
        assert_eq!(chain.len(), 1);
        assert!(chain[0].offline);
        assert!(chain[0].base_url.is_none());
        settings.ai_failover.pop();
        assert_eq!(
            resolve_ai_chain(&settings, &lookup).unwrap_err().code(),
            codes::usecases::AI_OFFLINE_MODE
        );
        settings.ai_offline = false;
        assert_eq!(resolve_ai_chain(&settings, &lookup).unwrap().len(), 2);
    }

    fn fresh_ctx() -> AppContext {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        migrations::apply(&conn).expect("migrations");
        let app_settings = SqliteAppSettingsRepo::open_in_memory().expect("in-memory app settings");
        AppContext::new(
            Arc::new(Mutex::new(SqliteWorkspaceRepo::new(conn))),
            Arc::new(Mutex::new(app_settings)),
        )
    }

    #[test]
    fn prepared_tags_keep_the_displayed_commit_and_explicit_repo() {
        use crate::application::tag_management::{create_prepared, delete_prepared, prepare_tags};

        let (path, repo) = build_linear_repo(2);
        let (other_path, other) = build_linear_repo(1);
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let tip = head.parent(0).unwrap().id();
        let tip_string = tip.to_string();
        let visible = "refs/tags/folder/old";
        let reused = "refs/tags/reused";
        let mut source = repo
            .reference("refs/heads/source", tip, false, "fixture")
            .unwrap();
        repo.reference_ensure_log(visible).unwrap();
        let old_oid =
            infra_create_tag(&repo, "folder/old", Some(&tip_string), Some("old note")).unwrap();
        infra_create_tag(&repo, "reused", None, None).unwrap();
        infra_create_tag(&repo, "packed-parent", None, None).unwrap();
        assert!(repo.reference_has_log(visible).unwrap());
        repo.refdb().unwrap().compress().unwrap();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tags".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let alternate = add_local_repo(
            &ctx,
            workspace.id.clone(),
            other_path.to_string_lossy().into(),
        )
        .unwrap();
        let mut plan = prepare_tags(&ctx, &workspace.id, &selected.id, &tip_string).unwrap();
        assert_eq!(plan.tip(), tip);
        assert_eq!(plan.tags().len(), 1);
        assert_eq!(plan.tags()[0].name, "folder/old");
        assert_eq!(plan.tags()[0].annotation.as_deref(), Some("old note"));

        source.set_target(head.id(), "source moved").unwrap();
        set_active_repo(&ctx, workspace.id, Some(alternate.id)).unwrap();
        infra_create_tag(&repo, "introduced/child", None, None).unwrap();
        repo.refdb().unwrap().compress().unwrap();
        for conflict in ["packed-parent/child", "introduced"] {
            assert_eq!(
                create_prepared(&ctx, &plan, conflict, None)
                    .unwrap_err()
                    .code(),
                codes::git::GIT_ERROR
            );
            assert!(repo
                .find_reference(&format!("refs/tags/{conflict}"))
                .is_err());
        }
        assert_eq!(
            repo.refname_to_id("refs/tags/packed-parent").unwrap(),
            head.id()
        );
        assert_eq!(
            repo.refname_to_id("refs/tags/introduced/child").unwrap(),
            head.id()
        );
        assert_eq!(
            create_prepared(&ctx, &plan, "  reused  ", None).unwrap(),
            tip
        );
        assert_eq!(repo.refname_to_id(reused).unwrap(), tip);

        let annotation = "first release line\nsecond release line";
        let tag = create_prepared(&ctx, &plan, "release-notes", Some(annotation)).unwrap();
        assert_eq!(repo.refname_to_id("refs/tags/release-notes").unwrap(), tag);
        let tag = repo.find_tag(tag).unwrap();
        assert_eq!(tag.target_id(), tip);
        assert_eq!(tag.message().unwrap(), Some(annotation));
        assert_eq!(tag.tagger().unwrap().email().unwrap(), "test@local");

        assert_eq!(
            delete_prepared(&ctx, &mut plan, "reused")
                .unwrap_err()
                .code(),
            codes::git::TAG_CHANGED
        );
        delete_prepared(&ctx, &mut plan, "folder/old").unwrap();
        assert!(plan.tags().is_empty());
        assert!(!repo.reference_has_log(visible).unwrap());
        assert!(repo.find_reference(visible).is_err());
        assert!(repo
            .find_tag(git2::Oid::from_str(&old_oid).unwrap())
            .is_ok());
        create_prepared(&ctx, &plan, "folder//old", None).unwrap();
        assert_eq!(repo.refname_to_id(visible).unwrap(), tip);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head.id());
        assert_eq!(repo.refname_to_id("refs/heads/source").unwrap(), head.id());
        assert_eq!(other.tag_names(None).unwrap().len(), 0);
        drop((tag, head, source));
        drop((repo, other));
        let _ = fs::remove_dir_all(path);
        let _ = fs::remove_dir_all(other_path);
    }

    #[test]
    fn prepared_tags_reject_changed_refs_and_preserve_external_reflogs() {
        use crate::application::tag_management::{create_prepared, delete_prepared, prepare_tags};
        use crate::infrastructure::git::worktree_guard::GitFileLock;

        let (path, repo) = build_linear_repo(2);
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let tip = head.parent(0).unwrap().id();
        let tip_string = tip.to_string();
        let mut source = repo
            .reference("refs/heads/source", tip, false, "fixture")
            .unwrap();
        let alias = "refs/tags/alias";
        let indirect = "refs/tags/indirect";
        let direct = "refs/tags/annotated";
        repo.reference_symbolic(alias, source.name().unwrap(), false, "fixture")
            .unwrap();
        repo.reference_symbolic(indirect, alias, false, "fixture")
            .unwrap();
        repo.reference_ensure_log(direct).unwrap();
        infra_create_tag(
            &repo,
            "annotated",
            Some(&tip_string),
            Some("original notes"),
        )
        .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Stale tag dialog".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let mut plan = prepare_tags(&ctx, &workspace.id, &selected.id, &tip_string).unwrap();

        let target = repo.commondir().join("refs/tags/locked");
        let lock = GitFileLock::acquire(&target).unwrap();
        assert_eq!(
            create_prepared(&ctx, &plan, "locked", None)
                .unwrap_err()
                .code(),
            codes::git::GIT_ERROR
        );
        assert!(!target.exists());
        assert!(target.with_extension("lock").exists());
        drop(lock);

        let packed = repo.commondir().join("packed-refs");
        let packed_lock = GitFileLock::acquire(&packed).unwrap();
        assert_eq!(
            create_prepared(&ctx, &plan, "locked", None)
                .unwrap_err()
                .code(),
            codes::git::FS_ERROR
        );
        assert!(!target.exists());
        assert!(packed.with_extension("lock").exists());
        drop(packed_lock);

        let source_lock =
            GitFileLock::acquire(&repo.commondir().join("refs/heads/source")).unwrap();
        assert_eq!(
            delete_prepared(&ctx, &mut plan, "indirect")
                .unwrap_err()
                .code(),
            codes::git::GIT_ERROR
        );
        assert_eq!(repo.refname_to_id(indirect).unwrap(), tip);
        assert_eq!(repo.refname_to_id(alias).unwrap(), tip);
        drop(source_lock);

        repo.reference("refs/tags/appeared", tip, false, "external creation")
            .unwrap();
        assert_eq!(
            create_prepared(&ctx, &plan, "appeared", Some("unwanted"))
                .unwrap_err()
                .code(),
            codes::git::TAG_CHANGED
        );
        assert_eq!(repo.refname_to_id("refs/tags/appeared").unwrap(), tip);

        infra_create_tag(&repo, "annotated", Some(&tip_string), Some("new notes")).unwrap();
        let external_oid = repo.refname_to_id(direct).unwrap();
        let log = repo.commondir().join("logs").join(direct);
        let external_log = fs::read(&log).unwrap();
        for error in [
            delete_prepared(&ctx, &mut plan, "annotated").unwrap_err(),
            create_prepared(&ctx, &plan, "annotated", None).unwrap_err(),
        ] {
            assert_eq!(error.code(), codes::git::TAG_CHANGED);
        }
        assert_eq!(repo.refname_to_id(direct).unwrap(), external_oid);
        assert_eq!(fs::read(&log).unwrap(), external_log);

        source = source.set_target(head.id(), "external update").unwrap();
        assert_eq!(
            delete_prepared(&ctx, &mut plan, "alias")
                .unwrap_err()
                .code(),
            codes::git::TAG_CHANGED
        );
        assert_eq!(repo.refname_to_id(alias).unwrap(), head.id());
        source.set_target(tip, "restore fixture").unwrap();
        assert_eq!(create_prepared(&ctx, &plan, "indirect", None).unwrap(), tip);
        assert_eq!(repo.find_reference(indirect).unwrap().target(), Some(tip));
        delete_prepared(&ctx, &mut plan, "alias").unwrap();
        assert!(repo.find_reference(alias).is_err());
        assert_eq!(repo.refname_to_id(indirect).unwrap(), tip);
        assert_eq!(repo.refname_to_id("refs/heads/source").unwrap(), tip);
        drop((head, source));
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[cfg(unix)]
    #[test]
    fn prepared_tags_reject_a_same_path_repository_replacement() {
        use crate::application::tag_management::{create_prepared, delete_prepared, prepare_tags};
        let (path, repo) = build_linear_repo(1);
        let tip = repo.refname_to_id("HEAD").unwrap();
        let reference = "refs/tags/visible";
        repo.reference(reference, tip, false, "fixture").unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tag repository replacement".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let mut plan = prepare_tags(&ctx, &workspace.id, &selected.id, &tip.to_string()).unwrap();
        let fixture = tempfile::tempdir().unwrap();
        let replacement_path = fixture.path().join("replacement");
        let replacement =
            git2::Repository::clone(path.to_str().unwrap(), &replacement_path).unwrap();
        assert_eq!(replacement.refname_to_id(reference).unwrap(), tip);
        drop(replacement);
        let original_path = fixture.path().join("original");
        fs::rename(&path, &original_path).unwrap();
        fs::rename(&replacement_path, &path).unwrap();
        let actual = git2::Repository::open(&path).unwrap();
        for error in [
            delete_prepared(&ctx, &mut plan, "visible").unwrap_err(),
            create_prepared(&ctx, &plan, "new", None).unwrap_err(),
        ] {
            assert_eq!(error.code(), codes::git::TAG_CHANGED);
        }
        assert_eq!(actual.refname_to_id(reference).unwrap(), tip);
        assert!(actual.find_reference("refs/tags/new").is_err());
        let original = git2::Repository::open(original_path).unwrap();
        assert_eq!(original.refname_to_id(reference).unwrap(), tip);
        drop((original, actual, repo));
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn history_file_remote_delete_binds_the_badge_without_a_local_counterpart() {
        use crate::application::branch_delete::prepare_history_remote_delete;

        let (path, repo, expected, head) = cherry_pick_fixture();
        let destinations = tempfile::tempdir().unwrap();
        let remote = "team/fixture";
        let short = "candidate/topic";
        let selected_ref = format!("{remote}/{short}");
        let remote_ref = format!("refs/heads/{short}");
        let tracking = format!("refs/remotes/{selected_ref}");
        let clone_bare = |name: &str| {
            let directory = destinations.path().join(name);
            let bare = git2::build::RepoBuilder::new()
                .bare(true)
                .clone(path.to_str().unwrap(), &directory)
                .unwrap();
            bare.reference(&remote_ref, expected, false, "fixture")
                .unwrap();
            (bare, reqwest::Url::from_file_path(directory).unwrap())
        };
        let (fetch, fetch_url) = clone_bare("fetch.git");
        let (push, push_url) = clone_bare("push.git");
        repo.remote(remote, fetch_url.as_str()).unwrap();
        repo.remote_set_pushurl(remote, Some(push_url.as_str()))
            .unwrap();
        repo.reference(&tracking, expected, false, "fixture")
            .unwrap();
        assert!(repo.find_branch(short, git2::BranchType::Local).is_err());

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "History remote deletion".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare = |oid: git2::Oid| {
            prepare_history_remote_delete(
                &ctx,
                &workspace.id,
                &selected.id,
                &selected_ref,
                &oid.to_string(),
            )
        };
        assert!(matches!(
            prepare(head),
            Err(error) if error.code() == codes::git::DELETE_REMOTE_CHANGED
        ));
        let plan = prepare(expected).unwrap();
        assert_eq!(plan.remote(), remote);
        let delete = || plan.execute(&ctx, None, None);
        let before_index = fs::read(repo.path().join("index")).unwrap();

        let mut held_tracking = repo.transaction().unwrap();
        held_tracking.lock_ref(&tracking).unwrap();
        assert!(delete().is_err());
        assert_eq!(push.refname_to_id(&remote_ref).unwrap(), expected);
        drop(held_tracking);
        repo.reference(&tracking, head, true, "changed local tracking reference")
            .unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_CHANGED
        );
        assert_eq!(push.refname_to_id(&remote_ref).unwrap(), expected);
        assert_eq!(repo.refname_to_id(&tracking).unwrap(), head);
        repo.reference(&tracking, expected, true, "fixture restored")
            .unwrap();

        push.reference(&remote_ref, head, true, "actor changed target")
            .unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_CHANGED
        );
        assert_eq!(push.refname_to_id(&remote_ref).unwrap(), head);
        assert_eq!(repo.refname_to_id(&tracking).unwrap(), expected);
        push.reference(&remote_ref, expected, true, "fixture restored")
            .unwrap();
        repo.remote_set_pushurl(remote, Some(fetch_url.as_str()))
            .unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_CHANGED
        );
        assert_eq!(fetch.refname_to_id(&remote_ref).unwrap(), expected);
        assert_eq!(push.refname_to_id(&remote_ref).unwrap(), expected);

        repo.remote_set_pushurl(remote, Some(push_url.as_str()))
            .unwrap();
        repo.reference(&remote_ref, head, false, "independent local branch")
            .unwrap();
        delete().unwrap();
        assert!(push.find_reference(&remote_ref).is_err());
        assert!(repo.find_reference(&tracking).is_err());
        assert_eq!(fetch.refname_to_id(&remote_ref).unwrap(), expected);
        assert_eq!(repo.refname_to_id(&remote_ref).unwrap(), head);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), before_index);
        assert!(repo.statuses(None).unwrap().is_empty());

        fetch.remote("loopback", fetch_url.as_str()).unwrap();
        fetch
            .reference(
                &format!("refs/remotes/loopback/{short}"),
                expected,
                false,
                "fixture",
            )
            .unwrap();
        let bare = add_local_repo(
            &ctx,
            workspace.id.clone(),
            fetch.path().to_string_lossy().into(),
        )
        .unwrap();
        assert!(matches!(
            prepare_history_remote_delete(
                &ctx, &workspace.id, &bare.id, &format!("loopback/{short}"), &expected.to_string(),
            ),
            Err(error) if error.code() == codes::git::DELETE_REMOTE_BRANCH_FAILED
        ));
        assert_eq!(fetch.refname_to_id(&remote_ref).unwrap(), expected);

        drop((push, fetch, repo));
        fs::remove_dir_all(path).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn history_smart_remote_delete_checks_the_advertisement_and_server_result() {
        use crate::application::branch_delete::prepare_history_remote_delete;
        use std::{
            net::{TcpListener, TcpStream},
            os::unix::fs::PermissionsExt,
            process::{Child, Command, Stdio},
            time::{Duration, Instant},
        };

        struct GitDaemon(Child);
        impl Drop for GitDaemon {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        let (path, repo, expected, head) = cherry_pick_fixture();
        let destinations = tempfile::tempdir().unwrap();
        let remote_path = destinations.path().join("remote.git");
        let remote = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(path.to_str().unwrap(), &remote_path)
            .unwrap();
        let reference = "refs/heads/candidate/topic";
        let tracking = "refs/remotes/team/fixture/candidate/topic";
        remote
            .reference(reference, expected, false, "fixture")
            .unwrap();
        repo.reference(reference, head, false, "independent local branch")
            .unwrap();
        repo.reference(tracking, expected, false, "fixture")
            .unwrap();

        let port = TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut daemon = GitDaemon(
            Command::new("git")
                .args([
                    "daemon",
                    "--listen=127.0.0.1",
                    &format!("--port={port}"),
                    "--export-all",
                    "--enable=receive-pack",
                ])
                .arg(format!("--base-path={}", destinations.path().display()))
                .arg(destinations.path())
                .stdout(Stdio::null())
                .stderr(Stdio::inherit())
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(daemon.0.try_wait().unwrap().is_none(), "Git daemon exited");
            assert!(Instant::now() < deadline, "Git daemon startup timed out");
            std::thread::sleep(Duration::from_millis(15));
        }

        repo.remote(
            "team/fixture",
            &format!("git://127.0.0.1:{port}/remote.git"),
        )
        .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "History smart remote deletion".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let plan = prepare_history_remote_delete(
            &ctx,
            &workspace.id,
            &selected.id,
            "team/fixture/candidate/topic",
            &expected.to_string(),
        )
        .unwrap();
        assert_eq!(plan.remote(), "team/fixture");
        let delete = || plan.execute(&ctx, None, None);
        let index = fs::read(repo.path().join("index")).unwrap();

        remote
            .reference(reference, head, true, "changed before advertisement")
            .unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_CHANGED
        );
        assert_eq!(remote.refname_to_id(reference).unwrap(), head);
        assert_eq!(repo.refname_to_id(tracking).unwrap(), expected);
        remote
            .reference(reference, expected, true, "fixture restored")
            .unwrap();

        let mut config = remote.config().unwrap();
        config.set_bool("receive.denyDeletes", true).unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_BRANCH_FAILED
        );
        assert_eq!(remote.refname_to_id(reference).unwrap(), expected);
        assert_eq!(repo.refname_to_id(tracking).unwrap(), expected);
        config.remove("receive.denyDeletes").unwrap();

        let hook = remote.path().join("hooks/pre-receive");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::write(
            &hook,
            format!("#!/bin/sh\ncat >/dev/null\ngit update-ref {reference} {head}\n"),
        )
        .unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_BRANCH_FAILED
        );
        assert_eq!(remote.refname_to_id(reference).unwrap(), head);
        assert_eq!(repo.refname_to_id(tracking).unwrap(), expected);
        fs::remove_file(hook).unwrap();
        remote
            .reference(reference, expected, true, "fixture restored")
            .unwrap();

        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        assert_eq!(
            plan.execute(&ctx, Some(cancel), None).unwrap_err().code(),
            codes::git::SYNC_CANCELLED
        );
        assert_eq!(remote.refname_to_id(reference).unwrap(), expected);
        delete().unwrap();
        assert!(remote.find_reference(reference).is_err());
        assert!(repo.find_reference(tracking).is_err());
        assert_eq!(repo.refname_to_id(reference).unwrap(), head);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        assert!(repo.statuses(None).unwrap().is_empty());

        remote
            .reference(reference, expected, false, "fixture restored")
            .unwrap();
        repo.reference(tracking, expected, false, "fixture restored")
            .unwrap();
        let linked_path = destinations.path().join("linked");
        let linked = repo.worktree("linked", &linked_path, None).unwrap();
        let linked_repo = git2::Repository::open(&linked_path).unwrap();
        let alias = "refs/heads/tracking-alias";
        repo.reference_symbolic(alias, tracking, false, "fixture")
            .unwrap();
        linked_repo
            .reference_symbolic("HEAD", alias, true, "fixture")
            .unwrap();
        delete().unwrap();
        assert!(remote.find_reference(reference).is_err());
        assert_eq!(repo.refname_to_id(tracking).unwrap(), expected);
        assert_eq!(linked_repo.refname_to_id("HEAD").unwrap(), expected);

        drop((daemon, linked_repo, linked, remote, repo));
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn sidebar_delete_prepares_file_and_network_counterparts_before_local_deletion() {
        use crate::application::branch_delete::{
            delete_prepared, prepare_branch_remote_deletions, prepare_delete,
        };

        let (path, repo, topic, head) = cherry_pick_fixture();
        let destination = tempfile::tempdir().unwrap();
        let directory = destination.path().join("publication.git");
        let file = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(path.to_str().unwrap(), &directory)
            .unwrap();
        let branch = "candidate/topic";
        let reference = "refs/heads/candidate/topic";
        let published = "refs/remotes/file/candidate/topic";
        let tracking = "refs/remotes/team/lab/candidate/topic";
        let separate = "refs/remotes/team/lab/candidate/other";
        file.reference(reference, topic, false, "fixture").unwrap();
        repo.reference(reference, topic, false, "local branch")
            .unwrap();
        repo.remote("file", directory.to_str().unwrap()).unwrap();
        repo.remote("team/lab", "http://127.0.0.1:1/repository.git")
            .unwrap();
        repo.reference(published, topic, false, "file tracking")
            .unwrap();
        repo.reference(tracking, head, false, "network tracking")
            .unwrap();
        repo.reference(separate, topic, false, "other branch")
            .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Sidebar remote delete batches".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let local = prepare_delete(&ctx, &workspace.id, &selected.id, branch).unwrap();

        let complete = prepare_branch_remote_deletions(&ctx, &local).unwrap();
        assert!(complete.can_delete_all());
        let destinations: std::collections::HashSet<_> = complete
            .counterparts()
            .iter()
            .map(|plan| plan.remote())
            .collect();
        assert_eq!(
            destinations,
            std::collections::HashSet::from(["file", "team/lab"])
        );
        assert_eq!(repo.refname_to_id(reference).unwrap(), topic);
        assert_eq!(file.refname_to_id(reference).unwrap(), topic);
        let file_plan = complete
            .counterparts()
            .iter()
            .find(|plan| plan.remote() == "file")
            .unwrap();
        let network_plan = complete
            .counterparts()
            .iter()
            .find(|plan| plan.remote() == "team/lab")
            .unwrap();

        let only_file = |plans: crate::application::branch_delete::BranchRemoteDeletePlans| {
            assert!(!plans.can_delete_all());
            assert_eq!(
                plans
                    .counterparts()
                    .iter()
                    .map(|plan| plan.remote())
                    .collect::<Vec<_>>(),
                ["file"]
            );
        };
        repo.remote("team", "http://127.0.0.1:1/other.git").unwrap();
        // Both remote names can claim this tracking ref. It still counts as
        // an unavailable candidate for the selected local branch.
        only_file(prepare_branch_remote_deletions(&ctx, &local).unwrap());
        let mut config = repo.config().unwrap();
        config
            .set_str(
                "remote.team/lab.fetch",
                "+refs/heads/*:refs/remotes/isolated/*",
            )
            .unwrap();
        // With only "team" claiming the tracked ref it denotes a different
        // branch at that remote and must never be substituted.
        only_file(prepare_branch_remote_deletions(&ctx, &local).unwrap());
        config
            .set_str(
                "remote.team/lab.fetch",
                "+refs/heads/*:refs/remotes/team/lab/*",
            )
            .unwrap();
        config.remove("remote.team.fetch").unwrap();
        config.remove("remote.team.url").unwrap();

        repo.remote_set_url(
            "team/lab",
            "http://127.0.0.1:1/folder/%2e%2e/repository.git",
        )
        .unwrap();
        only_file(prepare_branch_remote_deletions(&ctx, &local).unwrap());
        repo.remote_set_url("team/lab", "file://missing.invalid/repository")
            .unwrap();
        only_file(prepare_branch_remote_deletions(&ctx, &local).unwrap());

        // Local deletion is published once. Remote steps retain independent
        // expected tracking OIDs and remain usable afterwards.
        delete_prepared(&ctx, &local).unwrap();
        assert!(repo.find_reference(reference).is_err());
        file_plan.execute(&ctx, None, None).unwrap();
        assert!(file.find_reference(reference).is_err());
        assert!(repo.find_reference(published).is_err());
        assert_eq!(
            network_plan.execute(&ctx, None, None).unwrap_err().code(),
            codes::git::DELETE_REMOTE_CHANGED
        );
        assert_eq!(repo.refname_to_id(tracking).unwrap(), head);
        assert_eq!(repo.refname_to_id(separate).unwrap(), topic);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
        assert!(repo.statuses(None).unwrap().is_empty());
        assert!(
            matches!(prepare_branch_remote_deletions(&ctx, &local), Err(error) if error.code() == codes::git::DELETE_CHANGED)
        );
        drop((file, repo));
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn prepared_remote_delete_uses_only_the_confirmed_push_destination_and_tip() {
        use crate::application::branch_delete::{
            delete_prepared_file_remote, prepare_delete, prepare_file_remote_deletions,
        };

        let (path, repo) = build_linear_repo(2);
        let current = repo.head().unwrap().peel_to_commit().unwrap();
        let expected = current.parent(0).unwrap();
        let branch = "candidate";
        let target = "refs/heads/candidate";
        let tracking = "refs/remotes/origin/candidate";
        repo.branch(branch, &expected, false).unwrap();
        repo.reference(tracking, expected.id(), false, "fixture")
            .unwrap();
        let repos = tempfile::tempdir().unwrap();
        let clone_bare = |name| {
            let path_to_clone = repos.path().join(name);
            let bare = git2::build::RepoBuilder::new()
                .bare(true)
                .clone(path.to_str().unwrap(), &path_to_clone)
                .unwrap();
            bare.reference(target, expected.id(), true, "fixture")
                .unwrap();
            let url = reqwest::Url::from_file_path(path_to_clone).unwrap();
            (bare, url)
        };
        let (fetch, fetch_url) = clone_bare("fetch remote.git");
        let (push, push_url) = clone_bare("push remote.git");
        repo.remote("origin", fetch_url.as_str()).unwrap();
        repo.remote_set_pushurl("origin", Some(push_url.as_str()))
            .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Remote deletion".into()).unwrap();
        let entry =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let local = prepare_delete(&ctx, &workspace.id, &entry.id, branch).unwrap();
        let plan = prepare_file_remote_deletions(&ctx, &local).unwrap();
        assert_eq!(plan.counterparts().collect::<Vec<_>>(), ["origin"]);
        assert!(plan.can_delete_all());
        let delete = || delete_prepared_file_remote(&ctx, &plan, "origin", None);

        repo.remote("network", "https://example.invalid/repository")
            .unwrap();
        repo.reference(
            "refs/remotes/network/candidate",
            expected.id(),
            false,
            "fixture",
        )
        .unwrap();
        let mixed = prepare_file_remote_deletions(&ctx, &local).unwrap();
        assert_eq!(mixed.counterparts().collect::<Vec<_>>(), ["origin"]);
        assert!(!mixed.can_delete_all());
        repo.remote_delete("network").unwrap();
        repo.remote("team/file", fetch_url.as_str()).unwrap();
        repo.reference(
            "refs/remotes/team/file/candidate",
            expected.id(),
            false,
            "fixture",
        )
        .unwrap();
        let files = prepare_file_remote_deletions(&ctx, &local).unwrap();
        assert_eq!(
            files.counterparts().collect::<Vec<_>>(),
            ["origin", "team/file"]
        );
        assert!(files.can_delete_all());
        repo.remote_delete("team/file").unwrap();

        repo.remote_set_pushurl("origin", Some(path.to_str().unwrap()))
            .unwrap();
        let non_bare = prepare_file_remote_deletions(&ctx, &local).unwrap();
        assert_eq!(non_bare.counterparts().len(), 0);
        assert!(!non_bare.can_delete_all());

        repo.remote_set_pushurl("origin", Some(fetch_url.as_str()))
            .unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_CHANGED
        );
        assert_eq!(fetch.refname_to_id(target).unwrap(), expected.id());
        repo.remote_set_pushurl("origin", Some(push_url.as_str()))
            .unwrap();

        let mut config = repo.config().unwrap();
        config
            .set_multivar("remote.origin.pushurl", "a^", fetch_url.as_str())
            .unwrap();
        assert_eq!(
            prepare_file_remote_deletions(&ctx, &local)
                .unwrap()
                .counterparts()
                .len(),
            0
        );
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_CHANGED
        );
        config
            .remove_multivar("remote.origin.pushurl", ".*")
            .unwrap();
        repo.remote_set_pushurl("origin", Some(push_url.as_str()))
            .unwrap();

        config
            .set_str(
                "remote.origin.fetch",
                &format!("+refs/heads/release:{tracking}"),
            )
            .unwrap();
        assert_eq!(
            prepare_file_remote_deletions(&ctx, &local)
                .unwrap()
                .counterparts()
                .len(),
            0
        );
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_CHANGED
        );
        assert_eq!(push.refname_to_id(target).unwrap(), expected.id());
        config
            .set_str("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
            .unwrap();

        push.reference(target, current.id(), true, "external move")
            .unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_CHANGED
        );
        assert_eq!(push.refname_to_id(target).unwrap(), current.id());
        assert_eq!(repo.refname_to_id(tracking).unwrap(), expected.id());
        push.reference(target, expected.id(), true, "fixture")
            .unwrap();

        push.config()
            .unwrap()
            .set_bool("receive.denyDeletes", true)
            .unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_BRANCH_FAILED
        );
        assert_eq!(push.refname_to_id(target).unwrap(), expected.id());
        push.config()
            .unwrap()
            .set_bool("receive.denyDeletes", false)
            .unwrap();
        push.config()
            .unwrap()
            .set_str("receive.procReceiveRefs", "d:refs/heads/candidate")
            .unwrap();
        assert_eq!(
            delete().unwrap_err().code(),
            codes::git::DELETE_REMOTE_BRANCH_FAILED
        );
        assert_eq!(push.refname_to_id(target).unwrap(), expected.id());
        push.config()
            .unwrap()
            .remove("receive.procReceiveRefs")
            .unwrap();

        #[cfg(unix)]
        {
            let push_path = push.path().to_path_buf();
            let original_path = repos.path().join("original push.git");
            fs::rename(&push_path, &original_path).unwrap();
            let replacement = git2::build::RepoBuilder::new()
                .bare(true)
                .clone(path.to_str().unwrap(), &push_path)
                .unwrap();
            replacement
                .reference(target, expected.id(), true, "fixture")
                .unwrap();
            assert_eq!(
                delete().unwrap_err().code(),
                codes::git::DELETE_REMOTE_CHANGED
            );
            assert_eq!(replacement.refname_to_id(target).unwrap(), expected.id());
            drop(replacement);
            fs::remove_dir_all(&push_path).unwrap();
            fs::rename(original_path, push_path).unwrap();
        }

        delete().unwrap();
        assert!(push.find_reference(target).is_err());
        assert!(repo.find_reference(tracking).is_err());
        assert_eq!(fetch.refname_to_id(target).unwrap(), expected.id());
        assert_eq!(repo.refname_to_id(target).unwrap(), expected.id());
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), current.id());
        drop((config, push, fetch, expected, current));
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_delete_is_scoped_to_its_repository_and_requires_the_original_ref() {
        use crate::application::branch_delete::{delete_prepared, prepare_delete};

        let (path, repo) = build_linear_repo(2);
        let (other_path, other) = build_linear_repo(1);
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let original = head.parent(0).unwrap();
        let mut branch = repo.branch("feature/local", &original, false).unwrap();
        let other_commit = other.head().unwrap().peel_to_commit().unwrap();
        other.branch("feature/local", &other_commit, false).unwrap();
        let reference = "refs/heads/feature/local";
        let log = repo.commondir().join("logs").join(reference);
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Delete branch".into()).unwrap();
        let entry =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let other_entry = add_local_repo(
            &ctx,
            workspace.id.clone(),
            other_path.to_string_lossy().into(),
        )
        .unwrap();
        let prepare = || prepare_delete(&ctx, &workspace.id, &entry.id, "feature/local").unwrap();
        let stale = prepare();
        branch
            .get_mut()
            .set_target(head.id(), "external move")
            .unwrap();
        let external_log = fs::read(&log).unwrap();
        assert_eq!(
            delete_prepared(&ctx, &stale).unwrap_err().code(),
            codes::git::DELETE_CHANGED
        );
        assert_eq!(fs::read(&log).unwrap(), external_log);

        #[cfg(unix)]
        {
            let replacement_root = tempfile::tempdir().unwrap();
            let replacement_path = replacement_root.path().join("replacement");
            let replacement =
                git2::Repository::clone(path.to_str().unwrap(), &replacement_path).unwrap();
            replacement
                .reference(reference, head.id(), true, "same tip")
                .unwrap();
            let original_path = replacement_root.path().join("original");
            let prepared = prepare();
            fs::rename(&path, &original_path).unwrap();
            fs::rename(&replacement_path, &path).unwrap();
            let unchanged_branch = git2::Repository::open(&path).unwrap();
            assert_eq!(
                delete_prepared(&ctx, &prepared).unwrap_err().code(),
                codes::git::DELETE_CHANGED
            );
            assert_eq!(
                unchanged_branch.refname_to_id(reference).unwrap(),
                head.id()
            );
            fs::rename(&path, &replacement_path).unwrap();
            fs::rename(original_path, &path).unwrap();
        }

        set_active_repo(&ctx, workspace.id.clone(), Some(other_entry.id)).unwrap();
        repo.refdb().unwrap().compress().unwrap();
        repo.config()
            .unwrap()
            .set_bool("branch.feature/local.rebase", true)
            .unwrap();
        let path_to_config = repo.commondir().join("config");
        let previous_config = fs::read(&path_to_config).unwrap();
        let previous_head = fs::read(repo.path().join("HEAD")).unwrap();
        delete_prepared(&ctx, &prepare()).unwrap();
        assert!(repo.find_reference(reference).is_err());
        assert!(!log.exists());
        assert_eq!(other.refname_to_id(reference).unwrap(), other_commit.id());
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head.id());
        assert_eq!(fs::read(repo.path().join("HEAD")).unwrap(), previous_head);
        assert_eq!(fs::read(path_to_config).unwrap(), previous_config);
        drop((branch, original, head, other_commit));
        drop((repo, other));
        let _ = fs::remove_dir_all(path);
        let _ = fs::remove_dir_all(other_path);
    }

    #[test]
    fn prepared_delete_protects_main_and_linked_worktree_heads_and_registration() {
        use crate::application::branch_delete::{delete_prepared, prepare_delete};

        let (path, repo) = build_linear_repo(2);
        let main = repo.head().unwrap();
        let main_name = main.shorthand().unwrap();
        let commit = main.peel_to_commit().unwrap();
        repo.branch("occupied", &commit, false).unwrap();
        repo.branch("scratch", &commit, false).unwrap();
        let fixture = tempfile::tempdir().unwrap();
        let linked_path = fixture.path().join("linked");
        crate::infrastructure::git::worktree::add_worktree(
            &repo,
            "linked",
            &linked_path,
            "occupied",
            false,
            None,
        )
        .unwrap();
        let linked = git2::Repository::open(linked_path).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Worktree protection".into()).unwrap();
        let entry =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare = |name| prepare_delete(&ctx, &workspace.id, &entry.id, name).unwrap();
        assert_eq!(
            delete_prepared(&ctx, &prepare(main_name))
                .unwrap_err()
                .code(),
            codes::git::DELETE_CHECKED_OUT_BRANCH
        );
        let occupied = prepare("occupied");
        let linked_index = fs::read(linked.path().join("index")).unwrap();
        assert_eq!(
            delete_prepared(&ctx, &occupied).unwrap_err().code(),
            codes::git::DELETE_IN_WORKTREE
        );
        repo.reference_symbolic("refs/heads/alias", "refs/heads/occupied", false, "fixture")
            .unwrap();
        fs::write(linked.path().join("HEAD"), b"ref: refs/heads/alias\n").unwrap();
        assert_eq!(
            delete_prepared(&ctx, &occupied).unwrap_err().code(),
            codes::git::DELETE_IN_WORKTREE
        );
        assert_eq!(linked.refname_to_id("HEAD").unwrap(), commit.id());
        assert_eq!(fs::read(linked.path().join("index")).unwrap(), linked_index);

        let linked_head = fs::read(linked.path().join("HEAD")).unwrap();
        fs::write(linked.path().join("HEAD"), format!("{}\n", commit.id())).unwrap();
        for gitdir in [linked.path(), repo.path()] {
            let previous_head = fs::read(gitdir.join("HEAD")).unwrap();
            fs::write(gitdir.join("HEAD"), format!("{}\n", commit.id())).unwrap();
            let metadata = [
                ("rebase-merge/head-name", "refs/heads/occupied\n".into()),
                ("rebase-apply/head-name", "refs/heads/occupied\n".into()),
                ("BISECT_START", "occupied\n".into()),
                (
                    "rebase-merge/update-refs",
                    format!(
                        "refs/heads/occupied\n{}\n{}\n",
                        commit.id(),
                        git2::Oid::ZERO_SHA1
                    ),
                ),
            ];
            for (file, contents) in metadata {
                let path = gitdir.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, contents).unwrap();
                assert_eq!(
                    delete_prepared(&ctx, &occupied).unwrap_err().code(),
                    codes::git::DELETE_IN_WORKTREE
                );
                assert_eq!(
                    repo.refname_to_id("refs/heads/occupied").unwrap(),
                    commit.id()
                );
                fs::remove_file(path).unwrap();
            }
            fs::write(gitdir.join("HEAD"), previous_head).unwrap();
        }

        fs::write(linked.path().join("HEAD"), linked_head).unwrap();

        let pending = repo.commondir().join("worktrees").join("pending");
        fs::create_dir(&pending).unwrap();
        fs::write(pending.join("locked"), b"initializing\n").unwrap();
        let scratch = prepare("scratch");
        assert_eq!(
            delete_prepared(&ctx, &scratch).unwrap_err().code(),
            codes::git::DELETE_WORKTREE_INITIALIZING
        );
        assert_eq!(
            repo.refname_to_id("refs/heads/scratch").unwrap(),
            commit.id()
        );
        assert!(!pending.join("HEAD.lock").exists());
        fs::remove_dir_all(pending).unwrap();
        delete_prepared(&ctx, &scratch).unwrap();
        assert!(repo.find_reference("refs/heads/scratch").is_err());
        assert_eq!(linked.refname_to_id("HEAD").unwrap(), commit.id());
        assert_eq!(
            repo.references_glob("refs/gitwave/delete/*")
                .unwrap()
                .count(),
            0
        );
        drop((linked, commit, main));
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_branch_creation_keeps_the_displayed_tip_and_repository() {
        use crate::application::branch_create::{create_prepared, prepare_create};

        let (path, repo) = build_linear_repo(2);
        let (other_path, other) = build_linear_repo(1);
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let shown = head.parent(0).unwrap();
        let mut source = repo.branch("source", &shown, false).unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Create branch".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let other_entry = add_local_repo(
            &ctx,
            workspace.id.clone(),
            other_path.to_string_lossy().into(),
        )
        .unwrap();
        let index = fs::read(repo.path().join("index")).unwrap();
        let plan =
            prepare_create(&ctx, &workspace.id, &selected.id, &shown.id().to_string()).unwrap();
        source
            .get_mut()
            .set_target(head.id(), "source moved")
            .unwrap();
        set_active_repo(&ctx, workspace.id, Some(other_entry.id)).unwrap();
        create_prepared(&ctx, &plan, "feature/new").unwrap();

        assert_eq!(
            repo.refname_to_id("refs/heads/feature/new").unwrap(),
            shown.id()
        );
        let reflog = repo.reflog("refs/heads/feature/new").unwrap();
        assert_eq!(
            reflog.get(0).unwrap().message().unwrap(),
            Some(format!("branch: Created from {}", shown.id()).as_str())
        );
        assert_eq!(repo.refname_to_id("refs/heads/source").unwrap(), head.id());
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head.id());
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        assert!(other.find_reference("refs/heads/feature/new").is_err());

        let existing = repo.head().unwrap().shorthand().unwrap().to_owned();
        assert_eq!(
            create_prepared(&ctx, &plan, &existing).unwrap_err().code(),
            codes::git::GIT_ERROR
        );
        repo.reference_symbolic("refs/heads/alias", "refs/heads/source", false, "fixture")
            .unwrap();
        for duplicate in ["feature//new", "alias"] {
            assert_eq!(
                create_prepared(&ctx, &plan, duplicate).unwrap_err().code(),
                codes::git::GIT_ERROR
            );
        }
        assert_eq!(
            repo.find_reference("refs/heads/alias")
                .unwrap()
                .symbolic_target()
                .unwrap(),
            Some("refs/heads/source")
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head.id());
        drop((source, shown, head));
        drop((repo, other));
        let _ = fs::remove_dir_all(path);
        let _ = fs::remove_dir_all(other_path);
    }

    #[test]
    fn prepared_branch_creation_refuses_a_relinked_repository() {
        use crate::application::branch_create::{create_prepared, prepare_create};

        let (path, repo) = build_linear_repo(1);
        let (replacement_path, replacement) = build_linear_repo(1);
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Relink".into()).unwrap();
        let entry =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let tip = repo.refname_to_id("HEAD").unwrap().to_string();
        let plan = prepare_create(&ctx, &workspace.id, &entry.id, &tip).unwrap();
        relink_repo(
            &ctx,
            workspace.id,
            entry.id,
            replacement_path.to_string_lossy().into(),
        )
        .unwrap();
        assert_eq!(
            create_prepared(&ctx, &plan, "feature/new")
                .unwrap_err()
                .code(),
            codes::git::CREATE_BRANCH_CHANGED
        );
        assert!(repo.find_reference("refs/heads/feature/new").is_err());
        assert!(replacement
            .find_reference("refs/heads/feature/new")
            .is_err());
        drop((repo, replacement));
        let _ = fs::remove_dir_all(path);
        let _ = fs::remove_dir_all(replacement_path);
    }

    #[test]
    fn prepared_rename_preserves_head_tracking_and_reflog_in_its_repository() {
        use crate::application::branch_rename::{prepare_rename, rename_prepared};
        let (path, repo) = build_linear_repo(2);
        let (other_path, other) = build_linear_repo(1);
        let old = repo.head().unwrap().shorthand().unwrap().to_owned();
        let tip = repo.refname_to_id("HEAD").unwrap();
        let old_log = fs::read(repo.commondir().join("logs/refs/heads").join(&old)).unwrap();
        let other_head = fs::read(other.path().join("HEAD")).unwrap();
        let other_config = fs::read(other.commondir().join("config")).unwrap();
        let old_remote = format!("branch.{old}.remote");
        let old_merge = format!("branch.{old}.merge");
        repo.remote("origin", "file:///never-contacted").unwrap();
        repo.reference("refs/remotes/origin/main", tip, false, "fixture")
            .unwrap();
        let mut config = repo.config().unwrap();
        config.set_str(&old_remote, "origin").unwrap();
        config.set_str(&old_merge, "refs/heads/main").unwrap();
        let push = format!("branch.{old}.pushoption");
        config.set_multivar(&push, "a^", "first").unwrap();
        config.set_multivar(&push, "a^", "first").unwrap();
        config.set_multivar(&push, "a^", "second").unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Rename".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let unselected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            other_path.to_string_lossy().into(),
        )
        .unwrap();
        let prepare = |name: &str| prepare_rename(&ctx, &workspace.id, &selected.id, name).unwrap();
        let request = prepare(&old);
        assert_eq!(request.local_name(), old);
        set_active_repo(&ctx, workspace.id.clone(), Some(unselected.id)).unwrap();
        rename_prepared(&ctx, &request, "topic").unwrap();
        let mut previous = "topic";
        for (name, packed) in [
            ("topic/child", true),
            ("topic", true),
            ("topic/loose", false),
            ("topic", false),
        ] {
            if packed {
                repo.refdb().unwrap().compress().unwrap();
                assert!(!repo.commondir().join("refs/heads").join(previous).is_file());
            }
            let request = prepare(previous);
            rename_prepared(&ctx, &request, name).unwrap();
            assert_eq!(repo.head().unwrap().shorthand().unwrap(), name);
            previous = name;
        }
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), tip);
        assert!(repo.find_reference(&format!("refs/heads/{old}")).is_err());
        assert!(repo.find_reference("refs/heads/topic/child").is_err());
        let log = fs::read(repo.commondir().join("logs/refs/heads/topic")).unwrap();
        assert!(log.starts_with(&old_log));
        assert_eq!(
            repo.find_branch("topic", git2::BranchType::Local)
                .unwrap()
                .upstream()
                .unwrap()
                .name()
                .unwrap(),
            Some("origin/main")
        );
        let read = git2::Repository::open(&path).unwrap();
        let settings = read.config().unwrap();
        let mut values = settings.multivar("branch.topic.pushoption", None).unwrap();
        let mut retained = Vec::new();
        while let Some(value) = values.next() {
            retained.push(value.unwrap().value().unwrap().to_owned());
        }
        assert_eq!(retained, ["first", "first", "second"]);
        assert!(settings.get_string(&old_merge).is_err());
        assert_eq!(fs::read(other.path().join("HEAD")).unwrap(), other_head);
        assert_eq!(
            fs::read(other.commondir().join("config")).unwrap(),
            other_config
        );
        assert_eq!(
            repo.references_glob("refs/gitwave/rename/*")
                .unwrap()
                .count(),
            0
        );
        drop(read);
        drop((repo, other));
        let _ = fs::remove_dir_all(path);
        let _ = fs::remove_dir_all(other_path);
    }

    #[test]
    fn prepared_rename_refuses_git_locks_before_moving_refs() {
        use crate::application::branch_rename::{prepare_rename, rename_prepared};
        let (path, repo) = build_linear_repo(2);
        let old = repo.head().unwrap().shorthand().unwrap().to_owned();
        let tip = repo.refname_to_id("HEAD").unwrap();
        let old_ref = format!("refs/heads/{old}");
        let dest = "refs/heads/topic";
        repo.config()
            .unwrap()
            .set_str(&format!("branch.{old}.remote"), "origin")
            .unwrap();
        let config = repo.commondir().join("config");
        let original_config = fs::read(&config).unwrap();
        let saved_head = fs::read(repo.path().join("HEAD")).unwrap();
        let log = repo.commondir().join("logs").join(&old_ref);
        let saved_log = fs::read(&log).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Rename with locks".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let plan = prepare_rename(&ctx, &workspace.id, &selected.id, &old).unwrap();
        assert_eq!(
            rename_prepared(&ctx, &plan, &old).unwrap_err().code(),
            codes::git::GIT_ERROR,
        );
        for file in [
            "config.lock",
            "index.lock",
            "HEAD.lock",
            "refs/heads/topic.lock",
        ] {
            let lock = repo.path().join(file);
            fs::write(&lock, b"external Git lock").unwrap();
            assert!(rename_prepared(&ctx, &plan, "topic").is_err());
            assert_eq!(fs::read(&lock).unwrap(), b"external Git lock");
            fs::remove_file(lock).unwrap();
            assert_eq!(repo.refname_to_id(&old_ref).unwrap(), tip);
            assert!(repo.find_reference(dest).is_err());
            assert_eq!(fs::read(&config).unwrap(), original_config);
            assert_eq!(fs::read(repo.path().join("HEAD")).unwrap(), saved_head);
            assert_eq!(fs::read(&log).unwrap(), saved_log);
        }
        let parent = repo.find_commit(tip).unwrap().parent_id(0).unwrap();
        repo.reference(&old_ref, parent, true, "moved while confirming")
            .unwrap();
        assert_eq!(
            rename_prepared(&ctx, &plan, "topic").unwrap_err().code(),
            codes::git::RENAME_CHANGED
        );
        assert_eq!(repo.refname_to_id(&old_ref).unwrap(), parent);
        assert_eq!(
            repo.references_glob("refs/gitwave/rename/*")
                .unwrap()
                .count(),
            0
        );
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn tracking_plan_targets_its_original_repository_and_remote_ref() {
        use crate::application::branch_tracking::{prepare_tracking, set_tracking};
        let (path, repo) = build_linear_repo(1);
        let (other_path, other) = build_linear_repo(1);
        let tip = repo.refname_to_id("HEAD").unwrap();
        let head = repo.head().unwrap().name().unwrap().to_owned();
        let other_config = fs::read(other.commondir().join("config")).unwrap();
        let commit = repo.find_commit(tip).unwrap();
        repo.branch("feature/topic", &commit, false).unwrap();
        // A local branch can have the same shorthand as the remote ref.
        repo.branch("mirror/review/topic", &commit, false).unwrap();
        repo.remote("origin", "file:///never-contacted").unwrap();
        repo.remote_with_fetch(
            "mirror",
            "file:///never-contacted",
            "+refs/heads/team/*:refs/remotes/mirror/review/*",
        )
        .unwrap();
        for name in ["origin/main", "mirror/review/topic"] {
            repo.reference(&format!("refs/remotes/{name}"), tip, false, "fixture")
                .unwrap();
        }
        repo.reference_symbolic(
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
            false,
            "fixture",
        )
        .unwrap();
        repo.config()
            .unwrap()
            .set_bool("branch.feature/topic.rebase", true)
            .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tracking".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let unselected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            other_path.to_string_lossy().into(),
        )
        .unwrap();
        let prepare =
            || prepare_tracking(&ctx, &workspace.id, &selected.id, "feature/topic").unwrap();
        let plan = prepare();
        assert_eq!(plan.local_name(), "feature/topic");
        assert_eq!(plan.current_upstream(), None);
        let remotes: Vec<_> = plan.remote_branches().collect();
        assert!(remotes.contains(&"origin/main"));
        assert!(remotes.contains(&"mirror/review/topic"));
        assert!(!remotes.contains(&"origin/HEAD"));
        set_active_repo(&ctx, workspace.id.clone(), Some(unselected.id)).unwrap();
        set_tracking(&ctx, &plan, Some("mirror/review/topic")).unwrap();
        assert_eq!(prepare().current_upstream(), Some("mirror/review/topic"));
        assert_eq!(
            repo.config()
                .unwrap()
                .get_string("branch.feature/topic.remote")
                .unwrap(),
            "mirror"
        );
        assert_eq!(
            repo.config()
                .unwrap()
                .get_string("branch.feature/topic.merge")
                .unwrap(),
            "refs/heads/team/topic"
        );
        assert_eq!(
            set_tracking(&ctx, &plan, None).unwrap_err().code(),
            codes::git::TRACKING_CHANGED
        );

        let plan = prepare();
        let config = repo.commondir().join("config");
        let bytes = fs::read(&config).unwrap();
        let lock = repo.commondir().join("config.lock");
        fs::write(&lock, "another Git writer").unwrap();
        assert_eq!(
            set_tracking(&ctx, &plan, None).unwrap_err().code(),
            codes::git::FS_ERROR
        );
        assert_eq!(fs::read(&config).unwrap(), bytes);
        assert_eq!(fs::read(&lock).unwrap(), b"another Git writer");
        fs::remove_file(lock).unwrap();
        set_tracking(&ctx, &plan, None).unwrap();
        assert_eq!(prepare().current_upstream(), None);
        let config = repo.config().unwrap();
        for key in ["branch.feature/topic.remote", "branch.feature/topic.merge"] {
            assert_eq!(
                config.get_entry(key).err().unwrap().code(),
                git2::ErrorCode::NotFound
            );
        }
        assert!(config.get_bool("branch.feature/topic.rebase").unwrap());
        assert_eq!(
            fs::read(other.commondir().join("config")).unwrap(),
            other_config
        );
        assert_eq!(repo.head().unwrap().name().unwrap(), head);
        assert_eq!(repo.refname_to_id("refs/heads/feature/topic").unwrap(), tip);
        drop(commit);
        drop((repo, other));
        let _ = fs::remove_dir_all(path);
        let _ = fs::remove_dir_all(other_path);
    }

    #[test]
    fn tracking_keeps_unlisted_local_upstream_until_explicitly_cleared() {
        use crate::application::branch_tracking::{keep_tracking, prepare_tracking, set_tracking};

        let (path, repo) = build_linear_repo(1);
        let commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("base", &commit, false).unwrap();
        let mut topic = repo.branch("topic", &commit, false).unwrap();
        topic.set_upstream(Some("base")).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Local tracking".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let plan = prepare_tracking(&ctx, &workspace.id, &selected.id, "topic").unwrap();
        assert_eq!(plan.current_upstream(), Some("base"));
        assert!(!plan.current_is_remote());
        assert_eq!(plan.remote_branches().len(), 0);
        let config = repo.commondir().join("config");
        let bytes = fs::read(&config).unwrap();
        keep_tracking(&ctx, &plan).unwrap();
        assert_eq!(fs::read(&config).unwrap(), bytes);
        set_tracking(&ctx, &plan, None).unwrap();
        assert!(topic.upstream().is_err());
        assert_eq!(
            keep_tracking(&ctx, &plan).unwrap_err().code(),
            codes::git::TRACKING_CHANGED
        );
        drop((topic, commit));
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn tracking_plan_stops_if_either_ref_disappears_or_the_branch_moves() {
        use crate::application::branch_tracking::{prepare_tracking, set_tracking};
        let (path, repo) = build_linear_repo(2);
        let tip = repo.refname_to_id("HEAD").unwrap();
        let parent = repo.find_commit(tip).unwrap().parent_id(0).unwrap();
        let local = "refs/heads/feature/topic";
        let remote = "refs/remotes/origin/topic";
        repo.remote("origin", "file:///never-contacted").unwrap();
        repo.reference(local, tip, false, "fixture").unwrap();
        let mut initial = repo.reference(remote, tip, false, "fixture").unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tracking changed".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare =
            || prepare_tracking(&ctx, &workspace.id, &selected.id, "feature/topic").unwrap();
        let config = repo.commondir().join("config");
        let bytes = fs::read(&config).unwrap();
        let old = prepare();
        initial.delete().unwrap();
        assert_eq!(
            set_tracking(&ctx, &old, Some("origin/topic"))
                .unwrap_err()
                .code(),
            codes::git::TRACKING_CHANGED
        );
        repo.reference(remote, tip, false, "fixture").unwrap();
        let old = prepare();
        repo.reference(local, parent, true, "move fixture").unwrap();
        assert_eq!(
            set_tracking(&ctx, &old, Some("origin/topic"))
                .unwrap_err()
                .code(),
            codes::git::TRACKING_CHANGED
        );
        assert_eq!(fs::read(&config).unwrap(), bytes);
        let old = prepare();
        repo.config()
            .unwrap()
            .set_str(
                "remote.origin.fetch",
                "+refs/heads/redirected/*:refs/remotes/origin/*",
            )
            .unwrap();
        let reconfigured = fs::read(&config).unwrap();
        assert_eq!(
            set_tracking(&ctx, &old, Some("origin/topic"))
                .unwrap_err()
                .code(),
            codes::git::TRACKING_CHANGED
        );
        assert_eq!(fs::read(&config).unwrap(), reconfigured);
        drop(initial);
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn tracking_plan_detects_nonlocal_settings_and_multiple_merge_values() {
        use crate::application::branch_tracking::{prepare_tracking, set_tracking};
        let (path, repo) = build_linear_repo(1);
        let tip = repo.refname_to_id("HEAD").unwrap();
        let current = repo.head().unwrap().shorthand().unwrap().to_owned();
        repo.remote("origin", "file:///never-contacted").unwrap();
        repo.reference("refs/heads/feature/topic", tip, false, "fixture")
            .unwrap();
        for name in ["topic", "other"] {
            repo.reference(
                &format!("refs/remotes/origin/{name}"),
                tip,
                false,
                "fixture",
            )
            .unwrap();
        }
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tracking from configuration".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare =
            || prepare_tracking(&ctx, &workspace.id, &selected.id, "feature/topic").unwrap();

        let config = repo.commondir().join("config");
        let original = fs::read_to_string(&config).unwrap();
        let tracking =
            "\n[branch \"feature/topic\"]\n\tremote = origin\n\tmerge = refs/heads/other\n";
        let inherited = repo.commondir().join("tracking-defaults");
        let worktree = repo.path().join("config.worktree");
        fs::write(&inherited, tracking).unwrap();
        fs::write(&worktree, tracking).unwrap();
        for (settings, upstream) in [
            (
                format!(
                    "{original}\n[includeIf \"onbranch:{current}\"]\n\tpath = tracking-defaults\n"
                ),
                "origin/topic",
            ),
            (
                format!("{original}\n[extensions]\n\tworktreeConfig = true\n"),
                "origin/topic",
            ),
            (
                format!("{original}{tracking}\tmerge = refs/heads/topic\n"),
                "origin/topic",
            ),
        ] {
            fs::write(&config, &settings).unwrap();
            let before = prepare();
            for choice in [Some(upstream), None] {
                assert_eq!(
                    set_tracking(&ctx, &before, choice).unwrap_err().code(),
                    codes::git::TRACKING_CONFIG_CONFLICT,
                    "settings={settings:?} choice={choice:?}",
                );
                assert_eq!(fs::read_to_string(&config).unwrap(), settings);
                assert_eq!(fs::read_to_string(&inherited).unwrap(), tracking);
                assert_eq!(fs::read_to_string(&worktree).unwrap(), tracking);
            }
        }
        #[cfg(unix)]
        {
            let settings = format!("{original}\n[extensions]\n\tworktreeConfig = true\n");
            fs::write(&config, &settings).unwrap();
            let physical = repo.path().join("worktree-config-target");
            fs::rename(&worktree, &physical).unwrap();
            fs::write(&physical, "[core]\n\tfilemode = true\n").unwrap();
            std::os::unix::fs::symlink(&physical, &worktree).unwrap();
            let before = prepare();
            let external_lock = repo.path().join("worktree-config-target.lock");
            fs::write(&external_lock, b"independent writer").unwrap();
            assert_eq!(
                set_tracking(&ctx, &before, Some("origin/topic"))
                    .unwrap_err()
                    .code(),
                codes::git::FS_ERROR,
            );
            assert_eq!(fs::read_to_string(&config).unwrap(), settings);
            assert_eq!(fs::read(&external_lock).unwrap(), b"independent writer");
            fs::remove_file(external_lock).unwrap();
            set_tracking(&ctx, &before, Some("origin/topic")).unwrap();
            assert_eq!(prepare().current_upstream(), Some("origin/topic"));
            fs::remove_file(&worktree).unwrap();
            std::os::unix::fs::symlink(&config, &worktree).unwrap();
            set_tracking(&ctx, &prepare(), None).unwrap();
            assert_eq!(prepare().current_upstream(), None);
            assert_eq!(fs::read_link(&worktree).unwrap(), config);
            assert_eq!(
                fs::read_to_string(physical).unwrap(),
                "[core]\n\tfilemode = true\n"
            );
        }
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn dirty_checkout_revalidates_contents_and_keeps_ignored_siblings() {
        use crate::application::branch_checkout::{
            checkout_dirty, prepare_checkout, CheckoutChoice, CheckoutPreparation, CheckoutStash,
        };
        use crate::domain::branch::BranchKind;
        let (path, repo) = build_linear_repo(2);
        repo.config()
            .unwrap()
            .set_bool("core.ignorecase", true)
            .unwrap();
        let mut repo = git2::Repository::open(&path).unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let head = repo.refname_to_id("HEAD").unwrap();
        let prior = repo.find_commit(head).unwrap().parent_id(0).unwrap();
        repo.reference("refs/heads/same", head, false, "fixture")
            .unwrap();
        repo.reference("refs/heads/older", prior, false, "fixture")
            .unwrap();
        fs::write(path.join("other-stash.txt"), "independent change\n").unwrap();
        let other_stash =
            crate::infrastructure::git::stash::save_stash(&mut repo, Some("unrelated"), true)
                .unwrap();
        fs::write(
            repo.path().join("info/exclude"),
            "mixed/secret.key\nmixed/nested/\n",
        )
        .unwrap();
        fs::create_dir_all(path.join("mixed/nested")).unwrap();
        let nested = git2::Repository::init(path.join("mixed/nested")).unwrap();
        fs::write(path.join("mixed/nested/data"), "nested private data").unwrap();
        fs::write(path.join("mixed/secret.key"), "private bytes").unwrap();
        fs::write(path.join("mixed/public"), "public bytes").unwrap();
        fs::write(path.join("file0.txt"), "staged A\n").unwrap();
        stage_paths_for_checkout_fixture(&repo, "file0.txt");
        fs::write(path.join("file1.txt"), "worktree A\n").unwrap();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Dirty checkout".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let plan = |name| match prepare_checkout(
            &ctx,
            &workspace.id,
            &selected.id,
            BranchKind::Local,
            name,
        )
        .unwrap()
        {
            CheckoutPreparation::Ready(plan) => plan,
            other => panic!("dirty checkout should prepare: {other:?}"),
        };
        let old = plan("same");
        assert_eq!(old.change_count(), 3);
        fs::write(path.join("file1.txt"), "worktree B\n").unwrap();
        assert_eq!(
            checkout_dirty(&ctx, &old, CheckoutChoice::Discard, "backup")
                .unwrap_err()
                .code(),
            codes::git::CHECKOUT_CHANGED,
        );
        fs::write(path.join("file0.txt"), "staged B\n").unwrap();
        stage_paths_for_checkout_fixture(&repo, "file0.txt");
        fs::write(path.join("file1.txt"), "worktree A\n").unwrap();
        assert_eq!(
            checkout_dirty(&ctx, &old, CheckoutChoice::StashAndSwitch, "backup")
                .unwrap_err()
                .code(),
            codes::git::CHECKOUT_CHANGED,
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
        assert_eq!(
            crate::infrastructure::git::stash::list_stashes(&mut repo)
                .unwrap()
                .len(),
            1
        );
        let result = checkout_dirty(
            &ctx,
            &plan("same"),
            CheckoutChoice::StashAndSwitch,
            "backup",
        )
        .unwrap();
        assert!(
            matches!(result.stash, CheckoutStash::Reapplied),
            "{result:?}"
        );
        assert_eq!(repo.head().unwrap().name().unwrap(), "refs/heads/same");
        assert_eq!(
            fs::read_to_string(path.join("file0.txt")).unwrap(),
            "staged B\n"
        );
        assert_eq!(
            fs::read_to_string(path.join("file1.txt")).unwrap(),
            "worktree A\n"
        );
        assert_eq!(
            fs::read_to_string(path.join("mixed/public")).unwrap(),
            "public bytes"
        );
        let copy = crate::infrastructure::git::working_copy::status(&repo, &selected.id).unwrap();
        assert_eq!(copy.files.len(), 3);
        assert!(copy.files.iter().all(|file| !file.staged));
        let result =
            checkout_dirty(&ctx, &plan("older"), CheckoutChoice::Discard, "backup").unwrap();
        assert!(
            matches!(result.stash, CheckoutStash::Discarded),
            "{result:?}"
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), prior);
        assert!(!path.join("mixed/public").exists());
        assert!(!path.join("file1.txt").exists());
        assert_eq!(
            fs::read_to_string(path.join("mixed/secret.key")).unwrap(),
            "private bytes"
        );
        assert_eq!(
            fs::read_to_string(path.join("mixed/nested/data")).unwrap(),
            "nested private data"
        );
        let stashes = crate::infrastructure::git::stash::list_stashes(&mut repo).unwrap();
        assert_eq!(stashes.len(), 1);
        assert_eq!(stashes[0].oid, other_stash);
        crate::infrastructure::git::worktree_guard::ensure_clean(&repo).unwrap();
        drop((repo, nested));
        let _ = fs::remove_dir_all(path);
    }

    fn stage_paths_for_checkout_fixture(repo: &git2::Repository, path: &str) {
        let mut index = repo.index().unwrap();
        index.add_path(std::path::Path::new(path)).unwrap();
        index.write().unwrap();
    }

    #[test]
    fn dirty_checkout_protects_index_hidden_files_and_discards_renames() {
        use crate::application::branch_checkout::{
            checkout_dirty, prepare_checkout, CheckoutChoice, CheckoutPreparation, CheckoutStash,
        };
        use crate::domain::branch::BranchKind;
        let (path, repo) = build_linear_repo(2);
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let head = repo.refname_to_id("HEAD").unwrap();
        repo.reference("refs/heads/same", head, false, "fixture")
            .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Hidden changes".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let plan =
            || match prepare_checkout(&ctx, &workspace.id, &selected.id, BranchKind::Local, "same")
                .unwrap()
            {
                CheckoutPreparation::Ready(plan) => plan,
                other => panic!("dirty checkout should prepare: {other:?}"),
            };

        let hidden = std::path::Path::new("file0.txt");
        let worktree_file = path.join(hidden);
        let mut index = repo.index().unwrap();
        let mut original = index.get_path(hidden, 0).unwrap();
        let saved_flags = (original.flags, original.flags_extended);
        fs::write(&worktree_file, b"private content").unwrap();
        fs::write(path.join("untracked"), b"other file").unwrap();
        fs::write(repo.path().join("info/exclude"), "file0.txt\n").unwrap();
        index.remove_path(hidden).unwrap();
        index.write().unwrap();
        let protected = |plan| {
            let error =
                checkout_dirty(&ctx, &plan, CheckoutChoice::Discard, "saved changes").unwrap_err();
            assert_eq!(error.code(), codes::git::CHECKOUT_PROTECTED_PATH);
            assert_eq!(fs::read(&worktree_file).unwrap(), b"private content");
            assert!(repo.find_reference("refs/stash").is_err());
        };
        protected(*plan());
        let assume_valid = git2::IndexEntryFlag::VALID.bits();
        let extended = git2::IndexEntryFlag::EXTENDED.bits();
        let skip_worktree = git2::IndexEntryExtendedFlag::SKIP_WORKTREE.bits();
        for (flags, flags_extended) in [(assume_valid, 0), (extended, skip_worktree)] {
            original.flags = saved_flags.0 | flags;
            original.flags_extended = saved_flags.1 | flags_extended;
            index.add(&original).unwrap();
            index.write().unwrap();
            protected(*plan());
        }
        (original.flags, original.flags_extended) = saved_flags;
        index.add(&original).unwrap();
        index.write().unwrap();
        assert_eq!(repo.head().unwrap().target(), Some(head));

        fs::rename(path.join("file1.txt"), path.join("renamed")).unwrap();
        fs::write(path.join("added"), b"staged content").unwrap();
        stage_paths_for_checkout_fixture(&repo, "added");
        fs::remove_file(path.join("added")).unwrap();
        let outcome =
            checkout_dirty(&ctx, &plan(), CheckoutChoice::Discard, "saved changes").unwrap();
        assert!(
            matches!(outcome.stash, CheckoutStash::Discarded),
            "{outcome:?}"
        );
        assert!(!path.join("renamed").exists());
        assert_eq!(repo.head().unwrap().name().unwrap(), "refs/heads/same");
        crate::infrastructure::git::worktree_guard::ensure_clean(&repo).unwrap();
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn dirty_checkout_refuses_to_replace_a_directory_with_ignored_files() {
        use crate::application::branch_checkout::{
            checkout_dirty, prepare_checkout, CheckoutChoice, CheckoutPreparation,
        };
        use crate::domain::branch::BranchKind;
        use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};
        let (path, repo) = build_linear_repo(1);
        let base = repo.refname_to_id("HEAD").unwrap();
        let tree = write_and_stage(&repo, "mixed", "destination file\n");
        let dest = make_commit(
            &repo,
            &git2::Signature::now("Test", "test@local").unwrap(),
            "Replace directory",
            tree,
            &[base],
        );
        repo.reference("refs/heads/destination", dest, false, "fixture")
            .unwrap();
        repo.reset(
            &repo.find_object(base, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();
        fs::write(repo.path().join("info/exclude"), "mixed/secret.key\n").unwrap();
        fs::create_dir(path.join("mixed")).unwrap();
        fs::write(path.join("mixed/public"), b"untracked draft").unwrap();
        fs::write(path.join("mixed/secret.key"), b"ignored data").unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Protected checkout".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let CheckoutPreparation::Ready(plan) = prepare_checkout(
            &ctx,
            &workspace.id,
            &selected.id,
            BranchKind::Local,
            "destination",
        )
        .unwrap() else {
            panic!("dirty checkout should prepare");
        };
        let outcome = checkout_dirty(&ctx, &plan, CheckoutChoice::Discard, "saved changes");
        assert!(
            matches!(outcome, Err(error) if error.code() == codes::git::CHECKOUT_PROTECTED_PATH)
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
        assert!(repo.find_reference("refs/stash").is_err());
        assert_eq!(
            fs::read(path.join("mixed/public")).unwrap(),
            b"untracked draft"
        );
        assert_eq!(
            fs::read(path.join("mixed/secret.key")).unwrap(),
            b"ignored data"
        );
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn dirty_checkout_keeps_the_stash_on_restore_conflict() {
        use crate::application::branch_checkout::{
            checkout_dirty, prepare_checkout, CheckoutChoice, CheckoutPreparation, CheckoutStash,
        };
        use crate::domain::branch::BranchKind;
        use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};
        let (path, mut repo) = build_linear_repo(1);
        let base = repo.refname_to_id("HEAD").unwrap();
        let tree = write_and_stage(&repo, "file0.txt", "destination version\n");
        let dest = make_commit(
            &repo,
            &git2::Signature::now("Test", "test@local").unwrap(),
            "Destination",
            tree,
            &[base],
        );
        repo.reference("refs/heads/destination", dest, false, "fixture")
            .unwrap();
        repo.reset(
            &repo.find_object(base, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();
        fs::write(path.join("file0.txt"), "local version\n").unwrap();
        stage_paths_for_checkout_fixture(&repo, "file0.txt");
        fs::write(path.join("note.txt"), "local untracked\n").unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Conflicted checkout".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let CheckoutPreparation::Ready(plan) = prepare_checkout(
            &ctx,
            &workspace.id,
            &selected.id,
            BranchKind::Local,
            "destination",
        )
        .unwrap() else {
            panic!("dirty checkout should prepare");
        };
        let result = checkout_dirty(
            &ctx,
            &plan,
            CheckoutChoice::StashAndSwitch,
            "original changes",
        )
        .unwrap();
        assert!(
            matches!(result.stash, CheckoutStash::Kept(error) if error.code() == codes::git::STASH_APPLY_CONFLICTS)
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), dest);
        let mut index = repo.index().unwrap();
        index.read(true).unwrap();
        assert!(index.has_conflicts());
        let stash = crate::infrastructure::git::stash::list_stashes(&mut repo).unwrap();
        assert_eq!(stash.len(), 1);
        let backup = repo
            .find_commit(git2::Oid::from_str(&stash[0].oid).unwrap())
            .unwrap();
        assert_eq!(backup.parent_count(), 3);
        assert_eq!(backup.parent_id(0).unwrap(), base);
        let original = backup
            .tree()
            .unwrap()
            .get_path(std::path::Path::new("file0.txt"))
            .unwrap();
        assert_eq!(
            repo.find_blob(original.id()).unwrap().content(),
            b"local version\n"
        );
        drop(backup);
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_revert_preserves_authorship_and_creates_an_empty_repeat_commit() {
        use crate::application::branch_checkout::commit_rewrite::{
            prepare_revert, rewrite_prepared,
        };

        let (path, repo) = build_linear_repo(2);
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let source = repo.refname_to_id("HEAD").unwrap();
        let previous_tree = repo
            .find_commit(source)
            .unwrap()
            .parent(0)
            .unwrap()
            .tree_id();
        let mut config = repo.config().unwrap();
        config.set_str("user.name", "Fixture Reverter").unwrap();
        config
            .set_str("user.email", "reverter@example.invalid")
            .unwrap();
        repo.reference("refs/heads/keep", source, false, "fixture")
            .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Prepared Revert".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare = || prepare_revert(&ctx, &workspace.id, &selected.id, &source.to_string());

        let first: git2::Oid = rewrite_prepared(&ctx, &prepare().unwrap())
            .unwrap()
            .parse()
            .unwrap();
        let commit = repo.find_commit(first).unwrap();
        assert_eq!(commit.tree_id(), previous_tree);
        assert_eq!(commit.parent_id(0).unwrap(), source);
        assert_eq!(commit.author().name().unwrap(), "Fixture Reverter");
        assert_eq!(commit.author().email().unwrap(), "reverter@example.invalid");
        assert_eq!(
            commit.committer().name().unwrap(),
            commit.author().name().unwrap()
        );
        assert_eq!(
            commit.message().unwrap().trim_end(),
            format!("Revert \"commit 1\"\n\nThis reverts commit {source}.")
        );
        assert!(!path.join("file1.txt").exists());
        let log = repo.reflog("HEAD").unwrap();
        assert_eq!(
            log.get(0).unwrap().message().unwrap(),
            Some("commit: Revert \"commit 1\"")
        );
        let index = fs::read(repo.path().join("index")).unwrap();
        let repeat: git2::Oid = rewrite_prepared(&ctx, &prepare().unwrap())
            .unwrap()
            .parse()
            .unwrap();
        let repeated = repo.find_commit(repeat).unwrap();
        assert_eq!(repeated.parent_id(0).unwrap(), first);
        assert_eq!(repeated.tree_id(), previous_tree);
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), repeat);

        repo.set_head_detached(source).unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let detached: git2::Oid = rewrite_prepared(&ctx, &prepare().unwrap())
            .unwrap()
            .parse()
            .unwrap();
        assert!(repo.head_detached().unwrap());
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), detached);
        assert_eq!(
            repo.find_commit(detached).unwrap().parent_id(0).unwrap(),
            source
        );
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), repeat);
        assert_eq!(repo.refname_to_id("refs/heads/keep").unwrap(), source);
        assert!(repo.statuses(None).unwrap().is_empty());
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        drop((commit, repeated, log, config));
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_revert_keeps_git_state_on_conflict_and_checks_the_confirmed_head() {
        use crate::application::branch_checkout::commit_rewrite::{
            prepare_revert, rewrite_prepared,
        };
        use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};

        let (path, repo) = build_linear_repo(2);
        let source = repo.refname_to_id("HEAD").unwrap();
        let root = repo.find_commit(source).unwrap().parent_id(0).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Revert rejection".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare = |oid: git2::Oid| {
            prepare_revert(&ctx, &workspace.id, &selected.id, &oid.to_string()).unwrap()
        };
        let stale = prepare(source);
        let sig = git2::Signature::now("Fixture Editor", "editor@example.invalid").unwrap();
        let edited = b"Newer content to keep\n";
        let tree = write_and_stage(&repo, "file1.txt", std::str::from_utf8(edited).unwrap());
        let tip = make_commit(
            &repo,
            &sig,
            "Edit file before reverting its addition",
            tree,
            &[source],
        );
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        assert_eq!(
            rewrite_prepared(&ctx, &stale).unwrap_err().code(),
            codes::git::REVERT_TARGET_CHANGED
        );
        let tree = repo.find_tree(tree).unwrap();
        let merge = repo
            .commit(
                None,
                &sig,
                &sig,
                "Two parents",
                &tree,
                &[
                    &repo.find_commit(tip).unwrap(),
                    &repo.find_commit(root).unwrap(),
                ],
            )
            .unwrap();
        let index = fs::read(repo.path().join("index")).unwrap();
        for (oid, code, message) in [
            (source, codes::git::REVERT_CONFLICTS, "file1.txt"),
            (root, codes::git::GIT_ERROR, "parent 0"),
            (
                merge,
                codes::git::REVERT_MERGE_COMMIT,
                "explicit reverse merge",
            ),
        ] {
            let error = rewrite_prepared(&ctx, &prepare(oid)).unwrap_err();
            assert_eq!(error.code(), code);
            assert!(error.to_string().contains(message), "{error}");
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), tip);
            assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
            assert_eq!(fs::read(path.join("file1.txt")).unwrap(), edited);
            assert_eq!(repo.state(), git2::RepositoryState::Clean);
            assert!(repo.statuses(None).unwrap().is_empty());
        }
        fs::write(path.join("file0.txt"), b"Existing staged change\n").unwrap();
        stage_paths_for_checkout_fixture(&repo, "file0.txt");
        let dirty_index = fs::read(repo.path().join("index")).unwrap();
        assert_eq!(
            rewrite_prepared(&ctx, &prepare(source)).unwrap_err().code(),
            codes::git::DIRTY_WORKTREE
        );
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), dirty_index);
        assert_eq!(
            fs::read(path.join("file0.txt")).unwrap(),
            b"Existing staged change\n"
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), tip);
        drop((stale, tree));
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    fn cherry_pick_fixture() -> (std::path::PathBuf, git2::Repository, git2::Oid, git2::Oid) {
        let (path, repo) = build_linear_repo(2);
        let source = repo.refname_to_id("HEAD").unwrap();
        let base = repo.find_commit(source).unwrap().parent_id(0).unwrap();
        repo.reference("refs/heads/pick-source", source, false, "fixture")
            .unwrap();
        repo.reset(
            &repo.find_object(base, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();
        (path, repo, source, base)
    }

    #[test]
    fn interactive_rebase_plan_is_bound_to_the_selected_repo_and_both_ref_chains() {
        use crate::application::branch_checkout::rebase::prepare_interactive_rebase;
        use crate::infrastructure::git::test_helpers::build_linear_repo;

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Interactive rebase plan".into()).unwrap();
        let (path, repo) = build_linear_repo(3);
        let (other_path, other) = build_linear_repo(1);
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let other_ref = add_local_repo(
            &ctx,
            workspace.id.clone(),
            other_path.to_string_lossy().into(),
        )
        .unwrap();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let parent = head.parent(0).unwrap();
        let base = parent.parent_id(0).unwrap();
        for branch in ["refs/heads/base", "refs/heads/same-base"] {
            repo.reference(branch, base, false, "fixture").unwrap();
        }
        repo.reference_symbolic("refs/heads/upstream", "refs/heads/base", false, "fixture")
            .unwrap();
        other
            .reference(
                "refs/heads/upstream",
                other.refname_to_id("HEAD").unwrap(),
                false,
                "fixture",
            )
            .unwrap();
        let mut index = repo.index().unwrap();
        index.read_tree(&head.tree().unwrap()).unwrap();
        index.write().unwrap();
        drop(index);
        let original_index = fs::read(repo.path().join("index")).unwrap();
        set_active_repo(&ctx, workspace.id.clone(), Some(other_ref.id)).unwrap();

        let plan =
            prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "upstream").unwrap();
        let todo_ids: Vec<_> = plan.todos().iter().map(|todo| todo.oid.as_str()).collect();
        assert_eq!(todo_ids, [parent.id().to_string(), head.id().to_string()]);
        plan.recheck(&ctx).unwrap();

        let mut reordered = plan.todos().to_vec();
        reordered.swap(0, 1);
        let result = plan.calculate(&ctx, &reordered).unwrap();
        let crate::infrastructure::git::interactive_rebase::RebaseReplay::Complete { tip } = result
        else {
            panic!("prepared rebase did not finish computing");
        };
        assert_eq!(repo.find_commit(tip).unwrap().message(), parent.message());
        assert_eq!(repo.find_commit(tip).unwrap().tree_id(), head.tree_id());
        reordered[0] = reordered[1].clone();
        assert_eq!(
            plan.calculate(&ctx, &reordered).unwrap_err().code(),
            codes::git::IREBASE_TODOS_CHANGED
        );

        let shallow_file = repo.path().join("shallow");
        fs::write(&shallow_file, format!("{}\n", head.id())).unwrap();
        assert_eq!(
            plan.recheck(&ctx).unwrap_err().code(),
            codes::git::IREBASE_TARGET_CHANGED
        );
        let shallow =
            prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "upstream").unwrap();
        assert_eq!(shallow.todos().len(), 1);
        fs::remove_file(shallow_file).unwrap();
        assert_eq!(
            shallow.recheck(&ctx).unwrap_err().code(),
            codes::git::IREBASE_TARGET_CHANGED
        );
        plan.recheck(&ctx).unwrap();
        drop(shallow);

        repo.reference_symbolic(
            "refs/heads/upstream",
            "refs/heads/same-base",
            true,
            "external change",
        )
        .unwrap();
        assert_eq!(
            plan.recheck(&ctx).unwrap_err().code(),
            codes::git::IREBASE_TARGET_CHANGED
        );
        repo.reference_symbolic(
            "refs/heads/upstream",
            "refs/heads/base",
            true,
            "restore fixture",
        )
        .unwrap();
        plan.recheck(&ctx).unwrap();

        let signature = repo.signature().unwrap();
        repo.tag(
            "tagged-base",
            &repo.find_object(base, None).unwrap(),
            &signature,
            "base",
            false,
        )
        .unwrap();
        repo.reference_symbolic(
            "refs/heads/tag-alias",
            "refs/tags/tagged-base",
            false,
            "fixture",
        )
        .unwrap();
        let tagged =
            prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "tag-alias").unwrap();
        assert_eq!(
            tagged
                .todos()
                .iter()
                .map(|todo| todo.oid.as_str())
                .collect::<Vec<_>>(),
            todo_ids
        );
        drop(tagged);

        repo.reference("refs/heads/same-head", head.id(), false, "fixture")
            .unwrap();
        repo.set_head("refs/heads/same-head").unwrap();
        assert_eq!(
            plan.recheck(&ctx).unwrap_err().code(),
            codes::git::IREBASE_TARGET_CHANGED
        );
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), head.id());
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), original_index);
        assert_eq!(
            other.refname_to_id("HEAD").unwrap(),
            other.refname_to_id("refs/heads/upstream").unwrap()
        );
        assert!(!repo.path().join("gitwave-interactive-rebase.json").exists());

        drop((plan, parent, head));
        drop((repo, other));
        fs::remove_dir_all(path).unwrap();
        fs::remove_dir_all(other_path).unwrap();
    }

    #[test]
    fn prepared_merge_reads_the_selected_repository_and_binds_the_preview() {
        use crate::{
            application::branch_checkout::merge::prepare_merge,
            infrastructure::git::test_helpers::{make_commit, write_and_stage},
        };

        let (path, repo, incoming, base) = cherry_pick_fixture();
        let (other_path, other, _, _) = cherry_pick_fixture();
        let tree = write_and_stage(&repo, "file1.txt", "local change\n");
        let local = make_commit(
            &repo,
            &repo.signature().unwrap(),
            "Local change",
            tree,
            &[base],
        );
        repo.reset(
            &repo.find_object(local, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Merge preview".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let other_selection = add_local_repo(
            &ctx,
            workspace.id.clone(),
            other_path.to_string_lossy().into(),
        )
        .unwrap();
        set_active_repo(&ctx, workspace.id.clone(), Some(other_selection.id)).unwrap();

        let index = repo.path().join("index");
        let reflog = repo.path().join("logs/HEAD");
        let preimage = (fs::read(&index).unwrap(), fs::read(&reflog).unwrap());
        let plan = prepare_merge(
            &ctx,
            &workspace.id,
            &selected.id,
            ("main", &local.to_string()),
            ("pick-source", &incoming.to_string()),
        )
        .unwrap();
        let preview = plan.preview();
        assert_eq!(preview.conflicts, ["file1.txt"]);
        assert!(!preview.fast_forward && !preview.up_to_date);
        plan.verify(&ctx).unwrap();
        assert_eq!(fs::read(&index).unwrap(), preimage.0);
        assert_eq!(fs::read(&reflog).unwrap(), preimage.1);
        assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"local change\n");
        assert!(!repo.path().join("MERGE_HEAD").exists());
        assert_eq!(repo.state(), git2::RepositoryState::Clean);

        repo.reference("refs/heads/pick-source", base, true, "incoming changed")
            .unwrap();
        assert_eq!(
            plan.verify(&ctx).unwrap_err().code(),
            codes::git::MERGE_TARGET_CHANGED
        );
        repo.reference(
            "refs/heads/pick-source",
            incoming,
            true,
            "incoming restored",
        )
        .unwrap();
        repo.reference("refs/heads/another", local, false, "same tip")
            .unwrap();
        repo.set_head("refs/heads/another").unwrap();
        assert_eq!(
            plan.verify(&ctx).unwrap_err().code(),
            codes::git::MERGE_TARGET_CHANGED
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), local);

        drop((plan, repo, other));
        fs::remove_dir_all(path).unwrap();
        fs::remove_dir_all(other_path).unwrap();
    }

    #[test]
    fn prepared_merge_publishes_fixed_commits_or_standard_conflict_state() {
        use crate::{
            application::branch_checkout::merge::prepare_merge,
            infrastructure::git::{
                merge::MergeKind,
                test_helpers::{make_commit, write_and_stage},
            },
        };

        for (topic, no_ff, expected) in [
            (None, false, MergeKind::FastForward),
            (None, true, MergeKind::ThreeWay),
            (Some("topic.txt"), false, MergeKind::ThreeWay),
            (Some("file1.txt"), false, MergeKind::ThreeWay),
        ] {
            let (path, repo, incoming, base) = cherry_pick_fixture();
            let head = if let Some(file) = topic {
                let tree = write_and_stage(&repo, file, "local change\n");
                let local = make_commit(
                    &repo,
                    &repo.signature().unwrap(),
                    "Local change",
                    tree,
                    &[base],
                );
                repo.reset(
                    &repo.find_object(local, None).unwrap(),
                    git2::ResetType::Hard,
                    None,
                )
                .unwrap();
                local
            } else {
                base
            };
            let ctx = fresh_ctx();
            let workspace = create_workspace(&ctx, "Publish clean merge".into()).unwrap();
            let selected =
                add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
            let prepare = |current: git2::Oid| {
                prepare_merge(
                    &ctx,
                    &workspace.id,
                    &selected.id,
                    ("main", &current.to_string()),
                    ("pick-source", &incoming.to_string()),
                )
                .unwrap()
            };
            let plan = prepare(head);

            let orig_head = repo.path().join("ORIG_HEAD");
            let index = repo.path().join("index");
            let head_log = repo.path().join("logs/HEAD");
            let old_original = format!("{incoming}\n").into_bytes();
            fs::write(&orig_head, &old_original).unwrap();
            let before = (fs::read(&index).unwrap(), fs::read(&head_log).unwrap());
            let dirty = path.join("untracked.txt");
            fs::write(&dirty, b"keep me\n").unwrap();
            assert_eq!(
                plan.execute_clean(&ctx, no_ff).unwrap_err().code(),
                codes::git::DIRTY_WORKTREE
            );
            assert_eq!(fs::read(&dirty).unwrap(), b"keep me\n");
            fs::remove_file(&dirty).unwrap();

            let original_head_lock = repo.path().join("ORIG_HEAD.lock");
            if topic == Some("topic.txt") {
                fs::write(&original_head_lock, b"another Git command").unwrap();
                assert!(plan.execute_clean(&ctx, no_ff).is_err());
                assert_eq!(
                    fs::read(&original_head_lock).unwrap(),
                    b"another Git command"
                );
                assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
                assert_eq!(fs::read(&index).unwrap(), before.0);
                assert_eq!(fs::read(&orig_head).unwrap(), old_original);
                fs::remove_file(&original_head_lock).unwrap();
            }

            let result = plan.execute_clean(&ctx, no_ff).unwrap();
            assert_eq!(result.kind, expected);
            let current = repo.head().unwrap().peel_to_commit().unwrap();
            assert_eq!(current.id().to_string(), result.new_head);
            if topic == Some("file1.txt") {
                assert_eq!(result.conflicts, ["file1.txt"]);
                assert_eq!(current.id(), head);
                assert_eq!(fs::read(&index).unwrap(), before.0);
                assert_eq!(fs::read(&head_log).unwrap(), before.1);
                assert_eq!(fs::read(&orig_head).unwrap(), old_original);
                assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"local change\n");

                let lock = repo.path().join("MERGE_HEAD.lock");
                fs::write(&lock, b"another Git command").unwrap();
                assert!(plan.execute(&ctx, no_ff).is_err());
                assert_eq!(fs::read(&lock).unwrap(), b"another Git command");
                assert_eq!(fs::read(&index).unwrap(), before.0);
                assert_eq!(fs::read(&orig_head).unwrap(), old_original);
                assert!(!repo.path().join("MERGE_HEAD").exists());
                assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"local change\n");
                fs::remove_file(lock).unwrap();

                let pending = plan.execute(&ctx, no_ff).unwrap();
                assert_eq!(pending.conflicts, ["file1.txt"]);
                assert_eq!(pending.new_head, head.to_string());
                assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
                assert_eq!(repo.state(), git2::RepositoryState::Merge);
                assert_eq!(fs::read(&head_log).unwrap(), before.1);
                assert_eq!(
                    fs::read(&orig_head).unwrap(),
                    format!("{head}\n").as_bytes()
                );
                assert_eq!(
                    fs::read(repo.path().join("MERGE_HEAD")).unwrap(),
                    format!("{incoming}\n").as_bytes(),
                );
                assert_eq!(fs::read(repo.path().join("MERGE_MODE")).unwrap(), b"no-ff");
                assert_eq!(
                    fs::read(repo.path().join("MERGE_MSG")).unwrap(),
                    b"Merge branch \"pick-source\"\n",
                );
                assert_eq!(
                    fs::read(path.join("file1.txt")).unwrap(),
                    format!("<<<<<<< HEAD\nlocal change\n=======\nv1\n>>>>>>> {incoming}\n")
                        .as_bytes(),
                );
                let mut staged = repo.index().unwrap();
                staged.read(true).unwrap();
                let conflict = staged
                    .conflict_get(std::path::Path::new("file1.txt"))
                    .unwrap();
                assert!(conflict.ancestor.is_none());
                assert_eq!(
                    repo.find_blob(conflict.our.unwrap().id).unwrap().content(),
                    b"local change\n",
                );
                assert_eq!(
                    repo.find_blob(conflict.their.unwrap().id)
                        .unwrap()
                        .content(),
                    b"v1\n",
                );
                drop(staged);
                crate::infrastructure::git::conflict::abort_merge_preserving_worktree(&repo)
                    .unwrap();
                assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
                assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"local change\n");
            } else {
                assert!(result.conflicts.is_empty());
                assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"v1\n");
                let reflog = repo.reflog("HEAD").unwrap();
                let entry = reflog.get(0).unwrap();
                let message = entry.message().unwrap();
                if expected == MergeKind::FastForward {
                    assert_eq!(current.id(), incoming);
                    assert_eq!(fs::read(&orig_head).unwrap(), old_original);
                    assert_eq!(message, Some("gitwave: merge"));
                } else {
                    assert_eq!(current.parent_count(), 2);
                    assert_eq!(current.parent_id(0).unwrap(), head);
                    assert_eq!(current.parent_id(1).unwrap(), incoming);
                    assert_eq!(
                        current.summary().unwrap(),
                        Some("Merge branch \"pick-source\"")
                    );
                    assert_eq!(
                        message,
                        Some("commit (merge): Merge branch \"pick-source\"")
                    );
                    if topic.is_some() {
                        assert_eq!(fs::read(path.join("topic.txt")).unwrap(), b"local change\n");
                        assert_eq!(
                            fs::read(&orig_head).unwrap(),
                            format!("{head}\n").as_bytes()
                        );
                    } else {
                        assert_eq!(
                            current.tree_id(),
                            repo.find_commit(incoming).unwrap().tree_id()
                        );
                        assert_eq!(fs::read(&orig_head).unwrap(), old_original);
                    }
                }
                fs::write(&dirty, b"still untracked").unwrap();
                let shallow_lock = repo.path().join("shallow.lock");
                fs::write(&shallow_lock, b"unrelated fetch").unwrap();
                let log = fs::read(&head_log).unwrap();
                assert_eq!(
                    prepare(current.id())
                        .execute_clean(&ctx, true)
                        .unwrap()
                        .kind,
                    MergeKind::AlreadyUpToDate
                );
                assert_eq!(log, fs::read(&head_log).unwrap());
                assert_eq!(fs::read(&shallow_lock).unwrap(), b"unrelated fetch");
                assert_eq!(fs::read(&dirty).unwrap(), b"still untracked");
                fs::remove_file(&shallow_lock).unwrap();
                fs::remove_file(&dirty).unwrap();
            }
            assert!(!original_head_lock.exists());
            assert_eq!(
                repo.refname_to_id("refs/heads/pick-source").unwrap(),
                incoming
            );
            assert_eq!(repo.state(), git2::RepositoryState::Clean);
            assert!(repo.statuses(None).unwrap().is_empty());
            drop(current);
            drop(repo);
            fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn prepared_modify_delete_merge_preserves_unchanged_conflict_file_bytes() {
        use crate::{
            application::branch_checkout::merge::prepare_merge,
            infrastructure::git::test_helpers::{make_commit, write_and_stage},
        };
        let (path, repo) = build_linear_repo(1);
        let initial = repo.refname_to_id("HEAD").unwrap();
        let sig = repo.signature().unwrap();
        let attributes = write_and_stage(&repo, ".gitattributes", "*.win text eol=crlf\n");
        let base = make_commit(
            &repo,
            &sig,
            "Set checkout attributes",
            attributes,
            &[initial],
        );
        let base = repo.find_commit(base).unwrap();
        let canonical = repo.blob(b"incoming text\n").unwrap();
        let incoming_tree = {
            let mut builder = repo.treebuilder(Some(&base.tree().unwrap())).unwrap();
            builder.remove("file0.txt").unwrap();
            builder.insert("library", base.id(), 0o160000).unwrap();
            builder.insert("incoming.win", canonical, 0o100644).unwrap();
            repo.find_tree(builder.write().unwrap()).unwrap()
        };
        let incoming = repo
            .commit(
                None,
                &sig,
                &sig,
                "Delete file0 and add a gitlink",
                &incoming_tree,
                &[&base],
            )
            .unwrap();
        repo.reference("refs/heads/incoming", incoming, false, "fixture")
            .unwrap();
        let tree = write_and_stage(&repo, "file0.txt", "local text\n");
        let head = make_commit(&repo, &sig, "Edit file0", tree, &[base.id()]);
        let file = path.join("file0.txt");
        repo.config()
            .unwrap()
            .set_bool("core.autocrlf", true)
            .unwrap();
        fs::remove_file(&file).unwrap();
        {
            let view = git2::Repository::open(&path).unwrap();
            view.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
                .unwrap();
            assert_eq!(fs::read(&file).unwrap(), b"local text\r\n");
        }
        repo.config()
            .unwrap()
            .set_str("core.autocrlf", "input")
            .unwrap();
        assert!(git2::Repository::open(&path)
            .unwrap()
            .statuses(None)
            .unwrap()
            .is_empty());

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Modify/delete merge".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let plan = prepare_merge(
            &ctx,
            &workspace.id,
            &selected.id,
            ("main", &head.to_string()),
            ("incoming", &incoming.to_string()),
        )
        .unwrap();
        assert_eq!(plan.preview().conflicts, ["file0.txt"]);
        let result = plan.execute(&ctx, false).unwrap();
        assert_eq!(result.conflicts, ["file0.txt"]);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
        assert_eq!(repo.state(), git2::RepositoryState::Merge);
        assert_eq!(fs::read(&file).unwrap(), b"local text\r\n");
        let mut index = repo.index().unwrap();
        index.read(true).unwrap();
        let conflict = index
            .conflict_get(std::path::Path::new("file0.txt"))
            .unwrap();
        assert!(conflict.ancestor.is_some());
        assert!(conflict.our.is_some());
        assert!(conflict.their.is_none());
        let library = path.join("library");
        assert!(library.is_dir());
        assert!(fs::read_dir(library).unwrap().next().is_none());
        let gitlink = index.get_path(std::path::Path::new("library"), 0).unwrap();
        assert_eq!(gitlink.mode, 0o160000);
        assert_eq!(gitlink.id, base.id());
        assert_eq!(
            fs::read(path.join("incoming.win")).unwrap(),
            b"incoming text\r\n"
        );
        assert_eq!(
            index
                .get_path(std::path::Path::new("incoming.win"), 0)
                .unwrap()
                .id,
            canonical,
        );
        drop((index, incoming_tree, base));
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn prepared_regular_rebase_lands_successes_and_leaves_conflicts_unpublished() {
        use crate::application::branch_checkout::rebase::prepare_rebase;
        use crate::infrastructure::git::{
            rebase::RebaseKind,
            test_helpers::{make_commit, write_and_stage},
        };

        for (topic, expected) in [
            (None, RebaseKind::FastForward),
            (Some("topic.txt"), RebaseKind::Clean),
            (Some("file1.txt"), RebaseKind::Conflicts),
        ] {
            let (path, repo, upstream, base) = cherry_pick_fixture();
            let original = if let Some(file) = topic {
                let sig = repo.signature().unwrap();
                let tree = write_and_stage(&repo, file, "topic contents\n");
                let oid = make_commit(&repo, &sig, "Topic commit", tree, &[base]);
                repo.reset(
                    &repo.find_object(oid, None).unwrap(),
                    git2::ResetType::Hard,
                    None,
                )
                .unwrap();
                oid
            } else {
                base
            };
            let ctx = fresh_ctx();
            let workspace = create_workspace(&ctx, "Prepared regular rebase".into()).unwrap();
            let selected =
                add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
            let prepare = |current: git2::Oid| {
                prepare_rebase(
                    &ctx,
                    &workspace.id,
                    &selected.id,
                    ("main", &current.to_string()),
                    ("pick-source", &upstream.to_string()),
                )
                .unwrap()
            };
            let plan = prepare(original);

            repo.reference("refs/heads/pick-source", base, true, "fixture moved")
                .unwrap();
            assert_eq!(
                plan.execute(&ctx).unwrap_err().code(),
                codes::git::REBASE_TARGET_CHANGED
            );
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
            repo.reference("refs/heads/pick-source", upstream, true, "fixture restored")
                .unwrap();
            let mut lock = repo.transaction().unwrap();
            lock.lock_ref("refs/heads/pick-source").unwrap();
            assert!(plan.execute(&ctx).is_err());
            drop(lock);

            let dirty = path.join("untracked.txt");
            fs::write(&dirty, "keep me\n").unwrap();
            assert_eq!(
                plan.execute(&ctx).unwrap_err().code(),
                codes::usecases::REBASE_DIRTY_WORKTREE
            );
            assert_eq!(fs::read_to_string(&dirty).unwrap(), "keep me\n");
            fs::remove_file(dirty).unwrap();

            let index = repo.path().join("index");
            let log = repo.path().join("logs/HEAD");
            let preimages = (fs::read(&index).unwrap(), fs::read(&log).unwrap());
            let result = plan.execute(&ctx).unwrap();
            assert_eq!(result.kind, expected);
            let head = repo.head().unwrap().peel_to_commit().unwrap();
            match expected {
                RebaseKind::FastForward => assert_eq!(head.id(), upstream),
                RebaseKind::Clean => {
                    assert_eq!(head.parent_id(0).unwrap(), upstream);
                    assert_eq!(head.summary().unwrap(), Some("Topic commit"));
                    assert_eq!(
                        fs::read_to_string(path.join("topic.txt")).unwrap(),
                        "topic contents\n"
                    );
                }
                RebaseKind::Conflicts => {
                    assert_eq!(result.conflicts, ["file1.txt"]);
                    assert_eq!(head.id(), original);
                    assert_eq!(fs::read(&index).unwrap(), preimages.0);
                    assert_eq!(fs::read(&log).unwrap(), preimages.1);
                    assert_eq!(
                        fs::read_to_string(path.join("file1.txt")).unwrap(),
                        "topic contents\n"
                    );
                }
                _ => unreachable!(),
            }
            if expected != RebaseKind::Conflicts {
                let log_before = fs::read(&log).unwrap();
                assert_eq!(
                    prepare(head.id()).execute(&ctx).unwrap().kind,
                    RebaseKind::AlreadyUpToDate
                );
                assert_eq!(fs::read(log).unwrap(), log_before);
                assert_eq!(fs::read_to_string(path.join("file1.txt")).unwrap(), "v1\n");
            }
            assert_eq!(
                repo.refname_to_id("refs/heads/pick-source").unwrap(),
                upstream
            );
            assert!(repo.statuses(None).unwrap().is_empty());
            assert_eq!(repo.state(), git2::RepositoryState::Clean);
            drop(head);
            drop(repo);
            fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn prepared_regular_rebase_binds_symbolic_upstream_and_linked_shallow_boundary() {
        use crate::{
            application::branch_checkout::rebase::prepare_rebase,
            infrastructure::git::{history::list_branches, rebase::RebaseKind},
        };

        let (path, repo, upstream, base) = cherry_pick_fixture();
        let linked_root = tempfile::tempdir().unwrap();
        let linked_path = linked_root.path().join("topic");
        let linked = {
            let branch = repo
                .reference("refs/heads/topic", base, false, "fixture")
                .unwrap();
            let mut options = git2::WorktreeAddOptions::new();
            options.reference(Some(&branch));
            repo.worktree("topic", &linked_path, Some(&options))
                .unwrap()
        };
        let linked_repo = git2::Repository::open_from_worktree(&linked).unwrap();
        let upstream_alias = "refs/heads/upstream";
        repo.reference_symbolic(upstream_alias, "refs/heads/pick-source", false, "fixture")
            .unwrap();
        let displayed = list_branches(&linked_repo)
            .unwrap()
            .into_iter()
            .find(|branch| branch.name == "upstream")
            .unwrap();
        assert_eq!(displayed.last_commit_sha, upstream.to_string());

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Rebase a linked worktree".into()).unwrap();
        let selected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            linked_path.to_string_lossy().into(),
        )
        .unwrap();
        let prepare = |tip: &str| {
            prepare_rebase(
                &ctx,
                &workspace.id,
                &selected.id,
                ("topic", &base.to_string()),
                ("upstream", tip),
            )
        };
        assert_eq!(
            prepare("").unwrap_err().code(),
            codes::git::REBASE_TARGET_CHANGED
        );
        repo.reference_symbolic(upstream_alias, "refs/heads/main", true, "fixture moved")
            .unwrap();
        assert_eq!(
            prepare(&displayed.last_commit_sha).unwrap_err().code(),
            codes::git::REBASE_TARGET_CHANGED
        );
        repo.reference_symbolic(
            upstream_alias,
            "refs/heads/pick-source",
            true,
            "fixture restored",
        )
        .unwrap();
        let plan = prepare(&displayed.last_commit_sha).unwrap();

        let shallow = linked_repo.path().join("shallow");
        fs::write(&shallow, format!("{base}\n")).unwrap();
        assert_eq!(
            plan.execute(&ctx).unwrap_err().code(),
            codes::git::REBASE_TARGET_CHANGED
        );
        assert_eq!(linked_repo.refname_to_id("HEAD").unwrap(), base);
        fs::remove_file(shallow).unwrap();

        let shallow_lock = linked_repo.path().join("shallow.lock");
        fs::write(&shallow_lock, b"concurrent fetch").unwrap();
        assert!(plan.execute(&ctx).is_err());
        assert_eq!(fs::read(&shallow_lock).unwrap(), b"concurrent fetch");
        assert!(!repo.path().join("shallow.lock").exists());
        assert_eq!(linked_repo.refname_to_id("HEAD").unwrap(), base);
        fs::remove_file(&shallow_lock).unwrap();

        assert_eq!(plan.execute(&ctx).unwrap().kind, RebaseKind::FastForward);
        assert_eq!(linked_repo.refname_to_id("HEAD").unwrap(), upstream);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
        assert!(!shallow_lock.exists());
        assert!(!repo.path().join("shallow.lock").exists());
        drop((plan, linked_repo, linked, repo));
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn prepared_interactive_rebase_publishes_to_the_bound_branch() {
        use crate::application::branch_checkout::rebase::prepare_interactive_rebase;
        use crate::infrastructure::git::{
            interactive_rebase::{InteractiveRebaseAction, InteractiveRebaseKind},
            test_helpers::{make_commit, write_and_stage},
        };

        let (path, repo, upstream, base) = cherry_pick_fixture();
        let tree = write_and_stage(&repo, "topic.txt", "topic change\n");
        let topic = make_commit(&repo, &repo.signature().unwrap(), "topic", tree, &[base]);
        repo.reset(
            &repo.find_object(topic, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();
        repo.reference_symbolic(
            "refs/heads/topic-alias",
            "refs/heads/main",
            false,
            "fixture",
        )
        .unwrap();
        repo.reference_symbolic("HEAD", "refs/heads/topic-alias", true, "fixture")
            .unwrap();
        repo.reference_symbolic(
            "refs/heads/upstream",
            "refs/heads/pick-source",
            false,
            "fixture",
        )
        .unwrap();
        let linked_root = tempfile::tempdir().unwrap();
        let linked_path = linked_root.path().join("upstream");
        let upstream_branch = repo.find_reference("refs/heads/pick-source").unwrap();
        let mut options = git2::WorktreeAddOptions::new();
        options.reference(Some(&upstream_branch));
        let linked = repo
            .worktree("upstream", &linked_path, Some(&options))
            .unwrap();
        let linked_repo = git2::Repository::open_from_worktree(&linked).unwrap();
        linked_repo
            .reference_symbolic("HEAD", "refs/heads/upstream", true, "fixture")
            .unwrap();
        let linked_index = fs::read(linked_repo.path().join("index")).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Prepared interactive rebase".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare =
            || prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "upstream").unwrap();
        let plan = prepare();
        let mut todos = plan.todos().to_vec();
        assert_eq!(todos.len(), 1);
        todos[0].action = InteractiveRebaseAction::Reword;
        todos[0].message = Some("reworded topic".into());
        let index = fs::read(repo.path().join("index")).unwrap();
        for name in ["refs/heads/upstream", "refs/heads/pick-source"] {
            let mut lock = repo.transaction().unwrap();
            lock.lock_ref(name).unwrap();
            assert!(plan.execute(&ctx, &todos).is_err());
            assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), topic);
            assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
            assert!(!path.join("file1.txt").exists());
        }

        let executed = plan.execute(&ctx, &todos).unwrap();
        assert_eq!(executed.kind, InteractiveRebaseKind::Clean);
        let tip = repo
            .find_commit(executed.new_head.unwrap().parse().unwrap())
            .unwrap();
        assert_eq!(tip.parent_id(0).unwrap(), upstream);
        assert_eq!(tip.message().unwrap(), "reworded topic");
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), tip.id());
        assert_eq!(
            repo.find_reference("HEAD")
                .unwrap()
                .symbolic_target()
                .unwrap(),
            Some("refs/heads/topic-alias")
        );
        assert_eq!(
            repo.find_reference("refs/heads/topic-alias")
                .unwrap()
                .symbolic_target()
                .unwrap(),
            Some("refs/heads/main")
        );
        assert_eq!(
            repo.find_reference("refs/heads/upstream")
                .unwrap()
                .symbolic_target()
                .unwrap(),
            Some("refs/heads/pick-source")
        );
        assert_eq!(
            repo.refname_to_id("refs/heads/pick-source").unwrap(),
            upstream
        );
        assert_eq!(linked_repo.refname_to_id("HEAD").unwrap(), upstream);
        assert_eq!(
            fs::read(linked_repo.path().join("index")).unwrap(),
            linked_index
        );
        assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"v1\n");
        assert_eq!(fs::read(path.join("topic.txt")).unwrap(), b"topic change\n");
        assert!(repo.statuses(None).unwrap().is_empty());
        for name in ["HEAD", "refs/heads/main"] {
            let log = repo.reflog(name).unwrap();
            let entry = log.get(0).unwrap();
            assert_eq!((entry.id_old(), entry.id_new()), (topic, tip.id()));
            assert_eq!(entry.message().unwrap(), Some("commit: reworded topic"));
        }
        assert_eq!(
            plan.execute(&ctx, &todos).unwrap_err().code(),
            codes::git::IREBASE_TARGET_CHANGED
        );

        let drop_plan = prepare();
        let mut dropped = drop_plan.todos().to_vec();
        assert_eq!(dropped.len(), 1);
        dropped[0].action = InteractiveRebaseAction::Drop;
        let executed = drop_plan.execute(&ctx, &dropped).unwrap();
        assert_eq!(executed.kind, InteractiveRebaseKind::Clean);
        assert_eq!(executed.new_head, Some(upstream.to_string()));
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), upstream);
        assert!(!path.join("topic.txt").exists());
        assert!(repo.statuses(None).unwrap().is_empty());
        assert!(!repo.path().join("gitwave-interactive-rebase.json").exists());
        drop((tip, linked_repo, linked, upstream_branch));
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn prepared_interactive_rebase_conflict_preserves_git_state() {
        use crate::application::branch_checkout::rebase::prepare_interactive_rebase;
        use crate::infrastructure::git::{
            interactive_rebase::{InteractiveRebaseAction, InteractiveRebaseKind},
            test_helpers::{make_commit, write_and_stage},
        };

        let (path, repo, upstream, base) = cherry_pick_fixture();
        let tree = write_and_stage(&repo, "file1.txt", "topic change\n");
        let topic = make_commit(&repo, &repo.signature().unwrap(), "topic", tree, &[base]);
        repo.reset(
            &repo.find_object(topic, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Conflicting prepared rebase".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let plan =
            prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "pick-source").unwrap();
        let paths = [
            "HEAD",
            "index",
            "refs/heads/main",
            "logs/HEAD",
            "logs/refs/heads/main",
        ];
        let state = || paths.map(|name| fs::read(repo.path().join(name)).unwrap());
        let before = state();
        let mut edit = plan.todos().to_vec();
        assert_eq!(edit.len(), 1);
        edit[0].action = InteractiveRebaseAction::Edit;
        let pause = repo.path().join("gitwave-interactive-rebase.json");
        fs::write(&pause, b"{}").unwrap();
        assert_eq!(
            plan.execute(&ctx, plan.todos()).unwrap_err().code(),
            codes::git::IREBASE_BLOCKED
        );
        assert_eq!(fs::read(&pause).unwrap(), b"{}");
        assert_eq!(state(), before);
        fs::remove_file(&pause).unwrap();
        let result = plan.execute(&ctx, &edit).unwrap();
        assert_eq!(result.kind, InteractiveRebaseKind::AutoAborted);
        assert_eq!(result.new_head, None);
        assert!(result
            .conflicts
            .iter()
            .any(|conflict| conflict.contains("file1.txt")));
        assert_eq!(state(), before);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), topic);
        assert_eq!(
            repo.refname_to_id("refs/heads/pick-source").unwrap(),
            upstream
        );
        assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"topic change\n");
        assert!(repo.statuses(None).unwrap().is_empty());
        assert!(!repo.path().join("gitwave-interactive-rebase.json").exists());
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn prepared_interactive_rebase_publishes_a_pause_readable_by_continue_and_abort() {
        use crate::application::branch_checkout::rebase::{
            prepare_interactive_rebase, prepare_paused_rebase,
        };
        use crate::infrastructure::git::{
            interactive_rebase::{
                continue_interactive_rebase as legacy_continue, InteractiveRebaseAction,
                InteractiveRebaseKind,
            },
            test_helpers::{make_commit, write_and_stage},
        };

        for scenario in [
            "continue",
            "legacy continue",
            "discard",
            "second edit",
            "fixup",
            "interrupted",
        ] {
            let (path, repo, upstream, base) = cherry_pick_fixture();
            let signature = repo.signature().unwrap();
            let first = write_and_stage(&repo, "topic.txt", "first topic edit\n");
            let first = make_commit(&repo, &signature, "first topic edit", first, &[base]);
            let second = write_and_stage(&repo, "last.txt", "last topic edit\n");
            let original = make_commit(&repo, &signature, "last topic edit", second, &[first]);
            repo.reset(
                &repo.find_object(original, None).unwrap(),
                git2::ResetType::Hard,
                None,
            )
            .unwrap();
            let ctx = fresh_ctx();
            let workspace = create_workspace(&ctx, "Prepared paused rebase".into()).unwrap();
            let selected =
                add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
            let plan = prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "pick-source")
                .unwrap();
            let mut todos = plan.todos().to_vec();
            assert_eq!(todos.len(), 2);
            todos[0].action = InteractiveRebaseAction::Edit;
            match scenario {
                "second edit" => todos[1].action = InteractiveRebaseAction::Edit,
                "fixup" => todos[1].action = InteractiveRebaseAction::Fixup,
                _ => {}
            }
            let marker = repo.path().join("gitwave-interactive-rebase.json");
            let lock =
                crate::infrastructure::git::worktree_guard::GitFileLock::acquire(&marker).unwrap();
            assert!(plan.execute(&ctx, &todos).is_err());
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
            assert!(!marker.exists());
            assert!(!path.join("file1.txt").exists());
            drop(lock);

            let result = plan.execute(&ctx, &todos).unwrap();
            assert_eq!(result.kind, InteractiveRebaseKind::PausedForEdit);
            let paused = repo
                .find_commit(result.new_head.unwrap().parse().unwrap())
                .unwrap();
            assert_eq!(paused.parent_id(0).unwrap(), upstream);
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), paused.id());
            assert!(!path.join("last.txt").exists());
            let bytes = fs::read(&marker).unwrap();
            let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(payload["upstream"], "refs/heads/pick-source");
            assert_eq!(payload["original_head"], original.to_string());
            assert_eq!(payload["remaining"][0]["oid"], original.to_string());

            let prepare_resume = || prepare_paused_rebase(&ctx, &workspace.id, &selected.id);
            let resume = prepare_resume().unwrap();
            repo.reference("refs/heads/other", paused.id(), false, "fixture")
                .unwrap();
            repo.set_head("refs/heads/other").unwrap();
            for code in [
                resume.continue_rebase(&ctx).unwrap_err().code(),
                resume.discard(&ctx).unwrap_err().code(),
                prepare_resume().unwrap_err().code(),
            ] {
                assert_eq!(code, codes::git::IREBASE_TARGET_CHANGED);
            }
            assert_eq!(fs::read(&marker).unwrap(), bytes);
            repo.set_head("refs/heads/main").unwrap();
            let mut external = repo.transaction().unwrap();
            external.lock_ref("refs/heads/main").unwrap();
            assert!(resume.continue_rebase(&ctx).is_err());
            assert!(resume.discard(&ctx).is_err());
            assert_eq!(fs::read(&marker).unwrap(), bytes);
            drop(external);

            if scenario == "interrupted" {
                // Preserve the installed marker and simulate checkout having
                // reached the worktree before it reached the index and HEAD.
                repo.reference("refs/heads/main", original, true, "fixture")
                    .unwrap();
                let mut index = repo.index().unwrap();
                index
                    .read_tree(&repo.find_commit(original).unwrap().tree().unwrap())
                    .unwrap();
                index.write().unwrap();
                assert!(path.join("file1.txt").exists());
                let interrupted = prepare_resume().unwrap();
                assert_eq!(
                    interrupted.continue_rebase(&ctx).unwrap_err().code(),
                    codes::git::IREBASE_PAUSE_INCOMPLETE
                );
                interrupted.discard(&ctx).unwrap();
                assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
                assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"v1\n");
                fs::remove_file(path.join("file1.txt")).unwrap();
            } else if scenario == "discard" {
                let local = path.join("local.txt");
                fs::write(&local, b"an untracked file").unwrap();
                fs::write(path.join("last.txt"), b"a colliding untracked file").unwrap();
                assert_eq!(
                    resume.discard(&ctx).unwrap_err().code(),
                    codes::git::CHECKOUT_PROTECTED_PATH
                );
                assert_eq!(
                    fs::read(path.join("last.txt")).unwrap(),
                    b"a colliding untracked file"
                );
                assert_eq!(fs::read(&marker).unwrap(), bytes);
                fs::remove_file(path.join("last.txt")).unwrap();
                repo.config()
                    .unwrap()
                    .set_str("core.autocrlf", "input")
                    .unwrap();
                fs::write(path.join("topic.txt"), b"filtered edit\r\n").unwrap();
                assert_eq!(
                    resume.discard(&ctx).unwrap_err().code(),
                    codes::git::CHECKOUT_PROTECTED_PATH
                );
                assert_eq!(
                    fs::read(path.join("topic.txt")).unwrap(),
                    b"filtered edit\r\n"
                );
                assert_eq!(fs::read(&marker).unwrap(), bytes);
                fs::write(path.join("topic.txt"), b"a staged edit").unwrap();
                repo.index().unwrap().read(true).unwrap();
                stage_paths_for_checkout_fixture(&repo, "topic.txt");
                fs::write(path.join("topic.txt"), b"another unstaged edit").unwrap();
                resume.discard(&ctx).unwrap();
                assert_eq!(fs::read(&local).unwrap(), b"an untracked file");
                assert_eq!(
                    fs::read(path.join("topic.txt")).unwrap(),
                    b"first topic edit\n"
                );
                fs::remove_file(local).unwrap();
                assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
                assert!(!path.join("file1.txt").exists());
            } else {
                fs::write(path.join("topic.txt"), "amended stage at pause\n").unwrap();
                repo.index().unwrap().read(true).unwrap();
                stage_paths_for_checkout_fixture(&repo, "topic.txt");
                let continued = if scenario == "legacy continue" {
                    legacy_continue(&repo).unwrap()
                } else {
                    resume.continue_rebase(&ctx).unwrap()
                };
                assert_eq!(
                    fs::read(path.join("topic.txt")).unwrap(),
                    b"amended stage at pause\n"
                );
                if scenario == "second edit" {
                    assert_eq!(continued.kind, InteractiveRebaseKind::PausedForEdit);
                    let bytes = fs::read(&marker).unwrap();
                    let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                    let second_tip: git2::Oid = continued.new_head.unwrap().parse().unwrap();
                    assert_eq!(payload["remaining"], serde_json::json!([]));
                    assert_eq!(payload["binding"]["head"], second_tip.to_string());
                    let second_pause = prepare_resume().unwrap();
                    repo.reference("refs/heads/other", second_tip, true, "fixture")
                        .unwrap();
                    repo.set_head("refs/heads/other").unwrap();
                    assert_eq!(
                        second_pause.discard(&ctx).unwrap_err().code(),
                        codes::git::IREBASE_TARGET_CHANGED
                    );
                    assert_eq!(fs::read(&marker).unwrap(), bytes);
                    repo.set_head("refs/heads/main").unwrap();
                    second_pause.discard(&ctx).unwrap();
                    assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
                } else {
                    assert_eq!(continued.kind, InteractiveRebaseKind::Clean);
                    if scenario == "fixup" {
                        assert_eq!(
                            repo.head()
                                .unwrap()
                                .peel_to_commit()
                                .unwrap()
                                .parent_id(0)
                                .unwrap(),
                            upstream
                        );
                    }
                }
            }
            assert_eq!(
                fs::read(path.join("last.txt")).unwrap(),
                b"last topic edit\n"
            );
            assert!(!marker.exists());
            assert!(repo.statuses(None).unwrap().is_empty());
            drop(paused);
            drop(repo);
            fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn prepared_rewrites_follow_locked_branch_aliases_and_preserve_their_links() {
        use crate::application::branch_checkout::commit_rewrite::{
            prepare_cherry_pick, prepare_revert, rewrite_prepared,
        };

        let (path, repo, source, base) = cherry_pick_fixture();
        const OUTER: &str = "refs/heads/rewrite-outer";
        const INNER: &str = "refs/heads/rewrite-inner";
        const TERMINAL: &str = "refs/heads/main";
        const OTHER: &str = "refs/heads/other";
        repo.reference_symbolic(INNER, TERMINAL, false, "fixture")
            .unwrap();
        repo.reference_symbolic(OUTER, INNER, false, "fixture")
            .unwrap();
        repo.reference_symbolic("HEAD", OUTER, true, "fixture")
            .unwrap();
        repo.reference(OTHER, base, false, "fixture").unwrap();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Prepared symbolic rewrite".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let source = source.to_string();
        let pick = || prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source).unwrap();
        let stale = pick();
        repo.reference_symbolic(INNER, OTHER, true, "external change")
            .unwrap();
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
        assert_eq!(
            rewrite_prepared(&ctx, &stale).unwrap_err().code(),
            codes::git::CHERRY_PICK_TARGET_CHANGED
        );
        assert_eq!(repo.refname_to_id(TERMINAL).unwrap(), base);
        assert!(!path.join("file1.txt").exists());
        repo.reference_symbolic(INNER, TERMINAL, true, "fixture")
            .unwrap();

        let plan = pick();
        let lock = repo.path().join(format!("{INNER}.lock"));
        fs::write(&lock, b"held elsewhere").unwrap();
        assert!(rewrite_prepared(&ctx, &plan).is_err());
        assert_eq!(fs::read(&lock).unwrap(), b"held elsewhere");
        fs::remove_file(lock).unwrap();
        let alias_logs =
            [OUTER, INNER].map(|name| fs::read(repo.path().join("logs").join(name)).ok());
        let picked: git2::Oid = rewrite_prepared(&ctx, &plan).unwrap().parse().unwrap();
        assert_eq!(repo.refname_to_id(TERMINAL).unwrap(), picked);
        assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"v1\n");
        let revert = prepare_revert(&ctx, &workspace.id, &selected.id, &source).unwrap();
        let reverted: git2::Oid = rewrite_prepared(&ctx, &revert).unwrap().parse().unwrap();
        assert!(!path.join("file1.txt").exists());
        assert_eq!(
            repo.find_commit(reverted).unwrap().parent_id(0).unwrap(),
            picked
        );
        assert_eq!(repo.refname_to_id(TERMINAL).unwrap(), reverted);
        assert_eq!(repo.refname_to_id(OTHER).unwrap(), base);
        for (from, to) in [("HEAD", OUTER), (OUTER, INNER), (INNER, TERMINAL)] {
            let reference = repo.find_reference(from).unwrap();
            assert_eq!(reference.symbolic_target().unwrap(), Some(to));
            assert_eq!(repo.refname_to_id(from).unwrap(), reverted);
        }
        for (name, original) in [OUTER, INNER].into_iter().zip(alias_logs) {
            assert_eq!(fs::read(repo.path().join("logs").join(name)).ok(), original);
        }
        for name in ["HEAD", TERMINAL] {
            let log = repo.reflog(name).unwrap();
            assert_eq!(log.get(0).unwrap().id_new(), reverted);
            assert_eq!(log.get(1).unwrap().id_new(), picked);
        }
        assert!(repo.statuses(None).unwrap().is_empty());
        drop((plan, stale, revert, repo));
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_rewrite_protects_an_alias_checked_out_in_another_worktree() {
        use crate::application::branch_checkout::commit_rewrite::{
            prepare_cherry_pick, rewrite_prepared,
        };
        use crate::infrastructure::git::worktree::add_worktree;

        let (path, repo, source, base) = cherry_pick_fixture();
        const ALIAS: &str = "refs/heads/rewrite-alias";
        repo.reference_symbolic(ALIAS, "refs/heads/main", false, "fixture")
            .unwrap();
        repo.reference_symbolic("HEAD", ALIAS, true, "fixture")
            .unwrap();
        repo.reference("refs/heads/other", base, false, "fixture")
            .unwrap();
        let linked_path = path.with_extension("linked-rewrite-alias");
        add_worktree(&repo, "linked", &linked_path, "other", false, None).unwrap();
        let linked = git2::Repository::open(&linked_path).unwrap();
        linked
            .reference_symbolic("HEAD", ALIAS, true, "fixture")
            .unwrap();
        let index = fs::read(linked.path().join("index")).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Rewrites protect shared aliases".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let plan =
            prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source.to_string()).unwrap();
        assert_eq!(
            rewrite_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::CHERRY_PICK_BLOCKED
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
        assert_eq!(linked.refname_to_id("HEAD").unwrap(), base);
        assert_eq!(fs::read(linked.path().join("index")).unwrap(), index);
        assert!(!path.join("file1.txt").exists() && !linked_path.join("file1.txt").exists());
        drop((plan, linked, repo));
        let _ = fs::remove_dir_all(linked_path);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_cherry_pick_preserves_metadata_and_targets_branch_or_detached_head() {
        use crate::application::branch_checkout::commit_rewrite::{
            prepare_cherry_pick, rewrite_prepared,
        };

        let (path, repo, source, base) = cherry_pick_fixture();
        let (other_path, other) = build_linear_repo(1);
        let other_tip = other.refname_to_id("HEAD").unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Prepared Cherry-pick".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let other_id = add_local_repo(
            &ctx,
            workspace.id.clone(),
            other_path.to_string_lossy().into(),
        )
        .unwrap()
        .id;
        set_active_repo(&ctx, workspace.id.clone(), Some(other_id)).unwrap();
        let prepare =
            || prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source.to_string());

        let plan = prepare().unwrap();
        let new_tip = rewrite_prepared(&ctx, &plan).unwrap();
        let result = repo.find_commit(new_tip.parse().unwrap()).unwrap();
        let original = repo.find_commit(source).unwrap();
        assert_ne!(result.id(), source);
        assert_eq!(result.parent_id(0).unwrap(), base);
        assert_eq!(result.parent_count(), 1);
        assert_eq!(result.author().name(), original.author().name());
        assert_eq!(result.author().email(), original.author().email());
        assert_eq!(result.author().when(), original.author().when());
        assert_eq!(result.tree_id(), original.tree_id());
        assert!(result
            .message()
            .unwrap()
            .starts_with(&format!("commit 1\n\n(cherry picked from commit {source})")));
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), result.id());
        assert_eq!(
            repo.refname_to_id("refs/heads/pick-source").unwrap(),
            source
        );
        assert_eq!(other.refname_to_id("HEAD").unwrap(), other_tip);
        assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"v1\n");
        assert!(repo.statuses(None).unwrap().is_empty());
        for name in ["HEAD", "refs/heads/main"] {
            let log = repo.reflog(name).unwrap();
            let entry = log.get(0).unwrap();
            assert_eq!((entry.id_old(), entry.id_new()), (base, result.id()));
            assert_eq!(entry.message().unwrap(), Some("commit: commit 1"));
        }

        let index = fs::read(repo.path().join("index")).unwrap();
        assert_eq!(
            rewrite_prepared(&ctx, &prepare().unwrap())
                .unwrap_err()
                .code(),
            codes::git::CHERRY_PICK_NO_CHANGES
        );
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);

        repo.set_head_detached(base).unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let detached = rewrite_prepared(&ctx, &prepare().unwrap()).unwrap();
        assert!(repo.head_detached().unwrap());
        assert_eq!(repo.refname_to_id("HEAD").unwrap().to_string(), detached);
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), result.id());
        assert_eq!(
            repo.refname_to_id("refs/heads/pick-source").unwrap(),
            source
        );
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        assert!(repo.statuses(None).unwrap().is_empty());
        assert!(!repo.path().join("MERGE_MSG").exists());
        assert!(!repo.path().join("CHERRY_PICK_HEAD").exists());

        let linked_root = tempfile::tempdir().unwrap();
        let linked_path = linked_root.path().join("linked");
        let branch = repo
            .reference("refs/heads/linked", base, false, "linked fixture")
            .unwrap();
        let mut options = git2::WorktreeAddOptions::new();
        options.reference(Some(&branch));
        let linked = repo
            .worktree("linked", &linked_path, Some(&options))
            .unwrap();
        let linked_repo = git2::Repository::open_from_worktree(&linked).unwrap();
        let linked_selection = add_local_repo(
            &ctx,
            workspace.id.clone(),
            linked_path.to_string_lossy().into(),
        )
        .unwrap();
        let linked_plan = prepare_cherry_pick(
            &ctx,
            &workspace.id,
            &linked_selection.id,
            &source.to_string(),
        )
        .unwrap();
        let linked_result = rewrite_prepared(&ctx, &linked_plan).unwrap();
        assert_eq!(
            linked_repo.refname_to_id("HEAD").unwrap().to_string(),
            linked_result
        );
        assert_eq!(
            repo.refname_to_id("refs/heads/linked").unwrap().to_string(),
            linked_result
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap().to_string(), detached);
        assert_eq!(fs::read(linked_path.join("file1.txt")).unwrap(), b"v1\n");
        assert_eq!(
            linked_repo
                .reflog("HEAD")
                .unwrap()
                .get(0)
                .unwrap()
                .message()
                .unwrap(),
            Some("commit: commit 1")
        );
        drop((linked_plan, linked_repo, linked, options));
        drop(branch);

        drop((plan, original, result));
        drop((repo, other));
        let _ = fs::remove_dir_all(path);
        let _ = fs::remove_dir_all(other_path);
    }

    #[test]
    fn prepared_cherry_pick_rejects_dirty_conflicted_and_stale_destinations() {
        use crate::application::branch_checkout::commit_rewrite::{
            prepare_cherry_pick, rewrite_prepared,
        };
        use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};

        let (path, repo, source, base) = cherry_pick_fixture();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Cherry-pick rejection".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare =
            || prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source.to_string());
        let plan = prepare().unwrap();
        for name in [
            "HEAD.lock",
            "refs/heads/main.lock",
            "index.lock",
            "logs/HEAD.lock",
            "logs/refs/heads/main.lock",
        ] {
            let lock = repo.path().join(name);
            fs::write(&lock, b"other writer").unwrap();
            assert!(rewrite_prepared(&ctx, &plan).is_err(), "{name}");
            assert_eq!(fs::read(&lock).unwrap(), b"other writer");
            fs::remove_file(lock).unwrap();
            assert!(!path.join("file1.txt").exists());
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
        }

        let merge_head = repo.path().join("MERGE_HEAD");
        let merge_marker = format!("{source}\n");
        fs::write(&merge_head, &merge_marker).unwrap();
        assert_eq!(
            rewrite_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::CHERRY_PICK_BLOCKED
        );
        assert_eq!(fs::read_to_string(&merge_head).unwrap(), merge_marker);
        fs::remove_file(merge_head).unwrap();
        let sequencer = repo.path().join("sequencer");
        let todo = format!("pick {source} fixture\n");
        fs::create_dir(&sequencer).unwrap();
        fs::write(sequencer.join("todo"), &todo).unwrap();
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        assert_eq!(
            rewrite_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::CHERRY_PICK_BLOCKED
        );
        assert_eq!(fs::read_to_string(sequencer.join("todo")).unwrap(), todo);
        fs::remove_dir_all(sequencer).unwrap();
        let exclude = repo.path().join("info/exclude");
        let previous_excludes = fs::read(&exclude).unwrap();
        fs::write(&exclude, b"file1.txt\n").unwrap();
        let ignored = path.join("file1.txt");
        fs::write(&ignored, b"ignored bytes\n").unwrap();
        assert_eq!(
            rewrite_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::CHECKOUT_PROTECTED_PATH
        );
        assert_eq!(fs::read(&ignored).unwrap(), b"ignored bytes\n");
        fs::remove_file(ignored).unwrap();
        fs::write(&exclude, previous_excludes).unwrap();

        let dirty = path.join("file0.txt");
        fs::write(&dirty, b"existing work\n").unwrap();
        stage_paths_for_checkout_fixture(&repo, "file0.txt");
        let index = fs::read(repo.path().join("index")).unwrap();
        assert_eq!(
            rewrite_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::DIRTY_WORKTREE
        );
        assert_eq!(fs::read(&dirty).unwrap(), b"existing work\n");
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);

        let tree = write_and_stage(&repo, "file1.txt", "different addition\n");
        let sig =
            git2::Signature::now("Destination Author", "destination@example.invalid").unwrap();
        let destination = make_commit(&repo, &sig, "Different addition", tree, &[base]);
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        assert_eq!(
            rewrite_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::CHERRY_PICK_TARGET_CHANGED
        );
        drop(plan);
        let plan = prepare().unwrap();
        let index = fs::read(repo.path().join("index")).unwrap();
        let error = rewrite_prepared(&ctx, &plan).unwrap_err();
        assert_eq!(error.code(), codes::git::CHERRY_PICK_CONFLICTS);
        assert!(error.to_string().contains("file1.txt"));
        assert_eq!(
            fs::read(path.join("file1.txt")).unwrap(),
            b"different addition\n"
        );
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), destination);
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        assert!(repo.statuses(None).unwrap().is_empty());
        assert!(!repo.path().join("MERGE_MSG").exists());
        assert!(!repo.path().join("CHERRY_PICK_HEAD").exists());

        repo.set_head_detached(destination).unwrap();
        assert_eq!(
            rewrite_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::CHERRY_PICK_TARGET_CHANGED
        );
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), destination);
        drop((plan, repo));
        let _ = fs::remove_dir_all(path);
    }

    #[cfg(unix)]
    #[test]
    fn prepared_cherry_pick_keeps_git_metadata_inside_the_confirmed_repository() {
        use crate::application::branch_checkout::commit_rewrite::{
            prepare_cherry_pick, rewrite_prepared,
        };
        use std::os::unix::fs::symlink;

        let (path, repo, source, base) = cherry_pick_fixture();
        let outside = tempfile::tempdir().unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Cherry-pick metadata paths".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare =
            || prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source.to_string());
        let plan = prepare().unwrap();

        for name in ["index", "logs/HEAD"] {
            let local = repo.path().join(name);
            let foreign = outside.path().join(local.file_name().unwrap());
            let original = fs::read(&local).unwrap();
            fs::write(&foreign, &original).unwrap();
            fs::remove_file(&local).unwrap();
            symlink(&foreign, &local).unwrap();
            assert_eq!(
                rewrite_prepared(&ctx, &plan).unwrap_err().code(),
                codes::git::FS_ERROR
            );
            assert!(fs::symlink_metadata(&local).unwrap().is_symlink());
            assert_eq!(fs::read(foreign).unwrap(), original);
            assert!(!path.join("file1.txt").exists());
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
            fs::remove_file(&local).unwrap();
            fs::write(local, original).unwrap();
        }

        let foreign_ref = outside.path().join("main");
        fs::write(&foreign_ref, format!("{base}\n")).unwrap();
        symlink(outside.path(), repo.path().join("refs/heads/outside")).unwrap();
        fs::write(repo.path().join("HEAD"), b"ref: refs/heads/outside/main\n").unwrap();
        assert_eq!(prepare().unwrap_err().code(), codes::git::FS_ERROR);
        assert_eq!(
            fs::read_to_string(foreign_ref).unwrap(),
            format!("{base}\n")
        );
        assert!(!outside.path().join("main.lock").exists());
        drop((plan, repo));
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_cherry_pick_records_gitlinks_without_changing_the_submodule_worktree() {
        use crate::application::branch_checkout::commit_rewrite::{
            prepare_cherry_pick, rewrite_prepared,
        };
        use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};
        use std::path::Path;

        let (path, repo) = build_linear_repo(1);
        let sig = git2::Signature::now("Test", "test@local").unwrap();
        let nested_path = path.join("library");
        let nested = git2::Repository::init(&nested_path).unwrap();
        nested
            .config()
            .unwrap()
            .set_bool("core.autocrlf", false)
            .unwrap();
        let tree = write_and_stage(&nested, "nested.txt", "original\n");
        let first = make_commit(&nested, &sig, "Original", tree, &[]);
        let tree = write_and_stage(&nested, "nested.txt", "incoming\n");
        let second = make_commit(&nested, &sig, "Incoming", tree, &[first]);
        nested
            .reset(
                &nested.find_object(first, None).unwrap(),
                git2::ResetType::Hard,
                None,
            )
            .unwrap();

        let tree = write_and_stage(
            &repo,
            ".gitmodules",
            "[submodule \"library\"]\n\tpath = library\n\turl = https://example.invalid/library.git\n",
        );
        let with_gitlink = |tree, oid, extra_file: Option<_>| {
            let tree = repo.find_tree(tree).unwrap();
            let mut builder = repo.treebuilder(Some(&tree)).unwrap();
            builder
                .insert("library", oid, i32::from(git2::FileMode::Commit))
                .unwrap();
            if let Some(blob) = extra_file {
                builder
                    .insert("picked.txt", blob, i32::from(git2::FileMode::Blob))
                    .unwrap();
            }
            builder.write().unwrap()
        };
        let base_tree = with_gitlink(tree, first, None);
        let parent = repo.refname_to_id("HEAD").unwrap();
        let base = make_commit(&repo, &sig, "Submodule base", base_tree, &[parent]);
        let base_tree = repo.find_tree(base_tree).unwrap();
        let restore_index = || {
            let mut index = repo.index().unwrap();
            index.read_tree(&base_tree).unwrap();
            index.write().unwrap();
        };
        restore_index();
        assert!(repo.statuses(None).unwrap().is_empty());
        let add_file = repo.blob(b"incoming file\n").unwrap();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Cherry-pick submodule".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        for extra_file in [None, Some(add_file)] {
            let target_tree = with_gitlink(base_tree.id(), second, extra_file);
            let source = repo
                .commit(
                    None,
                    &sig,
                    &sig,
                    "Update gitlink",
                    &repo.find_tree(target_tree).unwrap(),
                    &[&repo.find_commit(base).unwrap()],
                )
                .unwrap();
            let plan = prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source.to_string())
                .unwrap();
            rewrite_prepared(&ctx, &plan).unwrap();
            let new_head = repo.head().unwrap().peel_to_commit().unwrap();
            assert_eq!(new_head.parent_id(0).unwrap(), base);
            assert_eq!(new_head.tree_id(), target_tree);
            let mut index = repo.index().unwrap();
            index.read(true).unwrap();
            assert_eq!(index.get_path(Path::new("library"), 0).unwrap().id, second);
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), new_head.id());
            assert_eq!(nested.refname_to_id("HEAD").unwrap(), first);
            assert_eq!(
                fs::read(nested_path.join("nested.txt")).unwrap(),
                b"original\n"
            );
            let picked_file = path.join("picked.txt");
            if extra_file.is_some() {
                assert_eq!(fs::read(&picked_file).unwrap(), b"incoming file\n");
                fs::remove_file(picked_file).unwrap();
            } else {
                assert!(!picked_file.exists());
            }
            repo.reference("refs/heads/main", base, true, "restore fixture")
                .unwrap();
            restore_index();
        }
        drop(base_tree);
        drop((repo, nested));
        let _ = fs::remove_dir_all(path);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn prepared_rewrite_recovers_after_a_reflog_io_failure() {
        use crate::application::branch_checkout::commit_rewrite::{
            prepare_cherry_pick, prepare_revert, rewrite_prepared,
        };
        use crate::application::branch_checkout::merge::prepare_merge;
        use crate::application::branch_checkout::rebase::prepare_interactive_rebase;
        use crate::infrastructure::git::{
            interactive_rebase::InteractiveRebaseAction,
            test_helpers::{make_commit, write_and_stage},
        };
        use std::os::unix::fs::PermissionsExt as _;

        const CHILD: &str = "GITWAVE_REWRITE_FILE_LIMIT_CHILD";
        let Ok(mode) = std::env::var(CHILD) else {
            for mode in ["direct", "alias", "detached", "pause", "merge"] {
                let outcome = std::process::Command::new("sh")
                    .args([
                        "-c",
                        "umask 022 && ulimit -f 16 && trap '' XFSZ && exec \"$@\"",
                        "sh",
                    ])
                    .arg(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "application::use_cases::tests::prepared_rewrite_recovers_after_a_reflog_io_failure",
                        "--nocapture",
                    ])
                    .env(CHILD, mode)
                    .env("LC_ALL", "C")
                    .output()
                    .unwrap();
                assert!(
                    outcome.status.success(),
                    "{mode}: {}\n{}",
                    String::from_utf8_lossy(&outcome.stdout),
                    String::from_utf8_lossy(&outcome.stderr)
                );
            }
            return;
        };

        let limit = fs::read_to_string("/proc/self/limits").unwrap();
        let limit: usize = limit
            .lines()
            .find_map(|line| line.strip_prefix("Max file size"))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let (path, repo, mut source, base) = cherry_pick_fixture();
        let tracked = path.join("file0.txt");
        if mode == "merge" {
            let current = repo.find_commit(source).unwrap();
            let tree = current.tree().unwrap();
            let mut builder = repo.treebuilder(Some(&tree)).unwrap();
            let blob = repo.blob(b"incoming change\n").unwrap();
            builder.insert("file0.txt", blob, 0o100644).unwrap();
            let signature = repo.signature().unwrap();
            source = repo
                .commit(
                    None,
                    &signature,
                    &signature,
                    "Update file0",
                    &repo.find_tree(builder.write().unwrap()).unwrap(),
                    &[&current],
                )
                .unwrap();
            repo.reference("refs/heads/pick-source", source, true, "fixture")
                .unwrap();
            fs::set_permissions(&tracked, fs::Permissions::from_mode(0o700)).unwrap();
            stage_paths_for_checkout_fixture(&repo, "file0.txt");
        }
        let original = if matches!(mode.as_str(), "pause" | "merge") {
            let tree = write_and_stage(&repo, "topic.txt", "edit me\n");
            let topic = make_commit(&repo, &repo.signature().unwrap(), "topic", tree, &[base]);
            repo.reset(
                &repo.find_object(topic, None).unwrap(),
                git2::ResetType::Hard,
                None,
            )
            .unwrap();
            topic
        } else {
            base
        };
        let original_head_file = repo.path().join("ORIG_HEAD");
        let prior_original_head = format!("{source}\n");
        if mode == "merge" {
            fs::set_permissions(&tracked, fs::Permissions::from_mode(0o700)).unwrap();
            fs::write(&original_head_file, &prior_original_head).unwrap();
        }
        let alias = "refs/heads/rewrite-alias";
        if mode == "alias" {
            repo.reference_symbolic(alias, "refs/heads/main", false, "fixture")
                .unwrap();
            repo.reference_symbolic("HEAD", alias, true, "fixture")
                .unwrap();
        } else if mode == "detached" {
            repo.set_head_detached(base).unwrap();
        }
        let head = fs::read(repo.path().join("HEAD")).unwrap();
        let log = repo.path().join("logs/HEAD");
        let mut prior_head_log = fs::read(&log).unwrap();
        prior_head_log.resize(limit - 24, b'x');
        fs::write(&log, &prior_head_log).unwrap();
        let branch_log = repo.path().join("logs/refs/heads/main");
        let prior_branch_log = fs::read(&branch_log).unwrap();
        let index = repo.path().join("index");
        let prior_index = fs::read(&index).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Rewrite log failure".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let assert_restored = |error: AppError| {
            assert!(error.to_string().contains("File too large"), "{error}");
            assert_eq!(fs::read(&log).unwrap(), prior_head_log);
            assert_eq!(fs::read(&branch_log).unwrap(), prior_branch_log);
            assert_eq!(fs::read(&index).unwrap(), prior_index);
            assert_eq!(fs::read(repo.path().join("HEAD")).unwrap(), head);
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
            assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), original);
            assert!(!path.join("file1.txt").exists());
            assert!(!repo.path().join("gitwave-interactive-rebase.json").exists());
            // The rollback restores the on-disk index through a separate repository handle.
            let reopened = git2::Repository::open(&path).unwrap();
            let statuses = reopened.statuses(None).unwrap();
            let changes: Vec<_> = statuses
                .iter()
                .map(|entry| (entry.path().map(str::to_owned), entry.status()))
                .collect();
            assert!(changes.is_empty(), "worktree after rollback: {changes:?}");
        };
        if mode == "pause" {
            let plan = prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "pick-source")
                .unwrap();
            let mut todos = plan.todos().to_vec();
            assert_eq!(todos.len(), 1);
            todos[0].action = InteractiveRebaseAction::Edit;
            assert_restored(plan.execute(&ctx, &todos).unwrap_err());
            assert_eq!(fs::read(path.join("topic.txt")).unwrap(), b"edit me\n");
        } else if mode == "merge" {
            let plan = prepare_merge(
                &ctx,
                &workspace.id,
                &selected.id,
                ("main", &original.to_string()),
                ("pick-source", &source.to_string()),
            )
            .unwrap();
            assert!(plan.preview().conflicts.is_empty());
            repo.config()
                .unwrap()
                .set_bool("core.autocrlf", true)
                .unwrap();
            fs::remove_file(&tracked).unwrap();
            {
                let view = git2::Repository::open(&path).unwrap();
                view.checkout_head(Some(
                    git2::build::CheckoutBuilder::new()
                        .force()
                        .path("file0.txt"),
                ))
                .unwrap();
                assert_eq!(fs::read(&tracked).unwrap(), b"v0\r\n");
                assert!(view.statuses(None).unwrap().is_empty());
            }
            assert_eq!(
                plan.execute_clean(&ctx, false).unwrap_err().code(),
                codes::git::CHECKOUT_PROTECTED_PATH,
            );
            assert_eq!(fs::read(&tracked).unwrap(), b"v0\r\n");
            repo.config()
                .unwrap()
                .set_bool("core.autocrlf", false)
                .unwrap();
            fs::write(&tracked, b"v0\n").unwrap();
            fs::set_permissions(&tracked, fs::Permissions::from_mode(0o700)).unwrap();
            fs::write(&index, &prior_index).unwrap();
            assert_restored(plan.execute_clean(&ctx, false).unwrap_err());
            assert_eq!(
                fs::read_to_string(original_head_file).unwrap(),
                prior_original_head
            );
            assert_eq!(fs::read(&tracked).unwrap(), b"v0\n");
            assert_eq!(
                fs::metadata(tracked).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(fs::read(path.join("topic.txt")).unwrap(), b"edit me\n");
        } else {
            let source = source.to_string();
            // Cherry-pick adds file1. Revert has an empty result because file1 is already absent.
            for plan in [
                prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source).unwrap(),
                prepare_revert(&ctx, &workspace.id, &selected.id, &source).unwrap(),
            ] {
                assert_restored(rewrite_prepared(&ctx, &plan).unwrap_err());
            }
        }
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_reset_moves_only_the_confirmed_branch_and_keeps_untracked_files() {
        use crate::application::branch_checkout::reset::{
            prepare_reset, reset_prepared, ResetOutcome,
        };
        use crate::infrastructure::git::stash::{list_stashes, save_stash};

        let (atlas_path, mut atlas) = build_linear_repo(2);
        atlas
            .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let (beacon_path, beacon) = build_linear_repo(1);
        let old = atlas.refname_to_id("HEAD").unwrap();
        let target = atlas.find_commit(old).unwrap().parent_id(0).unwrap();
        let beacon_head = beacon.refname_to_id("HEAD").unwrap();
        atlas
            .reference("refs/heads/keep", old, false, "fixture")
            .unwrap();
        fs::write(atlas_path.join("earlier-stash.txt"), b"earlier backup").unwrap();
        let existing_stash = save_stash(&mut atlas, Some("earlier"), true).unwrap();
        fs::write(atlas_path.join("file0.txt"), b"staged changes\n").unwrap();
        stage_paths_for_checkout_fixture(&atlas, "file0.txt");
        fs::write(atlas_path.join("file1.txt"), b"unstaged changes\n").unwrap();
        fs::write(atlas_path.join("local-only.txt"), b"keep untracked").unwrap();
        let nested = git2::Repository::init(atlas_path.join("nested")).unwrap();
        fs::write(atlas_path.join("nested/scratch"), b"keep nested bytes").unwrap();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Prepared reset".into()).unwrap();
        let selected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            atlas_path.to_string_lossy().into(),
        )
        .unwrap();
        let active = add_local_repo(
            &ctx,
            workspace.id.clone(),
            beacon_path.to_string_lossy().into(),
        )
        .unwrap();
        let plan = prepare_reset(
            &ctx,
            &workspace.id,
            &selected.id,
            "main",
            &target.to_string(),
        )
        .unwrap();
        assert_eq!(plan.branch(), "main");
        assert_eq!(plan.target(), target);
        set_active_repo(&ctx, workspace.id.clone(), Some(active.id)).unwrap();
        assert!(matches!(
            reset_prepared(&ctx, &plan).unwrap(),
            ResetOutcome::Complete
        ));

        assert_eq!(
            atlas
                .find_reference("HEAD")
                .unwrap()
                .symbolic_target()
                .unwrap(),
            Some("refs/heads/main")
        );
        assert_eq!(atlas.refname_to_id("HEAD").unwrap(), target);
        assert_eq!(atlas.refname_to_id("refs/heads/keep").unwrap(), old);
        assert_eq!(beacon.refname_to_id("HEAD").unwrap(), beacon_head);
        let mut index = atlas.index().unwrap();
        index.read(true).unwrap();
        assert_eq!(
            index.write_tree().unwrap(),
            atlas.find_commit(target).unwrap().tree_id()
        );
        assert_eq!(fs::read(atlas_path.join("file0.txt")).unwrap(), b"v0\n");
        assert!(!atlas_path.join("file1.txt").exists());
        assert_eq!(
            fs::read(atlas_path.join("local-only.txt")).unwrap(),
            b"keep untracked"
        );
        assert_eq!(
            fs::read(atlas_path.join("nested/scratch")).unwrap(),
            b"keep nested bytes"
        );
        let stashes = list_stashes(&mut atlas).unwrap();
        assert_eq!(
            stashes
                .iter()
                .map(|entry| entry.oid.as_str())
                .collect::<Vec<_>>(),
            [existing_stash]
        );
        for reference in ["HEAD", "refs/heads/main"] {
            let log = atlas.reflog(reference).unwrap();
            let entry = log.get(0).unwrap();
            assert_eq!((entry.id_old(), entry.id_new()), (old, target));
            assert_eq!(
                entry.message().unwrap(),
                Some(format!("reset: moving to {target}").as_str())
            );
        }
        drop((plan, index, nested, atlas, beacon));
        let _ = fs::remove_dir_all(atlas_path);
        let _ = fs::remove_dir_all(beacon_path);
    }

    #[test]
    fn prepared_reset_rechecks_branch_git_locks_and_dirty_bytes() {
        use crate::application::branch_checkout::reset::{prepare_reset, reset_prepared};

        let (path, repo) = build_linear_repo(2);
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let old = repo.refname_to_id("HEAD").unwrap();
        let target = repo.find_commit(old).unwrap().parent_id(0).unwrap();
        let file = path.join("file1.txt");
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Stale reset".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare = || {
            prepare_reset(
                &ctx,
                &workspace.id,
                &selected.id,
                "main",
                &target.to_string(),
            )
        };
        fs::write(&file, b"change A\n").unwrap();
        let plan = prepare().unwrap();
        fs::write(&file, b"change B\n").unwrap();
        assert_eq!(
            reset_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::RESET_TARGET_CHANGED
        );
        assert_eq!(fs::read(&file).unwrap(), b"change B\n");
        let plan = prepare().unwrap();
        let index = fs::read(repo.path().join("index")).unwrap();
        for name in [
            "HEAD.lock",
            "refs/heads/main.lock",
            "index.lock",
            "logs/HEAD.lock",
            "logs/refs/heads/main.lock",
        ] {
            let lock = repo.path().join(name);
            fs::write(&lock, b"other writer").unwrap();
            assert!(reset_prepared(&ctx, &plan).is_err(), "{name}");
            assert_eq!(fs::read(&lock).unwrap(), b"other writer");
            fs::remove_file(lock).unwrap();
            assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
            assert_eq!(fs::read(&file).unwrap(), b"change B\n");
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), old);
        }
        fs::write(repo.path().join("MERGE_HEAD"), target.to_string()).unwrap();
        assert_eq!(
            reset_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::RESET_BLOCKED
        );
        assert!(repo.path().join("MERGE_HEAD").exists());
        fs::remove_file(repo.path().join("MERGE_HEAD")).unwrap();
        repo.set_head_detached(old).unwrap();
        assert_eq!(
            prepare().unwrap_err().code(),
            codes::git::RESET_DETACHED_HEAD
        );
        assert_eq!(
            reset_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::RESET_TARGET_CHANGED
        );
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        assert_eq!(fs::read(&file).unwrap(), b"change B\n");
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), old);
        drop((plan, repo));
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_reset_validates_untracked_source_path_after_staged_rename() {
        use crate::application::branch_checkout::reset::{
            prepare_reset, reset_prepared, ResetOutcome,
        };
        let (path, repo) = build_linear_repo(2);
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let old = repo.refname_to_id("HEAD").unwrap();
        let target = repo.find_commit(old).unwrap().parent_id(0).unwrap();
        let source = path.join("file1.txt");
        fs::rename(&source, path.join("moved.txt")).unwrap();
        let mut index = repo.index().unwrap();
        index
            .remove_path(std::path::Path::new("file1.txt"))
            .unwrap();
        index.add_path(std::path::Path::new("moved.txt")).unwrap();
        index.write().unwrap();
        fs::write(&source, b"untracked A\n").unwrap();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Reset after rename".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare = || {
            prepare_reset(
                &ctx,
                &workspace.id,
                &selected.id,
                "main",
                &target.to_string(),
            )
            .unwrap()
        };
        let plan = prepare();
        fs::write(&source, b"untracked B\n").unwrap();
        assert_eq!(
            reset_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::RESET_TARGET_CHANGED
        );
        assert_eq!(fs::read(&source).unwrap(), b"untracked B\n");
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), old);
        assert!(matches!(
            reset_prepared(&ctx, &prepare()).unwrap(),
            ResetOutcome::Complete
        ));
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), target);
        assert!(!path.join("moved.txt").exists());
        assert!(!source.exists());
        drop((plan, index, repo));
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_reset_preserves_untracked_case_aliases() {
        use crate::application::branch_checkout::reset::{
            prepare_reset, reset_prepared, ResetOutcome,
        };
        let (path, repo) = build_linear_repo(2);
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let old = repo.refname_to_id("HEAD").unwrap();
        let target = repo.find_commit(old).unwrap().parent_id(0).unwrap();
        let source = path.join("file1.txt");
        let alias = path.join("FILE1.txt");
        fs::rename(&source, path.join("moved.txt")).unwrap();
        let mut index = repo.index().unwrap();
        index
            .remove_path(std::path::Path::new("file1.txt"))
            .unwrap();
        index.add_path(std::path::Path::new("moved.txt")).unwrap();
        index.write().unwrap();
        fs::write(&alias, b"preserve this untracked file").unwrap();
        let folded = source.exists();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Reset filename spelling".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let plan = prepare_reset(
            &ctx,
            &workspace.id,
            &selected.id,
            "main",
            &target.to_string(),
        )
        .unwrap();
        let result = reset_prepared(&ctx, &plan);
        if folded {
            assert_eq!(
                result.unwrap_err().code(),
                codes::git::CHECKOUT_PROTECTED_PATH
            );
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), old);
        } else {
            assert!(matches!(result.unwrap(), ResetOutcome::Complete));
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), target);
        }
        assert_eq!(fs::read(&alias).unwrap(), b"preserve this untracked file");
        drop((plan, index, repo));
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_reset_protects_other_worktrees_using_the_branch_through_aliases() {
        use crate::application::branch_checkout::reset::{
            prepare_reset, reset_prepared, ResetOutcome,
        };
        use crate::infrastructure::git::worktree::add_worktree;
        let (path, main) = build_linear_repo(2);
        main.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let old = main.refname_to_id("HEAD").unwrap();
        let target = main.find_commit(old).unwrap().parent_id(0).unwrap();
        main.reference("refs/heads/other", old, false, "fixture")
            .unwrap();
        let linked_path = path.with_extension("linked-reset-fixture");
        add_worktree(&main, "linked", &linked_path, "other", false, None).unwrap();
        let linked = git2::Repository::open(&linked_path).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Reset protected worktrees".into()).unwrap();
        let primary =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let secondary = add_local_repo(
            &ctx,
            workspace.id.clone(),
            linked_path.to_string_lossy().into(),
        )
        .unwrap();
        let prepare = |id: &str, branch| {
            prepare_reset(&ctx, &workspace.id, id, branch, &target.to_string()).unwrap()
        };

        main.reference_symbolic("refs/heads/alias-main", "refs/heads/main", false, "fixture")
            .unwrap();
        linked
            .reference_symbolic("HEAD", "refs/heads/alias-main", true, "fixture")
            .unwrap();
        let plan = prepare(&primary.id, "main");
        assert_eq!(
            reset_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::RESET_BLOCKED
        );
        assert_eq!(main.refname_to_id("HEAD").unwrap(), old);
        assert_eq!(linked.refname_to_id("HEAD").unwrap(), old);
        assert!(path.join("file1.txt").exists() && linked_path.join("file1.txt").exists());

        main.reference_symbolic(
            "refs/heads/alias-private",
            "refs/worktree/selected",
            false,
            "fixture",
        )
        .unwrap();
        linked
            .reference_symbolic(
                "refs/worktree/selected",
                "refs/heads/main",
                false,
                "fixture",
            )
            .unwrap();
        linked
            .reference_symbolic("HEAD", "refs/heads/alias-private", true, "fixture")
            .unwrap();
        assert_eq!(linked.refname_to_id("HEAD").unwrap(), old);
        assert!(main.find_reference("refs/worktree/selected").is_err());
        assert_eq!(
            reset_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::RESET_BLOCKED
        );
        assert_eq!(main.refname_to_id("HEAD").unwrap(), old);

        linked
            .reference_symbolic("HEAD", "refs/heads/other", true, "fixture")
            .unwrap();
        main.reference_symbolic(
            "refs/heads/alias-other",
            "refs/heads/other",
            false,
            "fixture",
        )
        .unwrap();
        main.reference_symbolic("HEAD", "refs/heads/alias-other", true, "fixture")
            .unwrap();
        let plan = prepare(&secondary.id, "other");
        assert_eq!(
            reset_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::RESET_BLOCKED
        );
        main.reference_symbolic("HEAD", "refs/heads/main", true, "fixture")
            .unwrap();
        #[cfg(unix)]
        {
            let head_path = main.path().join("HEAD");
            let original = fs::read(&head_path).unwrap();
            fs::remove_file(&head_path).unwrap();
            std::os::unix::fs::symlink("refs/heads/other", &head_path).unwrap();
            assert_eq!(
                reset_prepared(&ctx, &plan).unwrap_err().code(),
                codes::git::RESET_BLOCKED
            );
            assert_eq!(linked.refname_to_id("HEAD").unwrap(), old);
            fs::remove_file(&head_path).unwrap();
            fs::write(&head_path, original).unwrap();
        }
        fs::write(main.path().join("BISECT_START"), "alias-other\n").unwrap();
        assert_eq!(
            reset_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::RESET_BLOCKED
        );
        fs::remove_file(main.path().join("BISECT_START")).unwrap();
        assert!(matches!(
            reset_prepared(&ctx, &plan).unwrap(),
            ResetOutcome::Complete
        ));
        assert_eq!(main.refname_to_id("HEAD").unwrap(), old);
        assert_eq!(linked.refname_to_id("HEAD").unwrap(), target);
        assert!(path.join("file1.txt").exists());
        assert!(!linked_path.join("file1.txt").exists());
        drop((plan, linked, main));
        let _ = fs::remove_dir_all(linked_path);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn prepared_detached_checkout_locks_source_and_uses_selected_repository() {
        use crate::application::branch_checkout::{
            checkout_clean, prepare_commit_checkout, CheckoutPreparation,
        };

        let (atlas_path, atlas) = build_linear_repo(2);
        let (beacon_path, beacon) = build_linear_repo(1);
        atlas
            .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let head = atlas.refname_to_id("HEAD").unwrap();
        let older = atlas.find_commit(head).unwrap().parent_id(0).unwrap();
        let beacon_head = beacon.refname_to_id("HEAD").unwrap();
        atlas
            .reference_symbolic("refs/heads/alias", "refs/heads/main", false, "fixture")
            .unwrap();
        atlas
            .reference_symbolic("HEAD", "refs/heads/alias", true, "fixture")
            .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Detached checkout".into()).unwrap();
        let selected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            atlas_path.to_string_lossy().into(),
        )
        .unwrap();
        let active = add_local_repo(
            &ctx,
            workspace.id.clone(),
            beacon_path.to_string_lossy().into(),
        )
        .unwrap();
        assert!(matches!(
            prepare_commit_checkout(&ctx, &workspace.id, &selected.id, &head.to_string()).unwrap(),
            CheckoutPreparation::Current
        ));
        let CheckoutPreparation::Ready(plan) =
            prepare_commit_checkout(&ctx, &workspace.id, &selected.id, &older.to_string()).unwrap()
        else {
            panic!("older commit should be ready");
        };
        assert_eq!(plan.change_count(), 0);
        assert_eq!(plan.local_name(), &older.to_string()[..7]);
        set_active_repo(&ctx, workspace.id.clone(), Some(active.id)).unwrap();
        let index = fs::read(atlas.path().join("index")).unwrap();
        let source = fs::read(atlas_path.join("file1.txt")).unwrap();
        for name in [
            "refs/heads/main.lock",
            "HEAD.lock",
            "index.lock",
            "logs/HEAD.lock",
        ] {
            let lock = atlas.path().join(name);
            fs::write(&lock, b"other writer").unwrap();
            assert!(checkout_clean(&ctx, &plan).is_err(), "{name}");
            assert_eq!(fs::read(&lock).unwrap(), b"other writer");
            fs::remove_file(lock).unwrap();
            assert_eq!(atlas.refname_to_id("HEAD").unwrap(), head);
            assert_eq!(fs::read(atlas.path().join("index")).unwrap(), index);
            assert_eq!(fs::read(atlas_path.join("file1.txt")).unwrap(), source);
        }
        let result = checkout_clean(&ctx, &plan).unwrap();
        assert!(!result.created);
        assert!(atlas.head_detached().unwrap());
        assert_eq!(atlas.refname_to_id("HEAD").unwrap(), older);
        assert_eq!(atlas.refname_to_id("refs/heads/main").unwrap(), head);
        assert_eq!(atlas.refname_to_id("refs/heads/alias").unwrap(), head);
        assert_eq!(beacon.refname_to_id("HEAD").unwrap(), beacon_head);
        assert!(!atlas_path.join("file1.txt").exists());
        let mut current_index = atlas.index().unwrap();
        current_index.read(true).unwrap();
        assert_eq!(
            current_index.write_tree().unwrap(),
            atlas.find_commit(older).unwrap().tree_id()
        );
        let log = atlas.reflog("HEAD").unwrap();
        let entry = log.get(0).unwrap();
        assert_eq!((entry.id_old(), entry.id_new()), (head, older));
        assert_eq!(
            entry.message().unwrap(),
            Some(format!("checkout: moving from alias to {older}").as_str())
        );
        drop((log, plan, atlas, beacon));
        let _ = fs::remove_dir_all(atlas_path);
        let _ = fs::remove_dir_all(beacon_path);
    }

    #[test]
    fn prepared_detached_checkout_keeps_recovery_stash_on_conflicts() {
        use crate::application::branch_checkout::{
            checkout_dirty, prepare_commit_checkout, CheckoutChoice, CheckoutPreparation,
            CheckoutStash,
        };
        use crate::infrastructure::git::stash::list_stashes;

        let (path, mut repo) = build_linear_repo(2);
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let head = repo.refname_to_id("HEAD").unwrap();
        let older = repo.find_commit(head).unwrap().parent_id(0).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Detached checkout conflicts".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare = |oid: git2::Oid| {
            let CheckoutPreparation::Ready(plan) =
                prepare_commit_checkout(&ctx, &workspace.id, &selected.id, &oid.to_string())
                    .unwrap()
            else {
                panic!("checkout plan expected");
            };
            plan
        };

        fs::write(path.join("local-only.txt"), b"restore this").unwrap();
        let success = checkout_dirty(
            &ctx,
            &prepare(older),
            CheckoutChoice::StashAndSwitch,
            "backup",
        )
        .unwrap();
        assert!(matches!(success.stash, CheckoutStash::Reapplied));
        assert!(list_stashes(&mut repo).unwrap().is_empty());
        assert_eq!(
            fs::read(path.join("local-only.txt")).unwrap(),
            b"restore this"
        );
        let discard =
            checkout_dirty(&ctx, &prepare(head), CheckoutChoice::Discard, "backup").unwrap();
        assert!(matches!(discard.stash, CheckoutStash::Discarded));
        assert!(repo.head_detached().unwrap());
        assert!(!path.join("local-only.txt").exists());
        assert!(list_stashes(&mut repo).unwrap().is_empty());
        {
            let log = repo.reflog("HEAD").unwrap();
            assert_eq!(
                log.get(0).unwrap().message().unwrap(),
                Some(format!("checkout: moving from {older} to {head}").as_str())
            );
        }

        let edited = path.join("file1.txt");
        fs::write(&edited, b"local edit A\n").unwrap();
        let pending = prepare(older);
        fs::write(&edited, b"local edit B\n").unwrap();
        assert_eq!(
            checkout_dirty(&ctx, &pending, CheckoutChoice::Discard, "backup")
                .unwrap_err()
                .code(),
            codes::git::CHECKOUT_CHANGED
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
        assert_eq!(fs::read(&edited).unwrap(), b"local edit B\n");
        let conflict = checkout_dirty(
            &ctx,
            &prepare(older),
            CheckoutChoice::StashAndSwitch,
            "backup",
        )
        .unwrap();
        let CheckoutStash::Kept(error) = conflict.stash else {
            panic!("stash conflict must retain backup: {conflict:?}");
        };
        assert_eq!(error.code(), codes::git::STASH_APPLY_CONFLICTS);
        assert!(repo.head_detached().unwrap());
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), older);
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), head);
        let mut index = repo.index().unwrap();
        index.read(true).unwrap();
        assert!(index.has_conflicts());
        let stashes = list_stashes(&mut repo).unwrap();
        assert_eq!(stashes.len(), 1);
        let saved = repo
            .find_commit(stashes[0].oid.parse().unwrap())
            .unwrap()
            .tree()
            .unwrap();
        let entry = saved.get_path(std::path::Path::new("file1.txt")).unwrap();
        assert_eq!(
            repo.find_blob(entry.id()).unwrap().content(),
            b"local edit B\n"
        );
        drop((entry, saved, index, pending));
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    #[cfg(unix)]
    fn prepared_detached_checkout_rejects_a_replacement_at_the_same_path() {
        use crate::application::branch_checkout::{
            checkout_clean, prepare_commit_checkout, CheckoutPreparation,
        };
        let (path, repo) = build_linear_repo(2);
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let head = repo.refname_to_id("HEAD").unwrap();
        let older = repo.find_commit(head).unwrap().parent_id(0).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Replacing a checkout directory".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let prepare = || {
            let CheckoutPreparation::Ready(plan) =
                prepare_commit_checkout(&ctx, &workspace.id, &selected.id, &older.to_string())
                    .unwrap()
            else {
                panic!("expected the older commit to be ready");
            };
            plan
        };
        let original_plan = prepare();
        assert_eq!(original_plan.change_count(), 0);
        drop(repo);
        let temp = tempfile::tempdir().unwrap();
        let replacement = temp.path().join("replacement");
        drop(git2::Repository::clone(path.to_str().unwrap(), &replacement).unwrap());
        fs::rename(&path, temp.path().join("original")).unwrap();
        fs::rename(replacement, &path).unwrap();
        let repo = git2::Repository::open(&path).unwrap();
        let index = fs::read(repo.path().join("index")).unwrap();
        assert_eq!(
            checkout_clean(&ctx, &original_plan).unwrap_err().code(),
            codes::git::CHECKOUT_CHANGED
        );
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), head);
        assert!(!repo.head_detached().unwrap());
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        checkout_clean(&ctx, &prepare()).unwrap();
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), older);
        assert!(repo.head_detached().unwrap());
        drop((original_plan, repo));
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn history_branch_deletion_rejects_moved_badges_and_keeps_their_commit() {
        use crate::application::branch_delete::{delete_prepared, prepare_delete_at_tip};

        let (path, repo, tip, base) = cherry_pick_fixture();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "History branch deletion".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let reference = "refs/heads/pick-source";
        let prepare = || {
            prepare_delete_at_tip(
                &ctx,
                &workspace.id,
                &selected.id,
                "pick-source",
                &tip.to_string(),
            )
        };
        let direct_plan = prepare().unwrap();
        let index = fs::read(repo.path().join("index")).unwrap();
        repo.reference(reference, base, true, "fixture moved")
            .unwrap();
        assert_eq!(prepare().unwrap_err().code(), codes::git::DELETE_CHANGED);
        assert_eq!(
            delete_prepared(&ctx, &direct_plan).unwrap_err().code(),
            codes::git::DELETE_CHANGED
        );
        assert_eq!(repo.refname_to_id(reference).unwrap(), base);

        // Replacing the direct ref with a symbolic ref is stale even when the
        // replacement resolves to the same commit advertised in History.
        let alternative = "refs/heads/alternative";
        repo.reference(alternative, tip, false, "fixture").unwrap();
        repo.reference_symbolic(reference, alternative, true, "fixture alias")
            .unwrap();
        assert_eq!(prepare().unwrap_err().code(), codes::git::DELETE_CHANGED);
        assert_eq!(
            delete_prepared(&ctx, &direct_plan).unwrap_err().code(),
            codes::git::DELETE_CHANGED
        );
        assert_eq!(
            repo.find_reference(reference)
                .unwrap()
                .symbolic_target_bytes(),
            Some(alternative.as_bytes())
        );
        repo.reference(reference, tip, true, "fixture restored")
            .unwrap();
        let log = repo.commondir().join("logs").join(reference);
        assert!(log.is_file());
        delete_prepared(&ctx, &prepare().unwrap()).unwrap();
        assert_eq!(
            repo.find_reference(reference).err().unwrap().code(),
            git2::ErrorCode::NotFound
        );
        assert!(!log.exists());
        assert_eq!(repo.find_commit(tip).unwrap().id(), tip);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        assert!(repo.statuses(None).unwrap().is_empty());
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn history_checkout_rejects_local_and_remote_badges_that_no_longer_point_to_their_commit() {
        use crate::application::branch_checkout::{
            checkout_clean, prepare_checkout_at_tip, CheckoutPreparation,
        };
        use crate::domain::branch::BranchKind;

        let (path, repo, original_tip, base) = cherry_pick_fixture();
        repo.remote("origin", path.to_str().unwrap()).unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "History checkout badges".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        for (kind, name, full) in [
            (BranchKind::Local, "pick-source", "refs/heads/pick-source"),
            (
                BranchKind::Remote,
                "origin/pick-remote",
                "refs/remotes/origin/pick-remote",
            ),
        ] {
            repo.reference(full, original_tip, true, "fixture").unwrap();
            let prepare = || {
                prepare_checkout_at_tip(
                    &ctx,
                    &workspace.id,
                    &selected.id,
                    kind,
                    name,
                    &original_tip.to_string(),
                )
            };
            let CheckoutPreparation::Ready(plan) = prepare().unwrap() else {
                panic!("expected a checkout plan");
            };
            repo.reference(full, base, true, "changed outside GitWave")
                .unwrap();
            assert_eq!(prepare().unwrap_err().code(), codes::git::CHECKOUT_CHANGED);
            assert_eq!(
                checkout_clean(&ctx, &plan).unwrap_err().code(),
                codes::git::CHECKOUT_CHANGED
            );
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
            assert!(!path.join("file1.txt").exists());
            assert!(repo.statuses(None).unwrap().is_empty());
        }
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn prepared_checkout_keeps_its_repo_and_rechecks_changes_and_refs() {
        use crate::application::branch_checkout::{
            checkout_clean, prepare_checkout, CheckoutPreparation,
        };
        use crate::domain::branch::BranchKind;

        let (atlas_path, atlas) = build_linear_repo(2);
        let (beacon_path, beacon) = build_linear_repo(1);
        atlas
            .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        beacon
            .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Scoped checkout".into()).unwrap();
        let selected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            atlas_path.to_string_lossy().into(),
        )
        .unwrap();
        let active = add_local_repo(
            &ctx,
            workspace.id.clone(),
            beacon_path.to_string_lossy().into(),
        )
        .unwrap();
        let head = atlas.refname_to_id("HEAD").unwrap();
        let older = atlas.find_commit(head).unwrap().parent_id(0).unwrap();
        let beacon_head = beacon.refname_to_id("HEAD").unwrap();
        let target_ref = "refs/heads/topic";
        atlas
            .reference(target_ref, older, false, "fixture")
            .unwrap();
        let CheckoutPreparation::Ready(plan) = prepare_checkout(
            &ctx,
            &workspace.id,
            &selected.id,
            BranchKind::Local,
            "topic",
        )
        .unwrap() else {
            panic!("a clean local branch must prepare");
        };
        assert_eq!(plan.change_count(), 0);
        set_active_repo(&ctx, workspace.id.clone(), Some(active.id)).unwrap();
        fs::write(atlas_path.join("pending.txt"), "outside change").unwrap();
        assert_eq!(
            checkout_clean(&ctx, &plan).unwrap_err().code(),
            codes::git::DIRTY_WORKTREE
        );
        assert_eq!(atlas.refname_to_id("HEAD").unwrap(), head);
        fs::remove_file(atlas_path.join("pending.txt")).unwrap();
        atlas
            .reference(target_ref, head, true, "moved outside GitWave")
            .unwrap();
        assert_eq!(
            checkout_clean(&ctx, &plan).unwrap_err().code(),
            codes::git::CHECKOUT_CHANGED
        );
        assert_eq!(atlas.refname_to_id("HEAD").unwrap(), head);
        atlas
            .reference(target_ref, older, true, "restore fixture")
            .unwrap();
        let index = fs::read(atlas.path().join("index")).unwrap();
        let contents = fs::read(atlas_path.join("file1.txt")).unwrap();
        for path in [
            atlas.path().join("HEAD.lock"),
            atlas.path().join("index.lock"),
            atlas.path().join("logs/HEAD.lock"),
            atlas.path().join("refs/heads/topic.lock"),
        ] {
            fs::write(&path, "").unwrap();
            assert!(checkout_clean(&ctx, &plan).is_err());
            fs::remove_file(path).unwrap();
            assert_eq!(atlas.refname_to_id("HEAD").unwrap(), head);
            assert_eq!(fs::read(atlas.path().join("index")).unwrap(), index);
            assert_eq!(fs::read(atlas_path.join("file1.txt")).unwrap(), contents);
        }
        let reflog = atlas.path().join("logs/HEAD");
        let permissions = fs::metadata(&reflog).unwrap().permissions();
        let mut readonly = permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&reflog, readonly).unwrap();
        let result = checkout_clean(&ctx, &plan);
        fs::set_permissions(&reflog, permissions).unwrap();
        assert_eq!(result.unwrap_err().code(), codes::git::FS_ERROR);
        assert_eq!(atlas.refname_to_id("HEAD").unwrap(), head);
        assert_eq!(fs::read(atlas.path().join("index")).unwrap(), index);
        assert_eq!(fs::read(atlas_path.join("file1.txt")).unwrap(), contents);
        let result = checkout_clean(&ctx, &plan).unwrap();
        assert_eq!(result.local_name, "topic");
        assert_eq!(atlas.refname_to_id("HEAD").unwrap(), older);
        assert!(!atlas_path.join("file1.txt").exists());
        let head_log = atlas.reflog("HEAD").unwrap();
        assert_eq!(
            head_log.get(0).unwrap().message().unwrap(),
            Some("checkout: moving from main to topic")
        );
        drop(head_log);
        assert_eq!(beacon.refname_to_id("HEAD").unwrap(), beacon_head);
        fs::write(atlas.path().join("info/exclude"), "file1.txt\n").unwrap();
        fs::write(atlas_path.join("file1.txt"), "ignored local data").unwrap();
        let CheckoutPreparation::Ready(back) =
            prepare_checkout(&ctx, &workspace.id, &selected.id, BranchKind::Local, "main").unwrap()
        else {
            panic!("ignored files do not count as displayed changes");
        };
        assert_eq!(back.change_count(), 0);
        assert!(checkout_clean(&ctx, &back).is_err());
        assert_eq!(atlas.refname_to_id("HEAD").unwrap(), older);
        assert_eq!(
            fs::read_to_string(atlas_path.join("file1.txt")).unwrap(),
            "ignored local data"
        );
        drop((atlas, beacon));
        let _ = fs::remove_dir_all(atlas_path);
        let _ = fs::remove_dir_all(beacon_path);
    }

    #[test]
    fn prepared_checkout_uses_remote_prefixes_and_detects_both_worktrees() {
        use crate::application::branch_checkout::{
            checkout_clean, prepare_checkout, CheckoutBlock, CheckoutPreparation,
        };
        use crate::domain::branch::BranchKind;
        use crate::infrastructure::git::worktree::add_worktree;

        let (atlas_path, atlas) = build_linear_repo(2);
        atlas
            .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let linked_path = atlas_path.with_extension("linked-fixture");
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Checkout worktrees".into()).unwrap();
        let main = add_local_repo(
            &ctx,
            workspace.id.clone(),
            atlas_path.to_string_lossy().into(),
        )
        .unwrap();
        let head = atlas.refname_to_id("HEAD").unwrap();
        let older = atlas.find_commit(head).unwrap().parent_id(0).unwrap();
        atlas
            .reference("refs/heads/other", older, false, "fixture")
            .unwrap();
        // Keep the linked worktree beside the source so it is not a dirty path in Atlas.
        add_worktree(&atlas, "linked", &linked_path, "other", false, None).unwrap();
        let linked = add_local_repo(
            &ctx,
            workspace.id.clone(),
            linked_path.to_string_lossy().into(),
        )
        .unwrap();
        for (repo_id, branch, expected) in [
            (&main.id, "other", "linked"),
            (&linked.id, "main", "(main)"),
        ] {
            let blocked =
                prepare_checkout(&ctx, &workspace.id, repo_id, BranchKind::Local, branch).unwrap();
            assert!(matches!(blocked, CheckoutPreparation::Blocked {
                reason: CheckoutBlock::Worktree(name), ..
            } if name == expected));
        }
        atlas
            .find_worktree("linked")
            .unwrap()
            .lock(Some("offline fixture"))
            .unwrap();
        let offline = linked_path.with_extension("offline-worktree");
        fs::rename(&linked_path, &offline).unwrap();
        let blocked =
            prepare_checkout(&ctx, &workspace.id, &main.id, BranchKind::Local, "other").unwrap();
        fs::rename(&offline, &linked_path).unwrap();
        assert!(matches!(blocked, CheckoutPreparation::Blocked {
            reason: CheckoutBlock::Worktree(name), ..
        } if name == "linked"));
        atlas.remote("origin/team", "file:///unused").unwrap();
        atlas
            .reference(
                "refs/remotes/origin/team/nested/name",
                head,
                false,
                "fixture",
            )
            .unwrap();
        let CheckoutPreparation::Ready(plan) = prepare_checkout(
            &ctx,
            &workspace.id,
            &main.id,
            BranchKind::Remote,
            "origin/team/nested/name",
        )
        .unwrap() else {
            panic!("a clean remote branch must prepare");
        };
        assert_eq!(plan.local_name(), "nested/name");
        let config = atlas.commondir().join("config.lock");
        fs::write(&config, "other process").unwrap();
        assert_eq!(
            checkout_clean(&ctx, &plan).unwrap_err().code(),
            codes::git::FS_ERROR
        );
        assert!(atlas
            .find_branch("nested/name", git2::BranchType::Local)
            .is_err());
        assert_eq!(fs::read_to_string(&config).unwrap(), "other process");
        fs::remove_file(config).unwrap();
        assert!(checkout_clean(&ctx, &plan).unwrap().created);
        let local = atlas
            .find_branch("nested/name", git2::BranchType::Local)
            .unwrap();
        assert_eq!(
            local.upstream().unwrap().name().unwrap(),
            Some("origin/team/nested/name")
        );
        drop(local);
        drop(atlas);
        let _ = fs::remove_dir_all(linked_path);
        let _ = fs::remove_dir_all(atlas_path);
    }

    #[test]
    fn prepared_checkout_does_not_count_a_bare_head_as_occupied() {
        use crate::application::branch_checkout::{
            checkout_clean, prepare_checkout, CheckoutPreparation,
        };
        use crate::domain::branch::BranchKind;

        let (source_path, source) = build_linear_repo(2);
        let bare_path = source_path.with_extension("bare");
        let linked_path = source_path.with_extension("linked");
        let bare = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(source_path.to_str().unwrap(), &bare_path)
            .unwrap();
        let tip = bare.refname_to_id("refs/heads/main").unwrap();
        let older = bare.find_commit(tip).unwrap().parent_id(0).unwrap();
        bare.reference("refs/heads/linked", older, false, "fixture")
            .unwrap();
        let output = std::process::Command::new("git")
            .arg("--git-dir")
            .arg(&bare_path)
            .args(["worktree", "add"])
            .arg(&linked_path)
            .arg("linked")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Bare checkout".into()).unwrap();
        let linked = add_local_repo(
            &ctx,
            workspace.id.clone(),
            linked_path.to_string_lossy().into(),
        )
        .unwrap();
        let CheckoutPreparation::Ready(plan) =
            prepare_checkout(&ctx, &workspace.id, &linked.id, BranchKind::Local, "main").unwrap()
        else {
            panic!("bare HEAD does not reserve a branch");
        };
        checkout_clean(&ctx, &plan).unwrap();
        let linked = git2::Repository::open(&linked_path).unwrap();
        assert_eq!(linked.head().unwrap().name().unwrap(), "refs/heads/main");
        assert_eq!(linked.refname_to_id("HEAD").unwrap(), tip);
        drop((source, bare, linked));
        let _ = fs::remove_dir_all(linked_path);
        let _ = fs::remove_dir_all(bare_path);
        let _ = fs::remove_dir_all(source_path);
    }

    #[cfg(unix)]
    #[test]
    fn prepared_checkout_restores_paths_written_before_a_checkout_error() {
        use crate::application::branch_checkout::{
            checkout_clean, prepare_checkout, CheckoutPreparation,
        };
        use crate::domain::branch::BranchKind;
        use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};
        use std::os::unix::fs::PermissionsExt;

        let (path, repo) = build_linear_repo(2);
        let signature = git2::Signature::now("Fixture", "checkout@local").unwrap();
        let first = repo.refname_to_id("HEAD").unwrap();
        let base_tree = write_and_stage(&repo, "z/base.txt", "original directory\n");
        let base = make_commit(&repo, &signature, "base", base_tree, &[first]);
        fs::remove_file(path.join("file1.txt")).unwrap();
        let mut index = repo.index().unwrap();
        index
            .remove_path(std::path::Path::new("file1.txt"))
            .unwrap();
        index.write().unwrap();
        drop(index);
        write_and_stage(&repo, "a-added.txt", "new file before the failing path\n");
        write_and_stage(&repo, "file0.txt", "target contents\n");
        let target_tree = write_and_stage(&repo, "z/new.txt", "cannot create this file\n");
        let target = make_commit(&repo, &signature, "target", target_tree, &[base]);
        repo.reference("refs/heads/topic", target, false, "fixture")
            .unwrap();
        let base_object = repo.find_object(base, None).unwrap();
        repo.reset(&base_object, git2::ResetType::Hard, None)
            .unwrap();
        drop(base_object);

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Checkout recovery".into()).unwrap();
        let selected =
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        let CheckoutPreparation::Ready(plan) = prepare_checkout(
            &ctx,
            &workspace.id,
            &selected.id,
            BranchKind::Local,
            "topic",
        )
        .unwrap() else {
            panic!("clean checkout plan must prepare");
        };
        assert_eq!(plan.change_count(), 0);
        let index_before = fs::read(repo.path().join("index")).unwrap();
        let directory = path.join("z");
        let permissions = fs::metadata(&directory).unwrap().permissions();
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o555)).unwrap();
        if tempfile::tempfile_in(&directory).is_err() {
            let error = checkout_clean(&ctx, &plan).unwrap_err();
            fs::set_permissions(&directory, permissions).unwrap();
            assert!(!error.to_string().contains("could not restore"), "{error}");
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
            assert_eq!(fs::read(repo.path().join("index")).unwrap(), index_before);
            assert_eq!(fs::read_to_string(path.join("file0.txt")).unwrap(), "v0\n");
            assert_eq!(fs::read_to_string(path.join("file1.txt")).unwrap(), "v1\n");
            assert!(!path.join("a-added.txt").exists());
            assert!(!path.join("z/new.txt").exists());
        } else {
            fs::set_permissions(&directory, permissions).unwrap();
        }
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn working_writes_keep_explicit_repo_after_active_selection_changes() {
        let (a_path, _a) = build_linear_repo(1);
        let (b_path, _b) = build_linear_repo(1);
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Workbench".into()).unwrap();
        let ar = add_local_repo(&ctx, ws.id.clone(), a_path.to_string_lossy().into()).unwrap();
        let br = add_local_repo(&ctx, ws.id.clone(), b_path.to_string_lossy().into()).unwrap();
        fs::write(a_path.join("pending.txt"), "repo A").unwrap();
        fs::write(b_path.join("pending.txt"), "repo B").unwrap();
        set_active_repo(&ctx, ws.id.clone(), Some(br.id)).unwrap();
        stage_files(&ctx, &ws.id, Some(&ar.id), vec!["pending.txt".into()]).unwrap();
        assert!(git2::Repository::open(&a_path)
            .unwrap()
            .index()
            .unwrap()
            .get_path(std::path::Path::new("pending.txt"), 0)
            .is_some());
        assert!(git2::Repository::open(&b_path)
            .unwrap()
            .index()
            .unwrap()
            .get_path(std::path::Path::new("pending.txt"), 0)
            .is_none());
        unstage_files(&ctx, &ws.id, Some(&ar.id), vec!["pending.txt".into()]).unwrap();
        assert!(git2::Repository::open(&a_path)
            .unwrap()
            .index()
            .unwrap()
            .get_path(std::path::Path::new("pending.txt"), 0)
            .is_none());
        ignore_path(&ctx, &ws.id, Some(&ar.id), "*.cache".into()).unwrap();
        assert!(a_path.join(".gitignore").exists());
        assert!(!b_path.join(".gitignore").exists());
        discard_changes(&ctx, &ws.id, Some(&ar.id), vec!["pending.txt".into()]).unwrap();
        assert!(!a_path.join("pending.txt").exists());
        assert_eq!(
            fs::read_to_string(b_path.join("pending.txt")).unwrap(),
            "repo B"
        );
        let other_ws = create_workspace(&ctx, "Other".into()).unwrap();
        assert!(stage_files(&ctx, &other_ws.id, Some(&ar.id), vec!["pending.txt".into()]).is_err());
        cleanup(&a_path);
        cleanup(&b_path);
    }

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }

    fn occupied_dest(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gitwave-clone-guard-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create dest");
        fs::write(dir.join("existing.txt"), "user data\n").expect("seed dest");
        dir
    }

    #[test]
    fn clone_refuses_nonempty_dest_without_replace() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Ws".into()).expect("create");
        let dest = occupied_dest("refuse");
        let dest_str = dest.to_string_lossy().to_string();
        let err = clone_repo(
            &ctx,
            ws.id,
            "https://github.com/o/r.git".into(),
            dest_str.clone(),
            false,
            None,
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(err.code(), codes::usecases::CLONE_DEST_NOT_EMPTY);
        // Nothing deleted: the user's data is intact, no network touched.
        assert_eq!(
            fs::read_to_string(dest.join("existing.txt")).unwrap(),
            "user data\n"
        );
        cleanup(&dest);
    }

    #[test]
    fn clone_replace_clears_dest_before_cloning() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Ws".into()).expect("create");
        let dest = occupied_dest("replace");
        let dest_str = dest.to_string_lossy().to_string();
        // Unroutable host: fails fast in clone_remote, AFTER the guard and
        // the explicit clear — proving replace_dest really clears.
        let err = clone_repo(
            &ctx,
            ws.id,
            "https://invalid.invalid/o/r.git".into(),
            dest_str,
            true,
            None,
            None,
            None,
        )
        .unwrap_err();
        assert_ne!(err.code(), codes::usecases::CLONE_DEST_NOT_EMPTY);
        assert!(
            !dest.join("existing.txt").exists(),
            "confirmed retry must clear the dest first"
        );
        cleanup(&dest);
    }

    #[test]
    fn create_then_list() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).expect("create");
        assert_eq!(ws.name, "Default");
        assert!(ws.id.starts_with("ws-"));
        let list = list_workspaces(&ctx).expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, ws.id);
    }

    #[test]
    fn update_settings_normalizes_blank_templates_to_default() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Ws".into()).expect("create");
        let mut settings = WorkspaceSettings::default();
        settings.prompt_templates.commit = Some("   ".into());
        settings.prompt_templates.pr = Some("Custom PR prompt.".into());
        update_workspace_settings(&ctx, ws.id.clone(), settings).expect("update");
        let stored = get_workspace(&ctx, ws.id).expect("get").settings;
        assert_eq!(stored.prompt_templates.commit, None, "blank means default");
        assert_eq!(
            stored.prompt_templates.pr.as_deref(),
            Some("Custom PR prompt.")
        );
    }

    #[test]
    fn empty_name_rejected() {
        let ctx = fresh_ctx();
        let err = create_workspace(&ctx, "   ".into()).expect_err("empty");
        assert_eq!(err.category(), "Protocol");
    }

    #[test]
    fn rename_then_delete() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let renamed = rename_workspace(&ctx, ws.id.clone(), "  Renamed  ".into()).expect("rename");
        let ws_after = ctx.workspaces.lock().unwrap().get(&ws.id).unwrap().unwrap();
        assert_eq!(ws_after.name, "Renamed");
        assert_eq!(renamed.id, ws_after.id);
        assert_eq!(renamed.name, ws_after.name);
        assert_eq!(renamed.updated_at, ws_after.updated_at);
        delete_workspace(&ctx, ws.id.clone()).expect("delete");
        let after = ctx.workspaces.lock().unwrap().get(&ws.id).unwrap();
        assert!(after.is_none());
    }

    #[test]
    fn workspace_import_returns_saved_repository_rows_in_transfer_order() {
        let context = fresh_ctx();
        let directory = tempfile::tempdir().unwrap();
        let atlas = directory.path().join("Atlas");
        let beacon = directory.path().join("Beacon");
        git2::Repository::init(&atlas).unwrap();
        git2::Repository::init(&beacon).unwrap();
        let path = directory.path().join("workspace.json");
        let repos = [&atlas, &directory.path().join("Missing"), &beacon]
            .into_iter()
            .map(|path| path.to_str().unwrap().to_owned())
            .collect();
        let transfer = WorkspaceTransfer {
            version: 1,
            name: "Import".into(),
            repos,
        };
        std::fs::write(&path, serde_json::to_vec(&transfer).unwrap()).unwrap();

        let workspace =
            import_workspace_with_repos(&context, path.to_str().unwrap(), None).unwrap();
        assert_eq!(workspace.name, "Import");
        assert_eq!(
            workspace
                .repos
                .iter()
                .map(|repo| repo.path.as_str())
                .collect::<Vec<_>>(),
            [atlas.to_str().unwrap(), beacon.to_str().unwrap()]
        );
        assert_eq!(
            workspace,
            get_workspace(&context, workspace.id.clone()).unwrap()
        );
    }

    #[test]
    fn workspace_import_rejects_transfer_files_larger_than_64_mib() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len(64 * 1024 * 1024 + 1).unwrap();
        let error = read_workspace_transfer(file.path().to_str().unwrap()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("64 MiB"));
    }

    #[test]
    fn set_active_repo_roundtrip() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        set_active_repo(&ctx, ws.id.clone(), Some("r-1".into())).unwrap();
        let after = ctx.workspaces.lock().unwrap().get(&ws.id).unwrap().unwrap();
        assert_eq!(after.last_active_repo_id.as_deref(), Some("r-1"));
        set_active_repo(&ctx, ws.id.clone(), None).unwrap();
        let after = ctx.workspaces.lock().unwrap().get(&ws.id).unwrap().unwrap();
        assert_eq!(after.last_active_repo_id, None);
    }

    // ─── Repo use case tests ─────────────────────────────────────────────

    #[test]
    fn init_repo_creates_and_persists() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let tmp = std::env::temp_dir().join(format!("gitwave-uc-init-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        let repo =
            init_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string()).expect("init_repo");
        assert_eq!(repo.workspace_id, ws.id);
        assert!(tmp.join(".git").exists());

        let list = list_repos(&ctx, ws.id).expect("list_repos");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, repo.id);

        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn add_local_repo_requires_valid_git_path() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let tmp = std::env::temp_dir().join(format!("gitwave-uc-local-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let err = add_local_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string())
            .expect_err("not a repo");
        assert_eq!(err.category(), "Protocol");

        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn add_local_repo_then_remove() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let tmp = std::env::temp_dir().join(format!("gitwave-uc-addremove-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        crate::infrastructure::git::repo_adapter::init(&tmp).expect("init");

        let repo = add_local_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string())
            .expect("add_local_repo");
        assert_eq!(list_repos(&ctx, ws.id.clone()).unwrap().len(), 1);

        remove_repo(&ctx, ws.id.clone(), repo.id).expect("remove_repo");
        assert_eq!(list_repos(&ctx, ws.id).unwrap().len(), 0);

        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn list_repos_marks_missing_when_path_deleted() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let tmp = std::env::temp_dir().join(format!("gitwave-uc-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        crate::infrastructure::git::repo_adapter::init(&tmp).expect("init");

        add_local_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string()).expect("add");
        fs::remove_dir_all(&tmp).expect("delete path");

        let list = list_repos(&ctx, ws.id.clone()).expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].status, RepoStatus::Missing);

        // Restore path → list should flip back to Active
        fs::create_dir_all(&tmp).unwrap();
        crate::infrastructure::git::repo_adapter::init(&tmp).expect("re-init");
        let list = list_repos(&ctx, ws.id).expect("list after restore");
        assert_eq!(list[0].status, RepoStatus::Active);

        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn add_local_repos_adds_all_in_order() {
        let (a_path, _a) = build_linear_repo(1);
        let (b_path, _b) = build_linear_repo(1);
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();

        let summary = add_local_repos(
            &ctx,
            &ws.id,
            vec![
                a_path.to_string_lossy().to_string(),
                b_path.to_string_lossy().to_string(),
            ],
        )
        .unwrap();
        assert_eq!(summary.added.len(), 2);
        assert!(summary.skipped.is_empty());
        assert!(summary.failed.is_empty());

        let listed: Vec<String> = list_repos(&ctx, ws.id.clone())
            .unwrap()
            .iter()
            .map(|r| r.path.clone())
            .collect();
        assert_eq!(
            listed,
            vec![
                a_path.to_string_lossy().to_string(),
                b_path.to_string_lossy().to_string(),
            ],
            "tabs must follow selection order"
        );

        let _ = fs::remove_dir_all(&a_path);
        let _ = fs::remove_dir_all(&b_path);
    }

    #[test]
    fn add_local_repos_skips_existing_and_batch_duplicates() {
        let (existing_path, _existing) = build_linear_repo(1);
        let (new_path, _new) = build_linear_repo(1);
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        add_local_repo(
            &ctx,
            ws.id.clone(),
            existing_path.to_string_lossy().to_string(),
        )
        .expect("seed repo");

        let existing = existing_path.to_string_lossy().to_string();
        let new = new_path.to_string_lossy().to_string();
        let summary = add_local_repos(
            &ctx,
            &ws.id,
            vec![existing.clone(), new.clone(), new.clone()],
        )
        .unwrap();

        assert_eq!(summary.added.len(), 1);
        assert_eq!(summary.added[0].path, new);
        assert_eq!(summary.skipped, vec![existing, new]);
        assert!(summary.failed.is_empty());
        assert_eq!(list_repos(&ctx, ws.id.clone()).unwrap().len(), 2);

        let _ = fs::remove_dir_all(&existing_path);
        let _ = fs::remove_dir_all(&new_path);
    }

    #[test]
    fn add_local_repos_reports_invalid_without_aborting() {
        let (a_path, _a) = build_linear_repo(1);
        let (b_path, _b) = build_linear_repo(1);
        let bad_path =
            std::env::temp_dir().join(format!("gitwave-uc-bad-add-{}", std::process::id()));
        let _ = fs::remove_dir_all(&bad_path);
        fs::create_dir_all(&bad_path).unwrap();

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let bad = bad_path.to_string_lossy().to_string();
        let summary = add_local_repos(
            &ctx,
            &ws.id,
            vec![
                a_path.to_string_lossy().to_string(),
                bad.clone(),
                b_path.to_string_lossy().to_string(),
            ],
        )
        .unwrap();

        assert_eq!(
            summary.added.len(),
            2,
            "valid paths on both sides must be added"
        );
        assert_eq!(summary.failed.len(), 1);
        assert_eq!(summary.failed[0].path, bad);
        assert_eq!(summary.failed[0].error.category(), "Protocol");
        assert!(summary.skipped.is_empty());
        assert_eq!(list_repos(&ctx, ws.id.clone()).unwrap().len(), 2);

        let _ = fs::remove_dir_all(&a_path);
        let _ = fs::remove_dir_all(&b_path);
        let _ = fs::remove_dir_all(&bad_path);
    }

    #[test]
    fn relink_repo_updates_path() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let old = std::env::temp_dir().join(format!("gitwave-uc-old-{}", std::process::id()));
        let new_p = std::env::temp_dir().join(format!("gitwave-uc-new-{}", std::process::id()));
        let _ = fs::remove_dir_all(&old);
        let _ = fs::remove_dir_all(&new_p);
        fs::create_dir_all(&old).unwrap();
        crate::infrastructure::git::repo_adapter::init(&old).expect("init old");
        fs::create_dir_all(&new_p).unwrap();
        crate::infrastructure::git::repo_adapter::init(&new_p).expect("init new");

        let repo = add_local_repo(&ctx, ws.id.clone(), old.to_string_lossy().to_string())
            .expect("add_local_repo");
        relink_repo(
            &ctx,
            ws.id.clone(),
            repo.id.clone(),
            new_p.to_string_lossy().to_string(),
        )
        .expect("relink");

        let list = list_repos(&ctx, ws.id).unwrap();
        assert_eq!(list[0].path, new_p.to_string_lossy().to_string());

        fs::remove_dir_all(&old).ok();
        fs::remove_dir_all(&new_p).ok();
    }

    #[test]
    fn relink_repo_stores_replacement_path_and_marks_active() {
        use std::path::PathBuf;

        struct TempTree(PathBuf);
        impl TempTree {
            fn create(name: &str) -> Self {
                let path = std::env::temp_dir()
                    .join(format!("gitwave-uc-relink-{name}-{}", std::process::id()));
                let _ = fs::remove_dir_all(&path);
                fs::create_dir_all(&path).unwrap();
                Self(path)
            }
        }
        impl Drop for TempTree {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let old = TempTree::create("missing");
        let replacement = TempTree::create("replacement");
        let kept = TempTree::create("kept");
        crate::infrastructure::git::repo_adapter::init(&old.0).expect("init missing checkout");
        crate::infrastructure::git::repo_adapter::init(&replacement.0)
            .expect("init replacement checkout");
        crate::infrastructure::git::repo_adapter::init(&kept.0).expect("init kept checkout");

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let missing_path = old.0.to_string_lossy().into_owned();
        let replacement_path = replacement.0.to_string_lossy().into_owned();
        let kept_path = kept.0.to_string_lossy().into_owned();
        assert_ne!(missing_path, replacement_path);

        let repo = add_local_repo(&ctx, ws.id.clone(), missing_path.clone()).expect("add missing");
        let kept_repo = add_local_repo(&ctx, ws.id.clone(), kept_path.clone()).expect("add kept");
        fs::remove_dir_all(&old.0).expect("delete the original checkout");

        let missing = list_repos(&ctx, ws.id.clone()).expect("mark missing");
        assert_eq!(missing.len(), 2);
        assert_eq!(missing[0].id, repo.id);
        assert_eq!(missing[0].path, missing_path);
        assert_eq!(missing[0].status, RepoStatus::Missing);
        assert!(missing[0].missing_since.is_some());
        assert_eq!(missing[1].id, kept_repo.id);
        assert_eq!(missing[1].path, kept_path);
        assert_eq!(missing[1].status, RepoStatus::Active);

        relink_repo(
            &ctx,
            ws.id.clone(),
            repo.id.clone(),
            replacement_path.clone(),
        )
        .expect("relink");

        let stored = get_workspace(&ctx, ws.id.clone())
            .expect("read stored catalog")
            .repos;
        assert_eq!(stored.len(), 2);
        assert_eq!(stored[0].id, repo.id);
        assert_eq!(stored[0].path, replacement_path);
        assert_eq!(stored[0].status, RepoStatus::Active);
        assert!(stored[0].missing_since.is_none());
        assert_eq!(stored[1].id, kept_repo.id);
        assert_eq!(stored[1].path, kept_path);
        assert_eq!(stored[1].status, RepoStatus::Active);

        let listed = list_repos(&ctx, ws.id).expect("refresh after relink");
        assert_eq!(listed[0].id, repo.id);
        assert_eq!(listed[0].path, replacement_path);
        assert_eq!(listed[0].status, RepoStatus::Active);
        assert!(listed[0].missing_since.is_none());
        assert_eq!(listed[1].id, kept_repo.id);
        assert_eq!(listed[1].path, kept_path);
        assert_eq!(listed[1].status, RepoStatus::Active);
    }

    // ─── History / diff / blame use case tests ──────────────────────────

    #[test]
    fn get_commit_log_linear_repo() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let tmp = std::env::temp_dir().join(format!("gitwave-history-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);

        // Set up a workspace with an active repo
        init_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string()).unwrap();
        let repos = list_repos(&ctx, ws.id.clone()).unwrap();
        let repo_ref = &repos[0];
        set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id.clone())).unwrap();

        // Build commits using git2 directly
        let git_repo = ctx.open_repo(&tmp.to_string_lossy()).unwrap();
        let sig = git2::Signature::now("Test", "test@local").unwrap();
        for i in 0..3u32 {
            let path = tmp.join(format!("file{i}.txt"));
            fs::write(&path, format!("v{i}\n")).unwrap();
            let mut index = git_repo.index().unwrap();
            index
                .add_path(std::path::Path::new(&format!("file{i}.txt")))
                .unwrap();
            let tree_oid = index.write_tree().unwrap();
            let tree = git_repo.find_tree(tree_oid).unwrap();
            let parent = if i == 0 {
                None
            } else {
                Some(git_repo.head().unwrap().peel_to_commit().unwrap())
            };
            let parents: Vec<&git2::Commit> = parent.iter().collect();
            git_repo
                .commit(
                    Some("HEAD"),
                    &sig,
                    &sig,
                    &format!("commit {i}"),
                    &tree,
                    &parents,
                )
                .unwrap();
        }

        let log = get_commit_log(&ctx, &ws.id, 10, None).expect("get_commit_log");
        cleanup(&tmp);

        assert_eq!(log.len(), 3, "expected 3 commits");
        for c in &log {
            assert!(!c.sha.is_empty());
        }
    }

    #[test]
    fn add_worktree_in_repo_ignores_a_later_active_repository() {
        let (active_path, active) = build_linear_repo(1);
        let (selected_path, selected) = build_linear_repo(1);
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Pinned worktree".into()).unwrap();
        let active_entry = add_local_repo(
            &ctx,
            workspace.id.clone(),
            active_path.to_string_lossy().into_owned(),
        )
        .unwrap();
        let selected_entry = add_local_repo(
            &ctx,
            workspace.id.clone(),
            selected_path.to_string_lossy().into_owned(),
        )
        .unwrap();
        set_active_repo(&ctx, workspace.id.clone(), Some(active_entry.id)).unwrap();
        let before: Vec<_> = list_repos(&ctx, workspace.id.clone())
            .unwrap()
            .into_iter()
            .map(|repo| repo.path)
            .collect();
        let destination = selected_path
            .parent()
            .unwrap()
            .join(format!("gitwave-pinned-wt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&destination);

        let info = add_worktree_in_repo(
            &ctx,
            &workspace.id,
            &selected_entry.id,
            "pinned".into(),
            destination.to_string_lossy().into_owned(),
            "pinned".into(),
            true,
            None,
        )
        .unwrap();
        let linked = git2::Repository::open(&destination).unwrap();
        let linked_branch = linked.head().unwrap().shorthand().unwrap().to_string();
        let selected_head = selected.head().unwrap().shorthand().unwrap().to_string();
        let selected_has_branch = selected
            .find_branch("pinned", git2::BranchType::Local)
            .is_ok();
        let active_has_branch = active
            .find_branch("pinned", git2::BranchType::Local)
            .is_ok();
        let after: Vec<_> = list_repos(&ctx, workspace.id.clone())
            .unwrap()
            .into_iter()
            .map(|repo| repo.path)
            .collect();
        drop(linked);
        let _ = fs::remove_dir_all(&active_path);
        let _ = fs::remove_dir_all(&selected_path);
        let _ = fs::remove_dir_all(&destination);

        assert_eq!(info.branch.as_deref(), Some("pinned"));
        assert_eq!(linked_branch, "pinned");
        assert_eq!(selected_head, "main");
        assert!(selected_has_branch);
        assert!(!active_has_branch);
        assert_eq!(before, after);
    }

    // ─── fetch: remote=None fans out to every configured remote ─────────

    use crate::infrastructure::git::test_helpers::{
        build_linear_repo, init_empty_repo, make_commit, write_and_stage,
    };

    fn uc_sig() -> git2::Signature<'static> {
        git2::Signature::now("Test", "test@local").unwrap()
    }

    #[test]
    fn fetch_without_remote_updates_every_remote() {
        let (origin_path, origin) = build_linear_repo(1);
        let (gitlab_path, gitlab) = build_linear_repo(1);
        let local_path = origin_path.with_extension("clone");
        let local = git2::Repository::clone(origin_path.to_str().unwrap(), &local_path).unwrap();
        crate::infrastructure::git::remote::add_remote(
            &local,
            "gitlab",
            gitlab_path.to_str().unwrap(),
        )
        .unwrap();

        // A new commit on origin (child of what local cloned) plus gitlab's
        // own unrelated tip; neither is known to local before the fetch.
        let base = local.head().unwrap().peel_to_commit().unwrap().id();
        let tree = write_and_stage(&origin, "from-origin.txt", "o\n");
        let origin_tip = make_commit(&origin, &uc_sig(), "origin tip", tree, &[base]);
        let gitlab_tip = gitlab.head().unwrap().peel_to_commit().unwrap().id();

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let repo_ref = add_local_repo(
            &ctx,
            ws.id.clone(),
            local_path.to_string_lossy().to_string(),
        )
        .expect("add_local_repo");
        set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id)).unwrap();

        fetch(&ctx, &ws.id, None, None, None, None, None, "test-req")
            .expect("fetch without a remote name");

        let local = git2::Repository::open(&local_path).unwrap();
        assert_eq!(
            local
                .find_reference("refs/remotes/origin/main")
                .unwrap()
                .target()
                .unwrap(),
            origin_tip,
            "origin's remote-tracking ref must advance"
        );
        assert_eq!(
            local
                .find_reference("refs/remotes/gitlab/main")
                .unwrap()
                .target()
                .unwrap(),
            gitlab_tip,
            "the second remote (gitlab) must be fetched too"
        );

        let _ = fs::remove_dir_all(&origin_path);
        let _ = fs::remove_dir_all(&gitlab_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn fetch_targets_the_explicit_repo_even_if_another_repo_is_active() {
        let (origin_path, origin) = build_linear_repo(1);
        let atlas_path = origin_path.with_extension("atlas");
        let beacon_path = origin_path.with_extension("beacon");
        let atlas = git2::Repository::clone(origin_path.to_str().unwrap(), &atlas_path).unwrap();
        let beacon = git2::Repository::clone(origin_path.to_str().unwrap(), &beacon_path).unwrap();
        let initial_head = atlas.head().unwrap().target().unwrap();
        let beacon_head = beacon.head().unwrap().target().unwrap();
        let tree = write_and_stage(&origin, "upstream.txt", "fixture upstream\n");
        let remote_tip = make_commit(&origin, &uc_sig(), "upstream tip", tree, &[initial_head]);

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Fetch scope".into()).unwrap();
        let selected =
            add_local_repo(&ctx, ws.id.clone(), atlas_path.to_string_lossy().into()).unwrap();
        let active =
            add_local_repo(&ctx, ws.id.clone(), beacon_path.to_string_lossy().into()).unwrap();
        set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();
        assert_eq!(
            atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
            initial_head
        );

        let missing = fetch(
            &ctx,
            &ws.id,
            Some("missing repo"),
            None,
            None,
            None,
            None,
            "invalid-target",
        )
        .unwrap_err();
        assert_eq!(missing.code(), codes::usecases::REPO_NOT_FOUND);
        assert_eq!(
            atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
            initial_head
        );
        fetch(
            &ctx,
            &ws.id,
            Some(&selected.id),
            None,
            None,
            None,
            None,
            "atlas-fetch",
        )
        .unwrap();
        assert_eq!(
            atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
            remote_tip
        );
        assert_eq!(atlas.head().unwrap().target().unwrap(), initial_head);
        assert_eq!(beacon.head().unwrap().target().unwrap(), beacon_head);
        assert_eq!(
            beacon.refname_to_id("refs/remotes/origin/main").unwrap(),
            beacon_head
        );
        assert!(!atlas_path.join("upstream.txt").exists());
        assert_eq!(
            get_workspace(&ctx, ws.id).unwrap().last_active_repo_id,
            Some(active.id)
        );

        drop(atlas);
        drop(beacon);
        drop(origin);
        cleanup(&atlas_path);
        cleanup(&beacon_path);
        cleanup(&origin_path);
    }

    #[test]
    fn pull_fast_forwards_only_the_explicit_repo() {
        let (origin_path, origin) = build_linear_repo(1);
        let atlas_path = origin_path.with_extension("atlas");
        let beacon_path = origin_path.with_extension("beacon");
        let atlas = git2::Repository::clone(origin_path.to_str().unwrap(), &atlas_path).unwrap();
        let beacon = git2::Repository::clone(origin_path.to_str().unwrap(), &beacon_path).unwrap();
        let initial_head = atlas.head().unwrap().target().unwrap();
        let tree = write_and_stage(&origin, "upstream.txt", "fixture upstream\n");
        let tip = make_commit(&origin, &uc_sig(), "upstream tip", tree, &[initial_head]);

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Pull scope".into()).unwrap();
        let selected =
            add_local_repo(&ctx, ws.id.clone(), atlas_path.to_string_lossy().into()).unwrap();
        let active =
            add_local_repo(&ctx, ws.id.clone(), beacon_path.to_string_lossy().into()).unwrap();
        set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();

        let missing = pull(
            &ctx,
            &ws.id,
            Some("missing repo"),
            None,
            PullOptions::default(),
            None,
            None,
            None,
            "invalid-target",
        )
        .unwrap_err();
        assert_eq!(missing.code(), codes::usecases::REPO_NOT_FOUND);
        assert_eq!(
            atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
            initial_head
        );
        assert_eq!(atlas.head().unwrap().target().unwrap(), initial_head);

        let changed = pull(
            &ctx,
            &ws.id,
            Some(&selected.id),
            None,
            PullOptions {
                expected_destination: Some("last-shown-branch".into()),
                ..PullOptions::default()
            },
            None,
            None,
            None,
            "changed-destination",
        )
        .unwrap_err();
        assert_eq!(changed.code(), codes::git::PULL_DESTINATION_CHANGED);
        assert_eq!(
            atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
            initial_head
        );

        pull(
            &ctx,
            &ws.id,
            Some(&selected.id),
            Some("origin".to_owned()),
            PullOptions {
                branch: Some("main".to_owned()),
                expected_destination: Some("main".to_owned()),
                ..PullOptions::default()
            },
            None,
            None,
            None,
            "atlas-pull",
        )
        .unwrap();
        assert_eq!(
            atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
            tip
        );
        assert_eq!(atlas.head().unwrap().target().unwrap(), tip);
        let worktree = fs::read_to_string(atlas_path.join("upstream.txt")).unwrap();
        assert!(worktree.lines().eq(["fixture upstream"]));
        assert_eq!(
            beacon.refname_to_id("refs/remotes/origin/main").unwrap(),
            initial_head
        );
        assert_eq!(beacon.head().unwrap().target().unwrap(), initial_head);
        assert!(!beacon_path.join("upstream.txt").exists());
        assert_eq!(
            get_workspace(&ctx, ws.id).unwrap().last_active_repo_id,
            Some(active.id)
        );

        drop(atlas);
        drop(beacon);
        drop(origin);
        cleanup(&atlas_path);
        cleanup(&beacon_path);
        cleanup(&origin_path);
    }

    #[test]
    fn push_targets_only_the_explicit_repo_and_its_tip_tags() {
        let (source_path, source) = build_linear_repo(1);
        let origin_path = source_path.with_extension("origin");
        let atlas_path = source_path.with_extension("atlas");
        let beacon_path = source_path.with_extension("beacon");
        let origin = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(source_path.to_str().unwrap(), &origin_path)
            .unwrap();
        let atlas = git2::Repository::clone(origin_path.to_str().unwrap(), &atlas_path).unwrap();
        let beacon = git2::Repository::clone(origin_path.to_str().unwrap(), &beacon_path).unwrap();
        let initial = origin.refname_to_id("refs/heads/main").unwrap();
        let tree = write_and_stage(&atlas, "atlas.txt", "from Atlas\n");
        let atlas_tip = make_commit(&atlas, &uc_sig(), "Atlas tip", tree, &[initial]);
        let beacon_tree = write_and_stage(&beacon, "beacon.txt", "from Beacon\n");
        let beacon_tip = make_commit(&beacon, &uc_sig(), "Beacon tip", beacon_tree, &[initial]);
        let annotated = atlas
            .tag(
                "fixture-tip",
                &atlas.find_object(atlas_tip, None).unwrap(),
                &uc_sig(),
                "Atlas fixture release",
                false,
            )
            .unwrap();
        atlas
            .tag_lightweight(
                "fixture-older",
                &atlas.find_object(initial, None).unwrap(),
                false,
            )
            .unwrap();

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Push scope".into()).unwrap();
        let selected =
            add_local_repo(&ctx, ws.id.clone(), atlas_path.to_string_lossy().into()).unwrap();
        let active =
            add_local_repo(&ctx, ws.id.clone(), beacon_path.to_string_lossy().into()).unwrap();
        set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();

        let missing = push(
            &ctx,
            &ws.id,
            Some("unknown repository"),
            None,
            PushRequest::default(),
            None,
            None,
            None,
            "missing-push",
        )
        .unwrap_err();
        assert_eq!(missing.code(), codes::usecases::REPO_NOT_FOUND);
        assert_eq!(origin.refname_to_id("refs/heads/main").unwrap(), initial);

        push(
            &ctx,
            &ws.id,
            Some(&selected.id),
            Some("origin".into()),
            PushRequest::default(),
            None,
            None,
            None,
            "atlas-push",
        )
        .unwrap();
        assert_eq!(origin.refname_to_id("refs/heads/main").unwrap(), atlas_tip);
        assert!(origin.find_reference("refs/tags/fixture-tip").is_err());
        atlas
            .branch("side", &atlas.find_commit(initial).unwrap(), false)
            .unwrap();
        atlas.set_head("refs/heads/side").unwrap();
        atlas
            .checkout_head(Some(git2::build::CheckoutBuilder::default().force()))
            .unwrap();
        push(
            &ctx,
            &ws.id,
            Some(&selected.id),
            Some("origin".into()),
            PushRequest {
                tags: true,
                branch: Some("main".into()),
                ..PushRequest::default()
            },
            None,
            None,
            None,
            "atlas-tip-tag",
        )
        .unwrap();
        assert_eq!(
            origin.refname_to_id("refs/tags/fixture-tip").unwrap(),
            annotated
        );
        assert_eq!(
            origin
                .find_object(annotated, None)
                .unwrap()
                .peel_to_commit()
                .unwrap()
                .id(),
            atlas_tip
        );
        assert_eq!(atlas.head().unwrap().shorthand().unwrap(), "side");
        assert!(origin.find_reference("refs/heads/side").is_err());
        assert!(origin.find_reference("refs/tags/fixture-older").is_err());
        assert_eq!(beacon.head().unwrap().target().unwrap(), beacon_tip);
        assert_eq!(
            beacon.refname_to_id("refs/remotes/origin/main").unwrap(),
            initial
        );
        assert_eq!(
            get_workspace(&ctx, ws.id).unwrap().last_active_repo_id,
            Some(active.id)
        );

        drop(atlas);
        drop(beacon);
        drop(origin);
        drop(source);
        cleanup(&atlas_path);
        cleanup(&beacon_path);
        cleanup(&origin_path);
        cleanup(&source_path);
    }

    #[test]
    fn save_stash_checks_the_active_target_before_waiting_for_sync() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Stash before sync".into()).unwrap();
        let sync_lock = workspace_sync_lock(&ws.id);
        let guard = sync_lock.lock().unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            send.send(save_stash(&ctx, &ws.id, None, None, true))
                .unwrap();
        });
        let result = receive.recv_timeout(std::time::Duration::from_secs(3));
        drop(guard);
        worker.join().unwrap();
        let error = result
            .expect("target validation before the sync lock")
            .unwrap_err();
        assert_eq!(error.code(), codes::usecases::NO_ACTIVE_REPO);
    }

    #[test]
    fn stash_save_list_and_diff_use_the_selected_repository() {
        let (atlas_path, atlas) = build_linear_repo(1);
        let (beacon_path, beacon) = build_linear_repo(1);
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Stash scope".into()).unwrap();
        let selected =
            add_local_repo(&ctx, ws.id.clone(), atlas_path.to_string_lossy().into()).unwrap();
        let active =
            add_local_repo(&ctx, ws.id.clone(), beacon_path.to_string_lossy().into()).unwrap();
        set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();

        let atlas_head = atlas.head().unwrap().target().unwrap();
        let beacon_head = beacon.head().unwrap().target().unwrap();
        for (repo, name, content) in [
            (&atlas, "atlas-only.txt", "staged Atlas change\n"),
            (&beacon, "beacon-only.txt", "staged Beacon change\n"),
        ] {
            fs::write(repo.workdir().unwrap().join(name), content).unwrap();
            let mut index = repo.index().unwrap();
            index
                .read_tree(&repo.head().unwrap().peel_to_tree().unwrap())
                .unwrap();
            index.add_path(std::path::Path::new(name)).unwrap();
            index.write().unwrap();
        }
        fs::write(atlas_path.join("notes.txt"), "untracked Atlas change\n").unwrap();
        let beacon_index = fs::read(beacon.path().join("index")).unwrap();

        let error = save_stash(&ctx, &ws.id, Some("unknown repository"), None, true).unwrap_err();
        assert_eq!(error.code(), codes::usecases::REPO_NOT_FOUND);
        assert!(atlas.find_reference("refs/stash").is_err());
        assert!(beacon.find_reference("refs/stash").is_err());

        let oid = save_stash(
            &ctx,
            &ws.id,
            Some(&selected.id),
            Some("Atlas fixture".into()),
            true,
        )
        .unwrap();
        let stash = atlas
            .find_commit(git2::Oid::from_str(&oid).unwrap())
            .unwrap();
        assert_eq!(stash.parent_id(0).unwrap(), atlas_head);
        assert!(stash.message().unwrap().contains("Atlas fixture"));
        assert!(stash
            .parent(1)
            .unwrap()
            .tree()
            .unwrap()
            .get_name("atlas-only.txt")
            .is_some());
        assert!(stash
            .parent(2)
            .unwrap()
            .tree()
            .unwrap()
            .get_name("notes.txt")
            .is_some());
        assert_eq!(atlas.refname_to_id("refs/stash").unwrap(), stash.id());
        assert!(!atlas_path.join("atlas-only.txt").exists());
        assert!(!atlas_path.join("notes.txt").exists());
        assert_eq!(beacon.head().unwrap().target().unwrap(), beacon_head);
        assert!(beacon.find_reference("refs/stash").is_err());
        assert_eq!(fs::read(beacon.path().join("index")).unwrap(), beacon_index);
        assert_eq!(
            fs::read_to_string(beacon_path.join("beacon-only.txt")).unwrap(),
            "staged Beacon change\n"
        );
        let entries = list_stashes(&ctx, &ws.id, Some(&selected.id)).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].oid, oid);
        assert!(list_stashes(&ctx, &ws.id, None).unwrap().is_empty());
        let unknown = list_stashes(&ctx, &ws.id, Some("unknown repository")).unwrap_err();
        assert_eq!(unknown.code(), codes::usecases::REPO_NOT_FOUND);
        let diff = get_stash_diff(&ctx, &ws.id, Some(&selected.id), &oid, None).unwrap();
        assert!(diff.files.iter().any(|file| file.path == "atlas-only.txt"));
        assert!(diff
            .files
            .iter()
            .any(|file| file.path == "notes.txt" && file.untracked == Some(true)));
        let tracked = get_stash_diff(&ctx, &ws.id, Some(&selected.id), &oid, Some(false)).unwrap();
        assert_eq!(tracked.files.len(), 1);
        assert_eq!(tracked.files[0].path, "atlas-only.txt");
        assert!(get_stash_diff(&ctx, &ws.id, Some(&active.id), &oid, None).is_err());
        assert_eq!(
            get_workspace(&ctx, ws.id).unwrap().last_active_repo_id,
            Some(active.id)
        );

        drop(stash);
        drop(atlas);
        drop(beacon);
        cleanup(&atlas_path);
        cleanup(&beacon_path);
    }

    #[test]
    fn stash_actions_reject_a_replaced_row_and_use_the_selected_repo() {
        let (atlas_path, atlas) = build_linear_repo(1);
        let (beacon_path, beacon) = build_linear_repo(1);
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Stash action scope".into()).unwrap();
        let selected =
            add_local_repo(&ctx, ws.id.clone(), atlas_path.to_string_lossy().into()).unwrap();
        let active =
            add_local_repo(&ctx, ws.id.clone(), beacon_path.to_string_lossy().into()).unwrap();
        set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();
        let selection = Some(selected.id.as_str());

        let first_file = atlas_path.join("first.txt");
        let second_file = atlas_path.join("second.txt");
        fs::write(&first_file, "First stash\n").unwrap();
        let first = save_stash(&ctx, &ws.id, selection, Some("first".into()), true).unwrap();
        let stale = list_stashes(&ctx, &ws.id, selection).unwrap().remove(0);
        fs::write(&second_file, "Second stash\n").unwrap();
        let second = save_stash(&ctx, &ws.id, selection, Some("second".into()), true).unwrap();
        let entries = list_stashes(&ctx, &ws.id, selection).unwrap();
        assert_eq!(
            entries.iter().map(|e| e.oid.as_str()).collect::<Vec<_>>(),
            [&second, &first]
        );

        for action in [StashAction::Apply, StashAction::Pop, StashAction::Drop] {
            let error = update_stash(&ctx, &ws.id, &selected.id, &stale, action).unwrap_err();
            assert_eq!(error.code(), codes::git::STASH_LIST_CHANGED);
        }
        assert!(!first_file.exists() && !second_file.exists());
        assert_eq!(list_stashes(&ctx, &ws.id, selection).unwrap(), entries);

        update_stash(&ctx, &ws.id, &selected.id, &entries[1], StashAction::Apply).unwrap();
        assert_eq!(fs::read_to_string(&first_file).unwrap(), "First stash\n");
        assert_eq!(list_stashes(&ctx, &ws.id, selection).unwrap(), entries);
        fs::remove_file(&first_file).unwrap();
        update_stash(&ctx, &ws.id, &selected.id, &entries[1], StashAction::Pop).unwrap();
        assert_eq!(fs::read_to_string(&first_file).unwrap(), "First stash\n");
        assert_eq!(list_stashes(&ctx, &ws.id, selection).unwrap(), entries[..1]);
        update_stash(&ctx, &ws.id, &selected.id, &entries[0], StashAction::Drop).unwrap();
        assert!(!second_file.exists());
        assert!(list_stashes(&ctx, &ws.id, selection).unwrap().is_empty());
        assert!(list_stashes(&ctx, &ws.id, None).unwrap().is_empty());
        assert!(!beacon_path.join("first.txt").exists());

        drop(atlas);
        drop(beacon);
        cleanup(&atlas_path);
        cleanup(&beacon_path);
    }

    #[test]
    fn fetch_without_remote_succeeds_on_repo_without_remotes() {
        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let tmp = std::env::temp_dir().join(format!("gitwave-uc-noremote-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        crate::infrastructure::git::repo_adapter::init(&tmp).expect("init");
        let repo_ref = add_local_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string())
            .expect("add_local_repo");
        set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id)).unwrap();

        fetch(&ctx, &ws.id, None, None, None, None, None, "test-req")
            .expect("no remotes means a silent no-op");
        cleanup(&tmp);
    }

    #[test]
    fn fetch_without_remote_tries_all_and_reports_first_failure() {
        let (origin_path, origin) = build_linear_repo(1);
        let local_path = origin_path.with_extension("clone");
        let local = git2::Repository::clone(origin_path.to_str().unwrap(), &local_path).unwrap();
        // A remote whose URL is not a repository, listed before origin.
        crate::infrastructure::git::remote::add_remote(
            &local,
            "bad",
            local_path.with_extension("missing").to_str().unwrap(),
        )
        .unwrap();

        let base = local.head().unwrap().peel_to_commit().unwrap().id();
        let tree = write_and_stage(&origin, "still.txt", "o\n");
        let origin_tip = make_commit(&origin, &uc_sig(), "origin tip", tree, &[base]);

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let repo_ref = add_local_repo(
            &ctx,
            ws.id.clone(),
            local_path.to_string_lossy().to_string(),
        )
        .expect("add_local_repo");
        set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id)).unwrap();

        let err = fetch(&ctx, &ws.id, None, None, None, None, None, "test-req")
            .expect_err("bad remote must fail the batch");
        assert_eq!(err.category(), "Network");

        // Best-effort semantics: origin was still fetched despite "bad".
        let local = git2::Repository::open(&local_path).unwrap();
        assert_eq!(
            local
                .find_reference("refs/remotes/origin/main")
                .unwrap()
                .target()
                .unwrap(),
            origin_tip,
            "remaining remotes must still be fetched after a failure"
        );

        let _ = fs::remove_dir_all(&origin_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn fetch_all_remotes_stops_immediately_when_cancelled() {
        // A cancelled "fetch all" must abort at the first remote instead of
        // grinding through the batch (the cancel button / timeout path).
        let (origin_path, origin) = build_linear_repo(1);
        let local_path = origin_path.with_extension("clone");
        let local = git2::Repository::clone(origin_path.to_str().unwrap(), &local_path).unwrap();
        // A remote whose URL is not a repository, listed before origin.
        crate::infrastructure::git::remote::add_remote(
            &local,
            "bad",
            local_path.with_extension("missing").to_str().unwrap(),
        )
        .unwrap();

        let base = local.head().unwrap().peel_to_commit().unwrap().id();
        let tree = write_and_stage(&origin, "still.txt", "o\n");
        let origin_tip = make_commit(&origin, &uc_sig(), "origin tip", tree, &[base]);

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        let repo_ref = add_local_repo(
            &ctx,
            ws.id.clone(),
            local_path.to_string_lossy().to_string(),
        )
        .expect("add_local_repo");
        set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id)).unwrap();

        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(true)); // pre-set
        let err = fetch(
            &ctx,
            &ws.id,
            None,
            None,
            None,
            Some(cancel),
            None,
            "test-req",
        )
        .expect_err("cancelled batch must fail");
        assert_eq!(err.code(), crate::domain::error_codes::git::SYNC_CANCELLED);

        // The batch stopped at the first remote; origin was never reached.
        let local = git2::Repository::open(&local_path).unwrap();
        assert_ne!(
            local
                .find_reference("refs/remotes/origin/main")
                .unwrap()
                .target()
                .unwrap(),
            origin_tip,
            "cancel must stop the batch before origin is fetched"
        );

        let _ = fs::remove_dir_all(&origin_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn fetch_workspace_repos_fetches_every_repo() {
        let (origin_a_path, origin_a) = build_linear_repo(1);
        let (origin_b_path, origin_b) = build_linear_repo(1);
        let local_a_path = origin_a_path.with_extension("clone");
        let local_b_path = origin_b_path.with_extension("clone");
        let local_a =
            git2::Repository::clone(origin_a_path.to_str().unwrap(), &local_a_path).unwrap();
        let local_b =
            git2::Repository::clone(origin_b_path.to_str().unwrap(), &local_b_path).unwrap();

        // A fresh commit on each origin that the clones do not know yet.
        let a_base = local_a.head().unwrap().peel_to_commit().unwrap().id();
        let a_tree = write_and_stage(&origin_a, "a-new.txt", "a\n");
        let a_tip = make_commit(&origin_a, &uc_sig(), "a tip", a_tree, &[a_base]);
        let b_base = local_b.head().unwrap().peel_to_commit().unwrap().id();
        let b_tree = write_and_stage(&origin_b, "b-new.txt", "b\n");
        let b_tip = make_commit(&origin_b, &uc_sig(), "b tip", b_tree, &[b_base]);

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        add_local_repo(
            &ctx,
            ws.id.clone(),
            local_a_path.to_string_lossy().to_string(),
        )
        .unwrap();
        add_local_repo(
            &ctx,
            ws.id.clone(),
            local_b_path.to_string_lossy().to_string(),
        )
        .unwrap();

        let summary = fetch_workspace_repos(&ctx, &ws.id, None, None, None, "test-req")
            .expect("sweep succeeds");
        assert_eq!(summary.total, 2);
        assert_eq!(summary.succeeded, 2);
        assert_eq!(summary.failed, 0);

        let local_a = git2::Repository::open(&local_a_path).unwrap();
        assert_eq!(
            local_a
                .find_reference("refs/remotes/origin/main")
                .unwrap()
                .target()
                .unwrap(),
            a_tip,
            "first repo's remote-tracking ref must advance"
        );
        let local_b = git2::Repository::open(&local_b_path).unwrap();
        assert_eq!(
            local_b
                .find_reference("refs/remotes/origin/main")
                .unwrap()
                .target()
                .unwrap(),
            b_tip,
            "second repo's remote-tracking ref must advance"
        );

        let _ = fs::remove_dir_all(&origin_a_path);
        let _ = fs::remove_dir_all(&origin_b_path);
        let _ = fs::remove_dir_all(&local_a_path);
        let _ = fs::remove_dir_all(&local_b_path);
    }

    #[test]
    fn fetch_workspace_repos_skips_failing_repo() {
        // A good repo cloned from origin, plus a repo whose only remote points
        // at a missing path. The sweep fetches the good one and counts the
        // other as failed — never aborting the batch.
        let (origin_path, origin) = build_linear_repo(1);
        let good_path = origin_path.with_extension("clone");
        let good = git2::Repository::clone(origin_path.to_str().unwrap(), &good_path).unwrap();

        let (bad_root, bad) = init_empty_repo();
        crate::infrastructure::git::remote::add_remote(
            &bad,
            "bad",
            bad_root.with_extension("missing").to_str().unwrap(),
        )
        .unwrap();

        let base = good.head().unwrap().peel_to_commit().unwrap().id();
        let tree = write_and_stage(&origin, "advanced.txt", "o\n");
        let origin_tip = make_commit(&origin, &uc_sig(), "origin tip", tree, &[base]);

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        add_local_repo(&ctx, ws.id.clone(), good_path.to_string_lossy().to_string()).unwrap();
        add_local_repo(&ctx, ws.id.clone(), bad_root.to_string_lossy().to_string()).unwrap();

        let summary = fetch_workspace_repos(&ctx, &ws.id, None, None, None, "test-req")
            .expect("best-effort sweep still returns a summary");
        assert_eq!(summary.total, 2);
        assert_eq!(summary.succeeded, 1);
        assert_eq!(summary.failed, 1);

        let good = git2::Repository::open(&good_path).unwrap();
        assert_eq!(
            good.find_reference("refs/remotes/origin/main")
                .unwrap()
                .target()
                .unwrap(),
            origin_tip,
            "the good repo must still be fetched after the other fails"
        );

        let _ = fs::remove_dir_all(&origin_path);
        let _ = fs::remove_dir_all(&good_path);
        let _ = fs::remove_dir_all(&bad_root);
    }

    #[test]
    fn fetch_workspace_repos_skips_missing_repos() {
        let (origin_path, _origin) = build_linear_repo(1);
        let local_path = origin_path.with_extension("clone");
        git2::Repository::clone(origin_path.to_str().unwrap(), &local_path).unwrap();

        let ctx = fresh_ctx();
        let ws = create_workspace(&ctx, "Default".into()).unwrap();
        add_local_repo(
            &ctx,
            ws.id.clone(),
            local_path.to_string_lossy().to_string(),
        )
        .unwrap();

        // Remove the working tree: the presence sweep flags the repo Missing,
        // so the sweep must skip it instead of counting a failure.
        let _ = fs::remove_dir_all(&local_path);

        let summary = fetch_workspace_repos(&ctx, &ws.id, None, None, None, "test-req")
            .expect("sweep succeeds with only missing repos");
        assert_eq!(summary.total, 0);
        assert_eq!(summary.succeeded, 0);
        assert_eq!(summary.failed, 0);

        let _ = fs::remove_dir_all(&origin_path);
    }

    #[test]
    fn read_only_workspace_fetch_skips_a_stale_entry_and_fetches_available_repos() {
        let fixture = tempfile::tempdir().unwrap();
        let catalog = fixture.path().join("state.db");
        let open_context = |connection| {
            AppContext::new(
                Arc::new(Mutex::new(SqliteWorkspaceRepo::new(connection))),
                Arc::new(Mutex::new(SqliteAppSettingsRepo::open_in_memory().unwrap())),
            )
        };
        let writable = Connection::open(&catalog).unwrap();
        migrations::apply(&writable).unwrap();
        let ctx = open_context(writable);
        let workspace = create_workspace(&ctx, "Read-only refresh".into()).unwrap();
        let (origin_path, origin) = build_linear_repo(1);
        let missing = fixture.path().join("missing");
        let present = fixture.path().join("present");
        for path in [&missing, &present] {
            git2::Repository::clone(origin_path.to_str().unwrap(), path).unwrap();
            add_local_repo(&ctx, workspace.id.clone(), path.to_string_lossy().into()).unwrap();
        }
        drop(ctx);
        fs::remove_dir_all(missing).unwrap();
        let tip = origin.head().unwrap().peel_to_commit().unwrap().id();
        origin
            .reference("refs/heads/refresh-marker", tip, false, "fixture")
            .unwrap();
        let before = fs::read(&catalog).unwrap();
        let read_only =
            Connection::open_with_flags(&catalog, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let ctx = open_context(read_only);
        let summary =
            fetch_workspace_repos_read_only(&ctx, &workspace.id, None, "test-req").unwrap();
        assert_eq!(summary.total, 1);
        assert_eq!(summary.succeeded, 1);
        let present = git2::Repository::open(present).unwrap();
        assert_eq!(
            present
                .find_reference("refs/remotes/origin/refresh-marker")
                .unwrap()
                .target(),
            Some(tip)
        );
        assert_eq!(fs::read(&catalog).unwrap(), before);
        let _ = fs::remove_dir_all(origin_path);
    }

    #[test]
    fn ollama_probe_gate_allows_loopback_only() {
        assert!(ollama_probe_allowed(None));
        assert!(ollama_probe_allowed(Some("http://127.0.0.1:11434")));
        assert!(ollama_probe_allowed(Some("http://localhost:11434/v1")));
        assert!(ollama_probe_allowed(Some("http://[::1]:11434")));
        assert!(ollama_probe_allowed(Some("127.0.0.1:11434")));
        assert!(!ollama_probe_allowed(Some("http://192.168.1.10:11434")));
        assert!(!ollama_probe_allowed(Some("http://evil.com")));
        assert!(!ollama_probe_allowed(Some("not a url at all")));
        // Fragment/userinfo tricks must not smuggle a loopback label past
        // the real request host.
        assert!(!ollama_probe_allowed(Some("http://evil.com#@127.0.0.1")));
        assert!(!ollama_probe_allowed(Some("http://evil.com?x=127.0.0.1")));
        assert!(!ollama_probe_allowed(Some("http://user:pass@evil.com/")));
    }

    #[tokio::test]
    async fn probe_ollama_rejects_non_loopback_at_use_case_entry() {
        let err = probe_ollama(Some("http://evil.com".to_string()))
            .await
            .expect_err("non-loopback probe must be rejected before any IO");
        assert_eq!(err.code(), codes::infra::UNSUPPORTED_PROVIDER);
    }
}
