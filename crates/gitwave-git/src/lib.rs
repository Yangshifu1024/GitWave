//! Git operations, credentials and transport for GitWave.
//!
//! `git2` uses the vendored libgit2 build. The separate Hooks panel edits
//! scripts for later use by Git.

/// Low-level Git types used by transactional application plans.
pub use git2 as backend;

pub mod blame;
pub mod branch;
pub mod conflict;
pub mod credentials;
pub mod diff;
pub mod diff_preview;
pub mod git2_adapter;
pub mod health;
pub mod history;
pub mod hooks;
pub mod image_preview;
pub mod interactive_rebase;
pub mod keychain;
pub mod lfs;
pub mod merge;
pub mod partial;
pub mod process;
pub mod proxy;
pub mod rebase;
pub mod reflog;
pub mod remote;
pub mod repo_adapter;
pub mod revert;
pub mod stash;
pub mod submodule;
pub mod tag;
pub mod working_copy;
pub mod worktree;
pub mod worktree_guard;

#[cfg(any(test, feature = "test-support"))]
pub mod test_helpers;
