//! Conflict listing / blob sides / resolve / abort for in-progress merges.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use git2::{ObjectType, Repository};

use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::infrastructure::git::worktree_guard::ensure_path_in_workdir;
use crate::infrastructure::process::hidden_command;

fn map_git_err(e: git2::Error) -> AppError {
    AppError::unknown_with(
        codes::git::GIT_ERROR,
        format!("git: {e}"),
        &[("error", e.to_string())],
    )
}

fn filesystem_error(error: io::Error) -> AppError {
    AppError::unknown_with(
        codes::git::FS_ERROR,
        error.to_string(),
        &[("error", error.to_string())],
    )
}

fn stale_conflict() -> AppError {
    let error = "The selected conflict changed. Reopen the file.";
    AppError::protocol_with(codes::git::GIT_ERROR, error, &[("error", error.to_owned())])
}

fn text_conflict_path(workdir: &Path, path: &str) -> Result<PathBuf> {
    ensure_path_in_workdir(workdir, path)?;
    let root = workdir.canonicalize().map_err(filesystem_error)?;
    let full = workdir.join(path);
    for parent in full.ancestors().skip(1) {
        match parent.canonicalize() {
            Ok(resolved) if resolved.starts_with(&root) => return Ok(full),
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(filesystem_error(error)),
        }
    }
    Err(AppError::protocol_with(
        codes::git::PATH_ESCAPES_WORKTREE,
        "path escapes worktree",
        &[("path", path.to_owned())],
    ))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ConflictFile {
    pub path: String,
    pub has_ours: bool,
    pub has_theirs: bool,
    pub has_base: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ConflictSides {
    pub path: String,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    pub base: Option<String>,
    pub working: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextConflict {
    pub sides: ConflictSides,
    stages: [Option<(git2::Oid, u32)>; 3],
}

/// Read a line-editable conflict losslessly, with the exact index stages it represents.
pub fn read_text_conflict(repo: &Repository, path: &str) -> Result<TextConflict> {
    let workdir = repo
        .workdir()
        .ok_or_else(|| AppError::protocol(codes::git::BARE_REPO, "bare repo has no workdir"))?;
    let full = text_conflict_path(workdir, path)?;
    let unsupported = || {
        AppError::protocol_with(
            codes::git::GIT_ERROR,
            "This conflict cannot be edited as plain text.",
            &[(
                "error",
                "This conflict cannot be edited as plain text.".to_owned(),
            )],
        )
    };
    let index = repo.index().map_err(map_git_err)?;
    let relative = Path::new(path);
    let stages = [1, 2, 3].map(|stage| index.get_path(relative, stage));
    if stages.iter().all(Option::is_none) {
        return Err(AppError::protocol_with(
            codes::git::GIT_ERROR,
            "The selected path is no longer conflicted.",
            &[(
                "error",
                "The selected path is no longer conflicted.".to_owned(),
            )],
        ));
    }
    let text = |entry: &Option<git2::IndexEntry>| -> Result<Option<String>> {
        let Some(entry) = entry else { return Ok(None) };
        if !matches!(entry.mode, 0o100644 | 0o100755) {
            return Err(unsupported());
        }
        let blob = repo.find_blob(entry.id).map_err(map_git_err)?;
        if blob.is_binary() {
            return Err(unsupported());
        }
        std::str::from_utf8(blob.content())
            .ok()
            .filter(|value| !value.contains('\0'))
            .map(|value| Some(value.to_owned()))
            .ok_or_else(unsupported)
    };
    let working = match std::fs::symlink_metadata(&full) {
        Ok(info) if info.is_file() => {
            let value = std::fs::read_to_string(&full).map_err(filesystem_error)?;
            if value.contains('\0') {
                return Err(unsupported());
            }
            Some(value)
        }
        Ok(_) => return Err(unsupported()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(filesystem_error(error)),
    };
    Ok(TextConflict {
        sides: ConflictSides {
            path: path.to_owned(),
            base: text(&stages[0])?,
            ours: text(&stages[1])?,
            theirs: text(&stages[2])?,
            working,
        },
        stages: stages.map(|entry| entry.map(|entry| (entry.id, entry.mode))),
    })
}

/// The on-disk Git lock excludes both Git and libgit2 writers while a replacement
/// index is prepared. A failed operation releases only the lock it acquired.
struct IndexLock {
    path: Option<PathBuf>,
    file: Option<File>,
}

impl IndexLock {
    fn acquire(index: &Path) -> io::Result<Self> {
        let mut name = index.as_os_str().to_owned();
        name.push(".lock");
        let path = PathBuf::from(name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(Self {
            path: Some(path),
            file: Some(file),
        })
    }

    fn publish(&mut self, temporary: &Path, index: &Path) -> io::Result<()> {
        let mut file = self.file.take().expect("index lock held");
        io::copy(&mut File::open(temporary)?, &mut file)?;
        file.set_permissions(fs::metadata(index)?.permissions())?;
        file.sync_all()?;
        drop(file);
        fs::rename(self.path.as_ref().expect("index lock path"), index)?;
        self.path = None;
        Ok(())
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        drop(self.file.take());
        if let Some(path) = self.path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn text_file(
    parent: &Path,
    content: &str,
    permissions: Option<fs::Permissions>,
    file_mode: u32,
) -> io::Result<tempfile::NamedTempFile> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    if permissions.is_none() {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(file_mode));
    }
    #[cfg(not(unix))]
    let _ = file_mode;
    let mut file = builder.tempfile_in(parent)?;
    file.write_all(content.as_bytes())?;
    if let Some(permissions) = permissions {
        file.as_file().set_permissions(permissions)?;
    }
    Ok(file)
}

/// Apply an exact preview to both the working file and the index. Build the
/// Git index with normal filters and restore the previous file if staging fails.
pub fn resolve_text_conflict(
    repo: &Repository,
    source: &TextConflict,
    content: &str,
) -> Result<()> {
    let path = source.sides.path.as_str();
    let workdir = repo
        .workdir()
        .ok_or_else(|| AppError::protocol(codes::git::BARE_REPO, "bare repo has no workdir"))?;
    let full = text_conflict_path(workdir, path)?;
    let mut index = repo.index().map_err(map_git_err)?;
    let index_path = index.path().map(Path::to_owned).ok_or_else(|| {
        AppError::protocol(codes::git::GIT_ERROR, "repository has no on-disk index")
    })?;
    let mut lock = IndexLock::acquire(&index_path).map_err(filesystem_error)?;
    index.read(true).map_err(map_git_err)?;
    if &read_text_conflict(repo, path)? != source {
        return Err(stale_conflict());
    }
    let parent = full.parent().expect("contained path has parent");
    fs::create_dir_all(parent).map_err(filesystem_error)?;
    let permissions = fs::metadata(&full).ok().map(|info| info.permissions());
    let before = source.sides.working.as_deref();
    let file_mode = source.stages[1]
        .or(source.stages[2])
        .or(source.stages[0])
        .map_or(0o666, |(_, mode)| 0o666 | (mode & 0o111));
    let backup = before
        .map(|bytes| text_file(parent, bytes, permissions.clone(), file_mode))
        .transpose()
        .map_err(filesystem_error)?;
    let replacement =
        text_file(parent, content, permissions.clone(), file_mode).map_err(filesystem_error)?;

    let temporary = tempfile::tempdir_in(repo.path()).map_err(filesystem_error)?;
    let temporary_index = temporary.path().join("index");
    fs::copy(&index_path, &temporary_index).map_err(filesystem_error)?;
    let staging_repo = Repository::open(workdir).map_err(map_git_err)?;
    let mut staging = git2::Index::open(&temporary_index).map_err(map_git_err)?;
    staging_repo.set_index(&mut staging).map_err(map_git_err)?;

    if &read_text_conflict(repo, path)? != source
        || fs::metadata(&full).ok().map(|info| info.permissions()) != permissions
    {
        return Err(stale_conflict());
    }
    drop(
        replacement
            .persist(&full)
            .map_err(|error| filesystem_error(error.error))?,
    );
    let has_resolution = || {
        fs::symlink_metadata(&full).is_ok_and(|metadata| metadata.is_file())
            && fs::read(&full).is_ok_and(|value| value == content.as_bytes())
    };
    let result = (|| {
        if !has_resolution() {
            return Err(stale_conflict());
        }
        let relative = Path::new(path);
        staging.conflict_remove(relative).map_err(map_git_err)?;
        staging.add_path(relative).map_err(map_git_err)?;
        staging.write().map_err(map_git_err)?;
        if !has_resolution() {
            return Err(stale_conflict());
        }
        lock.publish(&temporary_index, &index_path)
            .map_err(filesystem_error)
    })();
    if result.is_err() && has_resolution() {
        if let Some(backup) = backup {
            drop(
                backup
                    .persist(&full)
                    .map_err(|error| filesystem_error(error.error))?,
            );
        } else {
            fs::remove_file(&full).map_err(filesystem_error)?;
        }
    }
    result
}

pub fn list_conflicts(repo: &Repository) -> Result<Vec<ConflictFile>> {
    let index = repo.index().map_err(map_git_err)?;
    let mut out = Vec::new();
    for c in index.conflicts().map_err(map_git_err)? {
        let ic = c.map_err(map_git_err)?;
        let path = ic
            .our
            .as_ref()
            .or(ic.their.as_ref())
            .or(ic.ancestor.as_ref())
            .map(|e| String::from_utf8_lossy(&e.path).into_owned())
            .unwrap_or_default();
        if path.is_empty() {
            continue;
        }
        out.push(ConflictFile {
            path,
            has_ours: ic.our.is_some(),
            has_theirs: ic.their.is_some(),
            has_base: ic.ancestor.is_some(),
        });
    }
    Ok(out)
}

fn blob_text(repo: &Repository, id: git2::Oid) -> Result<Option<String>> {
    let blob = repo.find_blob(id).map_err(map_git_err)?;
    if blob.is_binary() {
        return Ok(Some(String::from_utf8_lossy(blob.content()).into_owned()));
    }
    Ok(Some(String::from_utf8_lossy(blob.content()).into_owned()))
}

pub fn get_conflict_sides(repo: &Repository, path: &str) -> Result<ConflictSides> {
    let index = repo.index().map_err(map_git_err)?;
    let mut ours = None;
    let mut theirs = None;
    let mut base = None;
    for c in index.conflicts().map_err(map_git_err)? {
        let ic = c.map_err(map_git_err)?;
        let p = ic
            .our
            .as_ref()
            .or(ic.their.as_ref())
            .or(ic.ancestor.as_ref())
            .map(|e| String::from_utf8_lossy(&e.path).into_owned())
            .unwrap_or_default();
        if p != path {
            continue;
        }
        if let Some(e) = ic.our {
            ours = blob_text(repo, e.id)?;
        }
        if let Some(e) = ic.their {
            theirs = blob_text(repo, e.id)?;
        }
        if let Some(e) = ic.ancestor {
            base = blob_text(repo, e.id)?;
        }
        break;
    }

    let working = repo.workdir().and_then(|wd| {
        let full = wd.join(path);
        std::fs::read_to_string(full).ok()
    });

    Ok(ConflictSides {
        path: path.to_string(),
        ours,
        theirs,
        base,
        working,
    })
}

/// Write resolved content to the worktree and stage the path (clears conflict).
pub fn resolve_conflict(repo: &Repository, path: &str, content: &str) -> Result<()> {
    let wd = repo
        .workdir()
        .ok_or_else(|| AppError::protocol(codes::git::BARE_REPO, "bare repo has no workdir"))?;
    // `create_dir_all` + `write` below would otherwise follow `..` / absolute
    // paths anywhere on disk.
    ensure_path_in_workdir(wd, path)?;
    let full = wd.join(path);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            AppError::unknown_with(
                codes::git::FS_ERROR,
                format!("mkdir: {e}"),
                &[("error", e.to_string())],
            )
        })?;
    }
    std::fs::write(&full, content).map_err(|e| {
        AppError::unknown_with(
            codes::git::FS_ERROR,
            format!("write: {e}"),
            &[("error", e.to_string())],
        )
    })?;

    let mut index = repo.index().map_err(map_git_err)?;
    let _ = index.conflict_remove(Path::new(path));
    index.add_path(Path::new(path)).map_err(map_git_err)?;
    index.write().map_err(map_git_err)?;
    Ok(())
}

pub fn abort_merge(repo: &Repository) -> Result<()> {
    // Reset index + worktree to HEAD; clear merge state files.
    let head = repo.head().map_err(map_git_err)?;
    let obj = head.peel(ObjectType::Commit).map_err(map_git_err)?;
    repo.reset(&obj, git2::ResetType::Hard, None)
        .map_err(map_git_err)?;
    let _ = std::fs::remove_file(repo.path().join("MERGE_HEAD"));
    let _ = std::fs::remove_file(repo.path().join("MERGE_MSG"));
    let _ = std::fs::remove_file(repo.path().join("MERGE_MODE"));
    let _ = std::fs::remove_file(repo.path().join("MERGE_RR"));
    let _ = std::fs::remove_file(repo.path().join("SQUASH_MSG"));
    let _ = std::fs::remove_file(repo.path().join("ORIG_HEAD"));
    Ok(())
}

/// Abort using Git's merge reset semantics so unrelated local edits survive.
pub fn abort_merge_preserving_worktree(repo: &Repository) -> Result<()> {
    let workdir = repo
        .workdir()
        .ok_or_else(|| AppError::protocol(codes::git::BARE_REPO, "bare repo has no workdir"))?;
    let output = hidden_command("git")
        .arg("--git-dir")
        .arg(repo.path())
        .arg("--work-tree")
        .arg(workdir)
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .args(["merge", "--abort"])
        .current_dir(workdir)
        .output()
        .map_err(filesystem_error)?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(AppError::protocol_with(
            codes::git::GIT_ERROR,
            "git merge --abort failed",
            &[("error", error)],
        ));
    }
    Ok(())
}

pub fn is_merge_in_progress(repo: &Repository) -> bool {
    repo.path().join("MERGE_HEAD").exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::git::merge::merge_branch;
    use crate::infrastructure::git::test_helpers::build_linear_repo;
    use git2::Signature;
    use std::fs;

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }

    #[cfg(unix)]
    fn executable(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn conflict_list_resolve_and_abort() {
        let (path, repo) = build_linear_repo(2);
        let sig = Signature::now("Test", "test@local").unwrap();
        let base = repo.head().unwrap().peel_to_commit().unwrap().id();

        // Branch feature from base.
        {
            let c = repo.find_commit(base).unwrap();
            repo.branch("feature", &c, true).unwrap();
        }
        repo.set_head("refs/heads/feature").unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::default().force()))
            .unwrap();
        fs::write(repo.workdir().unwrap().join("file0.txt"), "feature\n").unwrap();
        #[cfg(unix)]
        executable(&repo.workdir().unwrap().join("file0.txt"));
        {
            let mut index = repo.index().unwrap();
            index.add_path(std::path::Path::new("file0.txt")).unwrap();
            let tree = index.write_tree().unwrap();
            let tree = repo.find_tree(tree).unwrap();
            let parent = repo.find_commit(base).unwrap();
            repo.commit(Some("HEAD"), &sig, &sig, "feature edit", &tree, &[&parent])
                .unwrap();
        }

        // Diverging edit on main.
        repo.set_head("refs/heads/main").unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::default().force()))
            .unwrap();
        fs::write(repo.workdir().unwrap().join("file0.txt"), "main\n").unwrap();
        #[cfg(unix)]
        executable(&repo.workdir().unwrap().join("file0.txt"));
        {
            let mut index = repo.index().unwrap();
            index.add_path(std::path::Path::new("file0.txt")).unwrap();
            let tree = index.write_tree().unwrap();
            let tree = repo.find_tree(tree).unwrap();
            let parent = repo.find_commit(base).unwrap();
            repo.commit(Some("HEAD"), &sig, &sig, "main edit", &tree, &[&parent])
                .unwrap();
        }

        let res = merge_branch(&repo, "feature", false).unwrap();
        assert_eq!(
            res.kind,
            crate::infrastructure::git::merge::MergeKind::ThreeWay
        );
        assert!(!res.conflicts.is_empty());
        assert!(is_merge_in_progress(&repo));

        let listed = list_conflicts(&repo).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, "file0.txt");

        // An interrupted operation can leave unmerged index entries without
        // MERGE_HEAD. The conflict list must still expose them to the UI.
        let merge_head_path = repo.path().join("MERGE_HEAD");
        let merge_head = fs::read(&merge_head_path).unwrap();
        fs::remove_file(&merge_head_path).unwrap();
        assert!(!is_merge_in_progress(&repo));
        assert_eq!(list_conflicts(&repo).unwrap()[0].path, "file0.txt");
        fs::write(&merge_head_path, merge_head).unwrap();

        let sides = get_conflict_sides(&repo, "file0.txt").unwrap();
        assert!(sides.ours.as_deref().unwrap().contains("main"));
        assert!(sides.theirs.as_deref().unwrap().contains("feature"));

        let checked = read_text_conflict(&repo, "file0.txt").unwrap();
        let file = repo.workdir().unwrap().join("file0.txt");
        let before = fs::read(&file).unwrap();
        let index_path = repo.index().unwrap().path().unwrap().to_owned();
        let index_before = fs::read(&index_path).unwrap();
        let index_lock = index_path.with_extension("lock");
        fs::write(&index_lock, b"external git lock").unwrap();
        assert!(resolve_text_conflict(&repo, &checked, "resolved\n").is_err());
        assert_eq!(fs::read(&file).unwrap(), before);
        assert_eq!(fs::read(&index_path).unwrap(), index_before);
        assert_eq!(fs::read(&index_lock).unwrap(), b"external git lock");
        fs::remove_file(&index_lock).unwrap();

        fs::write(&file, b"external edit\n").unwrap();
        assert!(resolve_text_conflict(&repo, &checked, "resolved\n").is_err());
        assert_eq!(fs::read(&file).unwrap(), b"external edit\n");
        assert_eq!(fs::read(&index_path).unwrap(), index_before);
        assert!(!index_lock.exists());
        fs::write(&file, [0xff]).unwrap();
        assert!(read_text_conflict(&repo, "file0.txt").is_err());
        fs::write(&file, &before).unwrap();

        #[cfg(unix)]
        fs::remove_file(&file).unwrap();
        let checked = read_text_conflict(&repo, "file0.txt").unwrap();
        resolve_text_conflict(&repo, &checked, "resolved\n").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"resolved\n");
        repo.index().unwrap().read(true).unwrap();
        #[cfg(unix)]
        assert_eq!(
            repo.index()
                .unwrap()
                .get_path(Path::new("file0.txt"), 0)
                .unwrap()
                .mode,
            0o100755,
        );
        assert!(list_conflicts(&repo).unwrap().is_empty());
        assert!(is_merge_in_progress(&repo));

        let other = repo.workdir().unwrap().join("file1.txt");
        fs::write(&other, b"unrelated local edit\n").unwrap();
        abort_merge_preserving_worktree(&repo).unwrap();
        assert!(!is_merge_in_progress(&repo));
        assert_eq!(fs::read(&file).unwrap(), b"main\n");
        assert_eq!(fs::read(&other).unwrap(), b"unrelated local edit\n");
        cleanup(&path);
    }

    #[test]
    fn resolve_conflict_rejects_escaping_paths() {
        let (path, repo) = build_linear_repo(1);
        for evil in [
            "../outside.txt",
            "sub/../../outside.txt",
            "/abs/path.txt",
            "..\\win-outside.txt",
            "C:evil.txt",
        ] {
            let err = resolve_conflict(&repo, evil, "evil\n")
                .expect_err("escaping path must be rejected");
            assert_eq!(
                err.code(),
                codes::git::PATH_ESCAPES_WORKTREE,
                "wrong code for {evil}"
            );
        }
        // Legit relative paths (incl. new subdirs) still work.
        resolve_conflict(&repo, "sub/ok.txt", "ok\n").unwrap();
        assert_eq!(
            fs::read_to_string(repo.workdir().unwrap().join("sub/ok.txt")).unwrap(),
            "ok\n"
        );
        cleanup(&path);
    }
}
