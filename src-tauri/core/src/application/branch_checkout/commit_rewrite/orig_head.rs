use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use git2::{Oid, Repository};

use super::{filesystem_error, require_git_file, GitFileLock, Result};

/// Retain the pre-merge tip for recovery, as Git does for a three-way merge.
pub(super) struct OriginalHead {
    path: PathBuf,
    stage: tempfile::TempDir,
    lock: GitFileLock,
    before: Option<Vec<u8>>,
    after: String,
    installed: bool,
}

impl OriginalHead {
    pub(super) fn prepare(repo: &Repository, head: Oid) -> Result<Self> {
        let path = repo.path().join("ORIG_HEAD");
        require_git_file(repo.path(), &path)?;
        let lock = GitFileLock::acquire(&path).map_err(filesystem_error)?;
        require_git_file(repo.path(), &path)?;
        let before = read(&path)?;
        let stage = tempfile::tempdir_in(repo.path()).map_err(filesystem_error)?;
        if let Some(bytes) = &before {
            fs::write(stage.path().join("before"), bytes).map_err(filesystem_error)?;
        }
        let after = format!("{head}\n");
        fs::write(stage.path().join("after"), &after).map_err(filesystem_error)?;
        Ok(Self {
            path,
            stage,
            lock,
            before,
            after,
            installed: false,
        })
    }

    pub(super) fn install(&mut self, repo: &Repository) -> Result<()> {
        require_git_file(repo.path(), &self.path)?;
        if read(&self.path)? != self.before {
            return Err(changed());
        }
        self.lock
            .replace_locked(&self.stage.path().join("after"), &self.path)
            .map_err(filesystem_error)?;
        self.installed = true;
        Ok(())
    }

    pub(super) fn undo(&self, repo: &Repository) -> Result<()> {
        if !self.installed {
            return Ok(());
        }
        require_git_file(repo.path(), &self.path)?;
        if read(&self.path)?.as_deref() != Some(self.after.as_bytes()) {
            return Err(changed());
        }
        if self.before.is_some() {
            self.lock
                .replace_locked(&self.stage.path().join("before"), &self.path)
                .map_err(filesystem_error)
        } else {
            fs::remove_file(&self.path).map_err(filesystem_error)
        }
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(filesystem_error(error)),
    }
}

fn changed() -> crate::domain::error::AppError {
    filesystem_error(io::Error::new(
        ErrorKind::InvalidData,
        "ORIG_HEAD changed during Merge",
    ))
}
