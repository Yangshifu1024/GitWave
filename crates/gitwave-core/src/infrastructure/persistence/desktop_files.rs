//! File guards shared by desktop profiles and workspace transfers.

use std::fs::{self, Metadata};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{ensure, Context as _};

#[cfg(unix)]
type FileIdentity = (u64, u64);
#[cfg(windows)]
type FileIdentity = (u64, [u8; 16]);
#[cfg(not(any(unix, windows)))]
type FileIdentity = same_file::Handle;

/// Keep the database and its sidecars separate from other profile files.
pub fn prepare_private_database(
    database: &Path,
    protected_directory: Option<&Path>,
    protected_databases: &[&Path],
) -> anyhow::Result<()> {
    let directory = database
        .parent()
        .context("Locate private database directory")?;
    ensure!(
        Some(directory) != protected_directory,
        "The private directory refers to another GitWave profile"
    );
    check_private_directory(directory, protected_directory)?;
    fs::create_dir_all(directory)?;
    ensure!(
        directory.symlink_metadata()?.is_dir(),
        "The private database directory must be a regular directory"
    );
    check_private_directory(directory, protected_directory)?;

    let mut private = Vec::new();
    for path in sqlite_files(database) {
        if let Some(handle) = file_identity(&path, false)? {
            private.push(handle);
        }
    }
    if private.is_empty() {
        return Ok(());
    }
    for protected in protected_directory
        .map(|directory| directory.join("state.db"))
        .into_iter()
        .chain(protected_databases.iter().map(|path| path.to_path_buf()))
    {
        for path in protected_sqlite_files(&protected)? {
            if let Some(handle) = file_identity(&path, true)? {
                ensure!(
                    !private.contains(&handle),
                    "A private SQLite file aliases protected data"
                );
            }
        }
    }
    Ok(())
}

pub fn workspace_transfer_filename(name: &str) -> String {
    let safe = name.replace(
        |ch: char| ch.is_control() || r#"<>:"/\|?*"#.contains(ch),
        "_",
    );
    let safe = safe.trim_matches(|ch: char| ch == '.' || ch.is_whitespace());
    let base = if safe.is_empty() { "workspace" } else { safe };
    let prefix = if reserved_windows_name(base) { "_" } else { "" };
    format!("{prefix}{base}.gitwave-workspace.json")
}

