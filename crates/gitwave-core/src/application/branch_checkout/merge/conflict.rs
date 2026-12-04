//! Materialize a conflicting merge without modifying the selected worktree.
use std::{
    collections::BTreeSet,
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use git2::{
    build::CheckoutBuilder, DiffOptions, Index, IndexEntry, IndexTime, Oid, Repository, Tree,
};
use tempfile::TempDir;

use super::{changed, Result};
use crate::{
    application::branch_checkout::{filesystem_error, reference_chain::require_git_file},
    infrastructure::git::merge::{
        index_conflicts, merge_commit_index, merge_message, start_three_way,
    },
};

pub(in super::super) struct ConflictCandidate {
    paths: BTreeSet<PathBuf>,
    pub(in super::super) output: PathBuf,
    pub(in super::super) repo: Repository,
    _temp: TempDir,
}

impl ConflictCandidate {
    pub(in super::super) fn calculate(
        repo: &Repository,
        head: Oid,
        incoming: Oid,
        name: &str,
        expected_conflicts: &[String],
    ) -> Result<Self> {
        let source = repo.find_commit(head)?;
        let source_tree = source.tree()?;
        let merged = merge_commit_index(repo, &source, &repo.find_commit(incoming)?)?;
        if index_conflicts(&merged)? != expected_conflicts {
            return Err(changed());
        }
        let mut diff_options = DiffOptions::new();
        diff_options
            .include_typechange(true)
            .include_typechange_trees(true);
        let diff =
            repo.diff_tree_to_index(Some(&source_tree), Some(&merged), Some(&mut diff_options))?;
        let gitlink_updates: BTreeSet<_> = diff
            .deltas()
            .filter(super::super::changes::updates_gitlink)
            .filter_map(|delta| delta.old_file().path())
            .map(Path::to_owned)
            .collect();
        let mut paths: BTreeSet<_> = diff
            .deltas()
            .flat_map(|delta| [delta.old_file().path(), delta.new_file().path()])
            .flatten()
            .map(Path::to_owned)
            .collect();

        let temp = tempfile::Builder::new()
            .prefix("gitwave-merge-")
            .tempdir_in(repo.path())
            .map_err(filesystem_error)?;
        let output = temp.path().join("worktree");
        fs::create_dir(&output).map_err(filesystem_error)?;
        let mut view = Repository::init_bare(temp.path().join("git"))?;
        view.set_odb(&repo.odb()?)?;
        view.set_config(&repo.config()?.snapshot()?)?;
        view.reference("refs/heads/gitwave-merge", head, false, "prepare merge")?;
        view.set_head("refs/heads/gitwave-merge")?;
        view.set_workdir(repo.workdir().ok_or_else(changed)?, false)?;
        let mut index = view.index()?;
        index.read_tree(&view.find_tree(source_tree.id())?)?;
        index.write()?;
        drop(index);

        let info = view.path().join("info");
        fs::create_dir_all(&info).map_err(filesystem_error)?;
        for name in ["attributes", "exclude"] {
            copy_metadata(
                repo.commondir(),
                &Path::new("info").join(name),
                &info.join(name),
            )?;
        }
        copy_metadata(
            repo.path(),
            Path::new("shallow"),
            &view.path().join("shallow"),
        )?;

        let mut checkout = CheckoutBuilder::new();
        checkout
            .force()
            .target_dir(&output)
            .allow_conflicts(true)
            .conflict_style_merge(true)
            .disable_pathspec_match(true);
        for path in &paths {
            checkout.path(path);
        }
        start_three_way(&view, incoming, &mut checkout)?;
        if index_conflicts(&view.index()?)? != expected_conflicts {
            return Err(changed());
        }
        fs::write(
            view.path().join("MERGE_MSG"),
            format!("{}\n", merge_message(name)),
        )
        .map_err(filesystem_error)?;
        // File/directory conflicts can create additional checkout paths.
        collect_output_paths(&output, &output, &mut paths)?;
        // The private checkout staged these edits. Leave nested repositories
        // in the real worktree at their current HEAD.
        paths.retain(|path| !gitlink_updates.contains(path));
        Ok(Self {
            paths,
            output,
            repo: view,
            _temp: temp,
        })
    }

    pub(in super::super) fn materialized_tree(
        &self,
        repo: &Repository,
        source: &Tree<'_>,
    ) -> Result<Oid> {
        let mut index = Index::new_ext(repo.object_format())?;
        index.read_tree(source)?;
        let merge_index = self.repo.index()?;
        for path in &self.paths {
            if index
                .get_path(path, 0)
                .is_some_and(|entry| entry.mode == 0o160000)
                && [1, 2, 3]
                    .into_iter()
                    .any(|stage| merge_index.get_path(path, stage).is_some())
            {
                // A conflicted gitlink has no checkout bytes of its own.
                // Leave the original nested repository alone for resolution.
                continue;
            }
            if index.get_path(path, 0).is_some() {
                index.remove_path(path)?;
            }
        }
        for path in &self.paths {
            if let Some(entry) = merge_index
                .get_path(path, 0)
                .filter(|entry| entry.mode == 0o160000)
            {
                index.add(&entry)?;
                continue;
            }
            let file = self.output.join(path);
            let file_type = match fs::symlink_metadata(&file) {
                Ok(metadata) => metadata.file_type(),
                Err(error)
                    if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
                {
                    continue
                }
                Err(error) => return Err(filesystem_error(error)),
            };
            let (mode, blob) = if file_type.is_symlink() {
                let target = fs::read_link(&file).map_err(filesystem_error)?;
                (0o120000, repo.blob(target.as_os_str().as_encoded_bytes())?)
            } else if file_type.is_file() {
                (file_mode(&file)?, raw_blob(repo, &file)?)
            } else if file_type.is_dir() {
                continue;
            } else {
                return Err(changed());
            };
            index.add(&IndexEntry {
                ctime: IndexTime::new(0, 0),
                mtime: IndexTime::new(0, 0),
                dev: 0,
                ino: 0,
                mode,
                uid: 0,
                gid: 0,
                file_size: 0,
                id: blob,
                flags: 0,
                flags_extended: 0,
                path: git_path(path)?,
            })?;
        }
        Ok(index.write_tree_to(repo)?)
    }
}

fn raw_blob(repo: &Repository, path: &Path) -> Result<Oid> {
    let mut file = fs::File::open(path).map_err(filesystem_error)?;
    // The output already passed Git's checkout filters in the private worktree.
    let mut blob = repo.blob_writer(None)?;
    io::copy(&mut file, &mut blob).map_err(filesystem_error)?;
    Ok(blob.commit()?)
}

fn file_mode(path: &Path) -> Result<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let metadata = fs::metadata(path).map_err(filesystem_error)?;
        if metadata.permissions().mode() & 0o100 != 0 {
            return Ok(0o100755);
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(0o100644)
}

fn git_path(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    for component in path.components() {
        let std::path::Component::Normal(name) = component else {
            return Err(changed());
        };
        if !bytes.is_empty() {
            bytes.push(b'/');
        }
        bytes.extend_from_slice(name.as_encoded_bytes());
    }
    Ok(bytes)
}

fn copy_metadata(root: &Path, name: &Path, destination: &Path) -> Result<()> {
    let from = root.join(name);
    require_git_file(root, &from)?;
    match fs::copy(from, destination) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(filesystem_error(error)),
    }
}

fn collect_output_paths(
    root: &Path,
    directory: &Path,
    paths: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    for entry in fs::read_dir(directory).map_err(filesystem_error)? {
        let entry = entry.map_err(filesystem_error)?;
        let path = entry.path();
        if entry.file_type().map_err(filesystem_error)?.is_dir() {
            collect_output_paths(root, &path, paths)?;
        } else {
            let relative = path.strip_prefix(root).map_err(|_| changed())?;
            paths.insert(relative.to_owned());
        }
    }
    Ok(())
}
