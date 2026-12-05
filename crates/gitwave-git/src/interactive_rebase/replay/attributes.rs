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

use super::{AppError, FS_ERROR, Result};
use crate::git2_adapter::raw_git_error;
use gitwave_domain::error_codes::git::{
    IREBASE_ATTRIBUTES_CHANGED, IREBASE_ATTRIBUTES_UNSUPPORTED,
};

const ATTRIBUTES: &str = ".gitattributes";
// The same per-file limit used by libgit2's attribute loader.
const MAX_ATTR_BYTES: u64 = 100 * 1024 * 1024;

pub(super) struct IgnoredAttributes<'a> {
    repo: &'a Repository,
    original_index: Index,
    scratch: &'a Path,
    checked_trees: Vec<Oid>,
    known: BTreeSet<PathBuf>,
    copied: BTreeMap<PathBuf, SourcePath>,
    tracked_aliases: Vec<PathBuf>,
    pub(super) observations: AttributeObservations,
}

pub(super) struct AttributeObservations {
    root: Option<Dir>,
    ignore_case: bool,
    files: BTreeMap<PathBuf, Option<AttributeStamp>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SourcePath {
    ignore_case: bool,
}

#[derive(PartialEq, Eq)]
struct AttributeStamp {
    content: Oid,
    source: SourcePath,
}

impl AttributeStamp {
    fn from_contents(contents: &[u8], source: SourcePath) -> Result<Self> {
        Ok(Self {
            content: Oid::hash_object(ObjectType::Blob, contents).map_err(raw_git_error)?,
            source,
        })
    }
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
            original_index: repo.index().map_err(raw_git_error)?,
            scratch,
            checked_trees: Vec::new(),
            known: BTreeSet::new(),
            copied: BTreeMap::new(),
            tracked_aliases: Vec::new(),
            observations: AttributeObservations {
                root,
                ignore_case,
                files: BTreeMap::new(),
            },
        })
    }

    pub(super) fn prepare(&mut self, head: &Tree<'_>, incoming: &Commit<'_>) -> Result<()> {
        let Some(root) = &self.observations.root else {
            return Ok(());
        };
        let ignore_case = self.observations.ignore_case;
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
            Some(
                incoming
                    .parent(0)
                    .and_then(|parent| parent.tree())
                    .map_err(raw_git_error)?,
            )
        };
        let incoming = incoming.tree().map_err(raw_git_error)?;
        let mut paths = BTreeSet::new();
        // A three-way merge can consult attributes on changes from either side.
        for side in [head, &incoming] {
            let diff = self
                .repo
                .diff_tree_to_tree(ancestor.as_ref(), Some(side), None)
                .map_err(raw_git_error)?;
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
            if let Some(oid) = tracked_alias(self.repo, head, &path, ignore_case)? {
                let blob = self.repo.find_blob(oid).map_err(raw_git_error)?;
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
            let Some((input, source)) = open_attributes(root, &path, ignore_case)? else {
                self.observations.files.insert(path, None);
                continue;
            };
            // A path discovered on a later todo might have been overwritten
            // before the merge ever needed its attributes.
            let mut survives = true;
            for id in &self.checked_trees {
                if checkout_replaces(
                    self.repo,
                    &self.repo.find_tree(*id).map_err(raw_git_error)?,
                    &path,
                    &source,
                )? {
                    survives = false;
                    break;
                }
            }
            if !survives {
                continue;
            }
            if let Some(contents) = read_contents(input, &path)? {
                fs::write(scratch_file(self.scratch, &path)?, &contents)
                    .map_err(|error| io_error(&path, error))?;
                let stamp = AttributeStamp::from_contents(&contents, source)?;
                self.observations.files.insert(path.clone(), Some(stamp));
                self.copied.insert(path, source);
            } else {
                self.observations.files.insert(path, None);
            }
        }
        Ok(())
    }
}

impl AttributeObservations {
    pub(super) fn verify(&self) -> Result<()> {
        let Some(root) = &self.root else {
            return Ok(());
        };
        for (path, expected) in &self.files {
            let actual = match open_attributes(root, path, self.ignore_case)? {
                Some((input, source)) => read_contents(input, path)?
                    .map(|contents| AttributeStamp::from_contents(&contents, source))
                    .transpose()?,
                None => None,
            };
            if actual != *expected {
                let path = path.display().to_string();
                return Err(AppError::version_conflict_with(
                    IREBASE_ATTRIBUTES_CHANGED,
                    format!(
                        "Rebase merge attributes changed at {path}. Reopen Interactive rebase."
                    ),
                    &[("path", path)],
                ));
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
            Err(error) => return Err(raw_git_error(error)),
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
            || folded_replacement(
                repo,
                &repo.find_tree(entry.id()).map_err(raw_git_error)?,
                tail,
            )?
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
            Err(error) => Err(raw_git_error(error)),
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
        tree = repo.find_tree(id).map_err(raw_git_error)?;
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
            return Ok(None);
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

fn read_contents(input: File, path: &Path) -> Result<Option<Vec<u8>>> {
    let mut contents = Vec::new();
    input
        .take(MAX_ATTR_BYTES + 1)
        .read_to_end(&mut contents)
        .map_err(|error| io_error(path, error))?;
    if contents.len() as u64 > MAX_ATTR_BYTES {
        return Ok(None);
    }
    Ok(Some(contents))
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
    use super::{IREBASE_ATTRIBUTES_CHANGED, SourcePath, checkout_replaces, tracked_alias};
    use crate::interactive_rebase::{calculate_replay, plan_interactive_rebase};
    use crate::test_helpers::{build_linear_repo, write_and_stage};
    use crate::worktree_guard::ensure_clean;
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

    #[test]
    fn candidate_rechecks_changed_removed_and_new_ignored_rules() {
        let (path, repo) = build_linear_repo(2);
        let tip = repo.head().unwrap().peel_to_commit().unwrap();
        let base = tip.parent(0).unwrap();
        repo.branch("base", &base, false).unwrap();
        let todos = plan_interactive_rebase(&repo, "base").unwrap();
        let info = repo.path().join("info");
        fs::create_dir_all(&info).unwrap();
        fs::write(info.join("exclude"), "/.gitattributes\n").unwrap();
        let rules = path.join(".gitattributes");
        fs::write(&rules, "file1.txt merge=union\n").unwrap();
        let candidate = calculate_replay(&repo, base.id(), &todos).unwrap();
        candidate.verify_attributes().unwrap();

        fs::write(&rules, "file1.txt merge=other\n").unwrap();
        ensure_clean(&repo).unwrap();
        assert_eq!(
            candidate.verify_attributes().unwrap_err().code(),
            IREBASE_ATTRIBUTES_CHANGED
        );
        fs::remove_file(&rules).unwrap();
        ensure_clean(&repo).unwrap();
        assert_eq!(
            candidate.verify_attributes().unwrap_err().code(),
            IREBASE_ATTRIBUTES_CHANGED
        );

        let absent = calculate_replay(&repo, base.id(), &todos).unwrap();
        absent.verify_attributes().unwrap();
        fs::write(&rules, "file1.txt merge=union\n").unwrap();
        ensure_clean(&repo).unwrap();
        assert_eq!(
            absent.verify_attributes().unwrap_err().code(),
            IREBASE_ATTRIBUTES_CHANGED
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), tip.id());

        drop((absent, candidate, base, tip));
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }
}
