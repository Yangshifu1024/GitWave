//! Worktree list / add / remove via libgit2.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use git2::{Repository, WorktreeAddOptions, WorktreePruneOptions};

use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::worktree::WorktreeInfo;

fn map_git_err(e: git2::Error) -> AppError {
    AppError::unknown_with(
        codes::git::GIT_ERROR,
        format!("git: {e}"),
        &[("error", e.to_string())],
    )
}

pub fn list_worktrees(repo: &Repository) -> Result<Vec<WorktreeInfo>> {
    let mut out = Vec::new();
    let main = repo
        .is_worktree()
        .then(|| Repository::open(repo.commondir()))
        .transpose()
        .map_err(map_git_err)?;
    let main = main.as_ref().unwrap_or(repo);

    let main_path = main
        .workdir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| main.path().to_string_lossy().into_owned());
    let main_branch = main
        .head()
        .ok()
        .and_then(|h| h.shorthand().ok().map(str::to_string));
    out.push(WorktreeInfo {
        name: "(main)".into(),
        path: main_path,
        is_main: true,
        is_locked: false,
        branch: main_branch,
    });

    let names = repo.worktrees().map_err(map_git_err)?;
    for name in names.iter().flatten().flatten() {
        let wt = repo.find_worktree(name).map_err(map_git_err)?;
        let path = wt.path().to_string_lossy().into_owned();
        let is_locked = wt
            .is_locked()
            .is_ok_and(|status| !matches!(status, git2::WorktreeLockStatus::Unlocked));
        // Open the linked repo to read its HEAD branch when possible.
        let branch = Repository::open(wt.path()).ok().and_then(|r| {
            r.head()
                .ok()
                .and_then(|h| h.shorthand().ok().map(str::to_string))
        });
        out.push(WorktreeInfo {
            name: name.to_string(),
            path,
            is_main: false,
            is_locked,
            branch,
        });
    }
    Ok(out)
}

/// Create a new worktree at `path` checked out to `branch`.
/// If `create_branch` is true, create `branch` from `start_point` (defaults
/// to HEAD) first. Otherwise `branch` must be an existing local branch.
pub fn add_worktree(
    repo: &Repository,
    name: &str,
    path: &Path,
    branch: &str,
    create_branch: bool,
    start_point: Option<&str>,
) -> Result<WorktreeInfo> {
    if !single_worktree_name(name) {
        return Err(AppError::protocol_with(
            codes::git::INVALID_WORKTREE_NAME,
            format!("invalid worktree name: {name}"),
            &[("name", name.to_string())],
        ));
    }
    // A linked worktree's `path()` is its private gitdir. New administrative
    // directories always live under the common git directory.
    let admin = worktree_admin(repo, name);
    let admin_existed = admin.exists();

    if create_branch {
        let sp = start_point.unwrap_or("HEAD");
        let commit = repo
            .revparse_single(sp)
            .map_err(map_git_err)?
            .peel_to_commit()
            .map_err(map_git_err)?;
        repo.branch(branch, &commit, false).map_err(map_git_err)?;
    }

    match checkout_worktree(repo, name, path, branch) {
        Ok(wt) => Ok(WorktreeInfo {
            name: name.to_string(),
            path: wt.path().to_string_lossy().into_owned(),
            is_main: false,
            is_locked: false,
            branch: Some(branch.to_string()),
        }),
        Err(error) => {
            // libgit2 creates the administrative directory before it accepts
            // `path`. Only a directory this attempt created is removed. An
            // existing worktree with the same name, including a locked one,
            // stays registered. A branch this call created is still deleted.
            if !admin_existed {
                rollback_new_admin(repo, name, &admin);
            }
            if create_branch {
                let _ = crate::infrastructure::git::branch::delete_branch(repo, branch);
            }
            Err(error)
        }
    }
}

fn single_worktree_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(part)), None) => part == OsStr::new(name),
        _ => false,
    }
}

