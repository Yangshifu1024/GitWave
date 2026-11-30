//! Cherry-pick or revert on the branch or detached HEAD selected at confirmation.
mod reflog;

use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use git2::{
    build::CheckoutBuilder, DiffOptions, Index, ObjectType, Oid, Repository, Signature,
    Transaction, Tree,
};
use reflog::ReflogAppend;

use super::changes::updates_gitlink;
use super::reference_chain::{require_git_file, ReferenceChain};
use super::{
    checkout_block, checkout_error, commit_signature, filesystem_error, lock_reflog, restore_index,
    selected_repo_path, undo_checkout_paths, workspace_sync_lock, AppContext, Changes,
    CheckoutDirectory,
};
use crate::{
    application::branch_delete::WorktreeGuard,
    domain::{
        error::{AppError, Result},
        error_codes::git as errors,
    },
    infrastructure::git::{
        revert::{
            cherry_pick_message, cherry_pick_tree, revert_message, revert_tree, rewrite_source,
            validate_revert_source,
        },
        worktree_guard::{ensure_clean, GitFileLock},
    },
};

#[derive(Debug)]
pub struct CommitRewritePlan {
    workspace: String,
    repo_id: String,
    path: String,
    directory: CheckoutDirectory,
    head: ReferenceChain,
    source: Oid,
    rewrite: Rewrite,
}

#[derive(Debug, Clone, Copy)]
enum Rewrite {
    CherryPick,
    Revert,
}

impl Rewrite {
    fn changed(self) -> AppError {
        let (code, message) = match self {
            Self::CherryPick => (
                errors::CHERRY_PICK_TARGET_CHANGED,
                "The checked-out commit changed. Reopen the Cherry-pick confirmation.",
            ),
            Self::Revert => (
                errors::REVERT_TARGET_CHANGED,
                "The checked-out commit changed. Reopen the Revert confirmation.",
            ),
        };
        AppError::version_conflict(code, message)
    }

    fn blocked_code(self) -> &'static str {
        match self {
            Self::CherryPick => errors::CHERRY_PICK_BLOCKED,
            Self::Revert => errors::REVERT_BLOCKED,
        }
    }
}

pub(super) struct WorktreePublication<'a> {
    pub(super) workspace: &'a str,
    pub(super) head: &'a ReferenceChain,
    pub(super) extra_refs: &'a [String],
    pub(super) blocked_code: &'static str,
    pub(super) blocked_message: &'static str,
}

pub(super) struct CandidateUpdate<T, Verify> {
    pub(super) result: T,
    pub(super) update: Option<RefUpdate>,
    pub(super) verify: Verify,
}

pub(super) struct RefUpdate {
    pub(super) tip: Oid,
    pub(super) signature: Signature<'static>,
    pub(super) reflog: String,
}

impl CommitRewritePlan {
    fn open_checked(&self, ctx: &AppContext) -> Result<Repository> {
        if selected_repo_path(ctx, &self.workspace, &self.repo_id)? != self.path {
            return Err(self.rewrite.changed());
        }
        let repo = ctx
            .open_repo(&self.path)
            .map_err(|_| self.rewrite.changed())?;
        self.check_directory(&repo)?;
        Ok(repo)
    }

    fn check_directory(&self, repo: &Repository) -> Result<()> {
        if CheckoutDirectory::read(repo).is_ok_and(|directory| directory == self.directory) {
            Ok(())
        } else {
            Err(self.rewrite.changed())
        }
    }
}

impl WorktreePublication<'_> {
    fn lock_target<'repo>(
        &self,
        repo: &'repo Repository,
        changed: &impl Fn() -> AppError,
    ) -> Result<(Transaction<'repo>, Transaction<'repo>)> {
        require_git_file(repo.path(), &repo.path().join("HEAD"))?;
        let mut retained = repo.transaction()?;
        let mut extra: BTreeSet<_> = self.extra_refs.iter().map(String::as_str).collect();
        let publication = if let Some((branch, aliases)) = self.head.branch_chain.split_last() {
            retained.lock_ref("HEAD")?;
            extra.extend(aliases.iter().map(String::as_str));
            extra.remove(branch.as_str());
            lock_terminal_branch(repo, branch)?
        } else {
            let mut publication = repo.transaction()?;
            publication.lock_ref("HEAD")?;
            publication
        };
        for reference in extra {
            require_git_file(repo.commondir(), &repo.commondir().join(reference))?;
            retained.lock_ref(reference)?;
        }
        self.check_head(repo, changed)?;
        Ok((retained, publication))
    }

    fn check_head(&self, repo: &Repository, changed: &impl Fn() -> AppError) -> Result<()> {
        if !ReferenceChain::read(repo, "HEAD", changed).is_ok_and(|head| head == *self.head) {
            return Err(changed());
        }
        Ok(())
    }
}

