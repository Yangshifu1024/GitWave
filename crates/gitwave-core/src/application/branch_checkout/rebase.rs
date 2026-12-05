//! Prepare an interactive rebase against a specific worktree and ref snapshot.
pub(super) mod pause;
mod regular;
mod resume;
pub use regular::{prepare_rebase, RebasePlan};
pub use resume::{prepare_paused_rebase, PausedRebasePlan};

use super::{
    commit_rewrite::{publish_candidate, CandidateUpdate, RefUpdate, WorktreePublication},
    commit_signature,
    reference_chain::ReferenceChain,
    selected_repo_path, AppContext, CheckoutDirectory,
};
use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git as errors,
    },
    infrastructure::git::interactive_rebase::{
        calculate_replay, plan_between, prepare_pause_contents, InteractiveRebaseKind,
        InteractiveRebaseResult, InteractiveRebaseTodo, RebaseReplay,
    },
    infrastructure::git::worktree_guard::ensure_clean,
};
use gitwave_git::backend::{Oid, Repository};
use gitwave_git::git2_adapter::raw_git_error;
use pause::PausePublication;
use std::collections::BTreeSet;

#[derive(Debug)]
pub struct InteractiveRebasePlan {
    workspace: String,
    repo_id: String,
    path: String,
    directory: CheckoutDirectory,
    head: ReferenceChain,
    upstream_reference: String,
    upstream: ReferenceChain,
    upstream_commit: Oid,
    shallow: bool,
    todos: Vec<InteractiveRebaseTodo>,
}

impl InteractiveRebasePlan {
    pub fn todos(&self) -> &[InteractiveRebaseTodo] {
        &self.todos
    }

    /// Reopen the same worktree and verify both refs, including aliases.
    pub fn recheck(&self, ctx: &AppContext) -> Result<()> {
        self.open_checked(ctx).map(drop)
    }

    /// Compute the confirmed sequence as unreferenced Git objects.
    pub fn calculate(
        &self,
        ctx: &AppContext,
        todos: &[InteractiveRebaseTodo],
    ) -> Result<RebaseReplay> {
        let repo = self.open_checked(ctx)?;
        self.validate_todos(todos)?;
        ensure_clean(&repo)?;
        let candidate = calculate_replay(&repo, self.upstream_commit, todos)?;
        ensure_clean(&self.open_checked(ctx)?)?;
        candidate.verify_attributes()?;
        Ok(candidate.outcome)
    }

    /// Execute the confirmed sequence, persisting a marker if an Edit pauses.
    pub fn execute(
        &self,
        ctx: &AppContext,
        todos: &[InteractiveRebaseTodo],
    ) -> Result<InteractiveRebaseResult> {
        self.validate_todos(todos)?;
        publish_candidate(
            WorktreePublication {
                workspace: &self.workspace,
                head: &self.head,
                extra_refs: &self.upstream.branch_chain,
                existing_pause: None,
                blocked_code: errors::IREBASE_BLOCKED,
                blocked_message: "Finish the current Git operation before rebasing.",
            },
            || self.open_checked(ctx),
            |repo| self.check_directory(repo),
            changed,
            |repo, _| {
                let candidate = calculate_replay(repo, self.upstream_commit, todos)?;
                let (result, update) = match &candidate.outcome {
                    RebaseReplay::Complete { tip } => {
                        let result = InteractiveRebaseResult {
                            kind: InteractiveRebaseKind::Clean,
                            conflicts: Vec::new(),
                            new_head: Some(tip.to_string()),
                        };
                        let update = if *tip == self.head.tip {
                            None
                        } else {
                            let reflog = if *tip == self.upstream_commit {
                                format!("reset: moving to {tip}")
                            } else {
                                let commit = repo.find_commit(*tip).map_err(raw_git_error)?;
                                format!("commit: {}", commit.summary().ok().flatten().unwrap_or(""))
                            };
                            Some(RefUpdate {
                                tip: *tip,
                                signature: commit_signature(repo)?,
                                reflog,
                                record_original_head: false,
                                protect_literal_worktree: false,
                                pause: None,
                            })
                        };
                        (result, update)
                    }
                    RebaseReplay::AutoAborted { reason } => (
                        InteractiveRebaseResult {
                            kind: InteractiveRebaseKind::AutoAborted,
                            conflicts: vec![reason.clone()],
                            new_head: None,
                        },
                        None,
                    ),
                    RebaseReplay::Paused { tip, remaining } => {
                        let contents = prepare_pause_contents(
                            &self.upstream_reference,
                            remaining.clone(),
                            Some(self.head.tip),
                            *tip,
                            &self.head.branch_chain,
                            false,
                            self.head.tip,
                        )?;
                        let marker = PausePublication::prepare(repo, &contents)?;
                        let commit = repo.find_commit(*tip).map_err(raw_git_error)?;
                        (
                            InteractiveRebaseResult {
                                kind: InteractiveRebaseKind::PausedForEdit,
                                conflicts: Vec::new(),
                                new_head: Some(tip.to_string()),
                            },
                            Some(RefUpdate {
                                tip: *tip,
                                signature: commit_signature(repo)?,
                                reflog: format!(
                                    "commit: {}",
                                    commit.summary().ok().flatten().unwrap_or("")
                                ),
                                record_original_head: false,
                                protect_literal_worktree: false,
                                pause: Some(marker),
                            }),
                        )
                    }
                };
                Ok(CandidateUpdate {
                    result,
                    update,
                    verify: move || candidate.verify_attributes(),
                })
            },
        )
    }

