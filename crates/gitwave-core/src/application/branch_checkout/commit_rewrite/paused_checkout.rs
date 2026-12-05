use gitwave_git::git2_adapter::raw_git_error;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use gitwave_git::backend::{build::CheckoutBuilder, ObjectType, Oid, Repository, Tree};
use same_file::Handle;

use super::{commit_signature, filesystem_error, protected_path, AppError, Result};

pub(super) struct PausedCheckout {
    pub(super) view: Repository,
    pub(super) recovery: WorktreeRecovery,
}

pub(super) struct WorktreeRecovery {
    temp: Option<tempfile::TempDir>,
    target: BTreeMap<PathBuf, FileStamp>,
}

#[derive(PartialEq, Eq)]
enum FileStamp {
    Missing,
    Directory,
    Link(PathBuf),
    Regular {
        content: Oid,
        readonly: bool,
        #[cfg(unix)]
        mode: u32,
    },
}

impl PausedCheckout {
    pub(super) fn prepare(
        repo: &Repository,
        source: &Tree<'_>,
        target: &Tree<'_>,
        paths: &BTreeSet<PathBuf>,
    ) -> Result<Self> {
        let temp = backup_original(repo, source, paths)?;
        let materialized = temp.path().join("target");
        fs::create_dir(&materialized).map_err(filesystem_error)?;

        // A handle with its own HEAD lets safe checkout use the staged or
        // tracked worktree tree without updating the selected repository.
        let mut view =
            Repository::init_bare(temp.path().join("checkout.git")).map_err(raw_git_error)?;
        view.set_odb(&repo.odb().map_err(raw_git_error)?)
            .map_err(raw_git_error)?;
        view.set_config(
            &repo
                .config()
                .map_err(raw_git_error)?
                .snapshot()
                .map_err(raw_git_error)?,
        )
        .map_err(raw_git_error)?;
        let signature = commit_signature(repo)?;
        let baseline = repo
            .commit(
                None,
                &signature,
                &signature,
                "GitWave checkout baseline",
                source,
                &[],
            )
            .map_err(raw_git_error)?;
        view.set_head_detached(baseline).map_err(raw_git_error)?;
        view.set_workdir(workdir(repo)?, false)
            .map_err(raw_git_error)?;
        let mut index = view.index().map_err(raw_git_error)?;
        index
            .read_tree(&view.find_tree(source.id()).map_err(raw_git_error)?)
            .map_err(raw_git_error)?;
        index.write().map_err(raw_git_error)?;
        let info = view.commondir().join("info");
        fs::create_dir_all(&info).map_err(filesystem_error)?;
        for name in ["attributes", "exclude"] {
            match fs::copy(repo.commondir().join("info").join(name), info.join(name)) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(filesystem_error(error)),
            }
        }
        let mut options = CheckoutBuilder::new();
        options
            .force()
            .update_index(false)
            .disable_pathspec_match(true)
            .target_dir(&materialized);
        for path in paths {
            options.path(path).map_err(raw_git_error)?;
        }
        view.checkout_tree(
            view.find_tree(target.id())
                .map_err(raw_git_error)?
                .as_object(),
            Some(&mut options),
        )
        .map_err(raw_git_error)?;
        Ok(Self {
            view,
            recovery: WorktreeRecovery::from_output(temp, &materialized, paths)?,
        })
    }
}

impl WorktreeRecovery {
    pub(super) fn prepare(
        repo: &Repository,
        source: &Tree<'_>,
        paths: &BTreeSet<PathBuf>,
        output: &Path,
    ) -> Result<Self> {
        Self::from_output(backup_original(repo, source, paths)?, output, paths)
    }

    fn from_output(
        temp: tempfile::TempDir,
        output: &Path,
        paths: &BTreeSet<PathBuf>,
    ) -> Result<Self> {
        let target = paths
            .iter()
            .map(|path| Ok((path.clone(), file_stamp(&output.join(path))?)))
            .collect::<Result<_>>()?;
        Ok(Self {
            temp: Some(temp),
            target,
        })
    }

    pub(super) fn record_output(&mut self, repo: &Repository, path: &Path) {
        let Some(expected) = self.target.get_mut(path) else {
            return;
        };
        let Ok(actual) = workdir(repo).and_then(|root| file_stamp(&root.join(path))) else {
            return;
        };
        // Updating an existing file can retain permissions that the staged
        // checkout did not have. Record those permissions only after Git
        // reports progress and the written bytes match the staged output.
        if matches!(
            (&*expected, &actual),
            (
                FileStamp::Regular { content: expected, .. },
                FileStamp::Regular { content: written, .. }
            ) if expected == written
        ) {
            *expected = actual;
        }
    }

    pub(super) fn matches_target(&self, repo: &Repository, path: &Path) -> bool {
        let actual = workdir(repo).and_then(|root| file_stamp(&root.join(path)));
        actual.is_ok_and(|actual| self.target.get(path) == Some(&actual))
    }

