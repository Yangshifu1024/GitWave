use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use gitwave_git::backend::{Oid, Signature};
use same_file::Handle;

use super::{filesystem_error, lock_reflog, require_git_file, GitFileLock, Result};

pub(super) struct ReflogAppend {
    path: PathBuf,
    before: Option<(Handle, u64)>,
    _lock: GitFileLock,
}

impl ReflogAppend {
    pub(super) fn lock(root: &Path, path: PathBuf) -> Result<Self> {
        require_git_file(root, &path)?;
        let lock = lock_reflog(&path)?;
        require_git_file(root, &path)?;
        let before = match File::open(&path) {
            Ok(file) => {
                let size = file.metadata().map_err(filesystem_error)?.len();
                Some((Handle::from_file(file).map_err(filesystem_error)?, size))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(filesystem_error(error)),
        };
        Ok(Self {
            path,
            before,
            _lock: lock,
        })
    }

    pub(super) fn undo(&self, root: &Path, expected: &[u8]) -> Result<()> {
        require_git_file(root, &self.path)?;
        self.undo_inner(expected).map_err(filesystem_error)
    }

    pub(super) fn check(&self, root: &Path) -> Result<()> {
        require_git_file(root, &self.path)?;
        let before = self.before.as_ref();
        match File::open(&self.path) {
            Ok(file) => {
                let size = file.metadata().map_err(filesystem_error)?.len();
                let identity = Handle::from_file(file).map_err(filesystem_error)?;
                if before.is_some_and(|(old, old_size)| identity == *old && size == *old_size) {
                    Ok(())
                } else {
                    Err(filesystem_error(log_changed()))
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound && before.is_none() => Ok(()),
            Err(error) => Err(filesystem_error(error)),
        }
    }

    fn undo_inner(&self, expected: &[u8]) -> io::Result<()> {
        let mut file = match OpenOptions::new().read(true).write(true).open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound && self.before.is_none() => {
                return Ok(())
            }
            Err(error) => return Err(error),
        };
        let before_size = if let Some((identity, size)) = &self.before {
            if Handle::from_file(file.try_clone()?)? != *identity {
                return Err(log_changed());
            }
            *size
        } else {
            0
        };
        let size = file.metadata()?.len();
        let appended = size.checked_sub(before_size).ok_or_else(log_changed)?;
        if appended > expected.len() as u64 {
            return Err(log_changed());
        }
        if appended > 0 {
            file.seek(SeekFrom::Start(before_size))?;
            let mut tail = vec![0; appended as usize];
            file.read_exact(&mut tail)?;
            if !expected.starts_with(&tail) || file.metadata()?.len() != size {
                return Err(log_changed());
            }
        }
        if self.before.is_none() {
            drop(file);
            fs::remove_file(&self.path)
        } else if appended > 0 {
            file.set_len(before_size)?;
            file.sync_all()
        } else {
            Ok(())
        }
    }
}

pub(super) fn entry(before: Oid, after: Oid, signature: &Signature<'_>, message: &str) -> Vec<u8> {
    let time = signature.when();
    let offset = time.offset_minutes().unsigned_abs();
    let sign = if time.offset_minutes() < 0 || time.sign() == '-' {
        '-'
    } else {
        '+'
    };
    let mut line = format!("{before} {after} ").into_bytes();
    line.extend_from_slice(signature.name_bytes());
    line.extend_from_slice(b" <");
    line.extend_from_slice(signature.email_bytes());
    line.extend_from_slice(
        format!(
            "> {} {}{:02}{:02}\t{}\n",
            time.seconds() as u32,
            sign,
            offset / 60,
            offset % 60,
            message.trim_end_matches(|character: char| character.is_ascii_whitespace()),
        )
        .as_bytes(),
    );
    line
}

fn log_changed() -> io::Error {
    io::Error::other("reflog changed while publishing the commit")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_removes_only_the_expected_reflog_suffix() {
        use std::io::Write;

        let root = tempfile::tempdir().unwrap();
        let head = root.path().join("HEAD");
        let branch = root.path().join("branch");
        let baseline = b"prior reflog entries\n";
        for path in [&head, &branch] {
            fs::write(path, baseline).unwrap();
        }
        let signature = Signature::now("Test", "test@local").unwrap();
        let before = Oid::hash_object(gitwave_git::backend::ObjectType::Blob, b"before").unwrap();
        let after = Oid::hash_object(gitwave_git::backend::ObjectType::Blob, b"after").unwrap();
        let expected = entry(before, after, &signature, "commit: fixture");
        let head_log = ReflogAppend::lock(root.path(), head.clone()).unwrap();
        let branch_log = ReflogAppend::lock(root.path(), branch.clone()).unwrap();
        for (path, bytes) in [(&branch, expected.as_slice()), (&head, &expected[..25])] {
            OpenOptions::new()
                .append(true)
                .open(path)
                .unwrap()
                .write_all(bytes)
                .unwrap();
        }
        head_log.undo(root.path(), &expected).unwrap();
        branch_log.undo(root.path(), &expected).unwrap();
        assert_eq!(fs::read(&head).unwrap(), baseline);
        assert_eq!(fs::read(&branch).unwrap(), baseline);

        let external = b"another writer's log entry";
        OpenOptions::new()
            .append(true)
            .open(&head)
            .unwrap()
            .write_all(external)
            .unwrap();
        assert!(head_log.undo(root.path(), &expected).is_err());
        assert_eq!(
            fs::read(head).unwrap(),
            [baseline.as_slice(), external].concat()
        );
    }
}
