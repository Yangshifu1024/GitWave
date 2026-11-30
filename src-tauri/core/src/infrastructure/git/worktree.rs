//! Worktree list / add / remove via libgit2.

use std::path::Path;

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

    // Main worktree
    let main_path = repo
        .workdir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| repo.path().to_string_lossy().into_owned());
    let main_branch = repo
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
            // libgit2 creates the branch, then the worktree administrative
            // directory, and only then checks out `path`. A rejected path
            // must not keep either one: the next attempt uses the same name.
            // A branch that already existed stays, so an unrelated checkout
            // failure can be retried without losing it.
            let _ = repo.find_worktree(name).and_then(|wt| {
                let mut opts = WorktreePruneOptions::new();
                opts.valid(true).locked(true);
                wt.prune(Some(&mut opts))
            });
            let admin = repo.path().join("worktrees").join(name);
            if admin.exists() {
                let _ = std::fs::remove_dir_all(admin);
            }
            if create_branch {
                let _ = crate::infrastructure::git::branch::delete_branch(repo, branch);
            }
            Err(error)
        }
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
}
