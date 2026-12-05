use gitwave_git::backend::{Oid, Repository};
use gitwave_git::git2_adapter::raw_git_error;

use super::{
    changed, commit_signature, publish_candidate, selected_repo_path, AppContext, CandidateUpdate,
    CheckoutDirectory, InteractiveRebaseKind, InteractiveRebaseResult, PausePublication,
    RebaseReplay, RefUpdate, ReferenceChain, WorktreePublication,
};
use crate::{
    domain::{error::Result, error_codes::git as errors},
    infrastructure::git::interactive_rebase::{
        parse_pause_contents, prepare_pause_contents, resume_replay, verify_pause_binding,
        PauseState,
    },
};

use super::super::commit_rewrite::PausedWorktree;
use super::pause::PauseSnapshot;

#[derive(Debug)]
pub struct PausedRebasePlan {
    workspace: String,
    repo_id: String,
    path: String,
    directory: CheckoutDirectory,
    head: ReferenceChain,
    snapshot: PauseSnapshot,
    state: PauseState,
}

pub fn prepare_paused_rebase(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
) -> Result<PausedRebasePlan> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let directory = CheckoutDirectory::read(&repo)?;
    let snapshot = PauseSnapshot::read(&repo)?;
    let state = parse_pause_contents(&snapshot.bytes)?;
    let head = ReferenceChain::read(&repo, "HEAD", changed)?;
    verify_pause_binding(&repo, &state, true)?;
    Ok(PausedRebasePlan {
        workspace: workspace.to_owned(),
        repo_id: repo_id.to_owned(),
        path,
        directory,
        head,
        snapshot,
        state,
    })
}

impl PausedRebasePlan {
    /// Continue on the selected worktree, folding any staged changes into the
    /// paused commit before replaying the remaining sequence.
    pub fn continue_rebase(&self, ctx: &AppContext) -> Result<InteractiveRebaseResult> {
        let repo = self.open_checked(ctx)?;
        verify_pause_binding(&repo, &self.state, false)?;
        if self.state.completed() {
            self.snapshot.clear(&repo)?;
            return Ok(result(InteractiveRebaseKind::Clean, self.head.tip));
        }
        publish_candidate(
            WorktreePublication {
                workspace: &self.workspace,
                head: &self.head,
                extra_refs: &[],
                existing_pause: Some(PausedWorktree::Continue(&self.snapshot)),
                blocked_code: errors::IREBASE_BLOCKED,
                blocked_message: "Finish the current Git operation before rebasing.",
            },
            || self.open_checked(ctx),
            |repo| self.check_directory(repo),
            changed,
            |repo, staged| {
                let paused = repo.find_commit(self.head.tip).map_err(raw_git_error)?;
                let signature = commit_signature(repo)?;
                let starting_tip = if paused.tree_id() == staged {
                    paused.id()
                } else {
                    let tree = repo.find_tree(staged).map_err(raw_git_error)?;
                    paused
                        .amend(None, None, Some(&signature), None, None, Some(&tree))
                        .map_err(raw_git_error)?
                };
                let candidate = resume_replay(repo, starting_tip, &self.state.remaining)?;
                let original = self.original_head()?;
                let (tip, remaining, completed, outcome, reflog) = match &candidate.outcome {
                    RebaseReplay::Complete { tip } => (
                        *tip,
                        Vec::new(),
                        true,
                        result(InteractiveRebaseKind::Clean, *tip),
                        commit_reflog(repo, *tip)?,
                    ),
                    RebaseReplay::Paused { tip, remaining } => (
                        *tip,
                        remaining.clone(),
                        false,
                        result(InteractiveRebaseKind::PausedForEdit, *tip),
                        commit_reflog(repo, *tip)?,
                    ),
                    RebaseReplay::AutoAborted { reason } => {
                        let fallback = original.unwrap_or(starting_tip);
                        (
                            fallback,
                            Vec::new(),
                            true,
                            InteractiveRebaseResult {
                                kind: InteractiveRebaseKind::AutoAborted,
                                conflicts: vec![reason.clone()],
                                new_head: None,
                            },
                            format!("reset: moving to {fallback}"),
                        )
                    }
                };
                let contents = prepare_pause_contents(
                    &self.state.upstream,
                    remaining,
                    original,
                    tip,
                    &self.head.branch_chain,
                    completed,
                    self.head.tip,
                )?;
                let pause = PausePublication::replace(repo, &self.snapshot, &contents, completed)?;
                Ok(CandidateUpdate {
                    result: outcome,
                    update: Some(RefUpdate {
                        tip,
                        signature,
                        reflog,
                        record_original_head: false,
                        protect_literal_worktree: false,
                        pause: Some(pause),
                    }),
                    verify: move || candidate.verify_attributes(),
                })
            },
        )
    }

