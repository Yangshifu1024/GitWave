//! Delete the local reference captured by a branch confirmation.
use gitwave_git::git2_adapter::raw_git_error;
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use gitwave_git::backend::{ErrorCode, Oid, Reference, ReferenceFormat, Repository, Transaction};
use same_file::Handle;

use super::{
    branch_config::{filesystem_error, lock_file},
    ref_reflog::{read_file, remove_old_reflog},
    use_cases::{selected_repo_path, workspace_sync_lock, AppContext},
};
use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git as errors,
    },
    infrastructure::git::worktree_guard::GitFileLock,
};

#[derive(Debug, PartialEq, Eq)]
enum BranchTarget {
    Direct(Oid),
    Symbolic(String),
}

#[derive(Debug)]
pub struct DeletePlan {
    workspace: String,
    repo_id: String,
    path: String,
    directory: Handle,
    deletion: BranchDeletion,
}

#[derive(Debug)]
struct BranchDeletion {
    name: String,
    reference: String,
    target: BranchTarget,
}

mod remote;
pub use remote::{
    delete_prepared_file_remote, prepare_branch_remote_deletions, prepare_file_remote_deletions,
    prepare_history_remote_delete, BranchRemoteDeletePlans, FileRemoteDeletePlan,
    HistoryRemoteDeletePlan,
};

impl DeletePlan {
    pub fn local_name(&self) -> &str {
        &self.deletion.name
    }
}

pub fn prepare_delete(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    name: &str,
) -> Result<DeletePlan> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let directory = Handle::from_path(repo.commondir()).map_err(filesystem_error)?;
    let reference = format!("refs/heads/{name}");
    if !Reference::is_valid_name(&reference) {
        return Err(changed());
    }
    let target = read_target(&repo, &reference)?.ok_or_else(changed)?;
    let plan = DeletePlan {
        workspace: workspace.to_owned(),
        repo_id: repo_id.to_owned(),
        path,
        directory,
        deletion: BranchDeletion {
            name: name.to_owned(),
            reference,
            target,
        },
    };
    let current = ctx.open_repo(&plan.path).map_err(|_| changed())?;
    if !plan.matches_directory(&current) {
        return Err(changed());
    }
    Ok(plan)
}

/// Prepare deletion of the local branch shown on a particular History commit.
pub fn prepare_delete_at_tip(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    name: &str,
    tip: &str,
) -> Result<DeletePlan> {
    let expected = Oid::from_str(tip).map_err(raw_git_error)?;
    let plan = prepare_delete(ctx, workspace, repo_id, name)?;
    // History emits badges for direct local refs. The deletion transaction
    // revalidates this exact OID under the selected ref lock.
    if plan.deletion.target != BranchTarget::Direct(expected) {
        return Err(changed());
    }
    Ok(plan)
}

pub fn delete_prepared(ctx: &AppContext, plan: &DeletePlan) -> Result<()> {
    let workspace = workspace_sync_lock(&plan.workspace);
    let _guard = workspace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if selected_repo_path(ctx, &plan.workspace, &plan.repo_id)? != plan.path {
        return Err(changed());
    }
    let selected = ctx.open_repo(&plan.path).map_err(|_| changed())?;
    if !plan.matches_directory(&selected) {
        return Err(changed());
    }
    let main = Repository::open(selected.commondir()).map_err(raw_git_error)?;
    delete_reference(&main, &plan.deletion, |main| {
        let current = ctx.open_repo(&plan.path).map_err(|_| changed())?;
        if plan.matches_directory(&current) && plan.matches_directory(main) {
            Ok(())
        } else {
            Err(changed())
        }
    })
}

impl DeletePlan {
    fn matches_directory(&self, repo: &Repository) -> bool {
        Handle::from_path(repo.commondir()).is_ok_and(|directory| directory == self.directory)
    }
}

fn delete_reference(
    main: &Repository,
    plan: &BranchDeletion,
    revalidate_repository: impl Fn(&Repository) -> Result<()>,
) -> Result<()> {
    delete_reference_checked(main, plan, revalidate_repository, || Ok(()))
}

