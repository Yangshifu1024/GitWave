//! Allowlisted WebView preferences for the GPUI preview.
//!
//! The old app writes `webview-preferences.json` beside the preview layout
//! database. The preview imports only these keys, and only when it does not
//! already have a value.

use crate::domain::{
    error::AppError,
    error_codes::usecases::{PREFERENCES_EXPORT_PROTECTED, PREFERENCES_EXPORT_WRITE_FAILED},
};
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const WORKSPACE: &str = "gitwave.lastActiveWorkspaceId";
const REPOSITORY: &str = "gitwave.lastActiveRepoId";
const TERMINAL: &str = "gitwave.externalTool.terminal";
const EDITOR: &str = "gitwave.externalTool.editor";
const SPLITS: [&str; 5] = [
    "history-details",
    "history-files",
    "navigator",
    "changes-files",
    "changes-editor",
];
const APPEARANCE: [&str; 13] = [
    "gitwave-theme",
    "gitwave.language",
    "gitwave.aiLanguage",
    "gitwave-font-sans",
    "gitwave-font-mono",
    "gitwave-font-sans-size",
    "gitwave-font-mono-size",
    "gitwave-auto-refresh",
    "gitwave-auto-refresh-interval",
    "gitwave-palette",
    "gitwave-auto-update",
    "gitwave.palette-shortcut",
    "gitwave.workingCopy.ratio",
];

pub fn is_migration_key(key: &str) -> bool {
    matches!(key, WORKSPACE | REPOSITORY | TERMINAL | EDITOR)
        || key
            .strip_prefix("gitwave.split.")
            .is_some_and(|name| SPLITS.contains(&name))
        || APPEARANCE.contains(&key)
}

/// Keep allowlisted, non-empty values. A repository id without a workspace is omitted.
pub fn migration_document<I, K, V>(entries: I) -> Map<String, Value>
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    let mut kept = BTreeMap::new();
    for (key, value) in entries {
        let key = key.as_ref();
        if !is_migration_key(key) {
            continue;
        }
        let value = value.as_ref().trim();
        if value.is_empty() {
            continue;
        }
        kept.insert(key.to_owned(), value.to_owned());
    }
    if !kept.contains_key(WORKSPACE) {
        kept.remove(REPOSITORY);
    }
    kept.into_iter()
        .map(|(key, value)| (key, Value::String(value)))
        .collect()
}

pub fn preview_export_path() -> Result<PathBuf, AppError> {
    let config = dirs::config_local_dir().ok_or_else(|| {
        AppError::unknown(
            PREFERENCES_EXPORT_WRITE_FAILED,
            "Locate the preview preference directory",
        )
    })?;
    Ok(config
        .join("GitWave-GPUI-Preview")
        .join("webview-preferences.json"))
}

pub fn stable_data_directory() -> Result<PathBuf, AppError> {
    let data = dirs::data_dir().ok_or_else(|| {
        AppError::unknown(
            PREFERENCES_EXPORT_WRITE_FAILED,
            "Locate stable GitWave data",
        )
    })?;
    Ok(data.join("GitWave"))
}

pub fn export_for_preview<I, K, V>(entries: I) -> Result<PathBuf, AppError>
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    write_migration_document(&preview_export_path()?, &stable_data_directory()?, entries)
}

pub fn write_migration_document<I, K, V>(
    destination: &Path,
    stable_directory: &Path,
    entries: I,
) -> Result<PathBuf, AppError>
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    reject_protected_destination(destination, stable_directory)?;
    let (parent, filename) = destination
        .parent()
        .zip(destination.file_name())
        .ok_or_else(|| {
            AppError::unknown(
                PREFERENCES_EXPORT_WRITE_FAILED,
                "The preference export has no directory or filename",
            )
        })?;
    fs::create_dir_all(parent).map_err(write_error)?;
    let parent = parent.canonicalize().map_err(write_error)?;
    let publication = parent.join(filename);
    reject_protected_destination(&publication, stable_directory)?;
    let mut temporary = NamedTempFile::new_in(parent).map_err(write_error)?;
    serde_json::to_writer_pretty(temporary.as_file_mut(), &migration_document(entries))
        .map_err(write_error)?;
    reject_protected_destination(&publication, stable_directory)?;
    temporary.persist(publication).map_err(write_error)?;
    Ok(destination.to_path_buf())
}

fn reject_protected_destination(
    destination: &Path,
    stable_directory: &Path,
) -> Result<(), AppError> {
    if destination
        .parent()
        .is_some_and(|parent| path_is_inside(parent, stable_directory))
    {
        return Err(protected(
            "The preference export would be written inside stable GitWave data",
        ));
    }
    if destination
        .symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_symlink())
    {
        return Err(protected("The preference export path is a link"));
    }
    let stable_database = stable_directory.join("state.db");
    if same_file(destination, &stable_database) {
        return Err(protected(
            "The preference export path is the stable database",
        ));
    }
    Ok(())
}

