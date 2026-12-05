//! Prepare a merge in the repository selected by the caller.
mod conflict;

pub(super) use conflict::ConflictCandidate;

use crate::{
    domain::error_codes as codes,
    infrastructure::git::merge::{
        calculate_merge, merge_message, merge_preview_between, MergeKind, MergePreview, MergeResult,
    },
};
use gitwave_git::git2_adapter::raw_git_error;

use super::{
    branch_target::BranchTarget,
    commit_rewrite::{publish_candidate, CandidateUpdate, RefUpdate, WorktreePublication},
    commit_signature, AppContext, AppError, Result,
};

#[derive(Debug)]
pub struct MergePlan {
    branch_name: String,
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
    Ok(MergePlan {
        branch_name: selected.0.to_owned(),
        target,
        preview,
    })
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

    /// Merge the confirmed branch. Conflicts enter the standard Git merge state.
    pub fn execute(&self, ctx: &AppContext, no_ff: bool) -> Result<MergeResult> {
        if self.preview.conflicts.is_empty() {
            return self.execute_clean(ctx, no_ff);
        }
        let target = &self.target;
        let repo = target.open_checked(ctx, changed)?;
        let _shallow_locks = target.lock_shallow(&repo)?;
        super::commit_rewrite::merge_conflict::publish(
            self.publication(),
            || target.open_checked(ctx, changed),
            |repo| target.check_directory(repo, changed),
            changed,
            |repo| {
                ConflictCandidate::calculate(
                    repo,
                    target.head.tip,
                    target.branch_commit,
                    &self.branch_name,
                    &self.preview.conflicts,
                )
            },
            self.preview.conflicts.clone(),
        )
    }

    fn publication(&self) -> WorktreePublication<'_> {
        WorktreePublication {
            workspace: &self.target.workspace,
            head: &self.target.head,
            extra_refs: &self.target.branch.branch_chain,
            existing_pause: None,
            blocked_code: codes::git::MERGE_BLOCKED,
            blocked_message: "Finish the current Git operation before merging.",
        }
    }

    /// Publish a fresh merge candidate. A conflicting merge leaves the worktree
    /// untouched and reports the paths to be handled by the conflict workflow.
    pub fn execute_clean(&self, ctx: &AppContext, no_ff: bool) -> Result<MergeResult> {
        let target = &self.target;
        let repo = target.open_checked(ctx, changed)?;
        // Match Git's no-op even when the working copy has uncommitted changes.
        if self.preview.up_to_date {
            let (_, behind) = repo
                .graph_ahead_behind(target.head.tip, target.branch_commit)
                .map_err(raw_git_error)?;
            self.verify(ctx)?;
            if behind != 0 {
                return Err(changed());
            }
            return Ok(MergeResult {
                kind: MergeKind::AlreadyUpToDate,
                conflicts: Vec::new(),
                new_head: target.head.tip.to_string(),
            });
        }
        let _shallow_locks = target.lock_shallow(&repo)?;
        publish_candidate(
            self.publication(),
            || target.open_checked(ctx, changed),
            |repo| target.check_directory(repo, changed),
            changed,
            |repo, _| {
                let candidate = calculate_merge(
                    repo,
                    &self.branch_name,
                    target.head.tip,
                    target.branch_commit,
                    no_ff,
                )?;
                let result = candidate.result;
                if candidate.fast_forward != self.preview.fast_forward
                    || result.conflicts != self.preview.conflicts
                {
                    return Err(changed());
                }
                let update = if !result.conflicts.is_empty() {
                    None
                } else {
                    let reflog = match result.kind {
                        MergeKind::FastForward => "gitwave: merge".to_owned(),
                        MergeKind::ThreeWay => {
                            format!("commit (merge): {}", merge_message(&self.branch_name))
                        }
                        MergeKind::AlreadyUpToDate => return Err(changed()),
                    };
                    Some(RefUpdate {
                        tip: result.new_head.parse().map_err(raw_git_error)?,
                        signature: commit_signature(repo)?,
                        reflog,
                        record_original_head: result.kind == MergeKind::ThreeWay
                            && !candidate.fast_forward,
                        protect_literal_worktree: true,
                        pause: None,
                    })
                };
                Ok(CandidateUpdate {
                    result,
                    update,
                    verify: || Ok(()),
                })
            },
        )
    }
}

fn changed() -> AppError {
    AppError::version_conflict(
        codes::git::MERGE_TARGET_CHANGED,
        "The checked-out branch or merge target changed. Open the Merge dialog again.",
    )
}
