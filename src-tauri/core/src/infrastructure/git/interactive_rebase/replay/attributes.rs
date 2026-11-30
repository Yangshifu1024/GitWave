//! Preserve ignored worktree rules that survive the equivalent hard checkout.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

use cap_std::{
    ambient_authority,
    fs::{Dir, File, OpenOptions},
};
use git2::{Commit, ErrorCode, Index, ObjectType, Oid, Repository, Tree};

use super::{AppError, Result, FS_ERROR};
use crate::domain::error_codes::git::IREBASE_ATTRIBUTES_UNSUPPORTED;

const ATTRIBUTES: &str = ".gitattributes";
// The same per-file limit used by libgit2's attribute loader.
const MAX_ATTR_BYTES: u64 = 100 * 1024 * 1024;

pub(super) struct IgnoredAttributes<'a> {
    repo: &'a Repository,
    root: Option<Dir>,
    original_index: Index,
    scratch: &'a Path,
    ignore_case: bool,
    checked_trees: Vec<Oid>,
    known: BTreeSet<PathBuf>,
    copied: BTreeMap<PathBuf, SourcePath>,
    tracked_aliases: Vec<PathBuf>,
}

#[derive(Debug)]
struct SourcePath {
    ignore_case: bool,
}

impl<'a> IgnoredAttributes<'a> {
    pub(super) fn new(repo: &'a Repository, scratch: &'a Path) -> Result<Self> {
        let root = repo
            .workdir()
            .map(|path| {
                Dir::open_ambient_dir(path, ambient_authority())
                    .map_err(|error| io_error(path, error))
            })
            .transpose()?;
        let ignore_case = root
            .as_ref()
            .is_some_and(|root| same_worktree_file(root, Path::new(".git"), Path::new(".GIT")));
        Ok(Self {
            repo,
            root,
            original_index: repo.index()?,
            scratch,
            ignore_case,
            checked_trees: Vec::new(),
            known: BTreeSet::new(),
            copied: BTreeMap::new(),
            tracked_aliases: Vec::new(),
        })
    }

    pub(super) fn prepare(&mut self, head: &Tree<'_>, incoming: &Commit<'_>) -> Result<()> {
        let Some(root) = &self.root else {
            return Ok(());
        };
        for path in self.tracked_aliases.drain(..) {
            remove_scratch_file(self.scratch, &path)?;
        }
        self.checked_trees.push(head.id());
        let mut overwritten = Vec::new();
        for (path, source) in &self.copied {
            if checkout_replaces(self.repo, head, path, source)? {
                remove_scratch_file(self.scratch, path)?;
                overwritten.push(path.clone());
            }
        }
        for path in overwritten {
            self.copied.remove(&path);
        }

        let ancestor = if incoming.parent_count() == 0 {
            None
        } else {
            Some(incoming.parent(0)?.tree()?)
        };
        let incoming = incoming.tree()?;
        let mut paths = BTreeSet::new();
        // A three-way merge can consult attributes on changes from either side.
        for side in [head, &incoming] {
            let diff = self
                .repo
                .diff_tree_to_tree(ancestor.as_ref(), Some(side), None)?;
            for delta in diff.deltas() {
                for file in [delta.old_file(), delta.new_file()] {
                    let Some(path) = file.path().and_then(Path::parent) else {
                        continue;
                    };
                    for dir in path.ancestors() {
                        if dir
                            .components()
                            .all(|part| matches!(part, Component::Normal(_)))
                        {
                            paths.insert(dir.join(ATTRIBUTES));
                        }
                    }
                }
            }
        }
        for path in paths {
            if let Some(oid) = tracked_alias(self.repo, head, &path, self.ignore_case)? {
                let blob = self.repo.find_blob(oid)?;
                if blob.size() as u64 <= MAX_ATTR_BYTES {
                    fs::write(scratch_file(self.scratch, &path)?, blob.content())
                        .map_err(|error| io_error(&path, error))?;
                    self.tracked_aliases.push(path);
                    continue;
                }
            }
            if !self.known.insert(path.clone()) || self.original_index.get_path(&path, 0).is_some()
            {
                continue;
            }
            // The confirmed replay requires a clean checkout. Existing files
            // outside the index are its ignored worktree files.
            let Some((input, source)) = open_attributes(root, &path, self.ignore_case)? else {
                continue;
            };
            // A path discovered on a later todo might have been overwritten
            // before the merge ever needed its attributes.
            let mut survives = true;
            for id in &self.checked_trees {
                if checkout_replaces(self.repo, &self.repo.find_tree(*id)?, &path, &source)? {
                    survives = false;
                    break;
                }
            }
            if survives && copy_attributes(input, &path, self.scratch)? {
                self.copied.insert(path, source);
            }
        }
        Ok(())
    }
}

