//! Reflog cleanup after a successful reference transaction.

use gitwave_git::git2_adapter::raw_git_error;
use std::{fs, io, path::Path};

use gitwave_git::backend::{ErrorCode, Repository};

use super::branch_config::filesystem_error;
use crate::{domain::error::Result, infrastructure::git::worktree_guard::GitFileLock};

pub(super) fn remove_old_reflog(
    repo: &Repository,
    reference: &str,
    path: &Path,
    original: &[u8],
    revalidate_repository: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let mut transaction = repo.transaction().map_err(raw_git_error)?;
    transaction.lock_ref(reference).map_err(raw_git_error)?;
    match repo.find_reference(reference) {
        Ok(_) => return Ok(()),
        Err(error) if error.code() == ErrorCode::NotFound => {}
        Err(error) => return Err(raw_git_error(error)),
    }
    if fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound) {
        return Ok(());
    }
    let _log_lock = GitFileLock::acquire(path).map_err(filesystem_error)?;
    revalidate_repository()?;
    if read_file(path)?.as_deref() == Some(original) {
        fs::remove_file(path).map_err(filesystem_error)?;
    }
    Ok(())
}

pub(super) fn read_file(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(filesystem_error(error)),
    }
}
