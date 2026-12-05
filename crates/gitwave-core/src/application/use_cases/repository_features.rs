//! Repository submodules, LFS, hooks and ignore-file editing.

use super::repositories::{open_workspace_repo, workspace_repo_path};
use super::AppContext;
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::hooks::HookInfo;
use crate::domain::lfs::LfsStatus;
use crate::infrastructure::git::credentials::InlineAuth;
use crate::infrastructure::git::hooks::{
    list_hooks as infra_list_hooks, read_hook as infra_read_hook, write_hook as infra_write_hook,
};
use crate::infrastructure::git::lfs::{
    lfs_available as infra_lfs_available, lfs_install as infra_lfs_install,
    lfs_installed as infra_lfs_installed, list_tracked_patterns as infra_lfs_list_patterns,
    track_pattern as infra_lfs_track, untrack_pattern as infra_lfs_untrack,
};
use crate::infrastructure::git::remote::CancelFlag;
use crate::infrastructure::git::submodule::{
    add_submodule as infra_submodule_add, deinit_submodule as infra_submodule_deinit,
    init_submodule as infra_submodule_init, list_submodules as infra_list_submodules,
    update_submodule as infra_submodule_update,
};

/// List submodules of the active repo (S1).
pub fn list_submodules(
    ctx: &AppContext,
    workspace_id: &str,
) -> Result<Vec<crate::infrastructure::git::submodule::SubmoduleInfo>> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_list_submodules(&repo)
}

/// `git submodule init <name>`.
pub fn init_submodule(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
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
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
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
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_submodule_add(&repo, &url, &path, cancel, auth.as_ref())
}

/// `git submodule deinit <name>` — unregisters from `.git/config`. Milder
/// than git's version: the submodule worktree is left untouched (nothing
/// is deleted); the entry stays in `.gitmodules` and the index.
pub fn deinit_submodule(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_submodule_deinit(&repo, name)
}

pub fn list_submodules_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
) -> Result<Vec<crate::infrastructure::git::submodule::SubmoduleInfo>> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_list_submodules(&repo)
}

pub fn init_submodule_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: &str,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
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
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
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
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_submodule_add(&repo, &url, &path, cancel, auth.as_ref())
}

pub fn deinit_submodule_in_repo(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: &str,
    name: &str,
) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, Some(repo_id))?;
    infra_submodule_deinit(&repo, name)
}

// ─── Git LFS use cases ──────────────────────────────────────────────────────

/// Snapshot of the active repo's LFS state (binary available, local filters
/// wired, tracked patterns).
pub fn lfs_status(ctx: &AppContext, workspace_id: &str) -> Result<LfsStatus> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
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
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_lfs_install(&repo)
}

/// Track a path pattern with LFS (appends to `.gitattributes`).
pub fn lfs_track(ctx: &AppContext, workspace_id: &str, pattern: String) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_lfs_track(&repo, &pattern)
}

/// Stop tracking a pattern with LFS (removes the `.gitattributes` line).
pub fn lfs_untrack(ctx: &AppContext, workspace_id: &str, pattern: &str) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_lfs_untrack(&repo, pattern)
}

/// Read the repo-root `.gitignore` (empty string when absent) — S2 editor.
pub fn get_gitignore(
    ctx: &AppContext,
    workspace_id: &str,
    repo_id: Option<&str>,
) -> Result<String> {
    let repo_path = workspace_repo_path(ctx, workspace_id, repo_id)?;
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
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_list_hooks(&repo)
}

/// Read a hook's script (empty when the hook does not exist yet).
pub fn get_hook(ctx: &AppContext, workspace_id: &str, name: &str) -> Result<String> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
    infra_read_hook(&repo, name)
}

/// Write a hook script (on unix it is made executable).
pub fn save_hook(ctx: &AppContext, workspace_id: &str, name: &str, content: String) -> Result<()> {
    let repo = open_workspace_repo(ctx, workspace_id, None)?;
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
    let repo_path = workspace_repo_path(ctx, workspace_id, repo_id)?;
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
