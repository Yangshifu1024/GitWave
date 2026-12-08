//! Application operations used by the desktop workbench and host.

use std::path::Path;

use super::{
    desktop_preferences::{
        FontPreference, APPEARANCE_KEY, AUTO_UPDATE_KEY, LANGUAGE_KEY, REPLY_LANGUAGE_KEY,
        SHORTCUTS_KEY, SHOW_RESOURCE_USAGE_KEY,
    },
    get_proxy_settings,
    use_cases::workspace_export_json,
    AppContext,
};
use crate::domain::{
    blame::BlameLine, error::Result, history::CommitPage, hooks::HookInfo, lfs::LfsStatus,
    working_copy::FileStatusKind, workspace::RepoRef,
};
use crate::infrastructure::{
    git::{blame, conflict, git2_adapter::open_local, health, history, hooks, lfs, working_copy},
    github_pr, proxy,
};

pub mod changes;
pub mod references;

pub use crate::infrastructure::{
    ai::sanitize_ai_language,
    desktop_runtime::{fetch_update, runtime as task_runtime},
    external_tools::{
        list_editors, list_terminals, open_in_browser, open_in_editor, open_in_file_manager,
        open_in_terminal, DetectedTool,
    },
    git::{
        conflict::TextConflict,
        credentials::{http_credential_origin, remote_host, CredentialStorageOutcome, InlineAuth},
        diff::DiffSummary,
        diff_preview::DiffPreview,
        health::HealthReport,
        image_preview::ImageFormat,
        interactive_rebase::{
            autosquash_prefix, autosquash_todos, has_matchable_autosquash_todos,
            InteractiveRebaseAction, InteractiveRebaseKind, InteractiveRebaseResult,
            InteractiveRebaseTodo, MAX_FIXUP_SCAN_COMMITS,
        },
        partial::{Preview as PatchPreview, Selection as PatchSelection},
        rebase::RebaseKind,
        remote::{
            CancelFlag, ConfirmedPush, PullOptions, PushDestination, PushLease, PushRequest,
            PushTag, RemoteInfo,
        },
        repo_adapter::{CloneProgress, PreparedCloneDestination},
        submodule::SubmoduleInfo,
        tag::TagInfo,
        working_copy::{CommitTarget, LineCounts},
    },
    github_pr::Target as PullRequestTarget,
    history_time::{absolute_timestamp as history_timestamp, label as history_time_label},
    persistence::desktop_files::{workspace_transfer_filename, WorkspaceExport},
    resource_usage::{
        format_cpu_percent, format_memory_bytes, ResourceUsageSampler, ResourceUsageSnapshot,
    },
    ssh::keys::{expand_tilde, SshKey, SshKeyList, SshTestResult},
};

pub fn apply_saved_proxy(context: &AppContext) {
    match get_proxy_settings(context) {
        Ok(settings) => proxy::apply_settings(&settings),
        Err(error) => eprintln!("Open GitWave proxy settings: {error}"),
    }
}

pub struct InterfaceSettings {
    pub fonts: [String; FontPreference::ALL.len()],
    pub appearance: Option<String>,
    pub style: Option<String>,
    pub shortcuts: Option<String>,
    pub language: Option<String>,
    pub reply_language: Option<String>,
    pub auto_update: Option<String>,
    pub show_resource_usage: Option<String>,
}

pub fn interface_settings(context: &AppContext, style_key: &str) -> Result<InterfaceSettings> {
    let store = context
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut fonts = [const { String::new() }; FontPreference::ALL.len()];
    for preference in FontPreference::ALL {
        let raw = store
            .get(preference.key())?
            .and_then(|json| serde_json::from_str::<String>(&json).ok())
            .unwrap_or_default();
        fonts[preference as usize] = preference.normalize(&raw);
    }
    Ok(InterfaceSettings {
        fonts,
        appearance: store.get(APPEARANCE_KEY)?,
        style: store.get(style_key)?,
        shortcuts: store.get(SHORTCUTS_KEY)?,
        language: store.get(LANGUAGE_KEY)?,
        reply_language: store.get(REPLY_LANGUAGE_KEY)?,
        auto_update: store.get(AUTO_UPDATE_KEY)?,
        show_resource_usage: store.get(SHOW_RESOURCE_USAGE_KEY)?,
    })
}

pub fn tool_preferences<const N: usize>(
    context: &AppContext,
    keys: [&str; N],
) -> [Option<String>; N] {
    let store = context
        .app_settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    keys.map(|key| {
        store
            .get(key)
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str(&json).ok())
    })
}

pub fn stored_repositories(context: &AppContext, workspace: &str) -> Result<Vec<RepoRef>> {
    context.workspace_repo().list_repos(workspace)
}

pub fn prepare_workspace_export(
    path: &Path,
    protected_paths: &[std::path::PathBuf],
) -> std::result::Result<WorkspaceExport, String> {
    WorkspaceExport::prepare(path, protected_paths).map_err(|error| error.to_string())
}

