//! Shared worktree safety guards: dirty-state checks and path containment.
//!
//! Extracted from `revert.rs::ensure_clean` / `working_copy.rs` so every
//! destructive operation (merge, rebase, conflict resolve, staging) enforces
//! the same bar instead of each module rolling its own.
//!
//! Known limitations (accepted trade-offs for a local-first desktop app):
//! - TOCTOU: the status snapshot and the destructive step are separate
//!   calls; a concurrent writer can slip between them. The app assumes a
//!   single local user, so the window is acceptable — keep destructive ops
//!   immediately after the check.
//! - Symlinks: path checks are lexical. A symlink already inside the
//!   worktree pointing outside can make a contained-looking path write
//!   through to the target; treat hostile-repo symlinks as out of scope.

use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use git2::{Repository, Status};

use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;

/// Use Git's on-disk lock while reading or replacing a file that Git also
/// writes. A failed operation releases only the lock it acquired.
pub(crate) struct GitFileLock {
    path: Option<PathBuf>,
    file: Option<File>,
}

impl GitFileLock {
    pub(crate) fn acquire(target: &Path) -> io::Result<Self> {
        let mut name = target.as_os_str().to_owned();
        name.push(".lock");
        let path = PathBuf::from(name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(Self {
            path: Some(path),
            file: Some(file),
        })
    }

    pub(crate) fn publish(&mut self, temporary: &Path, target: &Path) -> io::Result<()> {
        let mut file = self.file.take().expect("Git file lock held");
        io::copy(&mut File::open(temporary)?, &mut file)?;
        match fs::metadata(target) {
            Ok(metadata) => file.set_permissions(metadata.permissions())?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        file.sync_all()?;
        drop(file);
        fs::rename(self.path.as_ref().expect("Git file lock path"), target)?;
        self.path = None;
        Ok(())
    }

    /// Publish a file prepared on the same volume while retaining the Git lock.
    pub(crate) fn replace_locked(&self, temporary: &Path, target: &Path) -> io::Result<()> {
        assert!(self.file.is_some(), "Git file lock held");
        let file = OpenOptions::new().read(true).write(true).open(temporary)?;
        match fs::metadata(target) {
            Ok(metadata) => file.set_permissions(metadata.permissions())?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        file.sync_all()?;
        drop(file);
        fs::rename(temporary, target)
    }
}

impl Drop for GitFileLock {
    fn drop(&mut self) {
        drop(self.file.take());
        if let Some(path) = self.path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn map_git_err(e: git2::Error) -> AppError {
    AppError::unknown_with(
        codes::git::GIT_ERROR,
        format!("git: {e}"),
        &[("error", e.to_string())],
    )
}

/// Refuse when the index or worktree carries any change (incl. untracked).
///
/// Destructive ops must call this before touching HEAD / index / worktree so
/// user staging work can never be silently mixed into the result.
pub fn ensure_clean(repo: &Repository) -> Result<()> {
    let mut opts = git2::StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        // Pin the libgit2 default explicitly: submodule state (a drifted
        // submodule HEAD) must stay in the snapshot, or the guard would
        // wave through dirt a hard reset could then clobber.
        .exclude_submodules(false);
    let statuses = repo.statuses(Some(&mut opts)).map_err(map_git_err)?;
    if !statuses.is_empty() {
        return Err(AppError::protocol(
            codes::git::DIRTY_WORKTREE,
            "working copy is not clean — commit or stash your changes first",
        ));
    }
    Ok(())
}

/// Classify worktree dirt into staged / unstaged / untracked buckets
/// (ignored files excluded, same as [`ensure_clean`]).
pub fn classify_dirty(repo: &Repository) -> Result<(bool, bool, bool)> {
    const INDEX_BITS: Status = Status::INDEX_NEW
        .union(Status::INDEX_MODIFIED)
        .union(Status::INDEX_DELETED)
        .union(Status::INDEX_RENAMED)
        .union(Status::INDEX_TYPECHANGE);
    const WORKTREE_BITS: Status = Status::WT_MODIFIED
        .union(Status::WT_DELETED)
        .union(Status::WT_RENAMED)
        .union(Status::WT_TYPECHANGE)
        .union(Status::CONFLICTED);

    let mut opts = git2::StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .exclude_submodules(false);
    let statuses = repo.statuses(Some(&mut opts)).map_err(map_git_err)?;
    let mut staged = false;
    let mut unstaged = false;
    let mut untracked = false;
    for entry in statuses.iter() {
        let st = entry.status();
        if st.contains(Status::WT_NEW) {
            untracked = true;
        }
        if st.intersects(INDEX_BITS) {
            staged = true;
        }
        if st.intersects(WORKTREE_BITS) {
            unstaged = true;
        }
    }
    Ok((staged, unstaged, untracked))
}

/// Reject anything that could leave the worktree: absolute paths replace the
/// base in `PathBuf::join`, and libgit2 treats `..` differently than the
/// filesystem does, so both layers are checked explicitly.
pub fn ensure_path_in_workdir(workdir: &Path, path: &str) -> Result<()> {
    reject_escaping_syntax(path)?;
    if !workdir.join(path).starts_with(workdir) {
        return Err(escapes_error(path));
    }
    Ok(())
}

/// Syntax-only half of [`ensure_path_in_workdir`] for call sites without a
/// guaranteed workdir (e.g. staging into a bare repo's index).
pub fn reject_escaping_syntax(path: &str) -> Result<()> {
    // Note: a leading `/` is rejected explicitly because Windows
    // `Path::is_absolute` does not treat `/abs/path` as absolute, while
    // repo-relative paths never legitimately start with one.
    if path.is_empty()
        || path.starts_with('/')
        || Path::new(path).is_absolute()
        || path.split(['/', '\\']).any(|seg| seg == "..")
    {
        return Err(escapes_error(path));
    }
    // Windows drive-relative syntax (`C:evil`): `Path::is_absolute` is false
    // for it, but `PathBuf::join` swaps the base to the drive — reject the
    // prefix at the syntax gate instead of relying on a downstream join
    // check (call sites without a workdir have none).
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(escapes_error(path));
    }
    Ok(())
}

fn escapes_error(path: &str) -> AppError {
    AppError::protocol_with(
        codes::git::PATH_ESCAPES_WORKTREE,
        format!("path escapes worktree: {path}"),
        &[("path", path.to_string())],
    )
}