    /// Restore the branch that started the pause. A legacy marker without an
    /// original commit can only drop the marker.
    pub fn discard(&self, ctx: &AppContext) -> Result<()> {
        let repo = self.open_checked(ctx)?;
        if self.state.completed() && verify_pause_binding(&repo, &self.state, false).is_ok() {
            return self.snapshot.clear(&repo);
        }
        verify_pause_binding(&repo, &self.state, true)?;
        let Some(original) = self.original_head()? else {
            return self.snapshot.clear(&repo);
        };
        publish_candidate(
            WorktreePublication {
                workspace: &self.workspace,
                head: &self.head,
                extra_refs: &[],
                existing_pause: Some(PausedWorktree::Discard(&self.snapshot)),
                blocked_code: errors::IREBASE_BLOCKED,
                blocked_message: "Finish the current Git operation before discarding the pause.",
            },
            || self.open_checked(ctx),
            |repo| self.check_directory(repo),
            changed,
            |repo, _| {
                let contents = prepare_pause_contents(
                    &self.state.upstream,
                    Vec::new(),
                    Some(original),
                    original,
                    &self.head.branch_chain,
                    true,
                    self.head.tip,
                )?;
                let pause = PausePublication::replace(repo, &self.snapshot, &contents, true)?;
                Ok(CandidateUpdate {
                    result: (),
                    update: Some(RefUpdate {
                        tip: original,
                        signature: commit_signature(repo)?,
                        reflog: format!("reset: moving to {original}"),
                        record_original_head: false,
                        protect_literal_worktree: false,
                        pause: Some(pause),
                    }),
                    verify: || Ok(()),
                })
            },
        )
    }

    fn original_head(&self) -> Result<Option<Oid>> {
        self.state
            .original_head
            .as_deref()
            .map(str::parse)
            .transpose()
            .map_err(raw_git_error)
    }

    fn open_checked(&self, ctx: &AppContext) -> Result<Repository> {
        if selected_repo_path(ctx, &self.workspace, &self.repo_id).map_err(|_| changed())?
            != self.path
        {
            return Err(changed());
        }
        let repo = ctx.open_repo(&self.path).map_err(|_| changed())?;
        self.check_directory(&repo)?;
        if ReferenceChain::read(&repo, "HEAD", changed).map_err(|_| changed())? != self.head {
            return Err(changed());
        }
        Ok(repo)
    }

    fn check_directory(&self, repo: &Repository) -> Result<()> {
        if CheckoutDirectory::read(repo).is_ok_and(|directory| directory == self.directory) {
            Ok(())
        } else {
            Err(changed())
        }
    }
}

fn result(kind: InteractiveRebaseKind, tip: Oid) -> InteractiveRebaseResult {
    InteractiveRebaseResult {
        kind,
        conflicts: Vec::new(),
        new_head: Some(tip.to_string()),
    }
}

fn commit_reflog(repo: &Repository, tip: Oid) -> Result<String> {
    let commit = repo.find_commit(tip).map_err(raw_git_error)?;
    Ok(format!(
        "commit: {}",
        commit.summary().map_err(raw_git_error)?.unwrap_or("")
    ))
}