    fn validate_todos(&self, todos: &[InteractiveRebaseTodo]) -> Result<()> {
        let mut expected: BTreeSet<_> = self.todos.iter().map(|todo| &todo.oid).collect();
        if !todos.iter().all(|todo| expected.remove(&todo.oid)) || !expected.is_empty() {
            return Err(AppError::version_conflict(
                errors::IREBASE_TODOS_CHANGED,
                "The rebase list no longer matches the selected commits. Reopen Interactive rebase.",
            ));
        }
        Ok(())
    }

    fn check_directory(&self, repo: &Repository) -> Result<()> {
        if CheckoutDirectory::read(repo).is_ok_and(|directory| directory == self.directory) {
            Ok(())
        } else {
            Err(changed())
        }
    }

    fn open_checked(&self, ctx: &AppContext) -> Result<Repository> {
        if selected_repo_path(ctx, &self.workspace, &self.repo_id).map_err(|_| changed())?
            != self.path
        {
            return Err(changed());
        }
        let repo = ctx.open_repo(&self.path).map_err(|_| changed())?;
        self.check_directory(&repo)?;
        if ReferenceChain::read(&repo, "HEAD", changed).map_err(|_| changed())? != self.head
            || ReferenceChain::read(&repo, &self.upstream_reference, changed)
                .map_err(|_| changed())?
                != self.upstream
        {
            return Err(changed());
        }
        // Fetching more shallow history may change the range without moving refs.
        if self.shallow || repo.is_shallow() {
            let current =
                plan_between(&repo, self.head.tip, self.upstream_commit).map_err(|_| changed())?;
            if !current
                .iter()
                .map(|todo| &todo.oid)
                .eq(self.todos.iter().map(|todo| &todo.oid))
            {
                return Err(changed());
            }
        }
        Ok(repo)
    }
}

pub fn prepare_interactive_rebase(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    upstream_branch: &str,
) -> Result<InteractiveRebasePlan> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let directory = CheckoutDirectory::read(&repo)?;
    let head = ReferenceChain::read(&repo, "HEAD", changed)?;
    let upstream_reference = format!("refs/heads/{upstream_branch}");
    let upstream = ReferenceChain::read(&repo, &upstream_reference, changed)?;
    let head_commit = repo.find_commit(head.tip).map_err(raw_git_error)?.id();
    let upstream_commit = repo
        .find_object(upstream.tip, None)
        .map_err(raw_git_error)?
        .peel_to_commit()
        .map_err(raw_git_error)?
        .id();
    let shallow = repo.is_shallow();
    let todos = plan_between(&repo, head_commit, upstream_commit)?;
    let plan = InteractiveRebasePlan {
        workspace: workspace.to_owned(),
        repo_id: repo_id.to_owned(),
        path,
        directory,
        head,
        upstream_reference,
        upstream,
        upstream_commit,
        shallow,
        todos,
    };
    plan.recheck(ctx)?;
    Ok(plan)
}

fn changed() -> AppError {
    AppError::version_conflict(
        errors::IREBASE_TARGET_CHANGED,
        "The checked-out branch or rebase target changed. Reopen Interactive rebase.",
    )
}
