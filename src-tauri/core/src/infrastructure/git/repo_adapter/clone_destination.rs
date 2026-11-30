//! Keep libgit2's recursive failure cleanup inside an app-owned directory.
use super::{clone_remote_in, CancelFlag, CloneProgress, CredentialStorageSlot, InlineAuth};
use crate::domain::{
    error::{AppError, Result},
    error_codes::{
        git::SYNC_CANCELLED,
        usecases::{CLONE_DEST_NOT_EMPTY, CLONE_DEST_PARTIAL, CLONE_DEST_UNAVAILABLE},
    },
};
use same_file::Handle;
use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

const CHECKOUT_DIR: &str = "repository";

pub(crate) fn clone_to_destination(
    url: &str,
    destination: &PreparedCloneDestination,
    on_progress: Option<Box<dyn Fn(CloneProgress) + Send>>,
    cancel: CancelFlag,
    auth: Option<&InlineAuth>,
    storage: CredentialStorageSlot,
) -> Result<()> {
    check_cancel(&cancel)?;
    destination.verify_before_transfer()?;
    let stage = CloneScratch::create(destination.staging_parent())?;
    destination.verify_identity()?;
    stage.verify()?;
    check_cancel(&cancel)?;
    let repository = stage.checkout_path();
    clone_remote_in(
        url,
        &repository,
        on_progress,
        Some(cancel.clone()),
        auth,
        Some(storage),
        true,
    )?;
    check_cancel(&cancel)?;
    stage.verify()?;
    destination.publish(&stage)
}

struct CloneScratch {
    // Drop the open handle before TempDir removes the directory on Windows.
    root: PublishDirectory,
    directory: tempfile::TempDir,
}

impl CloneScratch {
    fn create(parent: &Path) -> Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(".gitwave-clone-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let mut directory = builder.tempdir_in(parent).map_err(unavailable)?;
        match PublishDirectory::open(directory.path()) {
            Ok(root) => Ok(Self { root, directory }),
            Err(error) => {
                directory.disable_cleanup(true);
                Err(error)
            }
        }
    }

    fn verify(&self) -> Result<()> {
        if PublishDirectory::capture(self.directory.path())?.identity()? != self.root.identity()? {
            return Err(unavailable("The clone scratch directory changed"));
        }
        Ok(())
    }

    fn checkout_path(&self) -> PathBuf {
        self.directory.path().join(CHECKOUT_DIR)
    }
}

impl Drop for CloneScratch {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            self.directory.disable_cleanup(true);
            // Recursively clean the directory we opened, even if it moved.
            let _ = self
                .root
                .as_dir()
                .and_then(cap_std::fs::Dir::remove_open_dir_all);
        }
        #[cfg(not(unix))]
        if self.verify().is_err() {
            self.directory.disable_cleanup(true);
        }
    }
}

/// The filesystem identity selected for a staged clone, including later retries.
pub struct PreparedCloneDestination {
    requested: String,
    parent: PathBuf,
    parent_identity: Handle,
    path: PathBuf,
    existing: Option<Handle>,
}

impl PreparedCloneDestination {
    pub(crate) fn prepare(requested: String, cancel: &CancelFlag) -> Result<Self> {
        check_cancel(cancel)?;
        let requested_path = Path::new(&requested);
        let name = requested_path
            .file_name()
            .ok_or_else(|| unavailable("Choose a destination directory with a folder name"))?;
        let parent = requested_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        fs::create_dir_all(&parent).map_err(unavailable)?;
        let resolved = fs::canonicalize(&parent).map_err(unavailable)?;
        let parent_identity = PublishDirectory::capture(&resolved)?.identity()?;
        let path = resolved.join(name);
        let existing = match ordinary_directory(&path).map_err(unavailable)? {
            Some(_) => {
                let opened = PublishDirectory::capture(&path)?;
                let identity = opened.identity()?;
                if opened
                    .as_dir()
                    .map_err(unavailable)?
                    .entries()
                    .map_err(unavailable)?
                    .next()
                    .is_some()
                {
                    return Err(not_empty(requested_path));
                }
                if PublishDirectory::capture(&path)?.identity()? != identity {
                    return Err(unavailable("The destination directory changed"));
                }
                Some(identity)
            }
            None => None,
        };
        Ok(Self {
            requested,
            parent,
            parent_identity,
            path,
            existing,
        })
    }

    pub(crate) fn requested(&self) -> &str {
        &self.requested
    }

    fn verified_parent(&self) -> Result<PublishDirectory> {
        let current_parent = fs::canonicalize(&self.parent).map_err(unavailable)?;
        let parent = PublishDirectory::open(&current_parent)?;
        if current_parent.join(self.path.file_name().expect("destination has a name")) != self.path
            || parent.identity()? != self.parent_identity
        {
            return Err(unavailable("The destination's parent directory changed"));
        }
        Ok(parent)
    }

