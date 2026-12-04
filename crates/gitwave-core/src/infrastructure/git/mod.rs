//! libgit2 adapter for read and write git operations.
//!
//! `git2` uses the vendored libgit2 build. The separate Hooks panel edits
//! scripts for later use by Git.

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
pub mod lfs;
pub mod merge;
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

#[cfg(test)]
pub(crate) mod test_helpers;

pub mod partial;
