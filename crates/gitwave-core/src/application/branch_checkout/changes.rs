use gitwave_git::git2_adapter::raw_git_error;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use gitwave_git::backend::{
    DiffDelta, DiffFile, FileMode, Index, IndexEntryExtendedFlag, IndexEntryFlag, ObjectType, Oid,
    Repository, Status, Tree,
};

use super::{checkout_changed, filesystem_error};
use crate::{
    domain::error::{AppError, Result},
    domain::error_codes::git as errors,
    infrastructure::git::working_copy::status_entries,
};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Changes(Vec<Change>);

#[derive(Debug, PartialEq, Eq)]
struct Change {
    flags: Status,
    staged: Option<[Version; 2]>,
    worktree: Option<[Version; 2]>,
}

#[derive(Debug, PartialEq, Eq)]
struct Version {
    path: Option<PathBuf>,
    mode: FileMode,
    blob: Oid,
}

impl From<DiffFile<'_>> for Version {
    fn from(file: DiffFile<'_>) -> Self {
        Self {
            path: file.path().map(Path::to_owned),
            mode: file.mode(),
            blob: file.id(),
        }
    }
}

impl Changes {
    pub(super) fn read(repo: &Repository) -> Result<Self> {
        Self::read_affected(repo, None)
    }

    pub(super) fn read_reset(
        repo: &Repository,
        source: &Tree<'_>,
        destination: &Tree<'_>,
    ) -> Result<Self> {
        Self::read_affected(repo, Some((source, destination)))
    }

