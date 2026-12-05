//! Keep libgit2's recursive failure cleanup inside an app-owned directory.
use super::{CancelFlag, CloneProgress, CredentialStorageSlot, InlineAuth, clone_remote_in};
use gitwave_domain::{
    error::{AppError, Result},
    error_codes::{
        git::SYNC_CANCELLED,
        usecases::{
            CLONE_DEST_NOT_EMPTY, CLONE_DEST_PARTIAL, CLONE_DEST_RECOVERY, CLONE_DEST_UNAVAILABLE,
        },
    },
};
use same_file::Handle;
use std::{
    cell::Cell,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

const CHECKOUT_DIR: &str = "repository";
const PREVIOUS_DIR: &str = "previous";

pub fn clone_to_destination(
    url: &str,
    destination: &PreparedCloneDestination,
    on_progress: Option<Box<dyn Fn(CloneProgress) + Send>>,
    cancel: CancelFlag,
    auth: Option<&InlineAuth>,
    storage: CredentialStorageSlot,
) -> Result<Option<PathBuf>> {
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
    destination.publish(&stage, &cancel)
}

struct CloneScratch {
    // Drop the open handle before TempDir removes the directory on Windows.
    root: PublishDirectory,
    directory: tempfile::TempDir,
    preserve_scratch: Cell<bool>,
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
            Ok(root) => Ok(Self {
                root,
                directory,
                preserve_scratch: Cell::new(false),
            }),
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
        if self.preserve_scratch.get() {
            self.directory.disable_cleanup(true);
            return;
        }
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
    target: Destination,
}

enum Destination {
    Missing,
    Empty(Handle),
    NeedsConfirmation(ExistingContents),
    Replace(ExistingContents),
}

struct ExistingContents {
    identity: Handle,
    entries: Vec<CloneEntry>,
}

#[derive(PartialEq, Eq)]
struct CloneEntry {
    name: OsString,
    identity: (u128, u128),
}

impl CloneEntry {
    fn verify(&self, directory: &PublishDirectory) -> Result<()> {
        if directory.entry_identity(&self.name)? != self.identity {
            return Err(unavailable("A clone destination entry changed"));
        }
        Ok(())
    }
}

impl Destination {
    fn identity(&self) -> Option<&Handle> {
        match self {
            Self::Missing => None,
            Self::Empty(identity) => Some(identity),
            Self::NeedsConfirmation(contents) | Self::Replace(contents) => Some(&contents.identity),
        }
    }
}

impl PreparedCloneDestination {
    pub fn prepare(requested: String, cancel: &CancelFlag) -> Result<Self> {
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
        let target = match ordinary_directory(&path).map_err(unavailable)? {
            Some(_) => {
                let opened = PublishDirectory::capture(&path)?;
                let identity = opened.identity()?;
                let entries = opened.snapshot(None)?;
                if PublishDirectory::capture(&path)?.identity()? != identity {
                    return Err(unavailable("The destination directory changed"));
                }
                if entries.is_empty() {
                    Destination::Empty(identity)
                } else {
                    Destination::NeedsConfirmation(ExistingContents { identity, entries })
                }
            }
            None => Destination::Missing,
        };
        Ok(Self {
            requested,
            parent,
            parent_identity,
            path,
            target,
        })
    }

    pub fn needs_replacement_confirmation(&self) -> bool {
        matches!(self.target, Destination::NeedsConfirmation(_))
    }

    pub fn confirm_replacement(mut self) -> Self {
        if let Destination::NeedsConfirmation(contents) = self.target {
            self.target = Destination::Replace(contents);
        }
        self
    }

    pub fn requested(&self) -> &str {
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
        if self.needs_replacement_confirmation()
            || (matches!(self.target, Destination::Empty(_))
                && fs::read_dir(&self.path)
                    .map_err(unavailable)?
                    .next()
                    .is_some())
        {
            return Err(not_empty(Path::new(&self.requested)));
        }
        if let Destination::Replace(contents) = &self.target {
            let target = PublishDirectory::capture(&self.path)?;
            if target.identity()? != contents.identity || target.snapshot(None)? != contents.entries
            {
                return Err(unavailable(
                    "The contents of the destination directory changed",
                ));
            }
        }
        Ok(())
    }

    fn verify_identity(&self) -> Result<()> {
        self.verified_parent()?;
        let current = ordinary_directory(&self.path).map_err(unavailable)?;
        match (self.target.identity(), current) {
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

    fn publish(&self, stage: &CloneScratch, cancel: &CancelFlag) -> Result<Option<PathBuf>> {
        let parent = self.verified_parent()?;
        let name = self.path.file_name().expect("destination has a name");
        match &self.target {
            Destination::Empty(initial) => self.publish_inside(stage, initial).map(|()| None),
            Destination::NeedsConfirmation(_) => Err(not_empty(Path::new(&self.requested))),
            Destination::Replace(contents) => {
                self.publish_replacement(stage, &parent, name, contents, cancel)
            }
            Destination::Missing => {
                rename_without_replacing(&stage.root, OsStr::new(CHECKOUT_DIR), &parent, name)
                    .map(|()| None)
                    .map_err(|error| {
                        if error.kind() == io::ErrorKind::AlreadyExists {
                            not_empty(Path::new(&self.requested))
                        } else {
                            unavailable(error)
                        }
                    })
            }
        }
    }

    fn staging_parent(&self) -> &Path {
        if self.target.identity().is_some() {
            // Inherit the selected directory's ACLs while keeping libgit2's
            // cleanup confined to a private child.
            &self.path
        } else {
            self.path.parent().expect("destination has a parent")
        }
    }

    fn publish_replacement(
        &self,
        stage: &CloneScratch,
        parent: &PublishDirectory,
        name: &OsStr,
        contents: &ExistingContents,
        cancel: &CancelFlag,
    ) -> Result<Option<PathBuf>> {
        let target = parent.open_child(name)?;
        if target.identity()? != contents.identity {
            return Err(unavailable("The destination directory changed"));
        }
        let stage_name = stage
            .directory
            .path()
            .file_name()
            .expect("scratch has a name");
        if target.snapshot(Some(stage_name))? != contents.entries {
            return Err(unavailable(
                "The contents of the destination directory changed",
            ));
        }
        let source = stage.root.open_child(OsStr::new(CHECKOUT_DIR))?;
        let mut checkout = source.snapshot(None)?;
        checkout.sort_by_key(|entry| entry.name == ".git");
        let git_entry = checkout
            .last()
            .filter(|entry| entry.name == ".git")
            .ok_or_else(|| unavailable("The staged clone has no Git directory"))?;
        let saved_name = OsStr::new(PREVIOUS_DIR);
        stage
            .root
            .as_dir()
            .and_then(|root| root.create_dir(saved_name))
            .map_err(unavailable)?;
        let saved = stage.root.open_child_with_share(saved_name, true)?;
        let saved_identity = saved.identity()?;
        let mut archive_name = OsString::from("gitwave-previous-");
        archive_name.push(stage_name);
        check_cancel(cancel)?;

        // The old entries remain recoverable while publishing into the same
        // directory. Keep them in Git's metadata so they cannot be staged.
        stage.preserve_scratch.set(true);
        let mut displaced = Vec::new();
        let mut installed = Vec::new();
        let published = (|| {
            move_entries(&target, &saved, &contents.entries, &mut displaced)?;
            if !target.snapshot(Some(stage_name))?.is_empty() {
                return Err(unavailable(
                    "The contents of the destination directory changed",
                ));
            }
            move_entries(&source, &target, &checkout, &mut installed)?;
            self.verify_identity()?;
            git_entry.verify(&target)?;
            let git = target.open_child(&git_entry.name)?;
            if stage
                .root
                .open_child_with_share(saved_name, true)?
                .identity()?
                != saved_identity
            {
                return Err(unavailable(
                    "The directory holding the previous files changed",
                ));
            }
            rename_without_replacing(&stage.root, saved_name, &git, &archive_name)
                .map_err(unavailable)
        })();
        if let Err(error) = published {
            let had_published = !installed.is_empty();
            let withdraw_error = restore_entries(&target, &source, installed);
            let restore_error = restore_entries(&saved, &target, displaced);
            if let Some(error) = withdraw_error.or(restore_error) {
                return Err(recovery(stage, error));
            }
            // An external process may have edited a checked-out file while
            // it was visible. Keep the withdrawn checkout for recovery.
            if had_published {
                return Err(recovery(stage, error));
            }
            stage.preserve_scratch.set(false);
            return Err(error);
        }

        stage.preserve_scratch.set(false);
        Ok(Some(self.path.join(".git").join(archive_name)))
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
            use rustix::fs::{Mode, OFlags, open};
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

    fn snapshot(&self, exclude: Option<&OsStr>) -> Result<Vec<CloneEntry>> {
        let mut entries = Vec::new();
        for entry in self
            .as_dir()
            .and_then(|directory| directory.entries())
            .map_err(unavailable)?
        {
            let name = entry.map_err(unavailable)?.file_name();
            if Some(name.as_os_str()) != exclude {
                let identity = self.entry_identity(&name)?;
                entries.push(CloneEntry { name, identity });
            }
        }
        entries.sort_unstable_by(|left, right| left.name.cmp(&right.name));
        Ok(entries)
    }

    #[cfg(unix)]
    fn entry_identity(&self, name: &OsStr) -> Result<(u128, u128)> {
        use rustix::fs::{AtFlags, statat};
        let stat = statat(&self.file, name, AtFlags::SYMLINK_NOFOLLOW).map_err(unavailable)?;
        Ok((stat.st_dev as u128, stat.st_ino as u128))
    }

    #[cfg(windows)]
    fn entry_identity(&self, name: &OsStr) -> Result<(u128, u128)> {
        use std::{
            mem::MaybeUninit,
            os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
        };
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,
            FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdInfo,
            GetFileInformationByHandleEx,
        };
        let file = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.path.join(name))
            .map_err(unavailable)?;
        let mut info = MaybeUninit::<FILE_ID_INFO>::uninit();
        // The file and output buffer remain live for the call, and its
        // success result guarantees that it initialized the entire record.
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                info.as_mut_ptr().cast(),
                std::mem::size_of::<FILE_ID_INFO>() as u32,
            )
        } == 0
        {
            return Err(unavailable(io::Error::last_os_error()));
        }
        let info = unsafe { info.assume_init() };
        Ok((
            u128::from(info.VolumeSerialNumber),
            u128::from_ne_bytes(info.FileId.Identifier),
        ))
    }

    #[cfg(not(any(unix, windows)))]
    fn entry_identity(&self, _: &OsStr) -> Result<(u128, u128)> {
        Err(unavailable(io::ErrorKind::Unsupported.to_string()))
    }

    fn open_child(&self, name: &OsStr) -> Result<Self> {
        self.open_child_with_share(name, false)
    }

    #[cfg(unix)]
    fn open_child_with_share(&self, name: &OsStr, _: bool) -> Result<Self> {
        use rustix::fs::{Mode, OFlags, openat};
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
    fn open_child_with_share(&self, name: &OsStr, share_delete: bool) -> Result<Self> {
        Self::open_with_share(&self.path.join(name), share_delete)
    }

    #[cfg(not(any(unix, windows)))]
    fn open_child_with_share(&self, _: &OsStr, _: bool) -> Result<Self> {
        Err(unavailable(io::ErrorKind::Unsupported.to_string()))
    }
}

fn move_entries<'a>(
    from: &PublishDirectory,
    to: &PublishDirectory,
    entries: &'a [CloneEntry],
    moved: &mut Vec<&'a CloneEntry>,
) -> Result<()> {
    for entry in entries {
        entry.verify(from)?;
        rename_without_replacing(from, &entry.name, to, &entry.name).map_err(unavailable)?;
        moved.push(entry);
        entry.verify(to)?;
    }
    Ok(())
}