fn worktree_admin(repo: &Repository, name: &str) -> PathBuf {
    repo.commondir().join("worktrees").join(name)
}

fn rollback_new_admin(repo: &Repository, name: &str, admin: &Path) {
    let _ = repo.find_worktree(name).and_then(|wt| {
        let mut opts = WorktreePruneOptions::new();
        opts.valid(true).locked(true);
        wt.prune(Some(&mut opts))
    });
    if std::fs::symlink_metadata(admin)
        .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
    {
        let _ = std::fs::remove_dir_all(admin);
    }
}

fn checkout_worktree(
    repo: &Repository,
    name: &str,
    path: &Path,
    branch: &str,
) -> Result<git2::Worktree> {
    let mut opts = WorktreeAddOptions::new();
    let reference = repo
        .find_reference(&format!("refs/heads/{branch}"))
        .map_err(map_git_err)?;
    opts.reference(Some(&reference));
    repo.worktree(name, path, Some(&opts)).map_err(map_git_err)
}

pub fn remove_worktree(repo: &Repository, name: &str) -> Result<()> {
    if name == "(main)" {
        return Err(AppError::protocol(
            codes::git::REMOVE_MAIN_WORKTREE,
            "cannot remove the main worktree",
        ));
    }
    let wt = repo.find_worktree(name).map_err(map_git_err)?;
    let mut opts = WorktreePruneOptions::new();
    opts.valid(true).locked(true).working_tree(true);
    wt.prune(Some(&mut opts)).map_err(map_git_err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::git::test_helpers::build_linear_repo;
    use std::fs;

    #[test]
    fn list_includes_main() {
        let (path, repo) = build_linear_repo(1);
        let list = list_worktrees(&repo).unwrap();
        let _ = fs::remove_dir_all(&path);
        assert!(list.iter().any(|w| w.is_main));
    }

    #[test]
    fn list_from_linked_checkout_identifies_the_main_worktree() {
        let (path, repo) = build_linear_repo(1);
        let checkout_directory = tempfile::tempdir().unwrap();
        let checkout_path = checkout_directory.path().join("linked");
        add_worktree(&repo, "linked", &checkout_path, "linked", true, None).unwrap();

        let checkout = Repository::open(&checkout_path).unwrap();
        let entries = list_worktrees(&checkout).unwrap();
        let actual_paths = entries
            .iter()
            .map(|entry| (entry.is_main, fs::canonicalize(&entry.path).unwrap()))
            .collect::<Vec<_>>();
        let expected_paths = vec![
            (true, fs::canonicalize(&path).unwrap()),
            (false, fs::canonicalize(&checkout_path).unwrap()),
        ];
        drop(checkout);
        drop(repo);
        let _ = fs::remove_dir_all(&path);

        assert_eq!(actual_paths, expected_paths);
    }

    #[test]
    fn add_and_remove_worktree() {
        let (path, repo) = build_linear_repo(2);
        let wt_path = path
            .parent()
            .unwrap()
            .join(format!("gitwave-wt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&wt_path);

        let info = add_worktree(&repo, "feat-wt", &wt_path, "feat-wt", true, None).unwrap();
        assert!(!info.is_main);
        assert!(wt_path.exists());

        let list = list_worktrees(&repo).unwrap();
        assert!(list.iter().any(|w| w.name == "feat-wt"));

        remove_worktree(&repo, "feat-wt").unwrap();
        let list = list_worktrees(&repo).unwrap();
        assert!(!list.iter().any(|w| w.name == "feat-wt"));

        let _ = fs::remove_dir_all(&path);
        let _ = fs::remove_dir_all(&wt_path);
    }

    #[test]
    fn new_branch_follows_the_requested_start_and_source_head_stays() {
        let (path, repo) = build_linear_repo(2);
        let expected = repo.revparse_single("HEAD~1").unwrap().id();
        let wt_path = path
            .parent()
            .unwrap()
            .join(format!("gitwave-wt-start-{}", std::process::id()));
        let _ = fs::remove_dir_all(&wt_path);

        let info = add_worktree(
            &repo,
            "from-older",
            &wt_path,
            "from-older",
            true,
            Some("HEAD~1"),
        )
        .unwrap();
        let linked = Repository::open(&wt_path).unwrap();
        let linked_head = linked.head().unwrap();
        let linked_target = linked_head.target();
        let linked_symbol = linked_head.symbolic_target().unwrap().map(str::to_owned);
        let checked_out_older =
            wt_path.join("file0.txt").is_file() && !wt_path.join("file1.txt").exists();
        let source_head = repo.head().unwrap().shorthand().unwrap().to_string();
        let branch_tip = repo
            .find_branch("from-older", git2::BranchType::Local)
            .unwrap()
            .get()
            .peel_to_commit()
            .unwrap()
            .id();
        let _ = fs::remove_dir_all(&path);
        let _ = fs::remove_dir_all(&wt_path);

        assert_eq!(info.branch.as_deref(), Some("from-older"));
        assert_eq!(source_head, "main");
        assert_eq!(branch_tip, expected);
        assert!(
            linked_symbol.as_deref() == Some("refs/heads/from-older")
                || linked_target == Some(expected),
            "linked HEAD is {linked_symbol:?} {linked_target:?}"
        );
        assert!(checked_out_older);
    }

    #[test]
    fn invalid_path_removes_only_the_branch_created_for_that_attempt() {
        let (path, repo) = build_linear_repo(1);
        let commit = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("keep", &commit, false).unwrap();
        let blocker = path
            .parent()
            .unwrap()
            .join(format!("gitwave-wt-file-{}", std::process::id()));
        fs::write(&blocker, "not a directory").unwrap();

        let created = add_worktree(&repo, "feat-wt", &blocker, "feat-wt", true, None);
        let existing = add_worktree(&repo, "keep-wt", &blocker, "keep", false, None);
        let same_name = add_worktree(&repo, "main", &blocker, "main", true, None);
        let created_left = repo.find_branch("feat-wt", git2::BranchType::Local).is_ok();
        let kept = repo.find_branch("keep", git2::BranchType::Local).is_ok();
        let main = repo.find_branch("main", git2::BranchType::Local).is_ok();
        let head = repo.head().unwrap().shorthand().unwrap().to_string();
        let _ = fs::remove_dir_all(&path);
        let _ = fs::remove_file(&blocker);

        assert!(created.is_err());
        assert!(existing.is_err());
        assert!(same_name.is_err());
        assert!(!created_left);
        assert!(kept);
        assert!(main);
        assert_eq!(head, "main");
    }

    #[test]
    fn retry_after_an_invalid_path_creates_the_branch_once() {
        let (path, repo) = build_linear_repo(1);
        let parent = path.parent().unwrap();
        let blocker = parent.join(format!("gitwave-wt-retry-file-{}", std::process::id()));
        let wt_path = parent.join(format!("gitwave-wt-retry-{}", std::process::id()));
        fs::write(&blocker, "not a directory").unwrap();
        let _ = fs::remove_dir_all(&wt_path);

        assert!(add_worktree(&repo, "retry-wt", &blocker, "retry-wt", true, None).is_err());
        assert!(repo
            .find_branch("retry-wt", git2::BranchType::Local)
            .is_err());
        let info = add_worktree(&repo, "retry-wt", &wt_path, "retry-wt", true, None).unwrap();
        let linked = Repository::open(&wt_path).unwrap();
        let linked_name = linked.head().unwrap().shorthand().unwrap().to_string();
        let _ = fs::remove_dir_all(&path);
        let _ = fs::remove_dir_all(&wt_path);
        let _ = fs::remove_file(&blocker);

        assert_eq!(info.branch.as_deref(), Some("retry-wt"));
        assert_eq!(linked_name, "retry-wt");
    }

    #[test]
    fn failed_add_keeps_a_worktree_that_already_used_the_name() {
        let (path, repo) = build_linear_repo(1);
        let parent = path.parent().unwrap();
        let live_path = parent.join(format!("gitwave-wt-live-{}", std::process::id()));
        let blocker = parent.join(format!("gitwave-wt-live-file-{}", std::process::id()));
        let _ = fs::remove_dir_all(&live_path);
        fs::write(&blocker, "not a directory").unwrap();

        add_worktree(&repo, "live", &live_path, "live", true, None).unwrap();
        fs::write(live_path.join("marker.txt"), "kept").unwrap();
        let failed = add_worktree(&repo, "live", &blocker, "fresh", true, None);
        let still_open = Repository::open(&live_path).is_ok();
        let marker = fs::read_to_string(live_path.join("marker.txt")).ok();
        let listed = list_worktrees(&repo)
            .unwrap()
            .iter()
            .any(|worktree| worktree.name == "live");
        let fresh_left = repo.find_branch("fresh", git2::BranchType::Local).is_ok();
        let admin = repo.commondir().join("worktrees").join("live").is_dir();
        let _ = fs::remove_dir_all(&path);
        let _ = fs::remove_dir_all(&live_path);
        let _ = fs::remove_file(&blocker);

        assert!(failed.is_err());
        assert!(still_open);
        assert_eq!(marker.as_deref(), Some("kept"));
        assert!(listed);
        assert!(admin);
        assert!(!fresh_left);
    }

    #[test]
    fn unsafe_name_does_not_delete_the_named_directory() {
        let (path, repo) = build_linear_repo(1);
        let parent = path.parent().unwrap();
        let target = parent.join(format!("gitwave-wt-abs-{}", std::process::id()));
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("marker.txt"), "kept").unwrap();
        let name = target.to_str().unwrap();

        let absolute = add_worktree(&repo, name, &target, "missing", false, None);
        let escaped = add_worktree(&repo, "../gitwave-escaped", &target, "missing", false, None);
        let marker = fs::read_to_string(target.join("marker.txt")).ok();
        let config = repo.commondir().join("config").is_file();
        let _ = fs::remove_dir_all(&path);
        let _ = fs::remove_dir_all(&target);

        assert!(absolute.is_err());
        assert!(escaped.is_err());
        assert_eq!(marker.as_deref(), Some("kept"));
        assert!(config);
        assert_eq!(
            absolute.unwrap_err().code(),
            codes::git::INVALID_WORKTREE_NAME
        );
    }

    #[test]
    fn linked_repo_retries_after_cleaning_the_common_admin_dir() {
        let (path, repo) = build_linear_repo(1);
        let parent = path.parent().unwrap();
        let linked_path = parent.join(format!("gitwave-wt-linked-{}", std::process::id()));
        let blocker = parent.join(format!("gitwave-wt-linked-file-{}", std::process::id()));
        let again_path = parent.join(format!("gitwave-wt-again-{}", std::process::id()));
        let _ = fs::remove_dir_all(&linked_path);
        let _ = fs::remove_dir_all(&again_path);
        fs::write(&blocker, "not a directory").unwrap();

        add_worktree(&repo, "linked", &linked_path, "linked", true, None).unwrap();
        let linked = Repository::open(&linked_path).unwrap();
        assert!(add_worktree(&linked, "again", &blocker, "again", true, None).is_err());
        let leftover = repo.commondir().join("worktrees").join("again").exists();
        let info = add_worktree(&linked, "again", &again_path, "again", true, None).unwrap();
        let opened = Repository::open(&again_path).is_ok();
        let _ = fs::remove_dir_all(&path);
        let _ = fs::remove_dir_all(&linked_path);
        let _ = fs::remove_dir_all(&again_path);
        let _ = fs::remove_file(&blocker);

        assert!(!leftover);
        assert_eq!(info.name, "again");
        assert!(opened);
    }
}