pub fn publish_workspace_export(
    context: &AppContext,
    id: &str,
    destination: &WorkspaceExport,
) -> std::result::Result<(), String> {
    let payload = workspace_export_json(context, id).map_err(|error| error.to_string())?;
    destination
        .publish(&payload)
        .map_err(|error| error.to_string())
}

pub fn blame_file(target: &RepoRef, file: &str) -> Result<Vec<BlameLine>> {
    blame::blame_file(&open_local(Path::new(&target.path))?, file)
}

pub fn collect_health(context: &AppContext, path: &str) -> Result<HealthReport> {
    health::collect_health(&context.open_repo(path)?, 30)
}

pub fn search_history(
    target: &RepoRef,
    query: &str,
    cursor: Option<&str>,
    append: bool,
) -> Result<(CommitPage, bool)> {
    let repo = open_local(Path::new(&target.path))?;
    match history::commit_log_page(&repo, 30, Some(query), cursor) {
        Err(error)
            if append
                && error.code() == crate::domain::error_codes::git::HISTORY_CURSOR_EXPIRED =>
        {
            history::commit_log_page(&repo, 30, Some(query), None).map(|page| (page, false))
        }
        page => page.map(|page| (page, append)),
    }
}

pub fn list_hooks(target: &RepoRef) -> Result<Vec<HookInfo>> {
    hooks::list_hooks(&open_local(Path::new(&target.path))?)
}

pub fn read_hook(target: &RepoRef, name: &str) -> Result<String> {
    hooks::read_hook(&open_local(Path::new(&target.path))?, name)
}

pub fn save_reviewed_hook(
    target: &RepoRef,
    entry: &HookInfo,
    original: &str,
    script: &str,
) -> std::result::Result<Vec<HookInfo>, String> {
    let repo = open_local(Path::new(&target.path)).map_err(|error| error.to_string())?;
    let hooks_dir = hooks::hooks_dir(&repo).map_err(|error| error.to_string())?;
    if hooks_dir.join(&entry.name) != Path::new(&entry.actual_path) {
        return Err("The repository's hooks directory changed. Reopen Git Hooks.".into());
    }
    let fresh = hooks::read_hook(&repo, &entry.name).map_err(|error| error.to_string())?;
    if fresh != original {
        return Err("The hook changed on disk. Reload it before saving.".into());
    }
    hooks::write_hook(&repo, &entry.name, script).map_err(|error| error.to_string())?;
    hooks::list_hooks(&repo).map_err(|error| error.to_string())
}

pub fn ignore_untracked_path(
    target: &RepoRef,
    path: &str,
    pattern: Option<&str>,
) -> std::result::Result<(), String> {
    let repo = open_local(Path::new(&target.path)).map_err(|error| error.to_string())?;
    let status = working_copy::status(&repo, &target.id).map_err(|error| error.to_string())?;
    if !status
        .files
        .iter()
        .any(|file| file.path == path && file.kind == FileStatusKind::Untracked && !file.staged)
    {
        return Err("The selected file is no longer untracked.".into());
    }
    let pattern = pattern.ok_or_else(|| "Choose an ignore pattern.".to_owned())?;
    working_copy::ignore_path(&repo, pattern).map_err(|error| error.to_string())
}

pub enum LfsEdit {
    Load,
    Install,
    Track(String),
    Untrack(String),
}

pub fn edit_lfs(target: &RepoRef, action: LfsEdit) -> Result<LfsStatus> {
    let repo = open_local(Path::new(&target.path))?;
    match action {
        LfsEdit::Load => {}
        LfsEdit::Install => {
            lfs::lfs_install(&repo)?;
        }
        LfsEdit::Track(pattern) => lfs::track_pattern(&repo, &pattern)?,
        LfsEdit::Untrack(pattern) => lfs::untrack_pattern(&repo, &pattern)?,
    }
    Ok(LfsStatus {
        available: lfs::lfs_available(),
        installed: lfs::lfs_installed(&repo)?,
        patterns: lfs::list_tracked_patterns(&repo)?,
    })
}

pub fn pull_request_target(context: &AppContext, path: &str) -> Result<PullRequestTarget> {
    github_pr::target(&context.open_repo(path)?)
}

pub fn create_pull_request(
    context: &AppContext,
    path: &str,
    reviewed: &PullRequestTarget,
    base: &str,
    title: &str,
    body: &str,
) -> Result<String> {
    github_pr::create(&context.open_repo(path)?, reviewed, base, title, body)
}

pub fn has_stash_conflicts(context: &AppContext, target: &RepoRef) -> Result<bool> {
    let repo = context.open_repo(&target.path)?;
    Ok(!working_copy::status(&repo, &target.id)?.files.is_empty()
        || !conflict::list_conflicts(&repo)?.is_empty())
}