fn checkout_replaces(
    repo: &Repository,
    tree: &Tree<'_>,
    path: &Path,
    source: &SourcePath,
) -> Result<bool> {
    if source.ignore_case {
        return folded_replacement(repo, tree, path);
    }
    for part in path.ancestors().filter(|part| !part.as_os_str().is_empty()) {
        match tree.get_path(part) {
            Ok(entry) if part == path || entry.kind() != Some(ObjectType::Tree) => return Ok(true),
            Ok(_) => {}
            Err(error) if error.code() == ErrorCode::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(false)
}

fn folded_replacement(repo: &Repository, tree: &Tree<'_>, path: &Path) -> Result<bool> {
    let Some(Component::Normal(name)) = path.components().next() else {
        return Ok(false);
    };
    let tail = path
        .strip_prefix(name)
        .expect("first component is a prefix");
    for entry in tree.iter().filter(|entry| folded_name(entry, name)) {
        if tail.as_os_str().is_empty()
            || entry.kind() != Some(ObjectType::Tree)
            || folded_replacement(repo, &repo.find_tree(entry.id())?, tail)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn tracked_alias(
    repo: &Repository,
    tree: &Tree<'_>,
    path: &Path,
    ignore_case: bool,
) -> Result<Option<Oid>> {
    if !ignore_case {
        return match tree.get_path(path) {
            Ok(entry) if entry.filemode() == 0o120000 => Err(unsupported(path)),
            Ok(_) => Ok(None),
            Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        };
    }
    let mut tree = tree.clone();
    let mut is_alias = false;
    let mut components = path.components().peekable();
    while let Some(Component::Normal(name)) = components.next() {
        let id = {
            let mut matches = tree.iter().filter(|entry| folded_name(entry, name));
            let Some(entry) = matches.next() else {
                return Ok(None);
            };
            if matches.next().is_some() {
                return Err(unsupported(path));
            }
            is_alias |= entry.name_bytes() != name.as_encoded_bytes();
            if components.peek().is_none() {
                if entry.filemode() == 0o120000 {
                    return Err(unsupported(path));
                }
                if !is_alias || entry.kind() == Some(ObjectType::Tree) {
                    return Ok(None);
                }
                if matches!(entry.filemode(), 0o100644 | 0o100755) {
                    return Ok(Some(entry.id()));
                }
                return Err(unsupported(path));
            }
            if entry.kind() != Some(ObjectType::Tree) {
                return Ok(None);
            }
            entry.id()
        };
        tree = repo.find_tree(id)?;
    }
    Ok(None)
}

fn folded_name(entry: &git2::TreeEntry<'_>, name: &std::ffi::OsStr) -> bool {
    entry
        .name_bytes()
        .eq_ignore_ascii_case(name.as_encoded_bytes())
        || entry
            .name()
            .ok()
            .zip(name.to_str())
            .is_some_and(|(entry, name)| entry.to_lowercase() == name.to_lowercase())
}

fn open_attributes(
    root: &Dir,
    path: &Path,
    ignore_case: bool,
) -> Result<Option<(File, SourcePath)>> {
    let input = match root.open_with(path, &read_options()) {
        Ok(file) => file,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None)
        }
        Err(error) => return Err(io_error(path, error)),
    };
    let metadata = input.metadata().map_err(|error| io_error(path, error))?;
    if !metadata.is_file() || metadata.len() > MAX_ATTR_BYTES {
        return Ok(None);
    }
    for part in path.ancestors().filter(|part| !part.as_os_str().is_empty()) {
        if root
            .symlink_metadata(part)
            .map_err(|error| io_error(path, error))?
            .is_symlink()
        {
            return Err(unsupported(path));
        }
    }
    let ignore_case =
        ignore_case || same_worktree_file(root, path, &path.with_file_name(".GITATTRIBUTES"));
    Ok(Some((input, SourcePath { ignore_case })))
}

fn same_worktree_file(root: &Dir, path: &Path, alias: &Path) -> bool {
    let options = read_options();
    let handle = |path: &Path| {
        let file = if root.symlink_metadata(path)?.is_dir() {
            root.open_dir(path)?.into_std_file()
        } else {
            root.open_with(path, &options)?.into_std()
        };
        same_file::Handle::from_file(file)
    };
    matches!((handle(path), handle(alias)), (Ok(a), Ok(b)) if a == b)
}

fn read_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt as _;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    options
}

fn copy_attributes(input: File, path: &Path, scratch: &Path) -> Result<bool> {
    let target = scratch_file(scratch, path)?;
    let mut output = fs::File::create(&target).map_err(|error| io_error(path, error))?;
    let count = io::copy(&mut input.take(MAX_ATTR_BYTES + 1), &mut output)
        .map_err(|error| io_error(path, error))?;
    drop(output);
    if count > MAX_ATTR_BYTES {
        fs::remove_file(target).map_err(|error| io_error(path, error))?;
        return Ok(false);
    }
    Ok(true)
}

fn scratch_file(scratch: &Path, path: &Path) -> Result<PathBuf> {
    let target = scratch.join(path);
    fs::create_dir_all(target.parent().expect("attributes are inside scratch"))
        .map_err(|error| io_error(path, error))?;
    Ok(target)
}

fn remove_scratch_file(scratch: &Path, path: &Path) -> Result<()> {
    match fs::remove_file(scratch.join(path)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(path, error)),
    }
}

