//! Shared application state and repository access.

use std::sync::{Arc, Mutex, MutexGuard};

use gitwave_git::backend as git2;
use gitwave_storage::{AppSettingsRepository, WorkspaceRepository};

use super::use_cases::ai_preview;
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::infrastructure::git::git2_adapter::open_sha1;

/// Infrastructure and shared state used by application use cases.
#[derive(Clone)]
pub struct AppContext {
    pub(in crate::application) workspaces: Arc<Mutex<dyn WorkspaceRepository>>,
    pub(in crate::application) previews: Arc<Mutex<ai_preview::PreviewStore>>,
    /// App-level preferences, using the settings store's independent lock.
    pub(in crate::application) app_settings: Arc<Mutex<dyn AppSettingsRepository>>,
    pub(crate) ai_key_scope: &'static str,
}

impl AppContext {
    #[must_use]
    pub fn new(
        workspaces: Arc<Mutex<dyn WorkspaceRepository>>,
        app_settings: Arc<Mutex<dyn AppSettingsRepository>>,
    ) -> Self {
        Self {
            workspaces,
            previews: Default::default(),
            app_settings,
            ai_key_scope: "global",
        }
    }

    /// Keep development credentials separate from the installed app's keys.
    #[must_use]
    pub fn with_preview_ai_keys(mut self) -> Self {
        self.ai_key_scope = "global-preview";
        self
    }

    /// Open a Repository for the given repo path (no caching — git2::Repository
    /// is !Sync so can't be stored in shared state).
    pub(in crate::application) fn open_repo(&self, repo_path: &str) -> Result<git2::Repository> {
        open_sha1(repo_path).map_err(|e| {
            AppError::unknown_with(
                codes::usecases::REPO_OPEN_FAILED,
                format!("git open: {e}"),
                &[("error", e.to_string())],
            )
        })
    }

    pub(in crate::application) fn workspace_repo(
        &self,
    ) -> MutexGuard<'_, dyn WorkspaceRepository + 'static> {
        self.workspaces
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
