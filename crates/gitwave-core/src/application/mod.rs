//! Application layer — orchestrates domain operations, enforces use cases.
//!
//! See `docs/tech/architecture/00-overview.md` for the layer responsibilities.

pub mod ai_settings;
pub mod auto_refresh;
pub mod branch_checkout;
mod branch_config;
pub mod branch_create;
pub mod branch_delete;
pub mod branch_rename;
pub mod branch_tracking;
mod ref_reflog;
pub mod sync_ops;
pub mod tag_management;
pub mod use_cases;
pub mod webview_preferences;

pub use use_cases::{
    abort_interactive_rebase_pause, abort_merge, add_local_repo, add_remote, add_ssh_key,
    add_submodule, add_worktree, ai_palette_intent, amend_commit, apply_stash, checkout_branch,
    checkout_commit, checkout_remote_branch, cherry_pick_commit, clear_ai_api_key, clone_repo,
    commit, continue_interactive_rebase, create_branch, create_tag, create_workspace,
    deinit_submodule, delete_branch, delete_remote_branch, delete_ssh_key, delete_tag,
    delete_workspace, discard_changes, drop_stash, execute_interactive_rebase, explain_commit,
    explain_conflict, explain_health, explain_reflog, export_workspace, fetch,
    fetch_workspace_repos, generate_commit_message, generate_pr_description, get_ahead_behind,
    get_ai_key_status, get_blame, get_branches, get_commit_details, get_commit_diff,
    get_commit_log, get_conflict_sides, get_dirty_repos, get_file_diff, get_gitignore, get_health,
    get_hook, get_image_content, get_proxy_settings, get_repo_ai_rules, get_stash_diff,
    get_workdir_diff, get_working_copy, get_workspace, ignore_path, import_workspace, init_repo,
    init_submodule, interactive_rebase_paused, lfs_install, lfs_status, lfs_track, lfs_untrack,
    list_conflicts, list_hooks, list_reflog, list_remote_details, list_repos, list_ssh_keys,
    list_stashes, list_submodules, list_tags, list_workspaces, list_worktrees, merge_branch,
    merge_in_progress, merge_preview, plan_interactive_rebase, pop_stash, probe_ollama, pull, push,
    rebase_branch, relink_repo, remove_remote, remove_repo, remove_worktree, rename_branch,
    rename_remote, rename_workspace, reorder_repos, reset_hard, resolve_conflict, revert_commit,
    save_hook, save_stash, set_active_repo, set_ai_api_key, set_branch_upstream,
    set_proxy_settings, set_remote_push_url, set_remote_url, stage_all, stage_files,
    start_ssh_agent_service, test_ssh_connection, unstage_files, update_submodule,
    update_workspace_settings, write_gitignore, AheadBehind, AiGenerateOutcome, AiKeyStatus,
    AppContext, DirtyRepoSummary, PaletteIntent, PrDescriptionOutcome,
};