fn unsupported(path: &Path) -> AppError {
    AppError::unknown_with(
        IREBASE_ATTRIBUTES_UNSUPPORTED,
        format!(
            "Cannot safely replay merge attributes at {}",
            path.display()
        ),
        &[("path", path.display().to_string())],
    )
}

fn io_error(path: &Path, error: io::Error) -> AppError {
    AppError::unknown_with(
        FS_ERROR,
        format!("read or copy rebase attributes {}: {error}", path.display()),
        &[("error", error.to_string())],
    )
}

#[cfg(test)]
mod tests {
    use super::{checkout_replaces, tracked_alias, SourcePath};
    use crate::infrastructure::git::test_helpers::{build_linear_repo, write_and_stage};
    use std::{fs, path::Path};

    #[test]
    fn case_aliases_in_tree_cover_ignored_paths_on_folded_worktrees() {
        let (path, repo) = build_linear_repo(1);
        let oid = write_and_stage(&repo, "Folder/.GITATTRIBUTES", "f -merge\n");
        let tree = repo.find_tree(oid).unwrap();
        let attr = Path::new("folder/.gitattributes");
        let mut source = SourcePath { ignore_case: false };
        assert!(!checkout_replaces(&repo, &tree, attr, &source).unwrap());
        source.ignore_case = true;
        assert!(checkout_replaces(&repo, &tree, attr, &source).unwrap());
        let blob = repo
            .find_blob(tracked_alias(&repo, &tree, attr, true).unwrap().unwrap())
            .unwrap();
        assert_eq!(blob.content(), b"f -merge\n");
        drop(blob);
        drop(tree);
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }
}