fn delete_reference_checked(
    main: &Repository,
    plan: &BranchDeletion,
    revalidate_repository: impl Fn(&Repository) -> Result<()>,
    revalidate_selection: impl Fn() -> Result<()>,
) -> Result<()> {
    let mut worktrees =
        WorktreeGuard::new(main, &plan.reference, WorktreeOperation::Delete(&plan.name))?;
    let mut source = main.transaction().map_err(raw_git_error)?;
    source.lock_ref(&plan.reference).map_err(raw_git_error)?;
    revalidate_repository(main)?;
    if read_target(main, &plan.reference)?.as_ref() != Some(&plan.target) {
        return Err(changed());
    }
    worktrees.check_main()?;

    let log = main.commondir().join("logs").join(&plan.reference);
    let original_log = read_file(&log)?;
    source.remove(&plan.reference).map_err(raw_git_error)?;
    worktrees.check_linked()?;
    let mut recovery = RecoveryRef::new(main, plan)?;
    worktrees.check_linked()?;
    revalidate_repository(main)?;
    revalidate_selection()?;

    // The file backend transaction removes the ref while retaining its
    // reflog. Keep both recovery data and the log while rechecking worktrees.
    let commit_error = match source.commit() {
        Ok(()) => None,
        Err(error) if matches!(read_target(main, &plan.reference), Ok(Some(target)) if target == plan.target) =>
        {
            return Err(raw_git_error(error));
        }
        Err(error) => Some(error),
    };
    if let Err(error) = worktrees.check_linked() {
        if let Err(restore) = restore_reference(main, plan, &log) {
            return Err(recovery.retain(plan, format!("{error}. {restore}")));
        }
        return Err(error);
    }
    if let Some(error) = commit_error {
        if !matches!(read_target(main, &plan.reference), Ok(None)) {
            return Err(recovery.retain(plan, error.to_string()));
        }
        tracing::warn!(%error, branch = %plan.name, "branch was removed before Git reported an error");
    }

    // A new writer can acquire the ref lock after deletion. Its new branch
    // and reflog belong to that writer.
    if let Some(Err(error)) = original_log.as_deref().map(|original| {
        remove_old_reflog(main, &plan.reference, &log, original, || {
            revalidate_repository(main)
        })
    }) {
        tracing::warn!(%error, branch = %plan.name, "deleted branch reflog could not be removed");
    }
    Ok(())
}

fn read_target(repo: &Repository, reference: &str) -> Result<Option<BranchTarget>> {
    let reference = match repo.find_reference(reference) {
        Ok(reference) => reference,
        Err(error) if error.code() == ErrorCode::NotFound => return Ok(None),
        Err(error) => return Err(raw_git_error(error)),
    };
    Ok(Some(
        match reference.symbolic_target().map_err(raw_git_error)? {
            Some(target) => BranchTarget::Symbolic(target.to_owned()),
            None => BranchTarget::Direct(reference.target().ok_or_else(changed)?),
        },
    ))
}

enum WorktreeOperation<'a> {
    Delete(&'a str),
    Update {
        selected: &'a Path,
        locked_aliases: &'a [String],
        retained_refs: &'a [String],
        error_code: &'static str,
    },
}

pub(super) struct WorktreeGuard<'repo, 'plan> {
    repo: &'repo Repository,
    reference: &'plan str,
    operation: WorktreeOperation<'plan>,
    file_locks: HashMap<PathBuf, GitFileLock>,
    ref_locks: Transaction<'repo>,
    aliases: HashMap<String, Option<String>>,
}

impl<'repo, 'plan> WorktreeGuard<'repo, 'plan> {
    fn new(
        repo: &'repo Repository,
        reference: &'plan str,
        operation: WorktreeOperation<'plan>,
    ) -> Result<Self> {
        let mut guard = Self {
            repo,
            reference,
            operation,
            file_locks: HashMap::new(),
            ref_locks: repo.transaction().map_err(raw_git_error)?,
            aliases: HashMap::new(),
        };
        if !guard.excluded(repo.path()) {
            guard.require_plain_ref(&repo.path().join("HEAD"))?;
            if !repo.is_bare() {
                lock_file(repo.path(), "index", &mut guard.file_locks)?;
            }
            guard.ref_locks.lock_ref("HEAD").map_err(raw_git_error)?;
        }
        Ok(guard)
    }

