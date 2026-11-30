//! Confirm and apply a hard reset against the same branch and worktree.
use std::{
    fs,
    io::{self, ErrorKind},
    path::Path,
};

use git2::{build::CheckoutBuilder, Index, ObjectType, Oid, Repository};

use super::changes::Changes;
use super::{
    checkout_block, checkout_error, commit_signature, filesystem_error, lock_head_reflog,
    lock_reflog, selected_repo_path, undo_clean_checkout, workspace_sync_lock, AppContext,
    CheckoutDirectory,
};
use crate::{
    application::branch_delete::WorktreeGuard,
    domain::{
        error::{AppError, Result},
        error_codes::git as errors,
        stash::StashAction,
    },
    infrastructure::git::{stash, worktree_guard::GitFileLock},
};

#[derive(Debug)]
pub struct ResetPlan {
    workspace: String,
    repo_id: String,
    path: String,
    directory: CheckoutDirectory,
    branch: String,
    reference: String,
    previous: Oid,
    target: Oid,
    changes: Changes,
}

#[derive(Debug)]
pub enum ResetOutcome {
    Complete,
    BackupKept(AppError),
}

impl ResetPlan {
    pub fn branch(&self) -> &str {
        &self.branch
    }

    pub fn target(&self) -> Oid {
        self.target
    }

    fn open_checked(&self, ctx: &AppContext) -> Result<Repository> {
        if selected_repo_path(ctx, &self.workspace, &self.repo_id)? != self.path {
            return Err(changed());
        }
        let repo = ctx.open_repo(&self.path).map_err(|_| changed())?;
        self.check_directory(&repo)?;
        Ok(repo)
    }

    fn check_directory(&self, repo: &Repository) -> Result<()> {
        if CheckoutDirectory::read(repo).is_ok_and(|directory| directory == self.directory) {
            Ok(())
        } else {
            Err(changed())
        }
    }

    fn check_head(&self, repo: &Repository, expected: Oid) -> Result<()> {
        if repo.find_reference("HEAD")?.symbolic_target_bytes() == Some(self.reference.as_bytes())
            && repo.find_reference(&self.reference)?.target() == Some(expected)
        {
            Ok(())
        } else {
            Err(changed())
        }
    }
}

pub fn prepare_reset(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    branch: &str,
    oid: &str,
) -> Result<ResetPlan> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let directory = CheckoutDirectory::read(&repo)?;
    let reference = format!("refs/heads/{branch}");
    let head = repo.find_reference("HEAD")?;
    let Some(head_ref) = head.symbolic_target_bytes() else {
        return Err(AppError::protocol(
            errors::RESET_DETACHED_HEAD,
            "Detached HEAD — checkout a branch before resetting.",
        ));
    };
    if head_ref != reference.as_bytes() {
        return Err(changed());
    }
    let previous = repo
        .find_reference(&reference)?
        .target()
        .ok_or_else(changed)?;
    check_operation(&repo)?;
    let target = repo.find_commit(Oid::from_str(oid)?)?;
    let plan = ResetPlan {
        workspace: workspace.to_owned(),
        repo_id: repo_id.to_owned(),
        path,
        directory,
        branch: branch.to_owned(),
        reference,
        previous,
        target: target.id(),
        changes: Changes::read_reset(&repo, &repo.find_commit(previous)?.tree()?, &target.tree()?)?,
    };
    let current = plan.open_checked(ctx)?;
    plan.check_head(&current, previous)?;
    Ok(plan)
}

pub fn reset_prepared(ctx: &AppContext, plan: &ResetPlan) -> Result<ResetOutcome> {
    let mut backup = None;
    execute_reset(ctx, plan, &mut backup).map_err(|error| match backup {
        Some(oid) => AppError::unknown_with(
            errors::RESET_BACKUP_KEPT,
            format!("The reset did not complete. The backup stash is {oid}: {error}"),
            &[("oid", oid), ("error", error.to_string())],
        ),
        None => error,
    })
}

