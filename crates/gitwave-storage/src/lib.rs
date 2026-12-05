//! SQLite-backed persistence.
//!
//! `migrations` applies the SQL schema before the repositories open it.

pub mod app_settings_repo;
pub mod desktop_files;
pub mod migrations;
pub mod profile;
pub mod sqlite;
pub mod workspace_repo;

pub use app_settings_repo::{AppSettingsRepository, SqliteAppSettingsRepo};
pub use sqlite::{open, state_dir};
pub use workspace_repo::{SqliteWorkspaceRepo, WorkspaceRepository};
