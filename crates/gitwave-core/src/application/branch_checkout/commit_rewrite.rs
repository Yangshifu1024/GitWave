//! Cherry-pick or revert on the branch or detached HEAD selected at confirmation.
pub(super) mod merge_conflict;
mod paused_checkout;
mod reflog;
mod state_file;

use gitwave_git::git2_adapter::raw_git_error;
use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use gitwave_git::backend::{
    build::CheckoutBuilder, DiffOptions, Index, ObjectType, Oid, Repository, Signature,
    Transaction, Tree,
};
use paused_checkout::{verify_literal_source, PausedCheckout, WorktreeRecovery};
use reflog::ReflogAppend;
use state_file::StateFile;

use super::changes::{protected_path, updates_gitlink};
use super::rebase::pause::{PausePublication, PauseSnapshot};
use super::reference_chain::{require_git_file, ReferenceChain};
use super::{
    checkout_block_with_pause, checkout_error, commit_signature, filesystem_error, lock_reflog,
    restore_index, selected_repo_path, undo_checkout_paths, workspace_sync_lock, AppContext,
    Changes, CheckoutDirectory,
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
        worktree_guard::{classify_dirty, ensure_clean, GitFileLock},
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
    pub(super) existing_pause: Option<PausedWorktree<'a>>,
    pub(super) blocked_code: &'static str,
    pub(super) blocked_message: &'static str,
}

pub(super) enum PausedWorktree<'a> {
    Continue(&'a PauseSnapshot),
    Discard(&'a PauseSnapshot),
}

impl PausedWorktree<'_> {
    fn marker(&self) -> &PauseSnapshot {
        match self {
            Self::Continue(marker) | Self::Discard(marker) => marker,
        }
    }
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
    pub(super) record_original_head: bool,
    pub(super) protect_literal_worktree: bool,
    pub(super) pause: Option<PausePublication>,
}

