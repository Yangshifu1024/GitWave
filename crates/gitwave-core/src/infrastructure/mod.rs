//! Infrastructure layer — adapters for external capabilities.
//!
//! Concrete use cases consume these via `application::AppContext`.

pub mod ai;
pub mod desktop_runtime;
pub mod external_tools;
pub mod history_time;
#[cfg(test)]
mod observability;
pub mod resource_usage;
pub mod ssh;

pub mod github_pr;

pub use gitwave_git::{self as git, process, proxy};
pub use gitwave_storage as persistence;
