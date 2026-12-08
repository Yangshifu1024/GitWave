//! Read and update the exact working copy reviewed by the desktop workbench.

use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git::MERGE_TARGET_CHANGED,
        working_copy::{FileChange, WorkingCopy},
        workspace::RepoRef,
    },
    infrastructure::git::{
        conflict, diff_preview, git2_adapter::open_local,
        interactive_rebase::interactive_rebase_paused, partial, working_copy,
    },
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

use super::{CommitTarget, DiffPreview, LineCounts, PatchPreview, PatchSelection, TextConflict};

pub fn read_conflict(target: &RepoRef, path: &str) -> Result<TextConflict> {
    conflict::read_text_conflict(&open_local(Path::new(&target.path))?, path)
}

#[derive(PartialEq, Eq)]
pub struct Snapshot {
    pub status: WorkingCopy,
    pub target: CommitTarget,
    pub conflicts: Vec<String>,
    pub merging: bool,
    pub rebase_paused: bool,
    pub can_commit: bool,
    pub staged_count: usize,
    pub unstaged_count: usize,
    pub unique_change_count: usize,
}

impl Snapshot {
    pub fn can_amend(&self) -> bool {
        self.can_commit
            && !self.merging
            && self.conflicts.is_empty()
            && self.status.head_message.is_some()
    }
}

pub fn read_status(
    repository: &RepoRef,
    include_line_counts: bool,
) -> Result<(Snapshot, LineCounts)> {
    let repo = open_local(Path::new(&repository.path))?;
    let conflicts = conflict::list_conflicts(&repo)?
        .into_iter()
        .map(|file| file.path)
        .collect::<Vec<_>>();
    let mut status = working_copy::status(&repo, &repository.id)?;
    let conflicted: HashSet<_> = conflicts.iter().map(String::as_str).collect();
    status
        .files
        .retain(|file| !conflicted.contains(file.path.as_str()));
    let target = working_copy::commit_target(&repo)?;
    let merging = conflict::is_merge_in_progress(&repo);
    let counts = if include_line_counts {
        working_copy::line_counts(&repo, &status.files).unwrap_or_default()
    } else {
        HashMap::new()
    };
    let mut staged_paths = HashSet::new();
    let mut unstaged_paths = HashSet::new();
    let mut all_paths = HashSet::new();
    for file in &status.files {
        let path = file.path.as_str();
        all_paths.insert(path);
        if file.staged {
            staged_paths.insert(path);
        } else {
            unstaged_paths.insert(path);
        }
    }
    for path in &conflicts {
        all_paths.insert(path.as_str());
    }
    let staged_count = staged_paths.len();
    let unstaged_count = unstaged_paths.len();
    let unique_change_count = all_paths.len();
    Ok((
        Snapshot {
            status,
            target,
            conflicts,
            merging,
            rebase_paused: interactive_rebase_paused(&repo),
            can_commit: working_copy::can_commit(&repo),
            staged_count,
            unstaged_count,
            unique_change_count,
        },
        counts,
    ))
}

pub fn read_diff(
    repository: &RepoRef,
    file: &FileChange,
) -> Result<(DiffPreview, Option<PatchPreview>)> {
    let repo = open_local(Path::new(&repository.path))?;
    let preview = diff_preview::preview(
        &repo,
        Some(&file.path),
        Some(file.staged),
        None,
        None,
        false,
    )?;
    let index_patch = (!preview.truncated)
        .then(|| partial::preview(&repo, &file.path, file.staged).ok())
        .flatten();
    Ok((preview, index_patch))
}

pub enum Write {
    Stage(Vec<String>),
    StageSnapshot(Vec<String>),
    Unstage(Vec<String>),
    Discard(Vec<String>),
    Partial {
        file: FileChange,
        selection: PatchSelection,
    },
    Resolve {
        source: Arc<TextConflict>,
        text: String,
    },
    Commit {
        message: String,
        expected: CommitTarget,
        amend: Option<(String, String)>,
    },
    AbortMerge(CommitTarget),
}

pub fn create_fixup_commit(
    repository: &RepoRef,
    target_sha: &str,
    expected: &CommitTarget,
) -> Result<String> {
    let repo = open_local(Path::new(&repository.path))?;
    working_copy::create_fixup_commit_at(&repo, target_sha, expected)
}