    pub(super) fn verify_output(&self, repo: &Repository, paths: &BTreeSet<PathBuf>) -> Result<()> {
        let root = workdir(repo)?;
        for path in paths {
            let actual = file_stamp(&root.join(path))?;
            let matches = match (self.target.get(path), &actual) {
                (
                    Some(FileStamp::Regular {
                        content: expected, ..
                    }),
                    FileStamp::Regular { content, .. },
                ) => expected == content,
                (expected, actual) => expected == Some(actual),
            };
            if !matches {
                return Err(protected_path(path));
            }
        }
        Ok(())
    }

    pub(super) fn restore_permissions(
        &self,
        repo: &Repository,
        paths: &BTreeSet<PathBuf>,
        restored: &BTreeSet<PathBuf>,
    ) -> Result<()> {
        let original = self
            .temp
            .as_ref()
            .expect("prepared checkout snapshot")
            .path()
            .join("original");
        let root = workdir(repo)?;
        for path in paths {
            let saved = original.join(path);
            let expected = file_stamp(&saved)?;
            let FileStamp::Regular { content, .. } = expected else {
                continue;
            };
            let file = root.join(path);
            let current = file_stamp(&file)?;
            if current == expected {
                continue;
            }
            if !restored.contains(path)
                || !matches!(current, FileStamp::Regular { content: observed, .. } if observed == content)
            {
                return Err(protected_path(path));
            }
            let permissions = fs::metadata(saved).map_err(filesystem_error)?.permissions();
            let handle = open_without_following_link(&file)?;
            let identity = Handle::from_file(handle.try_clone().map_err(filesystem_error)?)
                .map_err(filesystem_error)?;
            if !handle.metadata().map_err(filesystem_error)?.is_file()
                || Handle::from_path(&file).map_err(filesystem_error)? != identity
                || file_stamp(&file)? != current
            {
                return Err(protected_path(path));
            }
            handle
                .set_permissions(permissions)
                .map_err(filesystem_error)?;
            if file_stamp(&file)? != expected {
                return Err(protected_path(path));
            }
        }
        Ok(())
    }

    pub(super) fn retain_on_error(&mut self, restored: Result<()>) -> Result<()> {
        restored.map_err(|error| {
            let dir = self.temp.take().expect("prepared checkout snapshot").keep();
            let recovery = dir.join("original");
            let message = format!(
                "{error}. Original file bytes are preserved in {}",
                recovery.display()
            );
            AppError::unknown_with(
                crate::domain::error_codes::git::GIT_ERROR,
                &message,
                &[("error", message.clone())],
            )
        })
    }
}

fn backup_original(
    repo: &Repository,
    source: &Tree<'_>,
    paths: &BTreeSet<PathBuf>,
) -> Result<tempfile::TempDir> {
    verify_literal_source(repo, paths, source)?;
    let temp = tempfile::Builder::new()
        .prefix("gitwave-checkout-recovery-")
        .tempdir_in(repo.path())
        .map_err(filesystem_error)?;
    let original = temp.path().join("original");
    fs::create_dir(&original).map_err(filesystem_error)?;
    for path in paths {
        let file = workdir(repo)?.join(path);
        let FileStamp::Regular { .. } = file_stamp(&file)? else {
            continue;
        };
        let backup = original.join(path);
        fs::create_dir_all(backup.parent().expect("backup has a parent"))
            .map_err(filesystem_error)?;
        let mut input = fs::File::open(file).map_err(filesystem_error)?;
        let permissions = input.metadata().map_err(filesystem_error)?.permissions();
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup)
            .map_err(filesystem_error)?;
        io::copy(&mut input, &mut output).map_err(filesystem_error)?;
        let entry = source.get_path(path).map_err(|_| protected_path(path))?;
        if Oid::hash_file(ObjectType::Blob, &backup).map_err(raw_git_error)? != entry.id() {
            return Err(protected_path(path));
        }
        output
            .set_permissions(permissions)
            .map_err(filesystem_error)?;
        output.sync_all().map_err(filesystem_error)?;
    }

    Ok(temp)
}

fn open_without_following_link(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_READ_ATTRIBUTES: u32 = 0x80;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options
            .access_mode(FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path).map_err(filesystem_error)
}

pub(super) fn verify_literal_source(
    repo: &Repository,
    paths: &BTreeSet<PathBuf>,
    source: &Tree<'_>,
) -> Result<()> {
    let root = workdir(repo)?;
    for path in paths {
        let Ok(entry) = source.get_path(path) else {
            continue;
        };
        if matches!(entry.filemode(), 0o100644 | 0o100755)
            && !matches!(file_stamp(&root.join(path))?, FileStamp::Regular { content, .. } if content == entry.id())
        {
            return Err(protected_path(path));
        }
    }
    Ok(())
}

