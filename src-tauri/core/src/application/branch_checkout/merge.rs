//! Prepare a merge in the repository selected by the caller.
use crate::{
    domain::error_codes as codes,
    infrastructure::git::merge::{merge_preview_between, MergePreview},
};

use super::{branch_target::BranchTarget, AppContext, AppError, Result};

#[derive(Debug)]
pub struct MergePlan {
    target: BranchTarget,
    preview: MergePreview,
}

/// Check the selected local branch without changing refs, index or worktree.
/// libgit2 can cache an automerged blob in the object database.
pub fn prepare_merge(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    current: (&str, &str),
    selected: (&str, &str),
) -> Result<MergePlan> {
    let target = BranchTarget::prepare(ctx, workspace, repo_id, current, selected, changed)?;
    let repo = target.open_checked(ctx, changed)?;
    let preview = merge_preview_between(&repo, target.head.tip, target.branch_commit)?;
    target.open_checked(ctx, changed)?;
    Ok(MergePlan { target, preview })
}

impl MergePlan {
    pub fn preview(&self) -> &MergePreview {
        &self.preview
    }

    /// Recheck the bound worktree and tips. Execution must recalculate the merge.
    pub fn verify(&self, ctx: &AppContext) -> Result<()> {
        self.target.open_checked(ctx, changed)?;
        Ok(())
    }
}

fn changed() -> AppError {
    AppError::version_conflict(
        codes::git::MERGE_TARGET_CHANGED,
        "The checked-out branch or merge target changed. Open the Merge dialog again.",
    )
}