    fn verify_before_transfer(&self) -> Result<()> {
        self.verify_identity()?;
        if self.existing.is_some()
            && fs::read_dir(&self.path)
                .map_err(unavailable)?
                .next()
                .is_some()
        {
            return Err(not_empty(Path::new(&self.requested)));
        }
        Ok(())
    }

    fn verify_identity(&self) -> Result<()> {
        self.verified_parent()?;
        let current = ordinary_directory(&self.path).map_err(unavailable)?;
        match (&self.existing, current) {
            (None, None) => Ok(()),
            (Some(initial), Some(_)) => {
                if &PublishDirectory::open(&self.path)?.identity()? != initial {
                    return Err(unavailable("The destination directory changed"));
                }
                Ok(())
            }
            _ => Err(unavailable("The destination directory changed")),
        }
    }

    fn publish(&self, stage: &CloneScratch) -> Result<()> {
        let parent = self.verified_parent()?;
        if let Some(initial) = &self.existing {
            return self.publish_inside(stage, initial);
        }
        match rename_without_replacing(
            &stage.root,
            OsStr::new(CHECKOUT_DIR),
            &parent,
            self.path.file_name().expect("destination has a name"),
        ) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Err(not_empty(Path::new(&self.requested)))
            }
            Err(error) => Err(unavailable(error)),
        }
    }

    fn staging_parent(&self) -> &Path {
        if self.existing.is_some() {
            // Inherit the selected directory's ACLs while keeping libgit2's
            // cleanup confined to a private child.
            &self.path
        } else {
            self.path.parent().expect("destination has a parent")
        }
    }

    fn publish_inside(&self, stage: &CloneScratch, initial: &Handle) -> Result<()> {
        let target = PublishDirectory::open(&self.path)?;
        if &target.identity()? != initial {
            return Err(unavailable("The destination directory changed"));
        }
        let stage_name = stage
            .directory
            .path()
            .file_name()
            .expect("scratch directory has a name");
        if target
            .as_dir()
            .map_err(unavailable)?
            .entries()
            .map_err(unavailable)?
            .any(|entry| entry.map_or(true, |entry| entry.file_name() != stage_name))
        {
            return Err(not_empty(Path::new(&self.requested)));
        }
        let source = stage.root.open_child(OsStr::new(CHECKOUT_DIR))?;
        let mut entries = source
            .as_dir()
            .map_err(unavailable)?
            .entries()
            .map_err(unavailable)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<Vec<_>>>()
            .map_err(unavailable)?;
        // An interrupted publish can leave checkout files, but only a
        // completed publish installs the marker that opens it as a Git repo.
        entries.sort_by_key(|name| name == ".git");
        for (moved, name) in entries.into_iter().enumerate() {
            rename_without_replacing(&source, &name, &target, &name).map_err(|error| {
                if moved == 0 {
                    unavailable(error)
                } else {
                    let path = &self.requested;
                    AppError::protocol_with(
                        CLONE_DEST_PARTIAL,
                        format!("could not finish cloning into {path}: {error}"),
                        &[("path", path.to_string()), ("error", error.to_string())],
                    )
                }
            })?;
        }
        if &PublishDirectory::capture(&self.path)?.identity()? != initial {
            return Err(unavailable("The destination directory changed"));
        }
        Ok(())
    }
}

struct PublishDirectory {
    file: fs::File,
    #[cfg(windows)]
    path: PathBuf,
}

impl PublishDirectory {
    fn open(path: &Path) -> Result<Self> {
        Self::open_with_share(path, false)
    }

    fn capture(path: &Path) -> Result<Self> {
        Self::open_with_share(path, true)
    }

