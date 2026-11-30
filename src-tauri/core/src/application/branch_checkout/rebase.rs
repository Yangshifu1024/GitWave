//! Prepare an interactive rebase against a specific worktree and ref snapshot.
use super::{reference_chain::ReferenceChain, selected_repo_path, AppContext, CheckoutDirectory};
use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git as errors,
    },
    infrastructure::git::interactive_rebase::{
        calculate_replay, plan_between, InteractiveRebaseTodo, RebaseReplay,
    },
    infrastructure::git::worktree_guard::ensure_clean,
};
use git2::{Oid, Repository};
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
        let mut expected: BTreeSet<_> = self.todos.iter().map(|todo| &todo.oid).collect();
        if !todos.iter().all(|todo| expected.remove(&todo.oid)) || !expected.is_empty() {
            return Err(AppError::version_conflict(
                errors::IREBASE_TODOS_CHANGED,
                "The rebase list no longer matches the selected commits. Reopen Interactive rebase.",
            ));
        }
        ensure_clean(&repo)?;
        let candidate = calculate_replay(&repo, self.upstream_commit, todos)?;
        ensure_clean(&self.open_checked(ctx)?)?;
        candidate.verify_attributes()?;
        Ok(candidate.outcome)
    }

    fn open_checked(&self, ctx: &AppContext) -> Result<Repository> {
        if selected_repo_path(ctx, &self.workspace, &self.repo_id).map_err(|_| changed())?
            != self.path
        {
            return Err(changed());
        }
        let repo = ctx.open_repo(&self.path).map_err(|_| changed())?;
        if CheckoutDirectory::read(&repo).map_err(|_| changed())? != self.directory
            || ReferenceChain::read(&repo, "HEAD", changed).map_err(|_| changed())? != self.head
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
    let head_commit = repo.find_commit(head.tip)?.id();
    let upstream_commit = repo.find_object(upstream.tip, None)?.peel_to_commit()?.id();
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