fn lock_terminal_branch<'repo>(
    repo: &'repo Repository,
    branch: &str,
) -> Result<Transaction<'repo>> {
    require_git_file(repo.commondir(), &repo.commondir().join(branch))?;
    let mut update = repo.transaction()?;
    update.lock_ref(branch)?;
    Ok(update)
}

pub fn prepare_cherry_pick(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    oid: &str,
) -> Result<CommitRewritePlan> {
    prepare_rewrite(ctx, workspace, repo_id, oid, Rewrite::CherryPick)
}

pub fn prepare_revert(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    oid: &str,
) -> Result<CommitRewritePlan> {
    prepare_rewrite(ctx, workspace, repo_id, oid, Rewrite::Revert)
}

fn prepare_rewrite(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    oid: &str,
    rewrite: Rewrite,
) -> Result<CommitRewritePlan> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let source = rewrite_source(&repo, oid)?.id();
    Ok(CommitRewritePlan {
        workspace: workspace.to_owned(),
        repo_id: repo_id.to_owned(),
        path,
        directory: CheckoutDirectory::read(&repo)?,
        head: ReferenceChain::read(&repo, "HEAD", || rewrite.changed())?,
        source,
        rewrite,
    })
}

pub fn rewrite_prepared(ctx: &AppContext, plan: &CommitRewritePlan) -> Result<String> {
    let blocked_message = match plan.rewrite {
        Rewrite::CherryPick => "Finish the current Git operation before cherry-picking.",
        Rewrite::Revert => "Finish the current Git operation before reverting.",
    };
    publish_candidate(
        WorktreePublication {
            workspace: &plan.workspace,
            head: &plan.head,
            extra_refs: &[],
            blocked_code: plan.rewrite.blocked_code(),
            blocked_message,
        },
        || plan.open_checked(ctx),
        |repo| plan.check_directory(repo),
        || plan.rewrite.changed(),
        |repo| {
            let head = repo.find_commit(plan.head.tip)?;
            let commit = repo.find_commit(plan.source)?;
            let target = match plan.rewrite {
                Rewrite::CherryPick => cherry_pick_tree(repo, &commit, &head)?,
                Rewrite::Revert => {
                    validate_revert_source(&commit)?;
                    revert_tree(repo, &commit, &head)?
                }
            };
            let signature = commit_signature(repo)?;
            let source_author = commit.author();
            let (author, message) = match plan.rewrite {
                Rewrite::CherryPick => (&source_author, cherry_pick_message(&commit)),
                Rewrite::Revert => (&signature, revert_message(&commit)),
            };
            let tip = repo.commit(None, author, &signature, &message, &target, &[&head])?;
            let summary = repo.find_commit(tip)?;
            let reflog = format!("commit: {}", summary.summary().ok().flatten().unwrap_or(""));
            Ok(CandidateUpdate {
                update: Some(RefUpdate {
                    tip,
                    signature,
                    reflog,
                }),
                result: tip.to_string(),
                verify: || Ok(()),
            })
        },
    )
}

