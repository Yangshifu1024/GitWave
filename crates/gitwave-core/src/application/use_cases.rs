//! Compatibility exports for the application use cases.

pub mod ai_preview;
mod ai_prompts;
mod ai_providers;
mod history;
mod network_settings;
mod references;
mod repositories;
mod repository_features;
mod synchronization;
mod working_copy;
mod workspaces;

#[cfg(test)]
pub(super) mod tests;

pub use super::context::AppContext;
pub use ai_prompts::{
    ai_palette_intent, explain_commit, explain_conflict, explain_health, explain_reflog,
    generate_commit_message, generate_pr_description, get_repo_ai_rules, PaletteIntent,
    PrDescriptionOutcome, DEFAULT_EXPLAIN_SYSTEM, DEFAULT_PR_SYSTEM, PALETTE_ACTIONS_CONFIRM,
    PALETTE_ACTIONS_IMMEDIATE, PALETTE_SYSTEM,
};
pub use ai_providers::{
    clear_ai_api_key, default_ai_model, get_ai_key_status, probe_ollama, set_ai_api_key,
    AiGenerateOutcome, AiKeyLookup, AiKeyStatus, ResolvedAiProvider,
};
pub use history::{
    get_blame, get_commit_details, get_commit_diff, get_commit_log, get_commit_page,
    get_diff_preview, get_file_diff, get_health, get_image_bytes_at, get_workdir_diff, list_reflog,
    list_reflog_in_repo, DiffPreviewRequest, MAX_IMAGE_BYTES,
};
pub use network_settings::{
    add_ssh_key, delete_ssh_key, get_proxy_settings, list_ssh_keys, set_proxy_settings,
    start_ssh_agent_service, test_ssh_connection,
};
pub use references::{
    abort_interactive_rebase_pause, abort_merge, checkout_branch, checkout_commit,
    checkout_remote_branch, cherry_pick_commit, continue_interactive_rebase, create_branch,
    create_branch_in_repo, create_tag, delete_branch, delete_remote_branch, delete_tag,
    delete_tag_in_repo, execute_interactive_rebase, get_ahead_behind, get_branches,
    get_conflict_sides, interactive_rebase_paused, list_conflicts, list_tags, list_tags_in_repo,
    merge_branch, merge_in_progress, merge_preview, plan_interactive_rebase, rebase_branch,
    rename_branch, reset_hard, reset_hard_in_repo, resolve_conflict, revert_commit,
    set_branch_upstream, AheadBehind,
};
pub use repositories::{
    add_local_repo, add_local_repos, add_worktree, add_worktree_in_repo, clone_repo,
    clone_repo_staged, init_repo, list_repos, list_worktrees, list_worktrees_in_repo,
    prepare_staged_clone_destination, register_worktree_in_repo, relink_repo, remove_repo,
    remove_worktree, remove_worktree_in_repo, reorder_repos, selected_repo_path, StagedClone,
};
pub use repository_features::{
    add_submodule, add_submodule_in_repo, deinit_submodule, deinit_submodule_in_repo,
    get_gitignore, get_hook, init_submodule, init_submodule_in_repo, lfs_install, lfs_status,
    lfs_track, lfs_untrack, list_hooks, list_submodules, list_submodules_in_repo, save_hook,
    update_submodule, update_submodule_in_repo, write_gitignore,
};
pub(super) use synchronization::workspace_sync_lock;
pub use synchronization::{
    add_remote, fetch, fetch_workspace_repos, fetch_workspace_repos_read_only, list_remote_details,
    list_remotes, pull, push, remove_remote, rename_remote, set_remote_push_url, set_remote_url,
};
pub use working_copy::{
    amend_commit, apply_stash, commit, discard_changes, drop_stash, get_dirty_repos,
    get_stash_diff, get_working_copy, ignore_path, list_stashes, pop_stash, save_stash, stage_all,
    stage_files, summarize_dirty_repos, unstage_files, update_stash, DirtyRepoSummary,
};
pub use workspaces::{
    create_workspace, delete_workspace, export_workspace, get_workspace, import_workspace,
    import_workspace_with_repos, list_workspaces, rename_workspace, set_active_repo,
    set_repo_ai_offline, update_workspace_settings, workspace_export_json, WorkspaceTransfer,
};