pub fn write_repository(repository: &RepoRef, write: Write) -> Result<Option<String>> {
    let repo = open_local(Path::new(&repository.path))?;
    match write {
        Write::Stage(paths) => working_copy::stage_paths(&repo, &paths).map(|()| None),
        Write::StageSnapshot(paths) => {
            working_copy::stage_snapshot_paths(&repo, &paths).map(|()| None)
        }
        Write::Unstage(paths) => working_copy::unstage_paths(&repo, &paths).map(|()| None),
        Write::Discard(paths) => {
            working_copy::discard_worktree_changes(&repo, &paths).map(|()| None)
        }
        Write::Partial { file, selection } => {
            partial::apply(&repo, &file.path, file.staged, selection).map(|()| None)
        }
        Write::Resolve { source, text } => {
            conflict::resolve_text_conflict(&repo, &source, &text).map(|()| None)
        }
        Write::Commit {
            message,
            expected,
            amend,
        } => if let Some((branch, head)) = amend {
            working_copy::amend_reviewed(&repo, &message, &branch, &head, &expected)
        } else {
            working_copy::commit_at(&repo, &message, &expected)
        }
        .map(Some),
        Write::AbortMerge(expected) => {
            if !conflict::is_merge_in_progress(&repo)
                || working_copy::commit_target(&repo)? != expected
            {
                return Err(AppError::version_conflict(
                    MERGE_TARGET_CHANGED,
                    "The merge changed. Review the refreshed state before aborting.",
                ));
            }
            conflict::abort_merge_preserving_worktree(&repo).map(|()| None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::workspace::RepoStatus;
    use crate::infrastructure::git::merge::merge_branch;
    use std::fs;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn run_git(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .expect("spawn git");
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn temp_repo_with_conflict() -> std::path::PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let dir = std::env::temp_dir().join(format!(
            "gitwave-changes-counts-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        run_git(&dir, &["init", "-b", "main"]);
        run_git(&dir, &["config", "user.name", "Test"]);
        run_git(&dir, &["config", "user.email", "test@local"]);
        fs::write(dir.join("both.txt"), "base\n").unwrap();
        fs::write(dir.join("staged_only.txt"), "base\n").unwrap();
        fs::write(dir.join("conflict.txt"), "base\n").unwrap();
        run_git(&dir, &["add", "."]);
        run_git(&dir, &["commit", "-m", "init"]);

        run_git(&dir, &["checkout", "-b", "feature"]);
        fs::write(dir.join("conflict.txt"), "theirs\n").unwrap();
        run_git(&dir, &["commit", "-am", "feature conflict edit"]);

        run_git(&dir, &["checkout", "main"]);
        fs::write(dir.join("conflict.txt"), "ours\n").unwrap();
        run_git(&dir, &["commit", "-am", "main conflict edit"]);

        let repo = open_local(&dir).unwrap();
        let merged = merge_branch(&repo, "feature", false).unwrap();
        assert!(!merged.conflicts.is_empty());
        dir
    }

    #[test]
    fn read_status_precomputes_staged_unstaged_and_unique_change_counts() {
        let dir = temp_repo_with_conflict();
        let repo = open_local(&dir).unwrap();

        // 1) both.txt: modified in both index and worktree.
        fs::write(dir.join("both.txt"), "staged\n").unwrap();
        working_copy::stage_paths(&repo, &["both.txt".into()]).unwrap();
        fs::write(dir.join("both.txt"), "unstaged\n").unwrap();

        // 2) staged_only.txt: modified only in index.
        fs::write(dir.join("staged_only.txt"), "staged\n").unwrap();
        working_copy::stage_paths(&repo, &["staged_only.txt".into()]).unwrap();

        // 3) untracked.txt: unstaged only.
        fs::write(dir.join("untracked.txt"), "new\n").unwrap();

        let repo_ref = RepoRef {
            id: "r-1".into(),
            workspace_id: "w-1".into(),
            path: dir.to_string_lossy().into_owned(),
            nickname: None,
            settings_override: None,
            status: RepoStatus::Active,
            missing_since: None,
            added_at: 0,
        };

        let (snapshot, _) = read_status(&repo_ref, false).unwrap();
        drop(repo);
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(snapshot.staged_count, 2, "both.txt + staged_only.txt");
        assert_eq!(snapshot.unstaged_count, 2, "both.txt + untracked.txt");
        assert_eq!(snapshot.conflicts, vec!["conflict.txt".to_string()]);
        assert_eq!(
            snapshot.unique_change_count, 4,
            "both.txt + staged_only.txt + untracked.txt + conflict.txt"
        );
    }
}
