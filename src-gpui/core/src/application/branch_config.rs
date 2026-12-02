//! On-disk locks used by branch metadata operations.
use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git as errors,
    },
    infrastructure::git::worktree_guard::GitFileLock,
};
use std::{
    collections::{hash_map::Entry, HashMap},
    fs, io,
    path::{Path, PathBuf},
};

pub(super) fn lock_file(
    directory: &Path,
    name: &str,
    locks: &mut HashMap<PathBuf, GitFileLock>,
) -> Result<PathBuf> {
    let path = fs::canonicalize(directory)
        .map_err(filesystem_error)?
        .join(name);
    let mut acquire = |path: &Path| -> Result<()> {
        if let Entry::Vacant(slot) = locks.entry(path.to_owned()) {
            slot.insert(GitFileLock::acquire(path).map_err(filesystem_error)?);
        }
        Ok(())
    };
    acquire(&path)?;
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            let target = fs::canonicalize(&path).map_err(filesystem_error)?;
            acquire(&target)?;
            Ok(target)
        }
        Ok(_) => Ok(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path),
        Err(error) => Err(filesystem_error(error)),
    }
}

pub(super) fn filesystem_error(error: io::Error) -> AppError {
    AppError::unknown_with(
        errors::FS_ERROR,
        error.to_string(),
        &[("error", error.to_string())],
    )
}