fn execute_reset(
    ctx: &AppContext,
    plan: &ResetPlan,
    backup_oid: &mut Option<String>,
) -> Result<ResetOutcome> {
    let workspace = workspace_sync_lock(&plan.workspace);
    let _serialized = workspace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut repo = plan.open_checked(ctx)?;
    let refs = Repository::open(repo.path())?;
    let mut head = refs.transaction()?;
    head.lock_ref("HEAD")?;
    let mut branch = refs.transaction()?;
    branch.lock_ref(&plan.reference)?;
    let selected = repo.path().to_owned();
    let main = Repository::open(repo.commondir())?;
    let mut worktrees = WorktreeGuard::for_reset(&main, &plan.reference, &selected)?;
    worktrees.check_main()?;
    worktrees.check_linked()?;

    let mut index = repo.index()?;
    let index_path = index.path().ok_or_else(changed)?.to_owned();
    let mut index_lock = GitFileLock::acquire(&index_path).map_err(filesystem_error)?;
    index.read(true)?;
    plan.open_checked(ctx)?;
    plan.check_head(&refs, plan.previous)?;
    check_operation(&repo)?;
    {
        let source = repo.find_commit(plan.previous)?.tree()?;
        let target = repo.find_commit(plan.target)?.tree()?;
        check_changes(&repo, plan, &source, &target)?;
    }

    let _head_log = lock_head_reflog(&repo)?;
    let _branch_log = lock_reflog(&repo.commondir().join("logs").join(&plan.reference))?;
    let signature = commit_signature(&repo)?;
    let message = format!("reset: moving to {}", plan.target);
    branch.set_target(&plan.reference, plan.target, Some(&signature), &message)?;

    let temp = tempfile::tempdir_in(repo.path()).map_err(filesystem_error)?;
    let original_index = temp.path().join("original-index");
    let private_index = temp.path().join("index");
    match fs::copy(&index_path, &original_index) {
        Ok(_) => {
            fs::copy(&original_index, &private_index).map_err(filesystem_error)?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(filesystem_error(error)),
    }
    repo.set_index(&mut Index::open(&private_index)?)?;

    plan.open_checked(ctx)?;
    let backup = if plan.changes.is_empty() {
        None
    } else {
        let message = format!("before reset to {}", plan.target);
        let oid = if plan.changes.has_untracked() {
            stash::backup_stash(&mut repo, &message)?
        } else {
            stash::backup_tracked(&mut repo, &message)?
        };
        *backup_oid = Some(oid.clone());
        let entry = stash::list_stashes(&mut repo)?
            .into_iter()
            .next()
            .filter(|entry| entry.oid == oid)
            .ok_or_else(changed)?;
        let lock = stash::LockedStash::open(&refs, &entry)?;
        Some(lock)
    };

    let source = repo.find_commit(plan.previous)?.tree()?;
    let target = repo.find_commit(plan.target)?.tree()?;
    check_changes(&repo, plan, &source, &target)?;
    worktrees.check_linked()?;
    plan.check_directory(&repo)?;
    let write_tree = (|| -> Result<()> {
        let mut options = CheckoutBuilder::new();
        options.force().overwrite_ignored(false);
        repo.checkout_tree(target.as_object(), Some(&mut options))?;
        let mut index = repo.index()?;
        index.read_tree(&target)?;
        index.write()?;
        plan.check_directory(&repo)?;
        index_lock
            .publish(&private_index, &index_path)
            .map_err(filesystem_error)
    })();
    if let Err(error) = write_tree {
        return Err(checkout_error(
            error,
            plan.check_directory(&repo)
                .and_then(|_| undo_clean_checkout(&repo, &source, &target)),
        ));
    }

    plan.check_directory(&repo)?;
    let publication = match worktrees.check_linked() {
        Ok(()) => branch.commit().map_err(AppError::from),
        Err(error) => {
            drop(branch);
            Err(error)
        }
    };
    if let Err(error) = publication {
        let recovery = (|| -> Result<()> {
            plan.check_directory(&repo)?;
            let mut unchanged = refs.transaction()?;
            unchanged.lock_ref(&plan.reference)?;
            plan.check_head(&refs, plan.previous)?;
            let mut index_lock = GitFileLock::acquire(&index_path).map_err(filesystem_error)?;
            if Oid::hash_file(ObjectType::Blob, &index_path)?
                != Oid::hash_file(ObjectType::Blob, &private_index)?
            {
                return Err(changed());
            }
            let worktree = undo_clean_checkout(&repo, &source, &target);
            worktree.and(restore_index(&mut index_lock, &original_index, &index_path))
        })();
        return Err(checkout_error(error, recovery));
    }
    drop((source, target));

    if let Some(backup) = backup {
        let settle = (|| -> Result<()> {
            plan.check_directory(&repo)?;
            let mut unchanged = refs.transaction()?;
            unchanged.lock_ref(&plan.reference)?;
            plan.check_head(&refs, plan.target)?;
            repo.set_index(&mut Index::open(&index_path)?)?;
            let target = repo.find_commit(plan.target)?.tree()?;
            if !Changes::read_reset(&repo, &target, &target)?.is_empty() {
                return Err(changed());
            }
            drop(target);
            backup.finish(&mut repo, StashAction::Drop, None)
        })();
        if let Err(error) = settle {
            return Ok(ResetOutcome::BackupKept(error));
        }
    }
    Ok(ResetOutcome::Complete)
}

fn restore_index(lock: &mut GitFileLock, backup: &Path, target: &Path) -> Result<()> {
    match fs::metadata(backup) {
        Ok(_) => lock.publish(backup, target).map_err(filesystem_error),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::remove_file(target).map_err(filesystem_error)
        }
        Err(error) => Err(filesystem_error(error)),
    }
}

fn check_changes(
    repo: &Repository,
    plan: &ResetPlan,
    source: &git2::Tree<'_>,
    target: &git2::Tree<'_>,
) -> Result<()> {
    if Changes::read_reset(repo, source, target)? != plan.changes {
        return Err(changed());
    }
    plan.changes.guard_reset_paths(repo, source, target)
}

fn check_operation(repo: &Repository) -> Result<()> {
    if checkout_block(repo, None)?.is_some() {
        return Err(AppError::protocol(
            errors::RESET_BLOCKED,
            "Finish the current Git operation or release the branch from the other worktree before resetting.",
        ));
    }
    Ok(())
}

fn changed() -> AppError {
    AppError::version_conflict(
        errors::RESET_TARGET_CHANGED,
        "The branch or working copy changed. Reopen the confirmation before resetting.",
    )
}