impl CommitRewritePlan {
    /// The branch (if attached) and commit this operation will apply to.
    pub fn destination(&self) -> (Option<&str>, Oid) {
        let branch = self
            .head
            .branch_chain
            .first()
            .and_then(|reference| reference.strip_prefix("refs/heads/"));
        (branch, self.head.tip)
    }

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
        let mut retained = repo.transaction().map_err(raw_git_error)?;
        let mut extra: BTreeSet<_> = self.extra_refs.iter().map(String::as_str).collect();
        let publication = if let Some((branch, aliases)) = self.head.branch_chain.split_last() {
            retained.lock_ref("HEAD").map_err(raw_git_error)?;
            extra.extend(aliases.iter().map(String::as_str));
            extra.remove(branch.as_str());
            lock_terminal_branch(repo, branch)?
        } else {
            let mut publication = repo.transaction().map_err(raw_git_error)?;
            publication.lock_ref("HEAD").map_err(raw_git_error)?;
            publication
        };
        for reference in extra {
            require_git_file(repo.commondir(), &repo.commondir().join(reference))?;
            retained.lock_ref(reference).map_err(raw_git_error)?;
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
    let mut update = repo.transaction().map_err(raw_git_error)?;
    update.lock_ref(branch).map_err(raw_git_error)?;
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
            existing_pause: None,
            blocked_code: plan.rewrite.blocked_code(),
            blocked_message,
        },
        || plan.open_checked(ctx),
        |repo| plan.check_directory(repo),
        || plan.rewrite.changed(),
        |repo, _| {
            let head = repo.find_commit(plan.head.tip).map_err(raw_git_error)?;
            let commit = repo.find_commit(plan.source).map_err(raw_git_error)?;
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
            let tip = repo
                .commit(None, author, &signature, &message, &target, &[&head])
                .map_err(raw_git_error)?;
            let summary = repo.find_commit(tip).map_err(raw_git_error)?;
            let reflog = format!("commit: {}", summary.summary().ok().flatten().unwrap_or(""));
            Ok(CandidateUpdate {
                update: Some(RefUpdate {
                    tip,
                    signature,
                    reflog,
                    record_original_head: false,
                    protect_literal_worktree: false,
                    pause: None,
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
    calculate: impl FnOnce(&Repository, Oid) -> Result<CandidateUpdate<T, Verify>>,
) -> Result<T> {
    let workspace = workspace_sync_lock(worktree.workspace);
    let _serialized = workspace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let refs = Repository::open(open_checked()?.path()).map_err(raw_git_error)?;
    let (_retained, mut publication) = worktree.lock_target(&refs, &changed)?;
    let repo = open_checked()?;
    let common = Repository::open(repo.commondir()).map_err(raw_git_error)?;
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
    let mut index = repo.index().map_err(raw_git_error)?;
    if index.path() != Some(index_path.as_path()) {
        return Err(changed());
    }
    index.read(true).map_err(raw_git_error)?;
    drop(index);
    worktree.check_operation(&repo, None)?;
    let source_tip = worktree.source_tree(&repo)?;
    let staged_tree = repo
        .index()
        .map_err(raw_git_error)?
        .write_tree()
        .map_err(raw_git_error)?;

    let CandidateUpdate {
        result,
        update,
        verify,
    } = calculate(&repo, source_tip)?;
    let Some(RefUpdate {
        tip: new_commit,
        signature,
        reflog,
        record_original_head,
        protect_literal_worktree,
        mut pause,
    }) = update
    else {
        worktree.check_source(&open_checked()?, source_tip, &changed)?;
        worktree.check_operation(&repo, None)?;
        verify()?;
        return Ok(result);
    };
    let source = repo.find_tree(source_tip).map_err(raw_git_error)?;
    let target = repo
        .find_commit(new_commit)
        .map_err(raw_git_error)?
        .tree()
        .map_err(raw_git_error)?;
    let trees_differ = source.id() != target.id();
    if trees_differ {
        Changes::read_reset(&repo, &source, &target)?
            .guard_rewrite_paths(&repo, &source, &target)?;
    }
    let diff = repo
        .diff_tree_to_tree(Some(&source), Some(&target), None)
        .map_err(raw_git_error)?;
    let updates_submodule = diff.deltas().any(|delta| updates_gitlink(&delta));
    let worktree_paths = worktree_paths(&diff);
    let protect_worktree =
        protect_literal_worktree || worktree.existing_pause.is_some() || pause.is_some();
    let mut checkout = if protect_worktree && !worktree_paths.is_empty() {
        Some(PausedCheckout::prepare(
            &repo,
            &source,
            &target,
            &worktree_paths,
        )?)
    } else {
        None
    };

    let head_log = ReflogAppend::lock(repo.path(), repo.path().join("logs/HEAD"))?;
    let branch_log = worktree
        .head
        .terminal_branch()
        .map(|branch| {
            ReflogAppend::lock(repo.commondir(), repo.commondir().join("logs").join(branch))
        })
        .transpose()?;
    publication
        .set_target(
            worktree.head.terminal_branch().unwrap_or("HEAD"),
            new_commit,
            Some(&signature),
            &reflog,
        )
        .map_err(raw_git_error)?;

    let index_files = if trees_differ || staged_tree != target.id() {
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
        let mut pending_index = Index::open(&private_index).map_err(raw_git_error)?;
        pending_index.read_tree(&target).map_err(raw_git_error)?;
        pending_index.write().map_err(raw_git_error)?;
        Some((temp, original_index, private_index))
    } else {
        None
    };
    let mut original_head = record_original_head
        .then(|| {
            StateFile::prepare(
                &repo,
                "ORIG_HEAD",
                format!("{}\n", worktree.head.tip).into_bytes(),
                false,
            )
        })
        .transpose()?;

    open_checked()?;
    worktree.check_source(&repo, source_tip, &changed)?;
    worktree.check_operation(&repo, None)?;
    verify()?;
    if let Some(pause) = &mut pause {
        pause.install(&repo)?;
    }
    let mut written = BTreeSet::new();
    let index_write = (|| -> Result<Option<(Oid, &Path)>> {
        let Some((_, original_index, private_index)) = &index_files else {
            return Ok(None);
        };
        if !worktree_paths.is_empty() {
            let mut options = CheckoutBuilder::new();
            options.safe().overwrite_ignored(false).update_index(false);
            if updates_submodule || protect_worktree {
                options.disable_pathspec_match(true);
                for path in &worktree_paths {
                    options.path(path).map_err(raw_git_error)?;
                }
            }
            if let Some(prepared) = &mut checkout {
                let view = &prepared.view;
                verify_literal_source(&repo, &worktree_paths, &source)?;
                options.progress(|path, _, _| {
                    if let Some(path) = path {
                        written.insert(path.to_owned());
                        prepared.recovery.record_output(&repo, path);
                    }
                });
                let target = view.find_tree(target.id()).map_err(raw_git_error)?;
                view.checkout_tree(target.as_object(), Some(&mut options))
                    .map_err(raw_git_error)?;
            } else {
                repo.checkout_tree(target.as_object(), Some(&mut options))
                    .map_err(raw_git_error)?;
            }
            verify_worktree(&repo, &worktree_paths, &target)?;
        }
        check_directory(&repo)?;
        require_git_file(repo.path(), &index_path)?;
        let updated_index =
            Oid::hash_file(ObjectType::Blob, private_index).map_err(raw_git_error)?;
        index_lock
            .replace_locked(private_index, &index_path)
            .map_err(filesystem_error)?;
        Ok(Some((updated_index, original_index)))
    })();
    let updated_index = index_write.map_err(|error| {
        let recovery = check_directory(&repo).and_then(|_| {
            let restored = restore_worktree(
                &repo,
                &source,
                &target,
                &worktree_paths,
                checkout
                    .as_ref()
                    .map(|snapshot| (&snapshot.recovery, &written)),
            );
            let pause = pause.as_mut().map_or(Ok(()), |pause| pause.undo(&repo));
            restored.and(pause)
        });
        let recovery = match &mut checkout {
            Some(snapshot) => snapshot.recovery.retain_on_error(recovery),
            None => recovery,
        };
        checkout_error(error, recovery)
    })?;

    let mut attempted_publication = false;
    let published = (|| -> Result<()> {
        open_checked()?;
        worktree.check_head(&refs, &changed)?;
        worktree.check_operation(&repo, pause.as_ref())?;
        if let Some(worktrees) = &mut worktrees {
            worktrees.check_linked()?;
        }
        head_log.check(repo.path())?;
        if let Some(log) = &branch_log {
            log.check(repo.commondir())?;
        }
        if let Some(original_head) = &mut original_head {
            original_head.install(&repo)?;
        }
        attempted_publication = true;
        publication.commit().map_err(raw_git_error)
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
                let mut lock = refs.transaction().map_err(raw_git_error)?;
                lock.lock_ref("HEAD").map_err(raw_git_error)?;
                worktree.check_head(&refs, &changed)?;
                lock
            };
            require_git_file(repo.path(), &index_path)?;
            if let Some((expected, _)) = updated_index
                && Oid::hash_file(ObjectType::Blob, &index_path).map_err(raw_git_error)? != expected
            {
                return Err(changed());
            }
            let restored = restore_worktree(
                &repo,
                &source,
                &target,
                &worktree_paths,
                checkout
                    .as_ref()
                    .map(|snapshot| (&snapshot.recovery, &written)),
            );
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
            let pause = pause.as_mut().map_or(Ok(()), |pause| pause.undo(&repo));
            let original = original_head
                .as_ref()
                .map_or(Ok(()), |head| head.undo(&repo));
            restored.and(logs).and(index).and(pause).and(original)
        })();
        let recovery = match &mut checkout {
            Some(snapshot) => snapshot.recovery.retain_on_error(recovery),
            None => recovery,
        };
        return Err(checkout_error(error, recovery));
    }
    if let Some(pause) = &pause {
        pause.finish(&repo)?;
    }
    Ok(result)
}

impl WorktreePublication<'_> {
    fn check_operation(&self, repo: &Repository, pause: Option<&PausePublication>) -> Result<()> {
        if let Some(pause) = pause {
            pause.verify(repo)?;
        } else if let Some(paused) = &self.existing_pause {
            paused.marker().verify(repo)?;
        }
        // A sequencer can have a todo list after the user commits a conflict resolution.
        let has_sequencer = match fs::symlink_metadata(repo.path().join("sequencer")) {
            Ok(_) => true,
            Err(error) if error.kind() == ErrorKind::NotFound => false,
            Err(error) => return Err(filesystem_error(error)),
        };
        let check_pause = pause.is_none() && self.existing_pause.is_none();
        if has_sequencer || checkout_block_with_pause(repo, None, check_pause)?.is_some() {
            return Err(AppError::protocol(self.blocked_code, self.blocked_message));
        }
        Ok(())
    }

    fn source_tree(&self, repo: &Repository) -> Result<Oid> {
        match self.existing_pause {
            None => {
                ensure_clean(repo)?;
                Ok(repo
                    .find_commit(self.head.tip)
                    .map_err(raw_git_error)?
                    .tree_id())
            }
            Some(PausedWorktree::Continue(_)) => {
                let (_, unstaged, untracked) = classify_dirty(repo)?;
                if unstaged || untracked {
                    return Err(AppError::protocol(
                        errors::DIRTY_WORKTREE,
                        "working copy has unstaged or untracked changes — stage them in Working Copy or stash first (staged changes are amended into the paused commit on continue)",
                    ));
                }
                Ok(repo
                    .index()
                    .map_err(raw_git_error)?
                    .write_tree()
                    .map_err(raw_git_error)?)
            }
            Some(PausedWorktree::Discard(_)) => {
                // Refresh a private copy of the current index from disk so
                // tracked edits can be restored on failure. Do not add new
                // untracked files to the rollback tree.
                let view = Repository::open(repo.path()).map_err(raw_git_error)?;
                let mut tracked = view.index().map_err(raw_git_error)?;
                tracked.update_all(["*"], None).map_err(raw_git_error)?;
                Ok(tracked.write_tree().map_err(raw_git_error)?)
            }
        }
    }

    fn check_source(
        &self,
        repo: &Repository,
        expected: Oid,
        changed: &impl Fn() -> AppError,
    ) -> Result<()> {
        if self.source_tree(repo)? != expected {
            return Err(changed());
        }
        Ok(())
    }
}

fn worktree_paths(diff: &gitwave_git::backend::Diff<'_>) -> BTreeSet<PathBuf> {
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
    written: Option<(&WorktreeRecovery, &BTreeSet<PathBuf>)>,
) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    if let Some((snapshot, written)) = written {
        let mut restored = BTreeSet::new();
        undo_checkout_paths(repo, source, target, true, |path| {
            if paths.contains(path) && written.contains(path) && snapshot.matches_target(repo, path)
            {
                restored.insert(path.to_owned());
                true
            } else {
                false
            }
        })?;
        snapshot.restore_permissions(repo, paths, &restored)?;
        verify_literal_source(repo, paths, source)?;
    } else {
        undo_checkout_paths(repo, source, target, false, |path| paths.contains(path))?;
    }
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
        options.pathspec(path.as_path()).map_err(raw_git_error)?;
    }
    let difference = repo
        .diff_tree_to_workdir(Some(expected), Some(&mut options))
        .map_err(raw_git_error)?;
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
        repo.reset(
            source.as_object(),
            gitwave_git::backend::ResetType::Hard,
            None,
        )
        .unwrap();
        let partial = path.join("file1.txt");
        fs::write(&partial, b"v").unwrap();
        let error = restore_worktree(
            &repo,
            &source.tree().unwrap(),
            &tip.tree().unwrap(),
            &["file1.txt".into()].into(),
            None,
        )
        .unwrap_err();
        assert!(error.to_string().contains("file1.txt"));
        assert_eq!(fs::read(partial).unwrap(), b"v");
        drop((source, tip));
        drop(repo);
        let _ = fs::remove_dir_all(path);
    }
}