pub(super) fn publish_candidate<T, Verify: Fn() -> Result<()>>(
    worktree: WorktreePublication<'_>,
    open_checked: impl Fn() -> Result<Repository>,
    check_directory: impl Fn(&Repository) -> Result<()>,
    changed: impl Fn() -> AppError,
    calculate: impl FnOnce(&Repository) -> Result<CandidateUpdate<T, Verify>>,
) -> Result<T> {
    let workspace = workspace_sync_lock(worktree.workspace);
    let _serialized = workspace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let refs = Repository::open(open_checked()?.path())?;
    let (_retained, mut publication) = worktree.lock_target(&refs, &changed)?;
    let repo = open_checked()?;
    let common = Repository::open(repo.commondir())?;
    let mut worktrees = worktree
        .head
        .branch_chain
        .split_last()
        .map(|(branch, aliases)| {
            WorktreeGuard::for_branch_update(
                &common,
                branch,
                aliases,
                worktree.extra_refs,
                repo.path(),
                worktree.blocked_code,
            )
        })
        .transpose()?;
    if let Some(worktrees) = &mut worktrees {
        worktrees.check_main()?;
        worktrees.check_linked()?;
    }

    let index_path = repo.path().join("index");
    require_git_file(repo.path(), &index_path)?;
    let mut index_lock = GitFileLock::acquire(&index_path).map_err(filesystem_error)?;
    require_git_file(repo.path(), &index_path)?;
    let mut index = repo.index()?;
    if index.path() != Some(index_path.as_path()) {
        return Err(changed());
    }
    index.read(true)?;
    drop(index);
    ensure_clean(&repo)?;
    worktree.check_operation(&repo)?;

    let CandidateUpdate {
        result,
        update,
        verify,
    } = calculate(&repo)?;
    let Some(RefUpdate {
        tip: new_commit,
        signature,
        reflog,
    }) = update
    else {
        ensure_clean(&open_checked()?)?;
        worktree.check_operation(&repo)?;
        verify()?;
        return Ok(result);
    };
    let source = repo.find_commit(worktree.head.tip)?.tree()?;
    let target = repo.find_commit(new_commit)?.tree()?;
    let trees_differ = source.id() != target.id();
    if trees_differ {
        Changes::read_reset(&repo, &source, &target)?
            .guard_rewrite_paths(&repo, &source, &target)?;
    }
    let diff = repo.diff_tree_to_tree(Some(&source), Some(&target), None)?;
    let updates_submodule = diff.deltas().any(|delta| updates_gitlink(&delta));
    let worktree_paths = worktree_paths(&diff);

    let head_log = ReflogAppend::lock(repo.path(), repo.path().join("logs/HEAD"))?;
    let branch_log = worktree
        .head
        .terminal_branch()
        .map(|branch| {
            ReflogAppend::lock(repo.commondir(), repo.commondir().join("logs").join(branch))
        })
        .transpose()?;
    publication.set_target(
        worktree.head.terminal_branch().unwrap_or("HEAD"),
        new_commit,
        Some(&signature),
        &reflog,
    )?;

    let index_files = if trees_differ {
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
        let mut pending_index = Index::open(&private_index)?;
        pending_index.read_tree(&target)?;
        pending_index.write()?;
        Some((temp, original_index, private_index))
    } else {
        None
    };

    open_checked()?;
    ensure_clean(&repo)?;
    worktree.check_operation(&repo)?;
    verify()?;
    let index_write = (|| -> Result<Option<(Oid, &Path)>> {
        let Some((_, original_index, private_index)) = &index_files else {
            return Ok(None);
        };
        if !worktree_paths.is_empty() {
            let mut options = CheckoutBuilder::new();
            options.safe().overwrite_ignored(false).update_index(false);
            if updates_submodule {
                options.disable_pathspec_match(true);
                for path in &worktree_paths {
                    options.path(path);
                }
            }
            repo.checkout_tree(target.as_object(), Some(&mut options))?;
            verify_worktree(&repo, &worktree_paths, &target)?;
        }
        check_directory(&repo)?;
        require_git_file(repo.path(), &index_path)?;
        let updated_index = Oid::hash_file(ObjectType::Blob, private_index)?;
        index_lock
            .replace_locked(private_index, &index_path)
            .map_err(filesystem_error)?;
        Ok(Some((updated_index, original_index)))
    })();
    let updated_index = index_write.map_err(|error| {
        checkout_error(
            error,
            check_directory(&repo)
                .and_then(|_| restore_worktree(&repo, &source, &target, &worktree_paths)),
        )
    })?;

    let mut attempted_publication = false;
    let published = (|| -> Result<()> {
        open_checked()?;
        worktree.check_head(&refs, &changed)?;
        worktree.check_operation(&repo)?;
        if let Some(worktrees) = &mut worktrees {
            worktrees.check_linked()?;
        }
        head_log.check(repo.path())?;
        if let Some(log) = &branch_log {
            log.check(repo.commondir())?;
        }
        attempted_publication = true;
        publication.commit().map_err(AppError::from)
    })();
    if let Err(error) = published {
        let recovery = (|| -> Result<()> {
            check_directory(&repo)?;
            // Attached HEAD and its aliases are still locked. Only the
            // publication transaction's terminal write lock was consumed.
            let _target = if let Some(branch) = worktree.head.terminal_branch() {
                let lock = lock_terminal_branch(&refs, branch)?;
                worktree.check_head(&refs, &changed)?;
                lock
            } else {
                require_git_file(refs.path(), &refs.path().join("HEAD"))?;
                let mut lock = refs.transaction()?;
                lock.lock_ref("HEAD")?;
                worktree.check_head(&refs, &changed)?;
                lock
            };
            require_git_file(repo.path(), &index_path)?;
            if let Some((expected, _)) = updated_index {
                if Oid::hash_file(ObjectType::Blob, &index_path)? != expected {
                    return Err(changed());
                }
            }
            let restored = restore_worktree(&repo, &source, &target, &worktree_paths);
            let logs = if attempted_publication {
                let expected = reflog::entry(worktree.head.tip, new_commit, &signature, &reflog);
                let head_log = head_log.undo(repo.path(), &expected);
                let branch_log = branch_log
                    .as_ref()
                    .map(|log| log.undo(repo.commondir(), &expected))
                    .transpose();
                head_log.and(branch_log.map(|_| ()))
            } else {
                Ok(())
            };
            let index = updated_index.map_or(Ok(()), |(_, original_index)| {
                restore_index(&mut index_lock, original_index, &index_path)
            });
            restored.and(logs).and(index)
        })();
        return Err(checkout_error(error, recovery));
    }
    Ok(result)
}

