//! Preserve and restore the reflog files owned by a branch move.
use super::filesystem_error;
use crate::{domain::error::Result, infrastructure::git::worktree_guard::GitFileLock};
use gitwave_git::backend::{ObjectType, Oid};
use gitwave_git::git2_adapter::raw_git_error;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub(super) struct SavedLog {
    pub(super) path: PathBuf,
    heads: PathBuf,
    pub(super) copy: Option<PathBuf>,
}

impl SavedLog {
    pub(super) fn capture(dir: &Path, reference: &str, copy: PathBuf) -> Result<Self> {
        let path = dir.join("logs").join(reference);
        let copy = match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                fs::copy(&path, &copy).map_err(filesystem_error)?;
                Some(copy)
            }
            Ok(_) => None,
            Err(error) if absent_path(&error) => None,
            Err(error) => return Err(filesystem_error(error)),
        };
        Ok(Self {
            path,
            heads: dir.join("logs/refs/heads"),
            copy,
        })
    }

    pub(super) fn fingerprint(&self) -> Result<Option<Oid>> {
        match fs::metadata(&self.path) {
            Ok(metadata) if metadata.is_file() => Ok(Some(
                Oid::hash_file(ObjectType::Blob, &self.path).map_err(raw_git_error)?,
            )),
            Ok(_) => Ok(None),
            Err(error) if absent_path(&error) => Ok(None),
            Err(error) => Err(filesystem_error(error)),
        }
    }

    pub(super) fn matches_saved(&self) -> Result<bool> {
        let expected = self
            .copy
            .as_deref()
            .map(|path| Oid::hash_file(ObjectType::Blob, path))
            .transpose()
            .map_err(raw_git_error)?;
        Ok(self.fingerprint()? == expected)
    }

    pub(super) fn write(&self, copy: &Path) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(filesystem_error)?;
        }
        let mut lock = GitFileLock::acquire(&self.path).map_err(filesystem_error)?;
        lock.publish(copy, &self.path).map_err(filesystem_error)
    }

    pub(super) fn prune_empty_parents(&self) -> Result<()> {
        for path in self.path.ancestors().skip(1) {
            if path == self.heads {
                break;
            }
            match fs::remove_dir(path) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => break,
                Err(error) => return Err(filesystem_error(error)),
            }
        }
        Ok(())
    }

    pub(super) fn restore(&self) -> Result<()> {
        if let Some(copy) = &self.copy {
            if fs::read(copy).map_err(filesystem_error)? == fs::read(&self.path).unwrap_or_default()
            {
                return Ok(());
            }
            self.write(copy)
        } else if self.path.is_file() {
            let _lock = GitFileLock::acquire(&self.path).map_err(filesystem_error)?;
            fs::remove_file(&self.path).map_err(filesystem_error)
        } else {
            Ok(())
        }
    }
}

pub(super) fn absent_path(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}
