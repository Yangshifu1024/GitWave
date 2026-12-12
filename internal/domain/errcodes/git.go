package errcodes

// Error codes raised by internal/gitcli (153 ported from Rust + 4 Git CLI codes).
const (
	// GitRaw is raw Git output error text.
	GitRaw = "git.raw"
	// GitError is a generic Git operation failure.
	GitError = "git.error"
	// GitPartialUnavailable indicates the partial staging preview is stale or unsupported.
	GitPartialUnavailable = "git.partial_unavailable"
	// GitHistoryCursorExpired indicates a history pagination cursor is stale or evicted.
	GitHistoryCursorExpired = "git.history_cursor_expired"

	// GitBinaryMissing indicates the `git` executable was not found in PATH.
	GitBinaryMissing = "git.binary_missing"
	// GitVersionUnsupported indicates the installed Git version is older than required.
	GitVersionUnsupported = "git.version_unsupported"
	// GitIndexLocked indicates `.git/index.lock` remained occupied after retries.
	GitIndexLocked = "git.index_locked"

	// Fetch / push / pull

	GitAuthFailed                = "git.auth_failed"
	GitFetchAuthFailed           = "git.fetch_auth_failed"
	GitFetchFailed               = "git.fetch_failed"
	GitPushAuthFailed            = "git.push_auth_failed"
	GitPushFailed                = "git.push_failed"
	GitPushChanged               = "git.push_changed"
	GitPushNonFastForward        = "git.push_non_fast_forward"
	GitPushLeaseStale            = "git.push_lease_stale"
	GitSyncRemoteRequired        = "git.sync.remote_required"
	GitSyncBranchRequired        = "git.sync.branch_required"
	GitSyncTimeout               = "git.sync_timeout"
	GitSyncCancelled             = "git.sync_cancelled"
	GitDeleteRemoteBranchFailed  = "git.delete_remote_branch_failed"
	GitDeleteRemoteChanged       = "git.delete_remote_changed"
	GitDeleteRemoteTagFailed     = "git.delete_remote_tag_failed"
	GitDeleteLocalTagAfterRemote = "git.delete_local_tag_after_remote_failed"
	GitRemoteNoURL               = "git.remote_no_url"
	GitRemoteNotFound            = "git.remote.not_found"
	GitRemoteExists              = "git.remote_exists"
	GitRemoteDuplicate           = "git.remote_duplicate"
	GitRemoteConfigChanged       = "git.remote_config_changed"
	GitRemoteNameEmpty           = "git.remote_name_empty"
	GitRemoteURLEmpty            = "git.remote_url_empty"
	GitRemoteOpFailed            = "git.remote_op_failed"
	GitPushDetachedHead          = "git.push_detached_head"
	GitPullDetachedHead          = "git.pull_detached_head"
	GitPullDestinationChanged    = "git.pull_destination_changed"
	GitPullStashListChanged      = "git.pull_stash_list_changed"
	GitStashReapplyFailed        = "git.stash_reapply_failed"
	GitStashRestoreFailed        = "git.stash_restore_failed"
	GitCannotResolveRef          = "git.cannot_resolve_ref"
	GitPullDirtyWorktree         = "git.pull_dirty_worktree"
	GitPullUnmergedIndex         = "git.pull_unmerged_index"
	GitPullOperationInProgress   = "git.pull_operation_in_progress"
	GitPullRebaseConflicts       = "git.pull_rebase_conflicts"
	GitPullNeedsMerge            = "git.pull_needs_merge"
	GitPullUnexpected            = "git.pull_unexpected"
	GitRebaseNoNewHead           = "git.rebase_no_new_head"
	GitRebaseTargetChanged       = "git.rebase_target_changed"
	GitRebaseBlocked             = "git.rebase_blocked"
	GitMergeTargetChanged        = "git.merge_target_changed"
	GitMergeBlocked              = "git.merge_blocked"

	// Working copy

	GitCommitMessageEmpty   = "git.commit_message_empty"
	GitSigningFailed        = "git.signing_failed"
	GitCommitTargetChanged  = "git.commit_target_changed"
	GitNothingToCommit      = "git.nothing_to_commit"
	GitFixupMergeCommit     = "git.fixup_merge_commit"
	GitFixupUnreachable     = "git.fixup_unreachable_commit"
	GitFixupNoFixups        = "git.fixup_no_fixups"
	GitFixupRootTarget      = "git.fixup_root_target"
	GitPathEscapesWorktree  = "git.path_escapes_worktree"
	GitDiscardConflicted    = "git.discard_conflicted"
	GitInvalidIgnorePattern = "git.invalid_ignore_pattern"
	GitReadGitignore        = "git.read_gitignore"
	GitWriteGitignore       = "git.write_gitignore"
	GitResetDetachedHead    = "git.reset_detached_head"
	GitResetTargetChanged   = "git.reset_target_changed"
	GitResetInvalid         = "git.reset.invalid"
	GitResetBlocked         = "git.reset_blocked"
	GitResetBackupKept      = "git.reset_backup_kept"
	GitAmendMergeInProgress = "git.amend_merge_in_progress"
	GitAmendTargetChanged   = "git.amend_target_changed"

	// Common Git errors

	GitBareRepo       = "git.bare_repo"
	GitInvalidOID     = "git.invalid_oid"
	GitCommitNotFound = "git.commit_not_found"
	GitFSError        = "git.fs_error"
	GitHeadUnborn     = "git.head_unborn"
	GitDirtyWorktree  = "git.dirty_worktree"

	// LFS

	GitLfsInvalidPattern  = "git.lfs.invalid_pattern"
	GitLfsPatternSpaces   = "git.lfs.pattern_spaces"
	GitLfsPatternComment  = "git.lfs.pattern_comment"
	GitLfsCLIFailed       = "git.lfs.cli_failed"
	GitLfsInstallFailed   = "git.lfs.install_failed"
	GitReadGitattributes  = "git.read_gitattributes"
	GitWriteGitattributes = "git.write_gitattributes"

	// Revert / cherry-pick

	GitRevertMergeCommit       = "git.revert_merge_commit"
	GitRevertConflicts         = "git.revert_conflicts"
	GitRevertTargetChanged     = "git.revert_target_changed"
	GitRevertBlocked           = "git.revert_blocked"
	GitCherryPickConflicts     = "git.cherry_pick_conflicts"
	GitCherryPickTargetChanged = "git.cherry_pick_target_changed"
	GitCherryPickBlocked       = "git.cherry_pick_blocked"
	GitCherryPickNoChanges     = "git.cherry_pick_no_changes"

	// Interactive rebase

	GitBadOID                       = "git.bad_oid"
	GitApplyConflict                = "git.apply_conflict"
	GitSerializePause               = "git.pause_serialize"
	GitWritePause                   = "git.pause_write"
	GitParsePause                   = "git.pause_parse"
	GitNotPaused                    = "git.not_paused"
	GitCleanupPause                 = "git.pause_cleanup"
	GitIRebaseAutoAborted           = "git.irebase_auto_aborted"
	GitIRebaseTargetChanged         = "git.irebase_target_changed"
	GitIRebaseTodosChanged          = "git.irebase_todos_changed"
	GitIRebaseAttributesUnsupported = "git.irebase_attributes_unsupported"
	GitIRebaseAttributesChanged     = "git.irebase_attributes_changed"
	GitIRebaseBlocked               = "git.irebase_blocked"
	GitIRebasePauseIncomplete       = "git.irebase_pause_incomplete"
	GitSquashFirstCommit            = "git.squash_first_commit"

	// Submodule

	GitSubmoduleNotFound       = "git.submodule.not_found"
	GitSubmoduleArgsRequired   = "git.submodule.args_required"
	GitSubmodulePathInvalid    = "git.submodule.path_invalid"
	GitSubmoduleAddFailed      = "git.submodule.add_failed"
	GitSubmoduleCloneFailed    = "git.submodule.clone_failed"
	GitSubmoduleNotInitialized = "git.submodule.not_initialized"
	GitSubmoduleAuthFailed     = "git.submodule.auth_failed"
	GitSubmoduleTargetChanged  = "git.submodule.target_changed"

	// Hooks

	GitHookInvalidName = "git.hook.invalid_name"
	GitHookReadFailed  = "git.hook.read_failed"
	GitHookWriteFailed = "git.hook.write_failed"
	GitHookChmodFailed = "git.hook.chmod_failed"

	// Init / clone

	GitInitExists          = "git.init.exists"
	GitInitFailed          = "git.init.failed"
	GitCloneAuthFailed     = "git.clone.auth_failed"
	GitCloneHTTPURLInvalid = "git.clone.http_url_invalid"
	GitCloneNotFound       = "git.clone.not_found"
	GitCloneNetwork        = "git.clone.network"

	// Rebase / merge / repo open

	GitFinalizeDetachedHead = "git.finalize_detached_head"
	GitRefNoName            = "git.ref_no_name"
	GitRefNotFound          = "git.ref_not_found"
	GitBranchNoTarget       = "git.branch_no_target"
	GitNotARepo             = "git.not_a_repo"
	GitOpenFailed           = "git.open_failed"

	// Worktree

	GitWorktreeRemoveMain    = "git.worktree.remove_main"
	GitWorktreeInvalidName   = "git.worktree.invalid_name"
	GitWorktreePathRequired  = "git.worktree.path_required"
	GitWorktreeTargetChanged = "git.worktree.target_changed"

	// Stash

	GitStashInvalidOID         = "git.stash.invalid_oid"
	GitStashListChanged        = "git.stash.list_changed"
	GitStashApplyConflicts     = "git.stash.apply_conflicts"
	GitStashUntrackedCollision = "git.stash.untracked_collision"
	GitStashDestinationChanged = "git.stash.destination_changed"

	// Branch

	GitBranchCreateChanged          = "git.branch.create_changed"
	GitBranchSelectionRequired      = "git.branch.selection_required"
	GitBranchDeleteCheckedOut       = "git.branch.delete_checked_out"
	GitBranchDeleteNotMerged        = "git.branch.delete_not_merged"
	GitBranchDeleteChanged          = "git.branch.delete_changed"
	GitBranchDeleteInWorktree       = "git.branch.delete_in_worktree"
	GitBranchDeleteWorktreeInit     = "git.branch.delete_worktree_initializing"
	GitBranchDeleteRestoreFailed    = "git.branch.delete_restore_failed"
	GitBranchRenameInWorktree       = "git.branch.rename_in_worktree"
	GitBranchRenameChanged          = "git.branch.rename_changed"
	GitBranchRenameConfigConflict   = "git.branch.rename_config_conflict"
	GitBranchRenameRecoveryKept     = "git.branch.rename_recovery_kept"
	GitBranchCheckoutChanged        = "git.branch.checkout_changed"
	GitBranchCheckoutNestedWorktree = "git.branch.checkout_nested_worktree"
	GitBranchCheckoutProtectedPath  = "git.branch.checkout_protected_path"
	GitBranchCheckoutBackupKept     = "git.branch.checkout_backup_kept"
	GitBranchTrackingChanged        = "git.branch.tracking_changed"
	GitBranchTrackingConfigConflict = "git.branch.tracking_config_conflict"

	// Tag

	GitTagNameEmpty = "git.tag.name_empty"
	GitTagChanged   = "git.tag.changed"
)