    fn read_affected(repo: &Repository, reset: Option<(&Tree<'_>, &Tree<'_>)>) -> Result<Self> {
        let root = repo.workdir().ok_or_else(checkout_changed)?;
        let root = root.canonicalize().map_err(filesystem_error)?;
        let mut changes = Vec::new();
        // Keep the physical addition and deletion of a worktree rename separate.
        for entry in status_entries(repo, false)?.iter() {
            if let Some((source, target)) = reset.filter(|_| entry.status() == Status::WT_NEW) {
                let delta = entry.index_to_workdir().ok_or_else(checkout_changed)?;
                let file = delta.new_file();
                let relative = file.path().ok_or_else(checkout_changed)?;
                if !reset_overlaps(source, relative) && !reset_overlaps(target, relative) {
                    continue;
                }
            }
            let staged = entry
                .head_to_index()
                .map(|delta| [delta.old_file().into(), delta.new_file().into()]);
            let worktree = match entry.index_to_workdir() {
                Some(delta) => {
                    let updated = delta.new_file();
                    let exists = updated.exists();
                    let mut version = Version::from(updated);
                    // git diff can leave the worktree OID unset. Hash the
                    // actual bytes, including same-length edits.
                    if exists {
                        let path = version.path.as_deref().ok_or_else(checkout_changed)?;
                        version.blob = worktree_blob(&root, path, version.mode)?;
                    }
                    Some([delta.old_file().into(), version])
                }
                None => None,
            };
            changes.push(Change {
                flags: entry.status(),
                staged,
                worktree,
            });
        }
        Ok(Self(changes))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn has_untracked(&self) -> bool {
        self.0
            .iter()
            .any(|change| change.flags.contains(Status::WT_NEW))
    }

    pub(super) fn guard_paths(
        &self,
        repo: &Repository,
        source: &Tree<'_>,
        destination: &Tree<'_>,
    ) -> Result<()> {
        self.check_paths(repo, source, destination, None, false)
    }

    pub(super) fn guard_reset_paths(
        &self,
        repo: &Repository,
        source: &Tree<'_>,
        destination: &Tree<'_>,
    ) -> Result<()> {
        self.check_paths(repo, source, destination, Some(HashMap::new()), false)
    }

    pub(super) fn guard_rewrite_paths(
        &self,
        repo: &Repository,
        source: &Tree<'_>,
        destination: &Tree<'_>,
    ) -> Result<()> {
        self.check_paths(repo, source, destination, Some(HashMap::new()), true)
    }

    fn check_paths(
        &self,
        repo: &Repository,
        source: &Tree<'_>,
        destination: &Tree<'_>,
        mut directory_entries: Option<HashMap<PathBuf, HashSet<OsString>>>,
        skip_gitlink_updates: bool,
    ) -> Result<()> {
        let root = repo.workdir().ok_or_else(checkout_changed)?;
        let index = repo.index().map_err(raw_git_error)?;
        // The forced checkout can rewrite entries that status hides, even
        // when the user has not confirmed any changes at those paths.
        if let Some(entry) = index.iter().find(|entry| {
            IndexEntryFlag::from_bits_truncate(entry.flags).is_valid()
                || IndexEntryExtendedFlag::from_bits_truncate(entry.flags_extended)
                    .is_skip_worktree()
        }) {
            return Err(protected_path(Path::new(
                String::from_utf8_lossy(&entry.path).as_ref(),
            )));
        }
        let approved: BTreeSet<_> = self
            .0
            .iter()
            .filter(|change| !skip_gitlink_updates || !change.flags.contains(Status::WT_NEW))
            .flat_map(|change| {
                change
                    .staged
                    .iter()
                    .chain(&change.worktree)
                    .flatten()
                    .filter_map(|version| version.path.as_deref())
            })
            .collect();
        let delta = repo
            .diff_tree_to_tree(Some(source), Some(destination), None)
            .map_err(raw_git_error)?;
        let affected: BTreeSet<_> = approved
            .iter()
            .copied()
            .chain(
                delta
                    .deltas()
                    .filter(|delta| !(skip_gitlink_updates && updates_gitlink(delta)))
                    .flat_map(|delta| {
                        [delta.old_file().path(), delta.new_file().path()]
                            .into_iter()
                            .flatten()
                    }),
            )
            .collect();
        for relative in affected {
            check_worktree_path(
                repo,
                &index,
                root,
                relative,
                source,
                &approved,
                directory_entries.as_mut(),
            )?;
        }
        Ok(())
    }

    pub(super) fn remove_untracked(&self, repo: &Repository) -> Result<()> {
        let root = repo.workdir().ok_or_else(checkout_changed)?;
        let root = root.canonicalize().map_err(filesystem_error)?;
        // Never ask checkout to remove whole untracked directories. They
        // can contain ignored files and nested Git repositories.
        for change in self
            .0
            .iter()
            .filter(|change| change.flags.contains(Status::WT_NEW))
        {
            let [_, version] = change.worktree.as_ref().ok_or_else(checkout_changed)?;
            let path = version.path.as_deref().ok_or_else(checkout_changed)?;
            if worktree_blob(&root, path, version.mode)? != version.blob
                || !repo
                    .status_file(path)
                    .map_err(raw_git_error)?
                    .contains(Status::WT_NEW)
            {
                return Err(checkout_changed());
            }
            fs::remove_file(root.join(path)).map_err(filesystem_error)?;
        }
        Ok(())
    }
}

fn reset_overlaps(target: &Tree<'_>, relative: &Path) -> bool {
    if target.get_path(relative).is_ok() {
        return true;
    }
    relative.ancestors().skip(1).any(|ancestor| {
        !ancestor.as_os_str().is_empty()
            && target
                .get_path(ancestor)
                .is_ok_and(|entry| entry.kind() != Some(ObjectType::Tree))
    })
}

/// An updated gitlink records a new submodule OID in the index only.
pub(super) fn updates_gitlink(delta: &DiffDelta<'_>) -> bool {
    delta.old_file().mode() == FileMode::Commit
        && delta.new_file().mode() == FileMode::Commit
        && delta.old_file().path_bytes() == delta.new_file().path_bytes()
}

fn check_worktree_path(
    repo: &Repository,
    index: &Index,
    root: &Path,
    relative: &Path,
    source: &Tree<'_>,
    approved: &BTreeSet<&Path>,
    mut directory_entries: Option<&mut HashMap<PathBuf, HashSet<OsString>>>,
) -> Result<()> {
    let mut prefix = PathBuf::new();
    for component in relative.components() {
        let std::path::Component::Normal(name) = component else {
            return Err(checkout_changed());
        };
        prefix.push(name);
        let path = root.join(&prefix);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(filesystem_error(error)),
        };
        // A case-folding or normalizing filesystem can resolve the Git path
        // to an untracked entry spelled differently. Reject that ambiguity
        // before a force checkout can overwrite it without a backup.
        if let Some(entries) = directory_entries.as_deref_mut() {
            let parent = path.parent().ok_or_else(checkout_changed)?;
            if !entries.contains_key(parent) {
                let names = fs::read_dir(parent)
                    .map_err(filesystem_error)?
                    .map(|entry| entry.map(|entry| entry.file_name()))
                    .collect::<io::Result<HashSet<_>>>()
                    .map_err(filesystem_error)?;
                entries.insert(parent.to_owned(), names);
            }
            if !entries
                .get(parent)
                .is_some_and(|names| names.contains(name))
            {
                return Err(protected_path(&prefix));
            }
        }
        if !metadata.is_dir() {
            return check_leaf(repo, index, &prefix, source, approved);
        }
        if prefix == relative {
            check_directory(repo, index, root, &prefix, source, approved)?;
        }
    }
    Ok(())
}