    pub(super) fn for_branch_update(
        repo: &'repo Repository,
        reference: &'plan str,
        locked_aliases: &'plan [String],
        retained_refs: &'plan [String],
        selected: &'plan Path,
        error_code: &'static str,
    ) -> Result<Self> {
        Self::new(
            repo,
            reference,
            WorktreeOperation::Update {
                selected,
                locked_aliases,
                retained_refs,
                error_code,
            },
        )
    }

    fn excluded(&self, gitdir: &Path) -> bool {
        matches!(self.operation, WorktreeOperation::Update { selected, .. } if gitdir == selected)
    }

    pub(super) fn check_main(&mut self) -> Result<()> {
        if self.excluded(self.repo.path())
            || (self.repo.is_bare() && matches!(self.operation, WorktreeOperation::Update { .. }))
        {
            return Ok(());
        }
        self.require_plain_ref(&self.repo.path().join("HEAD"))?;
        let head = self.repo.find_reference("HEAD").map_err(raw_git_error)?;
        if self.points_to_branch(
            head.symbolic_target().map_err(raw_git_error)?,
            self.repo.path(),
        )? {
            return Err(match self.operation {
                WorktreeOperation::Delete(name) => AppError::protocol_with(
                    errors::DELETE_CHECKED_OUT_BRANCH,
                    format!("cannot delete checked-out branch: {name}"),
                    &[("name", name.to_owned())],
                ),
                WorktreeOperation::Update { .. } => self.branch_in_use("(main)"),
            });
        }
        self.check_operation(self.repo.path(), "(main)")
    }

    pub(super) fn check_linked(&mut self) -> Result<()> {
        let worktrees = match fs::read_dir(self.repo.commondir().join("worktrees")) {
            Ok(worktrees) => worktrees,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(filesystem_error(error)),
        };
        for entry in worktrees {
            let entry = entry.map_err(filesystem_error)?;
            let dir = entry.path();
            if self.excluded(&dir) || !fs::metadata(&dir).map_err(filesystem_error)?.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            // --no-checkout can register a worktree while the branch ref is locked.
            if read_file(&dir.join("locked"))?
                .is_some_and(|reason| reason.trim_ascii() == b"initializing")
            {
                return Err(self.registration_in_progress(&name));
            }
            // Git switch can write the index and files before trying HEAD.
            let head_path = dir.join("HEAD");
            self.require_plain_ref(&head_path)?;
            lock_file(&dir, "index", &mut self.file_locks)?;
            lock_file(&dir, "HEAD", &mut self.file_locks)?;
            self.require_plain_ref(&head_path)?;
            let head =
                read_file(&head_path)?.ok_or_else(|| self.registration_in_progress(&name))?;
            let head = std::str::from_utf8(head.trim_ascii()).map_err(|_| changed())?;
            if self.points_to_branch(head.strip_prefix("ref:").map(str::trim_start), &dir)? {
                return Err(self.branch_in_use(&name));
            }
            self.check_operation(&dir, &name)?;
        }
        Ok(())
    }

    fn check_operation(&mut self, gitdir: &Path, worktree: &str) -> Result<()> {
        // These operations temporarily detach HEAD but still need the branch.
        for mode in ["rebase-merge", "rebase-apply"] {
            let directory = gitdir.join(mode);
            if mode == "rebase-apply" && read_file(&directory.join("applying"))?.is_some() {
                continue;
            }
            if let Some(bytes) = read_file(&directory.join("head-name"))? {
                let name = std::str::from_utf8(bytes.trim_ascii()).map_err(|_| changed())?;
                if name.starts_with("refs/") && self.points_to_branch(Some(name), gitdir)? {
                    return Err(self.branch_in_use(worktree));
                }
            }
        }
        if let Some(bytes) = read_file(&gitdir.join("BISECT_START"))? {
            let name = std::str::from_utf8(bytes.trim_ascii()).map_err(|_| changed())?;
            let reference = format!("refs/heads/{name}");
            if !name.is_empty() && self.points_to_branch(Some(&reference), gitdir)? {
                return Err(self.branch_in_use(worktree));
            }
        }
        if let Some(bytes) = read_file(&gitdir.join("rebase-merge/update-refs"))? {
            let refs = std::str::from_utf8(&bytes).map_err(|_| changed())?;
            for name in refs.lines().filter(|name| name.starts_with("refs/")) {
                if self.points_to_branch(Some(name), gitdir)? {
                    return Err(self.branch_in_use(worktree));
                }
            }
        }
        Ok(())
    }