impl WorktreePublication<'_> {
    fn check_operation(&self, repo: &Repository) -> Result<()> {
        // A sequencer can have a todo list after the user commits a conflict resolution.
        let has_sequencer = match fs::symlink_metadata(repo.path().join("sequencer")) {
            Ok(_) => true,
            Err(error) if error.kind() == ErrorKind::NotFound => false,
            Err(error) => return Err(filesystem_error(error)),
        };
        if has_sequencer || checkout_block(repo, None)?.is_some() {
            return Err(AppError::protocol(self.blocked_code, self.blocked_message));
        }
        Ok(())
    }
}

fn worktree_paths(diff: &git2::Diff<'_>) -> BTreeSet<PathBuf> {
    diff.deltas()
        .filter(|delta| !updates_gitlink(delta))
        .flat_map(|delta| {
            [delta.old_file().path(), delta.new_file().path()]
                .into_iter()
                .flatten()
                .map(Path::to_owned)
        })
        .collect()
}

fn restore_worktree(
    repo: &Repository,
    source: &Tree<'_>,
    target: &Tree<'_>,
    paths: &BTreeSet<PathBuf>,
) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    undo_checkout_paths(repo, source, target, |path| paths.contains(path))?;
    verify_worktree(repo, paths, source)
}

fn verify_worktree(
    repo: &Repository,
    paths: &BTreeSet<PathBuf>,
    expected: &Tree<'_>,
) -> Result<()> {
    let mut options = DiffOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(true)
        .recurse_ignored_dirs(true)
        .disable_pathspec_match(true);
    // The superproject checkout records gitlinks without updating nested HEADs.
    let mut materialized = paths
        .iter()
        .filter(|path| {
            !expected
                .get_path(path)
                .is_ok_and(|entry| entry.kind() == Some(ObjectType::Commit))
        })
        .peekable();
    if materialized.peek().is_none() {
        return Ok(());
    }
    for path in materialized {
        options.pathspec(path.as_path());
    }
    let difference = repo.diff_tree_to_workdir(Some(expected), Some(&mut options))?;
    if let Some(delta) = difference.get_delta(0) {
        let path = delta.new_file().path().or_else(|| delta.old_file().path());
        return Err(filesystem_error(std::io::Error::other(format!(
            "Unexpected worktree contents at {}",
            path.map_or_else(String::new, |path| path.display().to_string())
        ))));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::git::test_helpers::build_linear_repo;

    #[test]
    fn recovery_reports_partially_written_worktree_paths() {
        let (path, repo) = build_linear_repo(2);
        let tip = repo.head().unwrap().peel_to_commit().unwrap();
        let source = tip.parent(0).unwrap();
        repo.reset(source.as_object(), git2::ResetType::Hard, None)
            .unwrap();
        let partial = path.join("file1.txt");
        fs::write(&partial, b"v").unwrap();
        let error = restore_worktree(
            &repo,
            &source.tree().unwrap(),
            &tip.tree().unwrap(),
            &["file1.txt".into()].into(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("file1.txt"));
        assert_eq!(fs::read(partial).unwrap(), b"v");
        drop((source, tip));
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }
}
