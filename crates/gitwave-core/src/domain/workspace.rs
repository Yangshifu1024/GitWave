//! Workspace models and Core outcomes that carry adapter errors.

use serde::Serialize;

use super::error::AppError;

pub use gitwave_domain::workspace::{
    AiProviderConfig, PromptTemplates, RenamedWorkspace, RepoRef, RepoStatus, RepoSummary,
    Workspace, WorkspaceFetchSummary, WorkspaceSettings, WorkspaceSummary,
};

/// One failed or rejected path in a batch add; `error` carries the backend
/// wire shape so the UI can render it with `formatAppError`.
#[derive(Debug, Clone, Serialize)]
pub struct AddRepoFailure {
    pub path: String,
    pub error: AppError,
}

/// Best-effort outcome of adding several local repos at once. `skipped`
/// lists paths already present in the workspace (or duplicated in the
/// batch); `failed` lists paths that are not valid git repositories.
#[derive(Debug, Clone, Serialize, Default)]
pub struct AddReposSummary {
    pub added: Vec<RepoRef>,
    pub skipped: Vec<String>,
    pub failed: Vec<AddRepoFailure>,
}