    fn points_to_branch(&mut self, name: Option<&str>, gitdir: &Path) -> Result<bool> {
        let mut name = name.map(str::to_owned);
        let mut seen = HashSet::new();
        while let Some(current) = name.take() {
            let current = Reference::normalize_name(&current, ReferenceFormat::ALLOW_ONELEVEL)
                .map_err(raw_git_error)?;
            // The caller already locked these aliases and verified their terminal branch.
            if current == self.reference
                || matches!(self.operation, WorktreeOperation::Update { locked_aliases, .. }
                    if locked_aliases.contains(&current))
            {
                return Ok(true);
            }
            if current == "HEAD" || !seen.insert(current.clone()) {
                return Err(changed());
            }
            name = if worktree_local_reference(&current) {
                let requested = gitdir.join(&current);
                self.require_plain_ref(&requested)?;
                let path = lock_file(gitdir, &current, &mut self.file_locks)?;
                self.require_plain_ref(&requested)?;
                match read_file(&path)? {
                    Some(bytes) => {
                        let value =
                            std::str::from_utf8(bytes.trim_ascii()).map_err(|_| changed())?;
                        if let Some(next) = value.strip_prefix("ref: ") {
                            Some(next.to_owned())
                        } else {
                            Oid::from_str(value).map_err(|_| changed())?;
                            None
                        }
                    }
                    None => None,
                }
            } else if let Some(next) = self.aliases.get(&current) {
                next.clone()
            } else {
                if !matches!(self.operation, WorktreeOperation::Update { retained_refs, .. }
                    if retained_refs.contains(&current))
                {
                    self.ref_locks.lock_ref(&current).map_err(raw_git_error)?;
                }
                self.require_plain_ref(&self.repo.commondir().join(&current))?;
                let next = match read_target(self.repo, &current)? {
                    Some(BranchTarget::Symbolic(symbolic)) => Some(symbolic),
                    _ => None,
                };
                self.aliases.insert(current, next.clone());
                next
            };
        }
        Ok(false)
    }

    fn require_plain_ref(&self, path: &Path) -> Result<()> {
        match fs::symlink_metadata(path) {
            Ok(entry) if entry.file_type().is_symlink() => Err(match self.operation {
                WorktreeOperation::Delete(_) => changed(),
                WorktreeOperation::Update { error_code, .. } => AppError::protocol(
                    error_code,
                    "The branch usage cannot be verified through a filesystem symlink.",
                ),
            }),
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(filesystem_error(error)),
        }
    }

    fn branch_in_use(&self, worktree: &str) -> AppError {
        match self.operation {
            WorktreeOperation::Delete(name) => AppError::protocol_with(
                errors::DELETE_IN_WORKTREE,
                format!("cannot delete {name}: in use in worktree {worktree}"),
                &[("name", name.to_owned()), ("worktree", worktree.to_owned())],
            ),
            WorktreeOperation::Update { error_code, .. } => AppError::protocol_with(
                error_code,
                format!("The branch is in use in worktree {worktree}."),
                &[("worktree", worktree.to_owned())],
            ),
        }
    }

    fn registration_in_progress(&self, worktree: &str) -> AppError {
        match self.operation {
            WorktreeOperation::Delete(_) => registration_in_progress(worktree),
            WorktreeOperation::Update { .. } => self.branch_in_use(worktree),
        }
    }
}

