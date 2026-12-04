//! Infrastructure layer — adapters for external capabilities.
//!
//! Concrete use cases consume these via `application::AppContext`.

pub mod ai;
pub mod desktop_runtime;
pub mod external_tools;
pub mod git;
pub mod history_time;
pub mod observability;
pub mod persistence;
pub mod process;
pub mod proxy;
pub mod ssh;

pub mod github_pr;