fn restore_entries(
    from: &PublishDirectory,
    to: &PublishDirectory,
    entries: Vec<&CloneEntry>,
) -> Option<AppError> {
    let mut failure = None;
    for entry in entries.into_iter().rev() {
        let restored = entry.verify(from).and_then(|()| {
            rename_without_replacing(from, &entry.name, to, &entry.name).map_err(unavailable)?;
            entry.verify(to)
        });
        if let Err(error) = restored {
            failure = Some(error);
        }
    }
    failure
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
    use rustix::fs::{RenameFlags, renameat_with};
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

fn recovery(stage: &CloneScratch, error: impl std::fmt::Display) -> AppError {
    let backup = stage.directory.path();
    AppError::protocol_with(
        CLONE_DEST_RECOVERY,
        format!(
            "clone replacement failed: {error}. Recovery directory: {}",
            backup.display()
        ),
        &[
            ("path", backup.display().to_string()),
            ("error", error.to_string()),
        ],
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
        .map(|_| ())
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
            destination
                .publish(&staging, &CancelFlag::default())
                .unwrap_err()
                .code(),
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

        destination
            .publish(&staging, &CancelFlag::default())
            .unwrap();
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

        assert!(
            destination
                .publish(&staging, &CancelFlag::default())
                .is_err()
        );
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
        assert!(
            refused
                .to_string()
                .contains("destination directory changed")
        );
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
        assert!(
            refused
                .to_string()
                .contains("destination directory changed")
        );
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

    #[test]
    fn only_a_confirmed_clone_can_replace_the_original_nonempty_directory() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        fs::create_dir(&target).unwrap();
        let identity = Handle::from_path(&target).unwrap();
        let sentinel = target.join("existing");
        fs::write(&sentinel, b"original").unwrap();
        let plan = prepare(&target);
        let source = root.path().join("source");
        git2::Repository::init(&source).unwrap();

        assert!(plan.needs_replacement_confirmation());
        assert_eq!(
            clone_with_plan(&source, &plan).unwrap_err().code(),
            CLONE_DEST_NOT_EMPTY
        );
        assert_eq!(fs::read(&sentinel).unwrap(), b"original");
        let plan = plan.confirm_replacement();
        assert!(clone_with_plan(&root.path().join("missing-source"), &plan).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"original");
        clone_with_plan(&source, &plan).unwrap();

        assert!(!sentinel.exists());
        assert_eq!(Handle::from_path(&target).unwrap(), identity);
        let archive = fs::read_dir(target.join(".git"))
            .unwrap()
            .map(|entry| entry.unwrap())
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("gitwave-previous-")
            })
            .expect("previous contents are kept outside the worktree");
        assert_eq!(
            fs::read(archive.path().join("existing")).unwrap(),
            b"original"
        );
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    }

    #[test]
    fn a_confirmed_replacement_cannot_publish_into_a_different_directory() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("existing"), b"original").unwrap();
        let plan = prepare(&target).confirm_replacement();
        plan.verify_before_transfer().unwrap();
        let stage = CloneScratch::create(root.path()).unwrap();
        fs::create_dir(stage.checkout_path()).unwrap();

        let original = root.path().join("original");
        fs::rename(&target, &original).unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(target.join("existing"), b"replacement").unwrap();

        assert_eq!(
            plan.publish(&stage, &CancelFlag::default())
                .unwrap_err()
                .code(),
            CLONE_DEST_UNAVAILABLE
        );
        assert_eq!(fs::read(original.join("existing")).unwrap(), b"original");
        assert_eq!(fs::read(target.join("existing")).unwrap(), b"replacement");
        assert!(stage.checkout_path().is_dir());
    }

    #[test]
    fn a_confirmed_replacement_preserves_a_concurrent_addition() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("existing"), b"original").unwrap();
        let plan = prepare(&target).confirm_replacement();
        plan.verify_before_transfer().unwrap();
        let stage = CloneScratch::create(plan.staging_parent()).unwrap();
        fs::create_dir(stage.checkout_path()).unwrap();
        fs::write(target.join("new-file"), b"unapproved").unwrap();

        assert_eq!(
            plan.publish(&stage, &CancelFlag::default())
                .unwrap_err()
                .code(),
            CLONE_DEST_UNAVAILABLE
        );
        assert_eq!(fs::read(target.join("existing")).unwrap(), b"original");
        assert_eq!(fs::read(target.join("new-file")).unwrap(), b"unapproved");
    }

    #[test]
    fn a_confirmed_replacement_preserves_a_same_name_file_with_a_new_identity() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("chosen");
        fs::create_dir(&target).unwrap();
        let existing = target.join("existing");
        fs::write(&existing, b"original").unwrap();
        let plan = prepare(&target).confirm_replacement();
        plan.verify_before_transfer().unwrap();
        let stage = CloneScratch::create(plan.staging_parent()).unwrap();
        fs::create_dir(stage.checkout_path()).unwrap();
        fs::rename(&existing, root.path().join("original")).unwrap();
        fs::write(&existing, b"external replacement").unwrap();

        assert_eq!(
            plan.publish(&stage, &CancelFlag::default())
                .unwrap_err()
                .code(),
            CLONE_DEST_UNAVAILABLE
        );
        assert_eq!(fs::read(&existing).unwrap(), b"external replacement");
        assert_eq!(fs::read(root.path().join("original")).unwrap(), b"original");
    }

    #[test]
    fn an_interrupted_install_withdraws_its_entries_before_restoring_the_originals() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        let saved = root.path().join("previous");
        let target = root.path().join("chosen");
        for dir in [&source, &saved, &target] {
            fs::create_dir(dir).unwrap();
        }
        fs::write(source.join("a-overlap"), b"checkout").unwrap();
        fs::write(source.join("b-conflict"), b"checkout").unwrap();
        fs::write(saved.join("a-overlap"), b"original").unwrap();
        fs::write(target.join("b-conflict"), b"external").unwrap();

        let checkout = PublishDirectory::open(&source).unwrap();
        let destination = PublishDirectory::open(&target).unwrap();
        let previous = PublishDirectory::open(&saved).unwrap();
        let new_entries = checkout.snapshot(None).unwrap();
        let old_entries = previous.snapshot(None).unwrap();
        let mut installed = Vec::new();
        assert!(move_entries(&checkout, &destination, &new_entries, &mut installed).is_err());
        assert_eq!(installed.len(), 1);
        assert!(restore_entries(&destination, &checkout, installed).is_none());
        assert!(restore_entries(&previous, &destination, old_entries.iter().collect()).is_none());
        assert_eq!(fs::read(target.join("a-overlap")).unwrap(), b"original");
        assert_eq!(fs::read(target.join("b-conflict")).unwrap(), b"external");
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
        plan.publish(&stage, &CancelFlag::default()).unwrap();
        drop(stage);
        assert!(!relocated.exists());
        assert_eq!(fs::read(target.join("checkout")).unwrap(), b"original");
        assert_eq!(fs::read(replacement.join("checkout")).unwrap(), b"external");
    }
}