fn check_directory(
    repo: &Repository,
    index: &Index,
    root: &Path,
    relative: &Path,
    source: &Tree<'_>,
    approved: &BTreeSet<&Path>,
) -> Result<()> {
    let mut pending = vec![relative.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(root.join(&dir)).map_err(filesystem_error)? {
            let entry = entry.map_err(filesystem_error)?;
            let name = entry.file_name();
            let path = dir.join(&name);
            if name.eq_ignore_ascii_case(".git") {
                return Err(protected_path(&path));
            }
            if entry.file_type().map_err(filesystem_error)?.is_dir() {
                pending.push(path);
            } else {
                check_leaf(repo, index, &path, source, approved)?;
            }
        }
    }
    Ok(())
}

fn check_leaf(
    repo: &Repository,
    index: &Index,
    path: &Path,
    source: &Tree<'_>,
    approved: &BTreeSet<&Path>,
) -> Result<()> {
    // A previously tracked path can be staged for deletion yet contain an
    // ignored replacement that would never be included in the backup.
    if (index.get_path(path, 0).is_none()
        && repo.status_should_ignore(path).map_err(raw_git_error)?)
        || (source.get_path(path).is_err() && !approved.contains(path))
    {
        return Err(protected_path(path));
    }
    Ok(())
}

pub(super) fn protected_path(path: &Path) -> AppError {
    let path = path.to_string_lossy();
    AppError::protocol_with(
        errors::CHECKOUT_PROTECTED_PATH,
        format!("Switching branches would overwrite protected content at {path}."),
        &[("path", path.into_owned())],
    )
}

fn worktree_blob(root: &Path, relative: &Path, mode: FileMode) -> Result<Oid> {
    let path = root.join(relative);
    let directory = path.parent().ok_or_else(checkout_changed)?;
    let directory = directory.canonicalize().map_err(filesystem_error)?;
    if !directory.starts_with(root) {
        return Err(checkout_changed());
    }
    let file_type = fs::symlink_metadata(&path)
        .map_err(filesystem_error)?
        .file_type();
    if file_type.is_symlink() {
        let target = fs::read_link(&path).map_err(filesystem_error)?;
        Ok(
            Oid::hash_object(ObjectType::Blob, target.as_os_str().as_encoded_bytes())
                .map_err(raw_git_error)?,
        )
    } else if file_type.is_file() {
        Ok(Oid::hash_file(ObjectType::Blob, &path).map_err(raw_git_error)?)
    } else if file_type.is_dir() || mode == FileMode::Commit {
        // A Git stash records the gitlink, not a nested working directory.
        Err(AppError::protocol(
            errors::CHECKOUT_NESTED_WORKTREE,
            "Save changes in the nested repository before switching branches.",
        ))
    } else {
        Err(filesystem_error(io::Error::new(
            io::ErrorKind::InvalidData,
            "the working copy contains an unsupported file type",
        )))
    }
}
