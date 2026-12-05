use gitwave_git::backend::Oid;
use gitwave_git::git2_adapter::raw_git_error;

use super::super::{
    branch_target::BranchTarget,
    commit_rewrite::{publish_candidate, CandidateUpdate, RefUpdate, WorktreePublication},
    commit_signature, AppContext, AppError, Result,
};
use crate::{
    domain::error_codes as codes,
    infrastructure::git::rebase::{calculate_rebase, RebaseKind, RebaseResult},
};

#[derive(Debug)]
pub struct RebasePlan {
    target: BranchTarget,
}

/// Prepare the displayed current branch and selected local upstream.
pub fn prepare_rebase(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    current: (&str, &str),
    upstream: (&str, &str),
) -> Result<RebasePlan> {
    Ok(RebasePlan {
        target: BranchTarget::prepare(ctx, workspace, repo_id, current, upstream, changed)?,
    })
}

impl RebasePlan {
    pub fn execute(&self, ctx: &AppContext) -> Result<RebaseResult> {
        let target = &self.target;
        publish_candidate(
            WorktreePublication {
                workspace: &target.workspace,
                head: &target.head,
                extra_refs: &target.branch.branch_chain,
                existing_pause: None,
                blocked_code: codes::git::REBASE_BLOCKED,
                blocked_message: "Finish the current Git operation before rebasing.",
            },
            || target.open_checked(ctx, changed),
            |repo| target.check_directory(repo, changed),
            changed,
            |repo, _| {
                let shallow_locks = target.lock_shallow(repo)?;
                let repo = target.open_checked(ctx, changed)?;
                let result = calculate_rebase(&repo, target.head.tip, target.branch_commit)?;
                let update = match result.kind {
                    RebaseKind::Clean | RebaseKind::FastForward => {
                        if target.head.terminal_branch().is_none() {
                            return Err(AppError::protocol(
                                codes::git::FINALIZE_DETACHED_HEAD,
                                "cannot finalize rebase on detached HEAD",
                            ));
                        }
                        let new_head = result.new_head.as_deref().ok_or_else(|| {
                            AppError::protocol(
                                codes::usecases::REBASE_NO_NEW_HEAD,
                                "rebase finished without a new HEAD",
                            )
                        })?;
                        Some(RefUpdate {
                            tip: new_head.parse::<Oid>().map_err(raw_git_error)?,
                            signature: commit_signature(&repo)?,
                            reflog: "rebase".to_owned(),
                            record_original_head: false,
                            protect_literal_worktree: false,
                            pause: None,
                        })
                    }
                    RebaseKind::AlreadyUpToDate | RebaseKind::Conflicts => None,
                };
                Ok(CandidateUpdate {
                    result,
                    update,
                    verify: move || {
                        // Keep Git's shallow locks until publication or rollback finishes.
                        let _locks = &shallow_locks;
                        Ok(())
                    },
                })
            },
        )
        .map_err(|error| {
            if error.code() == codes::git::DIRTY_WORKTREE {
                AppError::protocol(
                    codes::usecases::REBASE_DIRTY_WORKTREE,
                    "rebase needs a clean worktree; commit or stash your changes first",
                )
            } else {
                error
            }
        })
    }
}

fn changed() -> AppError {
    AppError::version_conflict(
        codes::git::REBASE_TARGET_CHANGED,
        "The checked-out branch or rebase target changed. Select the upstream branch again.",
    )
}
