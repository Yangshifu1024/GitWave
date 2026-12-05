//! Domain models and structured application errors exposed by GitWave Core.

pub mod error;
pub mod error_codes;
pub mod workspace;

pub use gitwave_domain::{
    app_settings, blame, branch, diff, history, history_graph, hooks, lfs, reflog, stash,
    working_copy, worktree,
};

pub use app_settings::{ProxyMode, ProxySettings};
pub use blame::BlameLine;
pub use branch::{BranchInfo, BranchKind};
pub use diff::{DiffHunk, DiffLine, DiffLineKind, FileDiff};
pub use error::{AppError, Result};
pub use history::{
    CommitDetails, CommitRef, CommitRefKind, CommitSummary, FileStatus, FileSummary, PrCommit,
};
pub use hooks::HookInfo;
pub use lfs::LfsStatus;
pub use reflog::ReflogEntry;
pub use stash::StashEntry;
pub use working_copy::{FileChange, FileStatusKind, WorkingCopy};
pub use workspace::{
    PromptTemplates, RepoRef, RepoStatus, RepoSummary, Workspace, WorkspaceSettings,
    WorkspaceSummary,
};
pub use worktree::WorktreeInfo;