    fn open_with_share(path: &Path, share_delete: bool) -> Result<Self> {
        #[cfg(not(windows))]
        let _ = share_delete;
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
                FILE_SHARE_READ, FILE_SHARE_WRITE,
            };
            fs::OpenOptions::new()
                .read(true)
                // Keep this directory in place during path-based MoveFileExW.
                .share_mode(
                    FILE_SHARE_READ
                        | FILE_SHARE_WRITE
                        | if share_delete { FILE_SHARE_DELETE } else { 0 },
                )
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)
                .map_err(unavailable)?
        };
        #[cfg(unix)]
        let file = {
            use rustix::fs::{open, Mode, OFlags};
            fs::File::from(
                open(
                    path,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(unavailable)?,
            )
        };
        #[cfg(not(any(unix, windows)))]
        let file = fs::File::open(path).map_err(unavailable)?;
        let metadata = file.metadata().map_err(unavailable)?;
        if !metadata.is_dir() || is_redirected(&metadata) {
            return Err(unavailable("Choose an ordinary directory"));
        }
        Ok(Self {
            file,
            #[cfg(windows)]
            path: path.to_path_buf(),
        })
    }

    fn identity(&self) -> Result<Handle> {
        Handle::from_file(self.file.try_clone().map_err(unavailable)?).map_err(unavailable)
    }

    fn as_dir(&self) -> io::Result<cap_std::fs::Dir> {
        self.file.try_clone().map(cap_std::fs::Dir::from_std_file)
    }

    #[cfg(unix)]
    fn open_child(&self, name: &OsStr) -> Result<Self> {
        use rustix::fs::{openat, Mode, OFlags};
        let fd = openat(
            &self.file,
            name,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(unavailable)?;
        Ok(Self {
            file: fs::File::from(fd),
        })
    }

    #[cfg(windows)]
    fn open_child(&self, name: &OsStr) -> Result<Self> {
        Self::open(&self.path.join(name))
    }

    #[cfg(not(any(unix, windows)))]
    fn open_child(&self, _: &OsStr) -> Result<Self> {
        Err(unavailable(io::ErrorKind::Unsupported.to_string()))
    }
}

fn ordinary_directory(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !is_redirected(&metadata) => Ok(Some(metadata)),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose an ordinary directory",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn is_redirected(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_redirected(metadata: &fs::Metadata) -> bool {
    metadata.is_symlink()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_without_replacing(
    from: &PublishDirectory,
    name: &std::ffi::OsStr,
    to: &PublishDirectory,
    target: &std::ffi::OsStr,
) -> io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags};
    renameat_with(&from.file, name, &to.file, target, RenameFlags::NOREPLACE).map_err(Into::into)
}

#[cfg(windows)]
fn rename_without_replacing(
    from: &PublishDirectory,
    name: &std::ffi::OsStr,
    to: &PublishDirectory,
    target: &std::ffi::OsStr,
) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let from: Vec<_> = from
        .path
        .join(name)
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let to: Vec<_> = to
        .path
        .join(target)
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // The two terminated strings outlive the call, and flags=0 forbids replacing the target.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn rename_without_replacing(
    _: &PublishDirectory,
    _: &std::ffi::OsStr,
    _: &PublishDirectory,
    _: &std::ffi::OsStr,
) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

fn check_cancel(cancel: &CancelFlag) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(AppError::network(SYNC_CANCELLED, "sync cancelled by user"));
    }
    Ok(())
}

fn unavailable(error: impl std::fmt::Display) -> AppError {
    AppError::protocol_with(
        CLONE_DEST_UNAVAILABLE,
        format!("could not prepare the clone destination: {error}"),
        &[("error", error.to_string())],
    )
}