fn reserved_windows_name(name: &str) -> bool {
    let token = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        token.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    token
        .strip_prefix("COM")
        .or_else(|| token.strip_prefix("LPT"))
        .is_some_and(|number| {
            matches!(
                number,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

/// A destination inspected before export. Replacements require the inspected
/// file to be present and unchanged when the export is published.
#[derive(Debug)]
pub struct WorkspaceExport {
    source: PathBuf,
    destination: PathBuf,
    protected: Vec<PathBuf>,
    revision: Option<DestinationRevision>,
}

#[derive(Debug, PartialEq, Eq)]
struct DestinationRevision {
    identity: FileIdentity,
    size: u64,
    modified: SystemTime,
}

impl WorkspaceExport {
    pub fn prepare(path: &Path, protected: &[PathBuf]) -> anyhow::Result<Self> {
        if cfg!(windows) {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .context("Choose a file path")?;
            ensure!(
                !name.contains(':') && !reserved_windows_name(name),
                "Choose an ordinary file name"
            );
        }
        let source = std::path::absolute(path)?;
        let (destination, revision) = check_workspace_export_destination(&source, protected)?;
        Ok(Self {
            source,
            destination,
            protected: protected.to_vec(),
            revision,
        })
    }

    pub fn destination(&self) -> &Path {
        &self.destination
    }

    pub fn replaces_file(&self) -> bool {
        self.revision.is_some()
    }

    pub fn publish(&self, payload: &str) -> anyhow::Result<()> {
        let parent = self
            .destination
            .parent()
            .context("Choose a destination directory")?;
        let mut export = tempfile::NamedTempFile::new_in(parent)?;
        export.write_all(payload.as_bytes())?;
        export.as_file().sync_all()?;
        let (destination, revision) =
            check_workspace_export_destination(&self.source, &self.protected)?;
        ensure!(
            destination == self.destination && revision == self.revision,
            "The export destination changed. Review the path and try again."
        );
        if self.replaces_file() {
            export.persist(destination)?;
        } else {
            export.persist_noclobber(destination)?;
        }
        Ok(())
    }
}

fn check_workspace_export_destination(
    path: &Path,
    databases: &[PathBuf],
) -> anyhow::Result<(PathBuf, Option<DestinationRevision>)> {
    let destination = with_canonical_parent(path)?;
    let output_directory = destination
        .parent()
        .context("Choose a destination directory")?;
    let output_name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let revision = if let Some((identity, metadata)) = file_metadata(&destination, false)? {
        ensure!(
            !metadata.permissions().readonly(),
            "The export file is read-only"
        );
        Some(DestinationRevision {
            identity,
            size: metadata.len(),
            modified: metadata.modified()?,
        })
    } else {
        None
    };
    for database in databases {
        for protected in protected_sqlite_files(database)? {
            let name = match with_canonical_parent(&protected) {
                Ok(name) => name,
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|error| error.kind() == ErrorKind::NotFound) =>
                {
                    continue;
                }
                Err(error) => return Err(error),
            };
            let protected_name = name.file_name().unwrap_or_default().to_string_lossy();
            let protected_directory = name.parent().context("Locate protected data directory")?;
            let reserved = protected_name.eq_ignore_ascii_case(&output_name)
                && (protected_directory == output_directory
                    || same_file::is_same_file(protected_directory, output_directory)?);
            ensure!(!reserved, "The export path is reserved for GitWave data");
            if let Some(revision) = &revision {
                ensure!(
                    file_identity(&name, true)?.as_ref() != Some(&revision.identity),
                    "The export path refers to a GitWave database or SQLite sidecar"
                );
            }
        }
    }
    Ok((destination, revision))
}

fn with_canonical_parent(path: &Path) -> anyhow::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let file = absolute.file_name().context("Choose a file path")?;
    let parent = absolute
        .parent()
        .context("Choose a destination directory")?;
    Ok(parent.canonicalize()?.join(file))
}

fn check_private_directory(directory: &Path, protected: Option<&Path>) -> anyhow::Result<()> {
    let Some(protected) = protected else {
        return Ok(());
    };
    let protected = match protected.canonicalize() {
        Ok(protected) => protected,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for ancestor in directory.ancestors() {
        match ancestor.canonicalize() {
            Ok(existing) => {
                ensure!(
                    !existing.starts_with(&protected)
                        && !same_file::is_same_file(&existing, &protected)?,
                    "The private directory refers to another GitWave profile"
                );
                break;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn sqlite_files(database: &Path) -> [PathBuf; 4] {
    ["", "-wal", "-shm", "-journal"].map(|suffix| {
        let mut path = database.as_os_str().to_os_string();
        path.push(suffix);
        PathBuf::from(path)
    })
}

fn protected_sqlite_files(database: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut names = sqlite_files(database).to_vec();
    match database.canonicalize() {
        Ok(path) if path != database => names.extend(sqlite_files(&path)),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(names)
}

fn file_identity(path: &Path, follow_links: bool) -> anyhow::Result<Option<FileIdentity>> {
    Ok(file_metadata(path, follow_links)?.map(|(identity, _)| identity))
}

fn file_metadata(
    path: &Path,
    follow_links: bool,
) -> anyhow::Result<Option<(FileIdentity, Metadata)>> {
    let metadata = if follow_links {
        path.metadata()
    } else {
        path.symlink_metadata()
    };
    let metadata = match metadata {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        metadata.is_file(),
        "{} must be a regular file",
        path.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Closing another descriptor for a live SQLite file can release its fcntl locks.
        Ok(Some(((metadata.dev(), metadata.ino()), metadata)))
    }
    #[cfg(windows)]
    match windows_file_id(path, follow_links) {
        Ok(identity) => Ok(Some((identity, metadata))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
    #[cfg(not(any(unix, windows)))]
    match same_file::Handle::from_path(path) {
        Ok(handle) => Ok(Some((handle, metadata))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[cfg(windows)]
fn windows_file_id(path: &Path, follow_links: bool) -> std::io::Result<FileIdentity> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,
        FILE_READ_ATTRIBUTES,
    };

    // A destination must have no open handles when MoveFileExW replaces it.
    let mut options = fs::OpenOptions::new();
    options.access_mode(FILE_READ_ATTRIBUTES);
    if !follow_links {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let mut info = FILE_ID_INFO::default();
    let mut legacy = BY_HANDLE_FILE_INFORMATION::default();
    // Both output pointers refer to correctly sized, writable structures, and
    // the file handle stays open through the calls.
    unsafe {
        if GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        ) != 0
        {
            return Ok((info.VolumeSerialNumber, info.FileId.Identifier));
        }
        if GetFileInformationByHandle(file.as_raw_handle(), &mut legacy) == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    let index = (u128::from(legacy.nFileIndexHigh) << 32) | u128::from(legacy.nFileIndexLow);
    Ok((u64::from(legacy.dwVolumeSerialNumber), index.to_le_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_rechecks_new_and_reviewed_destinations() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("workspace.json");

        let vacant = WorkspaceExport::prepare(&file, &[]).unwrap();
        assert!(!vacant.replaces_file());
        fs::write(&file, "created after inspection").unwrap();
        assert!(vacant.publish("transfer").is_err());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "created after inspection"
        );

        let existing = WorkspaceExport::prepare(&file, &[]).unwrap();
        assert!(existing.replaces_file());
        fs::write(&file, "edited later").unwrap();
        assert!(existing.publish("transfer").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "edited later");

        WorkspaceExport::prepare(&file, &[])
            .unwrap()
            .publish("reviewed transfer")
            .unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "reviewed transfer");
    }
}
