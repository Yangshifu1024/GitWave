use gitwave_git::git2_adapter::raw_git_error;
use std::{fs, io::Write, path::Path};

use gitwave_git::backend::{ObjectType, Oid, Repository};
use same_file::Handle;
use tempfile::NamedTempFile;

use super::super::reference_chain::require_git_file;
use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git as errors,
    },
    infrastructure::git::{interactive_rebase::pause_path, worktree_guard::GitFileLock},
};

pub(in super::super) struct PausePublication {
    staged: Option<NamedTempFile>,
    installed: Option<Handle>,
    content: Oid,
    previous: Option<(PauseSnapshot, NamedTempFile)>,
    clear_after_commit: bool,
    _lock: GitFileLock,
}

#[derive(Debug)]
pub(in super::super) struct PauseSnapshot {
    identity: Handle,
    pub(super) bytes: Vec<u8>,
}

impl PauseSnapshot {
    pub(super) fn read(repo: &Repository) -> Result<Self> {
        let path = pause_path(repo);
        require_git_file(repo.path(), &path)?;
        let (identity, bytes) = read_marker(&path)?;
        Ok(Self { identity, bytes })
    }

    pub(in super::super) fn verify(&self, repo: &Repository) -> Result<()> {
        let path = pause_path(repo);
        require_git_file(repo.path(), &path)?;
        let (identity, bytes) = read_marker(&path)?;
        if self.identity != identity || self.bytes != bytes {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn clear(&self, repo: &Repository) -> Result<()> {
        let path = pause_path(repo);
        let _lock = GitFileLock::acquire(&path).map_err(write_error)?;
        self.verify(repo)?;
        fs::remove_file(path).map_err(write_error)
    }
}

impl PausePublication {
    pub(super) fn prepare(repo: &Repository, bytes: &[u8]) -> Result<Self> {
        Self::stage(repo, bytes, None, false)
    }

    pub(super) fn replace(
        repo: &Repository,
        snapshot: &PauseSnapshot,
        bytes: &[u8],
        clear_after_commit: bool,
    ) -> Result<Self> {
        Self::stage(repo, bytes, Some(snapshot), clear_after_commit)
    }

    fn stage(
        repo: &Repository,
        bytes: &[u8],
        previous: Option<&PauseSnapshot>,
        clear_after_commit: bool,
    ) -> Result<Self> {
        let path = pause_path(repo);
        require_git_file(repo.path(), &path)?;
        let lock = GitFileLock::acquire(&path).map_err(write_error)?;
        let previous = previous
            .map(|expected| {
                expected.verify(repo)?;
                let snapshot = PauseSnapshot::read(repo)?;
                if snapshot.identity != expected.identity || snapshot.bytes != expected.bytes {
                    return Err(changed());
                }
                let backup = stage_file(repo, &snapshot.bytes)?;
                Ok::<_, AppError>((snapshot, backup))
            })
            .transpose()?;
        Ok(Self {
            staged: Some(stage_file(repo, bytes)?),
            installed: None,
            content: Oid::hash_object(ObjectType::Blob, bytes).map_err(raw_git_error)?,
            previous,
            clear_after_commit,
            _lock: lock,
        })
    }

    pub(in super::super) fn install(&mut self, repo: &Repository) -> Result<()> {
        let staged = self.staged.take().expect("prepared pause marker");
        let identity =
            Handle::from_file(staged.reopen().map_err(write_error)?).map_err(write_error)?;
        let path = pause_path(repo);
        if let Some((snapshot, _)) = &self.previous {
            snapshot.verify(repo)?;
            replace_marker(staged, &path)?;
        } else {
            staged
                .persist_noclobber(path)
                .map_err(|error| write_error(error.error))?;
        }
        self.installed = Some(identity);
        Ok(())
    }

    pub(in super::super) fn verify(&self, repo: &Repository) -> Result<()> {
        let expected = self.installed.as_ref().expect("installed pause marker");
        let path = pause_path(repo);
        require_git_file(repo.path(), &path)?;
        let identity = Handle::from_path(&path).map_err(write_error)?;
        if identity != *expected
            || Oid::hash_file(ObjectType::Blob, &path).map_err(raw_git_error)? != self.content
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(in super::super) fn undo(&mut self, repo: &Repository) -> Result<()> {
        if self.installed.is_some() {
            self.verify(repo)?;
            if let Some((_, backup)) = self.previous.take() {
                replace_marker(backup, &pause_path(repo))?;
            } else {
                fs::remove_file(pause_path(repo)).map_err(write_error)?;
            }
        }
        Ok(())
    }

    pub(in super::super) fn finish(&self, repo: &Repository) -> Result<()> {
        if self.clear_after_commit {
            self.verify(repo)?;
            fs::remove_file(pause_path(repo)).map_err(write_error)?;
        }
        Ok(())
    }
}

fn replace_marker(staged: NamedTempFile, path: &Path) -> Result<()> {
    // The identity handle pins the old file. On Windows, std's rename can
    // replace a delete-shared file that MoveFileExW alone cannot overwrite.
    let staged = staged
        .into_temp_path()
        .keep()
        .map_err(|error| write_error(error.error))?;
    if let Err(error) = fs::rename(&staged, path) {
        let _ = fs::remove_file(staged);
        return Err(write_error(error));
    }
    Ok(())
}

fn stage_file(repo: &Repository, bytes: &[u8]) -> Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(repo.path()).map_err(write_error)?;
    file.write_all(bytes).map_err(write_error)?;
    file.as_file().sync_all().map_err(write_error)?;
    Ok(file)
}

fn read_marker(path: &Path) -> Result<(Handle, Vec<u8>)> {
    use std::io::Read;
    let mut file = fs::File::open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::protocol(errors::NOT_PAUSED, "no interactive rebase paused for edit")
        } else {
            write_error(error)
        }
    })?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(write_error)?;
    let identity = Handle::from_file(file).map_err(write_error)?;
    Ok((identity, bytes))
}

fn changed() -> AppError {
    AppError::version_conflict(
        errors::IREBASE_TARGET_CHANGED,
        "The interactive rebase pause changed.",
    )
}

fn write_error(error: std::io::Error) -> AppError {
    AppError::unknown_with(
        errors::WRITE_PAUSE,
        format!("write pause: {error}"),
        &[("error", error.to_string())],
    )
}

#[cfg(test)]
mod tests {
    use super::{fs, pause_path, PausePublication, PauseSnapshot, Repository};

    #[test]
    fn installing_a_prepared_pause_preserves_a_competing_marker() {
        let directory = tempfile::tempdir().unwrap();
        let repo = Repository::init(directory.path()).unwrap();
        let mut pause = PausePublication::prepare(&repo, b"prepared marker").unwrap();
        let path = pause_path(&repo);
        fs::write(&path, b"competing marker").unwrap();

        assert!(pause.install(&repo).is_err());
        pause.undo(&repo).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"competing marker");
    }

    #[test]
    fn replacing_and_undoing_a_pause_keeps_its_snapshot_open() {
        let directory = tempfile::tempdir().unwrap();
        let repo = Repository::init(directory.path()).unwrap();
        let path = pause_path(&repo);
        fs::write(&path, b"previous marker").unwrap();
        let previous = PauseSnapshot::read(&repo).unwrap();
        let mut pause = PausePublication::replace(&repo, &previous, b"new marker", false).unwrap();

        pause.install(&repo).unwrap();
        pause.verify(&repo).unwrap();
        assert!(previous.verify(&repo).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"new marker");
        pause.undo(&repo).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"previous marker");
    }
}
