//! Bind a local branch operation to the selected worktree and both refs.
use gitwave_git::git2_adapter::raw_git_error;
use std::{fs, io::ErrorKind, path::Path};

use gitwave_git::backend::{Oid, Repository};

use crate::infrastructure::git::worktree_guard::GitFileLock;

use super::{
    filesystem_error,
    reference_chain::{require_git_file, ReferenceChain},
    selected_repo_path, AppContext, AppError, CheckoutDirectory, Result,
};

#[derive(Debug)]
pub(super) struct BranchTarget {
    pub(super) workspace: String,
    pub(super) head: ReferenceChain,
    pub(super) branch: ReferenceChain,
    pub(super) branch_commit: Oid,
    repo_id: String,
    path: String,
    directory: CheckoutDirectory,
    shallow: ShallowSnapshot,
}

#[derive(Debug, PartialEq, Eq)]
struct ShallowSnapshot {
    common: Option<Vec<u8>>,
    linked: Option<Vec<u8>>,
}

impl BranchTarget {
    pub(super) fn prepare(
        ctx: &AppContext,
        workspace: &str,
        repo_id: &str,
        current: (&str, &str),
        selected: (&str, &str),
        changed: fn() -> AppError,
    ) -> Result<Self> {
        let path = selected_repo_path(ctx, workspace, repo_id)?;
        let repo = ctx.open_repo(&path)?;
        let directory = CheckoutDirectory::read(&repo)?;
        let head = ReferenceChain::read(&repo, "HEAD", changed)?;
        let branch = ReferenceChain::read(&repo, &format!("refs/heads/{}", selected.0), changed)?;
        let branch_commit = repo
            .find_object(branch.tip, None)
            .map_err(raw_git_error)?
            .peel_to_commit()
            .map_err(raw_git_error)?
            .id();
        let current_branch = head
            .terminal_branch()
            .and_then(|name| name.strip_prefix("refs/heads/"));
        if current_branch.unwrap_or("(detached)") != current.0
            || current.1.parse::<Oid>().ok() != Some(head.tip)
            || selected.1.parse::<Oid>().ok() != Some(branch_commit)
        {
            return Err(changed());
        }
        let target = Self {
            workspace: workspace.to_owned(),
            head,
            branch,
            branch_commit,
            repo_id: repo_id.to_owned(),
            path,
            directory,
            shallow: shallow_snapshot(&repo)?,
        };
        target.open_checked(ctx, changed)?;
        Ok(target)
    }

    pub(super) fn open_checked(
        &self,
        ctx: &AppContext,
        changed: fn() -> AppError,
    ) -> Result<Repository> {
        if selected_repo_path(ctx, &self.workspace, &self.repo_id).map_err(|_| changed())?
            != self.path
        {
            return Err(changed());
        }
        let repo = ctx.open_repo(&self.path).map_err(|_| changed())?;
        self.check_directory(&repo, changed)?;
        let branch_ref = &self.branch.branch_chain[0];
        if ReferenceChain::read(&repo, "HEAD", changed).map_err(|_| changed())? != self.head
            || ReferenceChain::read(&repo, branch_ref, changed).map_err(|_| changed())?
                != self.branch
            || shallow_snapshot(&repo)? != self.shallow
        {
            return Err(changed());
        }
        Ok(repo)
    }

    pub(super) fn check_directory(
        &self,
        repo: &Repository,
        changed: fn() -> AppError,
    ) -> Result<()> {
        if CheckoutDirectory::read(repo).is_ok_and(|directory| directory == self.directory) {
            return Ok(());
        }
        Err(changed())
    }

    pub(super) fn lock_shallow(&self, repo: &Repository) -> Result<Vec<GitFileLock>> {
        shallow_directories(repo)
            .map(|directory| {
                let path = directory.join("shallow");
                require_git_file(directory, &path)?;
                GitFileLock::acquire(&path).map_err(filesystem_error)
            })
            .collect()
    }
}

fn shallow_directories(repo: &Repository) -> impl Iterator<Item = &Path> {
    std::iter::once(repo.commondir()).chain(linked_gitdir(repo))
}

fn shallow_snapshot(repo: &Repository) -> Result<ShallowSnapshot> {
    let common = read_shallow(repo.commondir())?;
    let linked = linked_gitdir(repo).map(read_shallow).transpose()?.flatten();
    Ok(ShallowSnapshot { common, linked })
}

fn linked_gitdir(repo: &Repository) -> Option<&Path> {
    (repo.path() != repo.commondir()).then(|| repo.path())
}

fn read_shallow(directory: &Path) -> Result<Option<Vec<u8>>> {
    let path = directory.join("shallow");
    require_git_file(directory, &path)?;
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(filesystem_error(error)),
    }
}
