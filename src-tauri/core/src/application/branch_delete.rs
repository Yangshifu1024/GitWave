//! Delete the local reference captured by a branch confirmation.
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use git2::{ErrorCode, Oid, Reference, ReferenceFormat, Repository, Transaction};
use same_file::Handle;

use super::{
    branch_config::{filesystem_error, lock_file},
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
    delete_prepared_file_remote, prepare_file_remote_deletions, FileRemoteDeletePlan,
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
    let main = Repository::open(selected.commondir())?;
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
    let mut worktrees = WorktreeGuard::new(main, plan)?;
    let mut source = main.transaction()?;
    source.lock_ref(&plan.reference)?;
    revalidate_repository(main)?;
    if read_target(main, &plan.reference)?.as_ref() != Some(&plan.target) {
        return Err(changed());
    }
    worktrees.check_main()?;

    let log = main.commondir().join("logs").join(&plan.reference);
    let original_log = read_file(&log)?;
    source.remove(&plan.reference)?;
    worktrees.check_linked()?;
    let mut recovery = RecoveryRef::new(main, plan)?;
    worktrees.check_linked()?;
    revalidate_repository(main)?;

    // The file backend transaction removes the ref while retaining its
    // reflog. Keep both recovery data and the log while rechecking worktrees.
    let commit_error = match source.commit() {
        Ok(()) => None,
        Err(error) if matches!(read_target(main, &plan.reference), Ok(Some(target)) if target == plan.target) =>
        {
            return Err(error.into());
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
    if let Some(Err(error)) = original_log
        .as_deref()
        .map(|original| remove_old_reflog(main, &plan.reference, &log, original))
    {
        tracing::warn!(%error, branch = %plan.name, "deleted branch reflog could not be removed");
    }
    Ok(())
}

fn read_target(repo: &Repository, reference: &str) -> Result<Option<BranchTarget>> {
    let reference = match repo.find_reference(reference) {
        Ok(reference) => reference,
        Err(error) if error.code() == ErrorCode::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    Ok(Some(match reference.symbolic_target()? {
        Some(target) => BranchTarget::Symbolic(target.to_owned()),
        None => BranchTarget::Direct(reference.target().ok_or_else(changed)?),
    }))
}

struct WorktreeGuard<'repo, 'plan> {
    repo: &'repo Repository,
    plan: &'plan BranchDeletion,
    file_locks: HashMap<PathBuf, GitFileLock>,
    ref_locks: Transaction<'repo>,
    aliases: HashMap<String, Option<String>>,
}

impl<'repo, 'plan> WorktreeGuard<'repo, 'plan> {
    fn new(repo: &'repo Repository, plan: &'plan BranchDeletion) -> Result<Self> {
        let mut file_locks = HashMap::new();
        if !repo.is_bare() {
            lock_file(repo.path(), "index", &mut file_locks)?;
        }
        let mut ref_locks = repo.transaction()?;
        ref_locks.lock_ref("HEAD")?;
        Ok(Self {
            repo,
            plan,
            file_locks,
            ref_locks,
            aliases: HashMap::new(),
        })
    }

    fn check_main(&mut self) -> Result<()> {
        let head = self.repo.find_reference("HEAD")?;
        if self.points_to_branch(head.symbolic_target()?)? {
            return Err(AppError::protocol_with(
                errors::DELETE_CHECKED_OUT_BRANCH,
                format!("cannot delete checked-out branch: {}", self.plan.name),
                &[("name", self.plan.name.clone())],
            ));
        }
        self.check_operation(self.repo.path(), "(main)")
    }

    fn check_linked(&mut self) -> Result<()> {
        let worktrees = match fs::read_dir(self.repo.commondir().join("worktrees")) {
            Ok(worktrees) => worktrees,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(filesystem_error(error)),
        };
        for entry in worktrees {
            let entry = entry.map_err(filesystem_error)?;
            let dir = entry.path();
            if !fs::metadata(&dir).map_err(filesystem_error)?.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            // --no-checkout can register a worktree while the branch ref is locked.
            if read_file(&dir.join("locked"))?
                .is_some_and(|reason| reason.trim_ascii() == b"initializing")
            {
                return Err(registration_in_progress(&name));
            }
            // Git switch can write the index and files before trying HEAD.
            lock_file(&dir, "index", &mut self.file_locks)?;
            lock_file(&dir, "HEAD", &mut self.file_locks)?;
            let head =
                read_file(&dir.join("HEAD"))?.ok_or_else(|| registration_in_progress(&name))?;
            let head = std::str::from_utf8(head.trim_ascii()).map_err(|_| changed())?;
            if self.points_to_branch(head.strip_prefix("ref:").map(str::trim_start))? {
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
                if name.starts_with("refs/") && self.points_to_branch(Some(name))? {
                    return Err(self.branch_in_use(worktree));
                }
            }
        }
        if let Some(bytes) = read_file(&gitdir.join("BISECT_START"))? {
            let name = std::str::from_utf8(bytes.trim_ascii()).map_err(|_| changed())?;
            let reference = format!("refs/heads/{name}");
            if !name.is_empty() && self.points_to_branch(Some(&reference))? {
                return Err(self.branch_in_use(worktree));
            }
        }
        if let Some(bytes) = read_file(&gitdir.join("rebase-merge/update-refs"))? {
            let refs = std::str::from_utf8(&bytes).map_err(|_| changed())?;
            for name in refs.lines().filter(|name| name.starts_with("refs/")) {
                if self.points_to_branch(Some(name))? {
                    return Err(self.branch_in_use(worktree));
                }
            }
        }
        Ok(())
    }

    fn points_to_branch(&mut self, name: Option<&str>) -> Result<bool> {
        let mut name = name.map(str::to_owned);
        let mut seen = HashSet::new();
        while let Some(current) = name.take() {
            let current = Reference::normalize_name(&current, ReferenceFormat::ALLOW_ONELEVEL)?;
            if current == self.plan.reference {
                return Ok(true);
            }
            if current == "HEAD" || !seen.insert(current.clone()) {
                return Err(changed());
            }
            name = if let Some(next) = self.aliases.get(&current) {
                next.clone()
            } else {
                self.ref_locks.lock_ref(&current)?;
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

    fn branch_in_use(&self, worktree: &str) -> AppError {
        AppError::protocol_with(
            errors::DELETE_IN_WORKTREE,
            format!(
                "cannot delete {}: in use in worktree {worktree}",
                self.plan.name
            ),
            &[
                ("name", self.plan.name.clone()),
                ("worktree", worktree.to_owned()),
            ],
        )
    }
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
        let reference = repo.reference_matching(
            &name,
            oid,
            false,
            Oid::ZERO_SHA1,
            "branch deletion recovery",
        )?;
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
        if let Some(reference) = self.reference.as_mut().filter(|_| !self.keep) {
            if let Err(error) = reference.delete() {
                tracing::warn!(%error, recovery = %self.name, "branch deletion recovery reference could not be removed");
            }
        }
    }
}

fn restore_reference(repo: &Repository, plan: &BranchDeletion, log: &Path) -> Result<()> {
    let mut transaction = repo.transaction()?;
    transaction.lock_ref(&plan.reference)?;
    if read_target(repo, &plan.reference)?.is_some() {
        return Err(changed());
    }
    let had_reflog = read_file(log)?.is_some();
    transaction.set_reflog(&plan.reference, repo.reflog(&plan.reference)?)?;
    match &plan.target {
        BranchTarget::Direct(oid) => {
            transaction.set_target(&plan.reference, *oid, None, "branch deletion rolled back")?
        }
        BranchTarget::Symbolic(symbolic) => transaction.set_symbolic_target(
            &plan.reference,
            symbolic,
            None,
            "branch deletion rolled back",
        )?,
    }
    transaction.commit()?;
    if !had_reflog {
        // Setting an empty log above suppresses Git's automatic log entry.
        // Remove only that empty file and only while the restored ref matches.
        let cleanup = || -> Result<()> {
            let mut transaction = repo.transaction()?;
            transaction.lock_ref(&plan.reference)?;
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

fn remove_old_reflog(
    repo: &Repository,
    reference: &str,
    path: &Path,
    original: &[u8],
) -> Result<()> {
    let mut transaction = repo.transaction()?;
    transaction.lock_ref(reference)?;
    if read_target(repo, reference)?.is_none() && read_file(path)?.as_deref() == Some(original) {
        fs::remove_file(path).map_err(filesystem_error)?;
    }
    Ok(())
}

fn read_file(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(filesystem_error(error)),
    }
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
