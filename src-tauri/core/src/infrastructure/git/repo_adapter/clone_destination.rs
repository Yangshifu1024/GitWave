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
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

pub(crate) fn clone_to_destination(
    url: &str,
    destination: &Path,
    on_progress: Option<Box<dyn Fn(CloneProgress) + Send>>,
    cancel: CancelFlag,
    auth: Option<&InlineAuth>,
    storage: CredentialStorageSlot,
) -> Result<()> {
    check_cancel(&cancel)?;
    let destination = Destination::prepare(destination)?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".gitwave-clone-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let stage = builder
        .tempdir_in(destination.staging_parent())
        .map_err(unavailable)?;
    let repository = stage.path().join("repository");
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
    destination.publish(&repository)
}

struct Destination {
    requested: PathBuf,
    parent: PathBuf,
    parent_identity: Handle,
    path: PathBuf,
    existing: Option<Handle>,
}

impl Destination {
    fn prepare(requested: &Path) -> Result<Self> {
        let name = requested
            .file_name()
            .ok_or_else(|| unavailable("Choose a destination directory with a folder name"))?;
        let parent = requested
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        fs::create_dir_all(&parent).map_err(unavailable)?;
        let resolved = fs::canonicalize(&parent).map_err(unavailable)?;
        let parent_identity = Handle::from_path(&resolved).map_err(unavailable)?;
        let path = resolved.join(name);
        let existing = match ordinary_directory(&path).map_err(unavailable)? {
            Some(_) => {
                if fs::read_dir(&path).map_err(unavailable)?.next().is_some() {
                    return Err(not_empty(requested));
                }
                Some(Handle::from_path(&path).map_err(unavailable)?)
            }
            None => None,
        };
        Ok(Self {
            requested: requested.to_path_buf(),
            parent,
            parent_identity,
            path,
            existing,
        })
    }

    fn publish(self, repository: &Path) -> Result<()> {
        let current_parent = fs::canonicalize(&self.parent).map_err(unavailable)?;
        let parent = PublishDirectory::open(&current_parent)?;
        if current_parent.join(self.path.file_name().expect("destination has a name")) != self.path
            || parent.identity()? != self.parent_identity
        {
            return Err(unavailable("The destination's parent directory changed"));
        }
        if let Some(initial) = &self.existing {
            return self.publish_inside(repository, initial);
        }
        let source = PublishDirectory::open(repository.parent().expect("repository has a parent"))?;
        match rename_without_replacing(
            &source,
            repository
                .file_name()
                .expect("staged repository has a name"),
            &parent,
            self.path.file_name().expect("destination has a name"),
        ) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Err(not_empty(&self.requested))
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

    fn publish_inside(&self, repository: &Path, initial: &Handle) -> Result<()> {
        let target = PublishDirectory::open(&self.path)?;
        if &target.identity()? != initial {
            return Err(unavailable("The destination directory changed"));
        }
        let stage = repository.parent().expect("staged repository has a parent");
        if fs::read_dir(&self.path)
            .map_err(unavailable)?
            .any(|entry| entry.map_or(true, |entry| entry.path() != stage))
        {
            return Err(not_empty(&self.requested));
        }
        let mut entries = fs::read_dir(repository)
            .map_err(unavailable)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<Vec<_>>>()
            .map_err(unavailable)?;
        let source = PublishDirectory::open(repository)?;
        // An interrupted publish can leave checkout files, but only a
        // completed publish installs the marker that opens it as a Git repo.
        entries.sort_by_key(|name| name == ".git");
        for (moved, name) in entries.into_iter().enumerate() {
            rename_without_replacing(&source, &name, &target, &name).map_err(|error| {
                if moved == 0 {
                    unavailable(error)
                } else {
                    let path = self.requested.display();
                    AppError::protocol_with(
                        CLONE_DEST_PARTIAL,
                        format!("could not finish cloning into {path}: {error}"),
                        &[("path", path.to_string()), ("error", error.to_string())],
                    )
                }
            })?;
        }
        if &Handle::from_path(&self.path).map_err(unavailable)? != initial {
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
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
                FILE_SHARE_WRITE,
            };
            fs::OpenOptions::new()
                .read(true)
                // Keep this directory in place during path-based MoveFileExW.
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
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

    #[test]
    fn a_file_added_to_the_destination_during_transfer_is_preserved() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        fs::create_dir(&target).unwrap();
        let destination = Destination::prepare(&target).unwrap();
        let staging = tempfile::tempdir_in(destination.staging_parent()).unwrap();
        let staged = staging.path().join("repository");
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("checkout"), b"clone output").unwrap();
        fs::write(target.join("unrelated"), b"new content").unwrap();

        assert_eq!(
            destination.publish(&staged).unwrap_err().code(),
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
        let destination = Destination::prepare(&target).unwrap();
        let staging = tempfile::tempdir_in(destination.staging_parent()).unwrap();
        let staged = staging.path().join("repository");
        fs::create_dir_all(staged.join(".git")).unwrap();
        fs::write(staged.join("checkout"), b"clone output").unwrap();

        destination.publish(&staged).unwrap();
        assert_eq!(Handle::from_path(&target).unwrap(), identity);
        assert_eq!(fs::read(target.join("checkout")).unwrap(), b"clone output");
        assert!(target.join(".git").is_dir());
    }

    #[test]
    fn a_new_destination_cannot_replace_a_directory_created_during_transfer() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        let destination = Destination::prepare(&target).unwrap();
        fs::create_dir(&target).unwrap();
        let concurrent = Handle::from_path(&target).unwrap();
        let staged = root.path().join("staged");
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("checkout"), b"clone output").unwrap();

        assert!(destination.publish(&staged).is_err());
        assert_eq!(Handle::from_path(target).unwrap(), concurrent);
        assert!(staged.is_dir());
    }

    #[test]
    fn a_pre_cancelled_clone_does_not_create_destination_parents() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        let cancel = CancelFlag::default();
        cancel.store(true, Ordering::Relaxed);

        let error = clone_to_destination(
            "unused",
            &parent.join("chosen"),
            None,
            cancel,
            None,
            CredentialStorageSlot::new(),
        )
        .unwrap_err();
        assert_eq!(error.code(), SYNC_CANCELLED);
        assert!(!parent.exists());
    }
}
