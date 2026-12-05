use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use gitwave_git::backend::Repository;

use super::{filesystem_error, require_git_file, GitFileLock, Result};

/// Publish Git operation metadata while retaining the previous bytes for rollback.
pub(super) struct StateFile {
    path: PathBuf,
    stage: tempfile::TempDir,
    lock: GitFileLock,
    before: Option<Vec<u8>>,
    after: Vec<u8>,
    installed: bool,
}

impl StateFile {
    pub(super) fn prepare(
        repo: &Repository,
        name: &str,
        after: Vec<u8>,
        require_new: bool,
    ) -> Result<Self> {
        let path = repo.path().join(name);
        require_git_file(repo.path(), &path)?;
        let lock = GitFileLock::acquire(&path).map_err(filesystem_error)?;
        require_git_file(repo.path(), &path)?;
        let before = read(&path)?;
        if require_new && before.is_some() {
            return Err(changed(&path));
        }
        let stage = tempfile::tempdir_in(repo.path()).map_err(filesystem_error)?;
        if let Some(bytes) = &before {
            fs::write(stage.path().join("before"), bytes).map_err(filesystem_error)?;
        }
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
            return Err(changed(&self.path));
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
        self.verify(repo)?;
        if self.before.is_some() {
            self.lock
                .replace_locked(&self.stage.path().join("before"), &self.path)
                .map_err(filesystem_error)
        } else {
            fs::remove_file(&self.path).map_err(filesystem_error)
        }
    }

    pub(super) fn verify(&self, repo: &Repository) -> Result<()> {
        require_git_file(repo.path(), &self.path)?;
        if read(&self.path)?.as_deref() != Some(self.after.as_slice()) {
            return Err(changed(&self.path));
        }
        Ok(())
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(filesystem_error(error)),
    }
}

fn changed(path: &Path) -> crate::domain::error::AppError {
    filesystem_error(io::Error::new(
        ErrorKind::InvalidData,
        format!("{} changed during Merge", path.display()),
    ))
}
