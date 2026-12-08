package errcodes

// Error codes raised by internal/app use cases.
const (
	// Repo

	UsecaseRepoOpenFailed = "usecases.repo.open_failed"
	UsecaseNoActiveRepo   = "usecases.repo.no_active"
	UsecaseRepoNotFound   = "usecases.repo.not_found"

	// Workspace

	UsecaseWorkspaceNameEmpty = "usecases.workspace.name_empty"
	UsecaseWorkspaceNotFound  = "usecases.workspace.not_found"

	// Clone

	UsecaseCloneDestClearFailed       = "usecases.clone.dest_clear_failed"
	UsecaseCloneDestNotEmpty          = "usecases.clone.dest_not_empty"
	UsecaseCloneDestUnavailable       = "usecases.clone.dest_unavailable"
	UsecaseCloneDestPartial           = "usecases.clone.dest_partial"
	UsecaseCloneDestRecovery          = "usecases.clone.dest_recovery"
	UsecaseCloneCatalogFailedWithPrev = "usecases.clone.catalog_failed_with_previous"

	// AI provider chain / health / proxy

	UsecaseAIProviderUnsupported         = "usecases.ai.provider_unsupported"
	UsecaseAIFailoverProviderUnsupported = "usecases.ai.failover_provider_unsupported"
	UsecaseAIPreviewExpired              = "usecases.ai.preview_expired"
	UsecaseAIProviderNotConfigured       = "usecases.ai.provider_not_configured"
	UsecaseAISettingsChanged             = "usecases.ai.settings_changed"
	UsecaseAIOfflineMode                 = "usecases.ai.offline_mode"
	UsecaseAIAPIKeyMissing               = "usecases.ai.api_key_missing"
	UsecaseAIAllProvidersFailed          = "usecases.ai.all_providers_failed"
	UsecaseHealthSerializeFailed         = "usecases.health.serialize_failed"
	UsecaseProxyURLInvalid               = "usecases.proxy.url_invalid"
	UsecaseProxySerializeFailed          = "usecases.proxy.serialize_failed"

	// Commit / diff / image

	UsecaseCommitNoStaged         = "usecases.commit.no_staged"
	UsecaseCommitOIDInvalid       = "usecases.commit.oid_invalid"
	UsecaseFileDiffFromOIDInvalid = "usecases.file_diff.from_oid_invalid"
	UsecaseFileDiffToOIDInvalid   = "usecases.file_diff.to_oid_invalid"
	UsecaseImageOIDInvalid        = "usecases.image.oid_invalid"
	UsecaseImageTooLarge          = "usecases.image.too_large"

	// Branch / PR

	UsecaseBranchNotFoundAfterCreate = "usecases.branch.not_found_after_create"
	UsecasePRNoBaseBranch            = "usecases.pr.no_base_branch"
	UsecasePRNoCommitsYet            = "usecases.pr.no_commits_yet"
	UsecasePRNoCommonAncestor        = "usecases.pr.no_common_ancestor"
	UsecasePRNoCommitsAhead          = "usecases.pr.no_commits_ahead"

	// AI palette

	UsecasePaletteEmptyRequest           = "usecases.palette.empty_request"
	UsecasePaletteNoJSON                 = "usecases.palette.no_json"
	UsecasePaletteMalformedJSON          = "usecases.palette.malformed_json"
	UsecasePaletteActionForbidden        = "usecases.palette.action_forbidden"
	UsecasePaletteParamMissing           = "usecases.palette.param_missing"
	UsecasePaletteContextSerializeFailed = "usecases.palette.context_serialize_failed"

	// Rebase

	UsecaseRebaseDirtyWorktree = "usecases.rebase.dirty_worktree"
	UsecaseRebaseNoNewHead     = "usecases.rebase.no_new_head"

	// LFS / gitignore

	UsecaseLfsNotInstalled      = "usecases.lfs.not_installed"
	UsecaseGitignoreReadFailed  = "usecases.gitignore.read_failed"
	UsecaseGitignoreWriteFailed = "usecases.gitignore.write_failed"

	// Workspace transfer & preferences export

	UsecaseTransferReadFailed           = "usecases.transfer.read_failed"
	UsecaseTransferInvalid              = "usecases.transfer.invalid"
	UsecaseTransferVersionUnsupported   = "usecases.transfer.version_unsupported"
	UsecaseTransferSerializeFailed      = "usecases.transfer.serialize_failed"
	UsecaseTransferWriteFailed          = "usecases.transfer.write_failed"
	UsecaseTransferWorkspaceVanished    = "usecases.transfer.workspace_vanished"
	UsecasePreferencesExportProtected   = "usecases.preferences.export_protected"
	UsecasePreferencesExportWriteFailed = "usecases.preferences.export_write_failed"

	// Tests

	UsecaseTestNetwork             = "usecases.test.network"
	UsecaseTestProtocol            = "usecases.test.protocol"
	UsecaseTestCredential          = "usecases.test.credential"
	UsecaseTestUnknown             = "usecases.test.unknown"
	UsecaseTestKeychainUnavailable = "usecases.test.keychain_unavailable"
)