fn not_empty(path: &Path) -> AppError {
    let path = path.display();
    AppError::protocol_with(
        CLONE_DEST_NOT_EMPTY,
        format!("clone destination is not empty: {path}"),
        &[("path", path.to_string())],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepare(path: &Path) -> PreparedCloneDestination {
        PreparedCloneDestination::prepare(path.to_str().unwrap().to_owned(), &CancelFlag::default())
            .expect("the fixture destination is initially valid")
    }

    fn clone_with_plan(url: &Path, destination: &PreparedCloneDestination) -> Result<()> {
        clone_to_destination(
            url.to_str().unwrap(),
            destination,
            None,
            CancelFlag::default(),
            None,
            CredentialStorageSlot::new(),
        )
    }

    #[test]
    fn a_file_added_to_the_destination_during_transfer_is_preserved() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        fs::create_dir(&target).unwrap();
        let destination = prepare(&target);
        let staging = CloneScratch::create(destination.staging_parent()).unwrap();
        let staged = staging.checkout_path();
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("checkout"), b"clone output").unwrap();
        fs::write(target.join("unrelated"), b"new content").unwrap();

        assert_eq!(
            destination.publish(&staging).unwrap_err().code(),
            CLONE_DEST_NOT_EMPTY
        );
        assert_eq!(fs::read(target.join("unrelated")).unwrap(), b"new content");
        assert!(!target.join("checkout").exists());
    }

    #[test]
    fn an_existing_destination_keeps_its_directory_identity() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        fs::create_dir(&target).unwrap();
        let identity = Handle::from_path(&target).unwrap();
        let destination = prepare(&target);
        let staging = CloneScratch::create(destination.staging_parent()).unwrap();
        let staged = staging.checkout_path();
        fs::create_dir_all(staged.join(".git")).unwrap();
        fs::write(staged.join("checkout"), b"clone output").unwrap();

        destination.publish(&staging).unwrap();
        assert_eq!(Handle::from_path(&target).unwrap(), identity);
        assert_eq!(fs::read(target.join("checkout")).unwrap(), b"clone output");
        assert!(target.join(".git").is_dir());
    }

    #[test]
    fn a_new_destination_cannot_replace_a_directory_created_during_transfer() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        let destination = prepare(&target);
        fs::create_dir(&target).unwrap();
        let concurrent = Handle::from_path(&target).unwrap();
        let staging = CloneScratch::create(root.path()).unwrap();
        let staged = staging.checkout_path();
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("checkout"), b"clone output").unwrap();

        assert!(destination.publish(&staging).is_err());
        assert_eq!(Handle::from_path(target).unwrap(), concurrent);
        assert!(staged.is_dir());
    }

    #[test]
    fn a_pre_cancelled_clone_does_not_create_destination_parents() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        let cancel = CancelFlag::default();
        cancel.store(true, Ordering::Relaxed);

        let error = PreparedCloneDestination::prepare(
            parent.join("chosen").to_str().unwrap().to_owned(),
            &cancel,
        )
        .err()
        .expect("a cancelled submission leaves the directory alone");
        assert_eq!(error.code(), SYNC_CANCELLED);
        assert!(!parent.exists());
    }

    #[test]
    fn a_prepared_clone_rejects_a_replaced_empty_destination() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        fs::create_dir(&target).unwrap();
        let plan = prepare(&target);
        fs::rename(&target, root.path().join("original")).unwrap();
        fs::create_dir(&target).unwrap();

        let refused = clone_with_plan(&root.path().join("missing-source"), &plan).unwrap_err();
        assert_eq!(refused.code(), CLONE_DEST_UNAVAILABLE);
        assert!(refused
            .to_string()
            .contains("destination directory changed"));
        assert_eq!(fs::read_dir(target).unwrap().count(), 0);
    }

    #[test]
    fn a_prepared_clone_rejects_a_replaced_parent_directory() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("selected-parent");
        fs::create_dir(&parent).unwrap();
        let target = parent.join("chosen");
        let plan = prepare(&target);
        fs::rename(&parent, root.path().join("original-parent")).unwrap();
        fs::create_dir(&parent).unwrap();
        fs::write(parent.join("existing"), b"preserve").unwrap();

        let refused = clone_with_plan(&root.path().join("missing-source"), &plan).unwrap_err();
        assert_eq!(refused.code(), CLONE_DEST_UNAVAILABLE);
        assert!(refused.to_string().contains("parent directory changed"));
        assert!(!target.exists());
        assert_eq!(fs::read(parent.join("existing")).unwrap(), b"preserve");
    }

    #[test]
    fn a_prepared_clone_rejects_a_new_directory_at_its_target_before_retry() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        let plan = prepare(&target);
        fs::create_dir(&target).unwrap();
        let identity = Handle::from_path(&target).unwrap();

        let refused = clone_with_plan(&root.path().join("missing-source"), &plan).unwrap_err();
        assert_eq!(refused.code(), CLONE_DEST_UNAVAILABLE);
        assert!(refused
            .to_string()
            .contains("destination directory changed"));
        assert_eq!(Handle::from_path(&target).unwrap(), identity);
        assert_eq!(fs::read_dir(target).unwrap().count(), 0);
    }

    #[test]
    fn a_failed_transfer_can_retry_with_the_same_destination_plan() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        fs::create_dir(&target).unwrap();
        let identity = Handle::from_path(&target).unwrap();
        let plan = prepare(&target);

        assert!(clone_with_plan(&root.path().join("missing-source"), &plan).is_err());
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);

        let source = root.path().join("source");
        git2::Repository::init(&source).unwrap();
        clone_with_plan(&source, &plan).unwrap();
        assert!(target.join(".git").is_dir());
        assert_eq!(Handle::from_path(target).unwrap(), identity);
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_clone_scratch_path_keeps_publication_and_cleanup_on_the_open_directory() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        let plan = prepare(&target);
        let stage = CloneScratch::create(root.path()).unwrap();
        let original = stage.directory.path().to_path_buf();
        let repository = stage.checkout_path();
        fs::create_dir(&repository).unwrap();
        fs::write(repository.join("checkout"), b"original").unwrap();

        // Simulate a replacement immediately after the identity check.
        stage.verify().unwrap();
        let relocated = root.path().join("relocated-scratch");
        fs::rename(&original, &relocated).unwrap();
        let replacement = original.join(CHECKOUT_DIR);
        fs::create_dir_all(&replacement).unwrap();
        fs::write(replacement.join("checkout"), b"external").unwrap();

        assert_eq!(stage.verify().unwrap_err().code(), CLONE_DEST_UNAVAILABLE);
        plan.publish(&stage).unwrap();
        drop(stage);
        assert!(!relocated.exists());
        assert_eq!(fs::read(target.join("checkout")).unwrap(), b"original");
        assert_eq!(fs::read(replacement.join("checkout")).unwrap(), b"external");
    }
}