fn path_is_inside(path: &Path, root: &Path) -> bool {
    let Some(existing) = existing_ancestor(path) else {
        return false;
    };
    let Ok(existing) = existing.canonicalize() else {
        return false;
    };
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    existing == root || existing.starts_with(&root)
}

fn existing_ancestor(path: &Path) -> Option<&Path> {
    let mut cursor = path;
    loop {
        if cursor.exists() {
            return Some(cursor);
        }
        cursor = cursor.parent()?;
    }
}

#[cfg(unix)]
fn same_file(left: &Path, right: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    // Opening and closing a separate descriptor can drop SQLite's process locks.
    let (Ok(left), Ok(right)) = (fs::metadata(left), fs::metadata(right)) else {
        return false;
    };
    (left.dev(), left.ino()) == (right.dev(), right.ino())
}

#[cfg(not(unix))]
fn same_file(left: &Path, right: &Path) -> bool {
    same_file::is_same_file(left, right).unwrap_or(false)
}

fn protected(message: &str) -> AppError {
    AppError::unknown(PREFERENCES_EXPORT_PROTECTED, message)
}

fn write_error(error: impl ToString) -> AppError {
    AppError::unknown(PREFERENCES_EXPORT_WRITE_FAILED, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_document_keeps_only_filled_allowlisted_values() {
        let document = migration_document([
            (WORKSPACE, " replay "),
            (REPOSITORY, "atlas"),
            (TERMINAL, "gnome-terminal"),
            (EDITOR, " "),
            ("gitwave.split.history-details", "42"),
            ("gitwave.split.not-a-pane", "10"),
            ("gitwave-theme", " dark "),
            ("gitwave.aiLanguage", "zh"),
            ("gitwave.not-a-preference", "kept-out"),
        ]);
        assert_eq!(document[WORKSPACE], "replay");
        assert_eq!(document[REPOSITORY], "atlas");
        assert_eq!(document[TERMINAL], "gnome-terminal");
        assert_eq!(document["gitwave.split.history-details"], "42");
        assert_eq!(document["gitwave-theme"], "dark");
        assert_eq!(document["gitwave.aiLanguage"], "zh");
        assert!(!document.contains_key(EDITOR));
        assert!(!document.contains_key("gitwave.split.not-a-pane"));
        assert!(!document.contains_key("gitwave.not-a-preference"));
    }

    #[test]
    fn a_repository_without_a_workspace_is_left_out() {
        let document = migration_document([(REPOSITORY, "atlas")]);
        assert!(document.is_empty());
    }

    #[test]
    fn the_export_replaces_its_file_and_leaves_stable_data_alone() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("GitWave");
        fs::create_dir(&stable).unwrap();
        let state = stable.join("state.db");
        fs::write(&state, b"stable-bytes").unwrap();
        let preview = root.path().join("preview");
        fs::create_dir(&preview).unwrap();
        let old_staging_path = preview.join(".webview-preferences.json.tmp");
        fs::hard_link(&state, &old_staging_path).unwrap();
        let destination = preview.join("webview-preferences.json");
        write_migration_document(
            &destination,
            &stable,
            [
                (WORKSPACE, "replay"),
                (REPOSITORY, "atlas"),
                ("gitwave-theme", "dark"),
            ],
        )
        .unwrap();
        write_migration_document(&destination, &stable, [(WORKSPACE, "current")]).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(&destination).unwrap()).unwrap();
        assert_eq!(saved[WORKSPACE], "current");
        assert!(saved.get(REPOSITORY).is_none());
        assert_eq!(fs::read(&state).unwrap(), b"stable-bytes");
        assert_eq!(fs::read(&old_staging_path).unwrap(), b"stable-bytes");
    }

    #[test]
    fn the_export_refuses_a_path_inside_stable_data_or_a_link_to_it() {
        let root = tempfile::tempdir().unwrap();
        let stable = root.path().join("GitWave");
        fs::create_dir(&stable).unwrap();
        let state = stable.join("state.db");
        fs::write(&state, b"stable-bytes").unwrap();
        let inside = stable.join("webview-preferences.json");
        assert!(write_migration_document(&inside, &stable, [(WORKSPACE, "replay")]).is_err());
        assert!(!inside.exists());

        let linked = root.path().join("linked.json");
        fs::hard_link(&state, &linked).unwrap();
        assert!(write_migration_document(&linked, &stable, [(WORKSPACE, "replay")]).is_err());
        assert_eq!(fs::read(&state).unwrap(), b"stable-bytes");
        assert_eq!(fs::read(&linked).unwrap(), b"stable-bytes");

        #[cfg(unix)]
        {
            let through = root.path().join("alias");
            std::os::unix::fs::symlink(&stable, &through).unwrap();
            let destination = through.join("webview-preferences.json");
            assert!(
                write_migration_document(&destination, &stable, [(WORKSPACE, "replay")]).is_err()
            );
            assert_eq!(fs::read(&state).unwrap(), b"stable-bytes");
        }
    }
}
