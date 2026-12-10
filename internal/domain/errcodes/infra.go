package errcodes

// Error codes raised by non-Git infrastructure.
const (
	RepoWatchFailed = "watcher.setup_failed"

	// AI provider

	AIProviderHTTP        = "ai.provider_http"
	AIAllAttemptsFailed   = "ai.all_attempts_failed"
	AIClientBuild         = "ai.http.client_build"
	AIUnsupportedProvider = "ai.unsupported_provider"
	AIOpenAIKeyMissing    = "ai.openai.key_missing"
	AIOpenAIRequest       = "ai.openai.request_failed"
	AIOpenAIJSON          = "ai.openai.json_failed"
	AIOpenAIEmptyContent  = "ai.openai.empty_content"
	AIAnthropicKeyMissing = "ai.anthropic.key_missing"
	AIAnthropicRequest    = "ai.anthropic.request_failed"
	AIAnthropicJSON       = "ai.anthropic.json_failed"
	AIAnthropicMaxTokens  = "ai.anthropic.max_tokens"
	AIAnthropicNoText     = "ai.anthropic.no_text"
	AIOllamaUnreachable   = "ai.ollama.unreachable"
	AIOllamaProbeFailed   = "ai.ollama.probe_failed"
	AIOllamaJSON          = "ai.ollama.json_failed"
	AIOllamaRequest       = "ai.ollama.request_failed"
	AIOllamaEmptyContent  = "ai.ollama.empty_content"

	// AI keychain

	AIKeychainError  = "ai.keychain.error"
	AIKeyEmpty       = "ai.key.empty"
	AIKeychainSet    = "ai.keychain.set_failed"
	AIKeychainGet    = "ai.keychain.get_failed"
	AIKeychainDelete = "ai.keychain.delete_failed"

	// Persistence

	PersistWorkspaceNotFound = "persist.workspace.not_found"
	PersistRepoNotFound      = "persist.repo.not_found"
	PersistRepoNotFoundInWS  = "persist.repo.not_found_in_workspace"
	PersistReorderMismatch   = "persist.repo.reorder_mismatch"
	PersistSQLiteError       = "persist.sqlite.error"
	PersistSerdeError        = "persist.serde.error"
	PersistDataDirResolve    = "persist.data_dir.resolve"
	PersistDataDirCreate     = "persist.data_dir.create"
	PersistMigrationFailed   = "persist.migration.failed"

	// SSH

	SSHAddFailed        = "ssh.add_failed"
	SSHAddExit          = "ssh.add_exit_failed"
	SSHKeyPassphrase    = "ssh.key.passphrase"
	SSHAgentNotRunning  = "ssh.agent.not_running"
	SSHKeyPublicFile    = "ssh.key.public_file"
	SSHAgentStartFailed = "ssh.agent.start_failed"
	SSHDeleteFailed     = "ssh.delete_failed"
	SSHSpawnFailed      = "ssh.spawn_failed"

	// GitHub pull request publishing

	GitHubOrigin       = "github.origin"
	GitHubDetached     = "github.detached"
	GitHubTimedOut     = "github.timed_out"
	GitHubChanged      = "github.changed"
	GitHubInvalidDraft = "github.invalid_draft"
	GitHubPushFirst    = "github.push_first"
	GitHubUnexpected   = "github.unexpected"
	GitHubCLIStart     = "github.cli_start"
	GitHubCLIError     = "github.cli_error"
)