fn workdir(repo: &Repository) -> Result<&Path> {
    repo.workdir()
        .ok_or_else(|| filesystem_error(io::Error::other("missing worktree")))
}

fn file_stamp(path: &Path) -> Result<FileStamp> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(FileStamp::Missing)
        }
        Err(error) => return Err(filesystem_error(error)),
    };
    if metadata.is_file() {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        return Ok(FileStamp::Regular {
            content: Oid::hash_file(ObjectType::Blob, path).map_err(raw_git_error)?,
            readonly: metadata.permissions().readonly(),
            #[cfg(unix)]
            mode: metadata.permissions().mode(),
        });
    }
    if metadata.is_dir() {
        return Ok(FileStamp::Directory);
    }
    if metadata.is_symlink() {
        return Ok(FileStamp::Link(
            fs::read_link(path).map_err(filesystem_error)?,
        ));
    }
    Err(protected_path(path))
}

#[cfg(test)]
mod tests {
    use super::{fs, BTreeSet, PausedCheckout};
    use crate::infrastructure::git::test_helpers::{
        build_linear_repo, make_commit, write_and_stage,
    };

    #[cfg(unix)]
    #[test]
    fn paused_checkout_recovery_preserves_private_file_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let (root, repo) = build_linear_repo(1);
        repo.config()
            .unwrap()
            .set_bool("core.filemode", true)
            .unwrap();
        let file = root.join("file0.txt");
        let base = repo.head().unwrap().peel_to_commit().unwrap().id();
        let signature = repo.signature().unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        let source_tree = write_and_stage(&repo, "file0.txt", "original\n");
        let source = make_commit(&repo, &signature, "source", source_tree, &[base]);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        let target_tree = write_and_stage(&repo, "file0.txt", "target\n");
        let target = make_commit(&repo, &signature, "target", target_tree, &[source]);
        let target = repo.find_commit(target).unwrap();
        repo.reset(
            &repo.find_object(source, None).unwrap(),
            gitwave_git::backend::ResetType::Hard,
            None,
        )
        .unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        let source = repo.find_tree(source_tree).unwrap();
        let target = target.tree().unwrap();
        let paths = BTreeSet::from(["file0.txt".into()]);
        let snapshot = PausedCheckout::prepare(&repo, &source, &target, &paths).unwrap();
        repo.checkout_tree(
            target.as_object(),
            Some(super::CheckoutBuilder::new().force().update_index(false)),
        )
        .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"target\n");
        super::super::restore_worktree(
            &repo,
            &source,
            &target,
            &paths,
            Some((&snapshot.recovery, &paths)),
        )
        .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"original\n");
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn incomplete_or_concurrently_changed_checkout_retains_original_rebase_file_bytes() {
        for (observed, progress) in [(&b"cand"[..], false), (&b"candidate line\r\n"[..], true)] {
            let (root, repo) = build_linear_repo(1);
            repo.config()
                .unwrap()
                .set_str("core.autocrlf", "input")
                .unwrap();
            let before = repo.head().unwrap().peel_to_commit().unwrap();
            let tree = write_and_stage(&repo, "file0.txt", "candidate line\n");
            let after = make_commit(
                &repo,
                &repo.signature().unwrap(),
                "candidate",
                tree,
                &[before.id()],
            );
            let after = repo.find_commit(after).unwrap();
            repo.reset(
                before.as_object(),
                gitwave_git::backend::ResetType::Hard,
                None,
            )
            .unwrap();
            let before_tree = before.tree().unwrap();
            let after_tree = after.tree().unwrap();
            let paths = BTreeSet::from(["file0.txt".into()]);
            let mut prepared =
                PausedCheckout::prepare(&repo, &before_tree, &after_tree, &paths).unwrap();
            let backup = prepared
                .recovery
                .temp
                .as_ref()
                .unwrap()
                .path()
                .join("original");
            let file = root.join("file0.txt");
            fs::write(&file, b"candidate line\n").unwrap();
            assert!(prepared
                .recovery
                .matches_target(&repo, std::path::Path::new("file0.txt")));
            fs::write(&file, observed).unwrap();
            let written = if progress {
                paths.clone()
            } else {
                BTreeSet::new()
            };
            let restored = super::super::restore_worktree(
                &repo,
                &before_tree,
                &after_tree,
                &paths,
                Some((&prepared.recovery, &written)),
            );
            let error = prepared.recovery.retain_on_error(restored).unwrap_err();
            assert!(error.to_string().contains(backup.to_str().unwrap()));
            assert_eq!(fs::read(backup.join("file0.txt")).unwrap(), b"v0\n");
            assert_eq!(fs::read(file).unwrap(), observed);
            drop((prepared, after_tree, before_tree, after, before));
            drop(repo);
            fs::remove_dir_all(root).unwrap();
        }
    }
}