fn worktree_local_reference(name: &str) -> bool {
    !name.starts_with("refs/")
        || ["refs/bisect/", "refs/rewritten/", "refs/worktree/"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

struct RecoveryRef<'repo> {
    reference: Option<Reference<'repo>>,
    name: String,
    keep: bool,
}

impl<'repo> RecoveryRef<'repo> {
    fn new(repo: &'repo Repository, plan: &BranchDeletion) -> Result<Self> {
        let oid = match &plan.target {
            BranchTarget::Direct(oid) => *oid,
            BranchTarget::Symbolic(name) => match repo.refname_to_id(&plan.reference) {
                Ok(oid) => oid,
                Err(_) => {
                    return Ok(Self {
                        reference: None,
                        name: name.clone(),
                        keep: false,
                    });
                }
            },
        };
        let scratch = tempfile::Builder::new()
            .prefix("gitwave-delete-")
            .tempdir_in(repo.commondir())
            .map_err(filesystem_error)?;
        let name = format!(
            "refs/gitwave/delete/{}",
            scratch
                .path()
                .file_name()
                .expect("temporary name")
                .to_string_lossy(),
        );
        let reference = repo
            .reference_matching(
                &name,
                oid,
                false,
                Oid::ZERO_SHA1,
                "branch deletion recovery",
            )
            .map_err(raw_git_error)?;
        Ok(Self {
            reference: Some(reference),
            name,
            keep: false,
        })
    }

    fn retain(&mut self, plan: &BranchDeletion, error: String) -> AppError {
        self.keep = true;
        AppError::protocol_with(
            errors::DELETE_RESTORE_FAILED,
            format!(
                "could not restore {}. Recovery target {}. {error}",
                plan.name, self.name
            ),
            &[
                ("name", plan.name.clone()),
                ("recovery", self.name.clone()),
                ("error", error),
            ],
        )
    }
}

impl Drop for RecoveryRef<'_> {
    fn drop(&mut self) {
        if let Some(reference) = self.reference.as_mut().filter(|_| !self.keep)
            && let Err(error) = reference.delete()
        {
            tracing::warn!(%error, recovery = %self.name, "branch deletion recovery reference could not be removed");
        }
    }
}

fn restore_reference(repo: &Repository, plan: &BranchDeletion, log: &Path) -> Result<()> {
    let mut transaction = repo.transaction().map_err(raw_git_error)?;
    transaction
        .lock_ref(&plan.reference)
        .map_err(raw_git_error)?;
    if read_target(repo, &plan.reference)?.is_some() {
        return Err(changed());
    }
    let had_reflog = read_file(log)?.is_some();
    transaction
        .set_reflog(
            &plan.reference,
            repo.reflog(&plan.reference).map_err(raw_git_error)?,
        )
        .map_err(raw_git_error)?;
    match &plan.target {
        BranchTarget::Direct(oid) => transaction
            .set_target(&plan.reference, *oid, None, "branch deletion rolled back")
            .map_err(raw_git_error)?,
        BranchTarget::Symbolic(symbolic) => transaction
            .set_symbolic_target(
                &plan.reference,
                symbolic,
                None,
                "branch deletion rolled back",
            )
            .map_err(raw_git_error)?,
    }
    transaction.commit().map_err(raw_git_error)?;
    if !had_reflog {
        // Setting an empty log above suppresses Git's automatic log entry.
        // Remove only that empty file and only while the restored ref matches.
        let cleanup = || -> Result<()> {
            let mut transaction = repo.transaction().map_err(raw_git_error)?;
            transaction
                .lock_ref(&plan.reference)
                .map_err(raw_git_error)?;
            if read_target(repo, &plan.reference)?.as_ref() == Some(&plan.target)
                && read_file(log)?.is_some_and(|bytes| bytes.is_empty())
            {
                fs::remove_file(log).map_err(filesystem_error)?;
            }
            Ok(())
        };
        if let Err(error) = cleanup() {
            tracing::warn!(%error, branch = %plan.name, "empty deletion rollback reflog could not be removed");
        }
    }
    Ok(())
}

fn changed() -> AppError {
    AppError::protocol(
        errors::DELETE_CHANGED,
        "the repository or branch to delete has changed",
    )
}

fn registration_in_progress(worktree: &str) -> AppError {
    AppError::protocol_with(
        errors::DELETE_WORKTREE_INITIALIZING,
        format!("worktree {worktree} is still being registered"),
        &[("worktree", worktree.to_owned())],
    )
}
