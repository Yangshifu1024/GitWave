//! Working-copy status, stage / unstage, and commit via libgit2.

use std::cell::Cell;
use std::collections::{HashMap, HashSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use git2::{
    Delta, Diff, DiffDelta, DiffFindOptions, DiffFlags, DiffOptions, ErrorCode, FileMode, Index,
    IndexEntry, IndexTime, ObjectType, Oid, Repository, Status, StatusOptions,
};

use crate::git2_adapter::{commit_signature, map_git_err};
use crate::history::ahead_behind;
use crate::worktree_guard::{ensure_path_in_workdir, reject_escaping_syntax};
use gitwave_domain::error::{AppError, Result};
use gitwave_domain::error_codes as codes;
use gitwave_domain::working_copy::{FileChange, FileStatusKind, WorkingCopy};

/// Maximum combined count of deleted + untracked worktree files for which
/// content-based worktree rename detection runs. Above this limit libgit2's
/// rename pass hashes thousands of untracked files and degrades status by 3-5x.
const MAX_WORKTREE_RENAME_CANDIDATES: usize = 500;

/// Build a `WorkingCopy` snapshot for `repo_id`.
pub fn status(repo: &Repository, repo_id: &str) -> Result<WorkingCopy> {
    let (branch, upstream, sha, head_message) = head_meta(repo)?;
    let (ahead, behind) = if branch != "(detached)" && branch != "(unborn)" && upstream.is_some() {
        ahead_behind(repo, &branch).unwrap_or((0, 0))
    } else {
        (0, 0)
    };

    let statuses = status_entries(repo, false)?;
    let (mut wt_deleted, mut wt_new) = (0usize, 0usize);
    let mut wt_deleted_paths = Vec::new();
    let mut wt_new_paths = Vec::new();
    for entry in statuses.iter() {
        let flags = entry.status();
        let is_deleted = flags.contains(Status::WT_DELETED);
        let is_new = flags.contains(Status::WT_NEW);
        if !is_deleted && !is_new {
            continue;
        }
        if is_deleted {
            wt_deleted += 1;
        }
        if is_new {
            wt_new += 1;
        }
        if wt_deleted.saturating_add(wt_new) <= MAX_WORKTREE_RENAME_CANDIDATES
            && let Some(path) = worktree_entry_path(&entry)
        {
            if is_deleted {
                wt_deleted_paths.push(path.clone());
            }
            if is_new {
                wt_new_paths.push(path);
            }
        }
    }

    let mut files: Vec<FileChange> = Vec::with_capacity(statuses.len());

    for entry in statuses.iter() {
        let fallback_path = entry.path().unwrap_or_default();
        let flags = entry.status();
        for (staged, kind, delta) in [
            (true, index_kind(flags), entry.head_to_index()),
            (false, worktree_kind(flags), entry.index_to_workdir()),
        ] {
            let Some(kind) = kind else {
                continue;
            };
            let path = diff_path(
                delta.as_ref().and_then(|delta| delta.new_file().path()),
                fallback_path,
            );
            if path.is_empty() {
                continue;
            }
            let old_path = delta
                .as_ref()
                .filter(|_| staged || kind == FileStatusKind::Renamed)
                .and_then(|delta: &DiffDelta<'_>| {
                    delta
                        .old_file()
                        .path()
                        .map(|path| path.to_string_lossy().into_owned())
                });
            files.push(FileChange {
                path,
                old_path,
                kind,
                staged,
                additions: 0,
                deletions: 0,
            });
        }
    }

    // Run targeted worktree rename detection only over the bounded deleted +
    // untracked candidate paths instead of re-scanning the entire worktree.
    if wt_deleted > 0
        && wt_new > 0
        && wt_deleted.saturating_add(wt_new) <= MAX_WORKTREE_RENAME_CANDIDATES
    {
        let renames = detect_worktree_renames(repo, &wt_deleted_paths, &wt_new_paths)?;
        if !renames.is_empty() {
            let mut renamed_old = HashSet::with_capacity(renames.len());
            let mut renamed_new = HashMap::with_capacity(renames.len());
            for (old, new) in renames {
                renamed_old.insert(old.clone());
                renamed_new.insert(new, old);
            }
            files.retain(|file| {
                file.staged
                    || file.kind != FileStatusKind::Deleted
                    || !renamed_old.contains(&file.path)
            });
            for file in &mut files {
                if !file.staged
                    && file.kind == FileStatusKind::Untracked
                    && let Some(old) = renamed_new.remove(&file.path)
                {
                    file.kind = FileStatusKind::Renamed;
                    file.old_path = Some(old);
                }
            }
        }
    }

    Ok(WorkingCopy {
        repo_id: repo_id.to_string(),
        branch,
        upstream,
        sha,
        head_message,
        ahead,
        behind,
        files,
    })
}

fn worktree_entry_path(entry: &git2::StatusEntry<'_>) -> Option<String> {
    entry
        .index_to_workdir()
        .and_then(|delta| delta.new_file().path().or_else(|| delta.old_file().path()))
        .map(|path| path.to_string_lossy().into_owned())
        .or_else(|| entry.path().ok().map(str::to_owned))
        .filter(|path| !path.is_empty())
}

fn detect_worktree_renames(
    repo: &Repository,
    deleted_paths: &[String],
    untracked_paths: &[String],
) -> Result<Vec<(String, String)>> {
    let mut diff_opts = DiffOptions::new();
    diff_opts
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .show_untracked_content(true)
        .disable_pathspec_match(true);
    for path in deleted_paths.iter().chain(untracked_paths.iter()) {
        diff_opts.pathspec(path).map_err(map_git_err)?;
    }
    let mut diff = repo
        .diff_index_to_workdir(None, Some(&mut diff_opts))
        .map_err(map_git_err)?;
    let mut find_opts = DiffFindOptions::new();
    find_opts.renames(true).for_untracked(true);
    diff.find_similar(Some(&mut find_opts))
        .map_err(map_git_err)?;

    let mut renames = Vec::new();
    for delta in diff.deltas() {
        if delta.status() == Delta::Renamed
            && let (Some(old), Some(new)) = (delta.old_file().path(), delta.new_file().path())
        {
            renames.push((
                old.to_string_lossy().into_owned(),
                new.to_string_lossy().into_owned(),
            ));
        }
    }
    Ok(renames)
}

/// Optional additions and deletions keyed by (staged, file path).
pub type LineCounts = HashMap<(bool, String), (u32, u32)>;

/// Count small text changes on demand without changing the status snapshot.
/// Binary files, renames and files outside the inspection budget have no count.
pub fn line_counts(repo: &Repository, files: &[FileChange]) -> Result<LineCounts> {
    const MAX_FILES: usize = 64;
    const MAX_FILE_BYTES: u64 = 512 * 1024;
    const MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024;
    let mut counts = LineCounts::new();
    if files.is_empty() || files.len() > MAX_FILES {
        return Ok(counts);
    }

    let index = repo.index().map_err(map_git_err)?;
    let odb = repo.odb().map_err(map_git_err)?;
    let head = match repo.head() {
        Ok(head) => Some(head.peel_to_tree().map_err(map_git_err)?),
        Err(error) if error.code() == ErrorCode::UnbornBranch => None,
        Err(error) => return Err(map_git_err(error)),
    };
    let blob_bytes = |id| {
        let (size, kind) = odb.read_header(id).ok()?;
        let bytes = size as u64;
        (kind == ObjectType::Blob && bytes <= MAX_FILE_BYTES).then_some(bytes)
    };
    let mut remaining_bytes = MAX_TOTAL_BYTES;
    for staged in [true, false] {
        let mut options = DiffOptions::new();
        options
            .disable_pathspec_match(true)
            .context_lines(0)
            .max_size(MAX_FILE_BYTES as i64);
        let mut included = false;
        for file in files.iter().filter(|file| file.staged == staged) {
            if matches!(file.kind, FileStatusKind::Renamed | FileStatusKind::Copied)
                || reject_escaping_syntax(&file.path).is_err()
            {
                continue;
            }
            let path = Path::new(&file.path);
            let Some(index_bytes) = index
                .get_path(path, 0)
                .map_or(Some(0), |entry| blob_bytes(entry.id))
            else {
                continue;
            };
            let other_bytes = if staged {
                head.as_ref()
                    .and_then(|tree| tree.get_path(path).ok())
                    .map_or(Some(0), |entry| blob_bytes(entry.id()))
            } else {
                repo.workdir().and_then(|workdir| {
                    match std::fs::symlink_metadata(workdir.join(path)) {
                        Ok(metadata) => {
                            let bytes = metadata.len();
                            (metadata.is_file() && bytes <= MAX_FILE_BYTES).then_some(bytes)
                        }
                        Err(error)
                            if file.kind == FileStatusKind::Deleted
                                && error.kind() == std::io::ErrorKind::NotFound =>
                        {
                            Some(0)
                        }
                        Err(_) => None,
                    }
                })
            };
            let Some(bytes) =
                other_bytes.and_then(|bytes| remaining_bytes.checked_sub(index_bytes + bytes))
            else {
                continue;
            };
            if options.pathspec(path).is_err() {
                continue;
            }
            remaining_bytes = bytes;
            included = true;
        }
        if !included {
            continue;
        }
        let diff = if staged {
            repo.diff_tree_to_index(head.as_ref(), Some(&index), Some(&mut options))
        } else {
            options
                .include_untracked(true)
                .recurse_untracked_dirs(true)
                .show_untracked_content(true);
            repo.diff_index_to_workdir(Some(&index), Some(&mut options))
        }
        .map_err(map_git_err)?;
        collect_line_counts(&diff, staged, &mut counts)?;
    }
    Ok(counts)
}

fn collect_line_counts(diff: &Diff<'_>, staged: bool, counts: &mut LineCounts) -> Result<()> {
    let mut path = None;
    let current = Cell::new((0_u32, 0_u32));
    diff.foreach(
        &mut |delta, _| {
            if let Some(previous) = path.take() {
                counts.insert((staged, previous), current.get());
            }
            current.set((0, 0));
            let sides = [delta.old_file(), delta.new_file()];
            if !delta.flags().contains(DiffFlags::BINARY)
                && matches!(
                    delta.status(),
                    Delta::Added | Delta::Deleted | Delta::Modified | Delta::Untracked
                )
                && sides.iter().all(|file| {
                    !file.exists()
                        || matches!(
                            file.mode(),
                            FileMode::Blob | FileMode::BlobGroupWritable | FileMode::BlobExecutable
                        )
                })
            {
                path = sides[1]
                    .path()
                    .or_else(|| sides[0].path())
                    .and_then(Path::to_str)
                    .map(str::to_owned);
            }
            true
        },
        None,
        None,
        Some(&mut |_, _, line| {
            let (added, deleted) = current.get();
            match line.origin() {
                '+' => current.set((added + 1, deleted)),
                '-' => current.set((added, deleted + 1)),
                _ => {}
            }
            true
        }),
    )
    .map_err(map_git_err)?;
    if let Some(path) = path {
        counts.insert((staged, path), current.get());
    }
    Ok(())
}

fn diff_path(path: Option<&Path>, fallback: &str) -> String {
    path.map_or_else(
        || fallback.to_owned(),
        |path| path.to_string_lossy().into_owned(),
    )
}

pub fn status_entries(
    repo: &Repository,
    detect_worktree_renames: bool,
) -> Result<git2::Statuses<'_>> {
    let mut opts = StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_unmodified(false)
        .renames_head_to_index(true)
        .renames_index_to_workdir(detect_worktree_renames);
    repo.statuses(Some(&mut opts)).map_err(map_git_err)
}

fn head_meta(repo: &Repository) -> Result<(String, Option<String>, String, Option<String>)> {
    match repo.head() {
        Ok(head) => {
            let commit = head.peel_to_commit().map_err(map_git_err)?;
            let sha = commit.id().to_string();
            // Full message (not just summary) so Amend can prefill the exact
            // text the user wrote last time.
            let message = Some(commit.message().unwrap_or("").trim_end().to_string());

            if head.is_branch() {
                let branch = head.shorthand().unwrap_or("(unknown)").to_string();
                let upstream = repo
                    .find_branch(&branch, git2::BranchType::Local)
                    .ok()
                    .and_then(|b| b.upstream().ok())
                    .and_then(|u| u.name().ok().map(str::to_string));
                Ok((branch, upstream, sha, message))
            } else {
                // Detached HEAD: amend is hidden by the UI (message stays but
                // branch name signals the state).
                Ok(("(detached)".into(), None, sha, None))
            }
        }
        Err(e) if e.code() == git2::ErrorCode::UnbornBranch => {
            let branch = repo
                .find_reference("HEAD")
                .ok()
                .and_then(|r| {
                    r.symbolic_target()
                        .ok()
                        .flatten()
                        .map(|t| t.trim_start_matches("refs/heads/").to_string())
                })
                .unwrap_or_else(|| "main".into());
            Ok((branch, None, String::new(), None))
        }
        Err(e) => Err(map_git_err(e)),
    }
}

fn index_kind(s: Status) -> Option<FileStatusKind> {
    if s.contains(Status::INDEX_NEW) {
        Some(FileStatusKind::Added)
    } else if s.contains(Status::INDEX_DELETED) {
        Some(FileStatusKind::Deleted)
    } else if s.contains(Status::INDEX_RENAMED) {
        Some(FileStatusKind::Renamed)
    } else if s.contains(Status::INDEX_TYPECHANGE) || s.contains(Status::INDEX_MODIFIED) {
        Some(FileStatusKind::Modified)
    } else {
        None
    }
}

fn worktree_kind(s: Status) -> Option<FileStatusKind> {
    if s.contains(Status::WT_NEW) {
        Some(FileStatusKind::Untracked)
    } else if s.contains(Status::WT_DELETED) {
        Some(FileStatusKind::Deleted)
    } else if s.contains(Status::WT_RENAMED) {
        Some(FileStatusKind::Renamed)
    } else if s.contains(Status::WT_TYPECHANGE) || s.contains(Status::WT_MODIFIED) {
        Some(FileStatusKind::Modified)
    } else {
        None
    }
}

/// Stage paths into the index (idempotent).
pub fn stage_paths(repo: &Repository, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    for path in paths {
        // `index.add_path` with an absolute path replaces the base and
        // `..` climbs out of the workdir — reject before libgit2 sees it.
        reject_escaping_syntax(path)?;
    }
    let workdir = repo.workdir();
    let mut sorted: Vec<&str> = paths.iter().map(String::as_str).collect();
    if sorted.len() > 1 {
        sorted.sort_unstable();
        sorted.dedup();
    }
    let mut index = repo.index().map_err(map_git_err)?;
    for path in sorted {
        stage_path(&mut index, workdir, Path::new(path))?;
    }
    index.write().map_err(map_git_err)?;
    Ok(())
}

fn stage_path(index: &mut Index, workdir: Option<&Path>, path: &Path) -> Result<()> {
    if workdir.is_some_and(|root| std::fs::symlink_metadata(root.join(path)).is_err()) {
        index.remove_path(path).map_err(map_git_err)
    } else {
        index.add_path(path).map_err(map_git_err)
    }
}

/// Stage only paths from the displayed snapshot, even if the worktree has
/// changed since it was read.
pub fn stage_snapshot_paths(repo: &Repository, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    for path in paths {
        reject_escaping_syntax(path)?;
    }

    let mut index = repo.index().map_err(map_git_err)?;
    if index.has_conflicts() {
        let workdir = repo.workdir();
        let mut sorted: Vec<&str> = paths.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        sorted.dedup();
        for path in sorted.into_iter().map(Path::new) {
            // A file that conflicted after the snapshot must be resolved explicitly.
            if !(1..=3).any(|stage| index.get_path(path, stage).is_some()) {
                stage_path(&mut index, workdir, path)?;
            }
        }
    } else {
        let allowed: HashSet<&str> = paths.iter().map(String::as_str).collect();
        // Let libgit2 scan once, then accept literal paths without interpreting
        // any of the names from the snapshot as patterns.
        let mut filter = |path: &Path, _: &[u8]| {
            i32::from(!path.to_str().is_some_and(|name| allowed.contains(name)))
        };
        index
            .add_all(["*"], git2::IndexAddOption::DEFAULT, Some(&mut filter))
            .map_err(map_git_err)?;
    }
    index.write().map_err(map_git_err)
}

/// Restore the given literal file paths in the index to HEAD.
pub fn unstage_paths(repo: &Repository, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let head = match repo.head() {
        Ok(head) => Some(head.peel_to_tree().map_err(map_git_err)?),
        Err(error) if error.code() == ErrorCode::UnbornBranch => None,
        Err(error) => return Err(map_git_err(error)),
    };
    let mut index = repo.index().map_err(map_git_err)?;
    for name in paths {
        reject_escaping_syntax(name)?;
        let path = Path::new(name);
        if (1..=3).any(|stage| index.get_path(path, stage).is_some()) {
            index.conflict_remove(path).map_err(map_git_err)?;
        }
        let entry = match head.as_ref().map(|tree| tree.get_path(path)) {
            Some(Ok(entry)) if entry.kind() != Some(git2::ObjectType::Tree) => Some(entry),
            Some(Ok(_)) | None => None,
            Some(Err(error)) if error.code() == ErrorCode::NotFound => None,
            Some(Err(error)) => return Err(map_git_err(error)),
        };
        if let Some(entry) = entry {
            index
                .add(&IndexEntry {
                    ctime: IndexTime::new(0, 0),
                    mtime: IndexTime::new(0, 0),
                    dev: 0,
                    ino: 0,
                    mode: entry.filemode() as u32,
                    uid: 0,
                    gid: 0,
                    file_size: 0,
                    id: entry.id(),
                    flags: 0,
                    flags_extended: 0,
                    path: name.as_bytes().to_vec(),
                })
                .map_err(map_git_err)?;
        } else if index.get_path(path, 0).is_some() {
            index.remove(path, 0).map_err(map_git_err)?;
        }
    }
    index.write().map_err(map_git_err)
}

/// Stage every dirty path (tracked modifications + deletions + untracked).
pub fn stage_all(repo: &Repository) -> Result<()> {
    let mut index = repo.index().map_err(map_git_err)?;
    if !index.has_conflicts() {
        // Single-pass bulk staging avoids a separate status + rename scan and
        // avoids re-evaluating .gitignore rules per path.
        index
            .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
            .map_err(map_git_err)?;
        index.write().map_err(map_git_err)?;
        return Ok(());
    }
    drop(index);

    // Conservative fallback when merge conflicts exist so unresolved conflict
    // entries are not blindly cleared.
    let statuses = status_entries(repo, false)?;
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    for entry in statuses.iter() {
        let flags = entry.status();
        if flags.contains(Status::CONFLICTED) || worktree_kind(flags).is_none() {
            continue;
        }
        let Some(path) = worktree_entry_path(&entry) else {
            continue;
        };
        if seen.insert(path.clone()) {
            paths.push(path);
        }
    }
    stage_paths(repo, &paths)
}

/// Resolve MERGE_HEAD to the commit it names (the branch being merged in).
fn read_merge_head(repo: &Repository) -> Result<git2::Commit<'_>> {
    let raw = std::fs::read_to_string(repo.path().join("MERGE_HEAD")).map_err(|e| {
        AppError::unknown_with(
            codes::git::FS_ERROR,
            format!("read MERGE_HEAD: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    // An octopus merge (several heads) leaves one oid per line here;
    // committing it with a single extra parent would silently drop the
    // others from the history, so refuse with an actionable message.
    let (first, rest) = match raw.split_once('\n') {
        Some((first, rest)) => (first, rest.trim()),
        None => (raw.as_str(), ""),
    };
    if !rest.is_empty() {
        return Err(AppError::protocol(
            codes::git::GIT_ERROR,
            "octopus merge (multiple MERGE_HEAD entries) is not supported — finish or abort the merge with git",
        ));
    }
    let oid = git2::Oid::from_str(first.trim()).map_err(map_git_err)?;
    repo.find_commit(oid).map_err(map_git_err)
}

/// Create a commit from the current index. Returns new commit SHA.
/// Never auto-runs: caller must pass an explicit message (P1).
///
/// While a merge is in progress (MERGE_HEAD present) the commit finishes
/// the merge: MERGE_HEAD becomes the second parent and the merge state is
/// cleaned up afterwards — libgit2's `commit`, unlike the git CLI, leaves
/// MERGE_HEAD in place.
pub fn commit(repo: &Repository, message: &str) -> Result<String> {
    commit_inner(repo, message, None, CommitMode::Standard)
}

/// A working copy's HEAD and staged contents as shown to the user.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct CommitTarget {
    reference: String,
    head: Option<Oid>,
    index: u64,
    merge: Option<Oid>,
}

pub fn commit_target(repo: &Repository) -> Result<CommitTarget> {
    let index = repo.index().map_err(map_git_err)?;
    commit_target_with_index(repo, &index)
}

fn commit_target_with_index(repo: &Repository, index: &Index) -> Result<CommitTarget> {
    let reference = checked_out_ref(repo)?;
    let head = match repo.head() {
        Ok(head) => Some(head.peel_to_commit().map_err(map_git_err)?.id()),
        Err(error) if error.code() == ErrorCode::UnbornBranch => None,
        Err(error) => return Err(map_git_err(error)),
    };
    let merge = if super::conflict::is_merge_in_progress(repo) {
        Some(read_merge_head(repo)?.id())
    } else {
        None
    };
    let mut index_hash = DefaultHasher::new();
    for entry in index.iter() {
        (entry.path, entry.id, entry.mode, entry.flags).hash(&mut index_hash);
    }
    Ok(CommitTarget {
        reference,
        head,
        index: index_hash.finish(),
        merge,
    })
}

fn checked_out_ref(repo: &Repository) -> Result<String> {
    let head = repo.find_reference("HEAD").map_err(map_git_err)?;
    Ok(match head.kind() {
        Some(git2::ReferenceType::Symbolic) => head
            .symbolic_target()
            .map_err(map_git_err)?
            .ok_or_else(commit_target_changed)?
            .to_owned(),
        _ => "HEAD".into(),
    })
}

fn commit_target_changed() -> AppError {
    AppError::version_conflict(
        codes::git::COMMIT_TARGET_CHANGED,
        "The branch or staged changes changed. Review the refreshed changes before committing.",
    )
}

/// The ordinary commit action can complete a merge. Other operations
/// need their own continue command to preserve Git's sequencer state.
pub fn can_commit(repo: &Repository) -> bool {
    matches!(
        repo.state(),
        git2::RepositoryState::Clean | git2::RepositoryState::Merge
    )
}

/// Commit only the index and reference the user reviewed.
pub fn commit_at(repo: &Repository, message: &str, expected: &CommitTarget) -> Result<String> {
    commit_inner(repo, message, Some(expected), CommitMode::Standard)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CommitMode {
    Standard,
    Fixup,
}

fn ensure_clean_for_fixup(repo: &Repository) -> Result<()> {
    if crate::interactive_rebase::interactive_rebase_paused(repo) {
        return Err(AppError::protocol(
            codes::git::IREBASE_BLOCKED,
            "Continue or abort the paused interactive rebase before creating a fixup commit.",
        ));
    }
    if repo.state() != git2::RepositoryState::Clean {
        return Err(AppError::protocol(
            codes::git::PULL_OPERATION_IN_PROGRESS,
            "Finish or abort the current Git operation before creating a fixup commit.",
        ));
    }
    Ok(())
}

/// Format the subject line for a `fixup!` commit matching `git commit --fixup=<sha>`.
pub fn fixup_commit_message(target_summary: &str) -> String {
    format!("fixup! {}", target_summary.trim())
}

/// Create a `fixup! <target summary>` commit targeting a non-merge commit reachable from HEAD.
pub fn create_fixup_commit(repo: &Repository, target_sha: &str) -> Result<String> {
    create_fixup_commit_inner(repo, target_sha, None)
}

/// Create a `fixup! <target summary>` commit using the reviewed working-copy target.
pub fn create_fixup_commit_at(
    repo: &Repository,
    target_sha: &str,
    expected: &CommitTarget,
) -> Result<String> {
    create_fixup_commit_inner(repo, target_sha, Some(expected))
}

fn create_fixup_commit_inner(
    repo: &Repository,
    target_sha: &str,
    expected: Option<&CommitTarget>,
) -> Result<String> {
    ensure_clean_for_fixup(repo)?;
    if let Some(expected) = expected
        && commit_target(repo)? != *expected
    {
        return Err(commit_target_changed());
    }
    let target_oid = Oid::from_str(target_sha).map_err(|error| {
        AppError::protocol_with(
            codes::git::BAD_OID,
            format!("invalid commit id {target_sha}: {error}"),
            &[("oid", target_sha.to_owned()), ("error", error.to_string())],
        )
    })?;
    let target_commit = repo.find_commit(target_oid).map_err(|_| {
        AppError::protocol_with(
            codes::git::COMMIT_NOT_FOUND,
            format!("commit not found: {target_sha}"),
            &[("oid", target_sha.to_owned())],
        )
    })?;
    if target_commit.parent_count() > 1 {
        return Err(AppError::protocol(
            codes::git::FIXUP_MERGE_COMMIT,
            "cannot create a fixup commit targeting a merge commit",
        ));
    }
    let head_oid = repo
        .head()
        .map_err(|error| {
            if error.code() == git2::ErrorCode::UnbornBranch {
                AppError::protocol(codes::git::HEAD_UNBORN, "HEAD has no commits yet")
            } else {
                map_git_err(error)
            }
        })?
        .peel_to_commit()
        .map_err(map_git_err)?
        .id();
    let reachable = head_oid == target_oid
        || repo
            .graph_descendant_of(head_oid, target_oid)
            .map_err(map_git_err)?;
    if !reachable {
        return Err(AppError::protocol(
            codes::git::FIXUP_UNREACHABLE_COMMIT,
            "fixup target commit is not reachable from HEAD",
        ));
    }
    let summary = target_commit.summary().ok().flatten().unwrap_or("").trim();
    let subject = if summary.is_empty() {
        target_sha.get(..7).unwrap_or(target_sha)
    } else {
        summary
    };
    let message = fixup_commit_message(subject);
    commit_inner(repo, &message, expected, CommitMode::Fixup)
}

fn commit_inner(
    repo: &Repository,
    message: &str,
    expected: Option<&CommitTarget>,
    mode: CommitMode,
) -> Result<String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(AppError::protocol(
            codes::git::COMMIT_MESSAGE_EMPTY,
            "commit message cannot be empty",
        ));
    }

    let mut index = repo.index().map_err(map_git_err)?;
    let _index_lock = if expected.is_some() || mode == CommitMode::Fixup {
        Some(IndexLock::acquire(&index)?)
    } else {
        None
    };
    let mut transaction = if let Some(expected) = expected {
        let mut transaction = repo.transaction().map_err(map_git_err)?;
        transaction.lock_ref("HEAD").map_err(map_git_err)?;
        if checked_out_ref(repo)? != expected.reference {
            return Err(commit_target_changed());
        }
        if expected.reference != "HEAD" {
            transaction
                .lock_ref(&expected.reference)
                .map_err(map_git_err)?;
        }
        index.read(true).map_err(map_git_err)?;
        if mode == CommitMode::Fixup {
            ensure_clean_for_fixup(repo)?;
        }
        if !can_commit(repo) || commit_target_with_index(repo, &index)? != *expected {
            return Err(commit_target_changed());
        }
        Some(transaction)
    } else {
        if mode == CommitMode::Fixup {
            index.read(true).map_err(map_git_err)?;
            ensure_clean_for_fixup(repo)?;
        }
        None
    };
    let tree_oid = index.write_tree().map_err(map_git_err)?;
    let tree = repo.find_tree(tree_oid).map_err(map_git_err)?;
    let sig = commit_signature(repo)?;

    let parent_commit = match repo.head() {
        Ok(h) => Some(h.peel_to_commit().map_err(map_git_err)?),
        Err(e) if e.code() == git2::ErrorCode::UnbornBranch => None,
        Err(e) => return Err(map_git_err(e)),
    };

    let merge_head = if super::conflict::is_merge_in_progress(repo) {
        Some(read_merge_head(repo)?)
    } else {
        None
    };

    // Refuse empty commits (tree identical to parent) — except when
    // finishing a merge: an all-"ours" resolution yields the HEAD tree but
    // the commit is still required to record the second parent.
    if let Some(ref parent) = parent_commit {
        let parent_tree = parent.tree().map_err(map_git_err)?;
        if merge_head.is_none() && parent_tree.id() == tree.id() {
            return Err(AppError::protocol(
                codes::git::NOTHING_TO_COMMIT,
                "nothing to commit",
            ));
        }
    } else if tree.is_empty() {
        return Err(AppError::protocol(
            codes::git::NOTHING_TO_COMMIT,
            "nothing to commit",
        ));
    }

    let mut parents: Vec<&git2::Commit<'_>> = parent_commit.iter().collect();
    if let Some(ref merge_commit) = merge_head {
        parents.push(merge_commit);
    }
    let oid = if let (Some(transaction), Some(expected)) = (transaction.as_mut(), expected) {
        let oid = repo
            .commit(None, &sig, &sig, trimmed, &tree, &parents)
            .map_err(map_git_err)?;
        let reflog = format!("commit: {}", trimmed.lines().next().unwrap_or_default());
        transaction
            .set_target(&expected.reference, oid, Some(&sig), &reflog)
            .map_err(map_git_err)?;
        oid
    } else {
        repo.commit(Some("HEAD"), &sig, &sig, trimmed, &tree, &parents)
            .map_err(map_git_err)?
    };
    if let Some(transaction) = transaction {
        transaction.commit().map_err(map_git_err)?;
    }

    // Finishing a merge: clear MERGE_HEAD / MERGE_MSG / MERGE_MODE so
    // is_merge_in_progress (and the UI banner) settles. Best-effort, like
    // the other cleanup_state call sites (merge / revert / rebase).
    if merge_head.is_some() {
        let _ = repo.cleanup_state();
    }
    Ok(oid.to_string())
}

/// Amend HEAD: replace it with a new commit that has the same parents but
/// the current index as tree and `message` as message (`git commit --amend`).
/// Returns the new commit SHA. Never auto-runs: caller must pass an explicit
/// message after the user confirmed the history rewrite (P1).
///
/// Semantics match git: the original author (name/email/time) is preserved,
/// only the committer identity/timestamp is refreshed. Allowed with an empty
/// staged set — amending message-only is a legal `--amend` use.
pub fn amend_commit(repo: &Repository, message: &str) -> Result<String> {
    amend_commit_inner(repo, message, None)
}

/// Amend the branch and commit identified when the user confirmed the rewrite.
pub fn amend_commit_at(
    repo: &Repository,
    message: &str,
    branch: &str,
    head_oid: &str,
) -> Result<String> {
    amend_commit_inner(
        repo,
        message,
        Some(AmendExpectation::Head(branch, head_oid)),
    )
}

/// Amend only the commit and staged contents the user reviewed.
pub fn amend_reviewed(
    repo: &Repository,
    message: &str,
    branch: &str,
    head_oid: &str,
    expected: &CommitTarget,
) -> Result<String> {
    amend_commit_inner(
        repo,
        message,
        Some(AmendExpectation::Reviewed {
            branch,
            head_oid,
            expected,
        }),
    )
}

#[derive(Clone, Copy)]
enum AmendExpectation<'a> {
    Head(&'a str, &'a str),
    Reviewed {
        branch: &'a str,
        head_oid: &'a str,
        expected: &'a CommitTarget,
    },
}

fn amend_target_changed() -> AppError {
    AppError::protocol(
        codes::git::AMEND_TARGET_CHANGED,
        "the branch or HEAD changed after amend was confirmed",
    )
}

struct IndexLock(PathBuf);

impl IndexLock {
    fn acquire(index: &git2::Index) -> Result<Self> {
        let index_path = index.path().ok_or_else(|| {
            map_git_err(git2::Error::from_str(
                "this repository has no on-disk index",
            ))
        })?;
        let mut path = index_path.as_os_str().to_os_string();
        path.push(".lock");
        let path = PathBuf::from(path);
        // Git checkout and stage use this same lock. Keep it until the
        // rewrite's ref update is finished, including on a stale target.
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| {
                map_git_err(git2::Error::from_str(&format!(
                    "failed to lock the index: {error}"
                )))
            })?;
        Ok(Self(path))
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn amend_commit_inner(
    repo: &Repository,
    message: &str,
    expected: Option<AmendExpectation<'_>>,
) -> Result<String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(AppError::protocol(
            codes::git::COMMIT_MESSAGE_EMPTY,
            "commit message cannot be empty",
        ));
    }
    let mut index = repo.index().map_err(map_git_err)?;
    let _index_lock = expected.map(|_| IndexLock::acquire(&index)).transpose()?;
    // An explicit amend also holds HEAD's symbolic ref, so a checkout can't
    // retarget it between checking the selection and moving its branch.
    let mut head_lock = expected
        .map(|_| repo.transaction())
        .transpose()
        .map_err(map_git_err)?;
    if let Some(lock) = &mut head_lock {
        lock.lock_ref("HEAD").map_err(map_git_err)?;
        index.read(true).map_err(map_git_err)?;
    }
    if super::conflict::is_merge_in_progress(repo) {
        return Err(AppError::protocol(
            codes::git::AMEND_MERGE_IN_PROGRESS,
            "amend is not allowed while a merge is in progress — finish or abort the merge first",
        ));
    }
    let head = match repo.head() {
        Ok(h) => h,
        Err(e) if e.code() == git2::ErrorCode::UnbornBranch => {
            return Err(AppError::protocol(
                codes::git::HEAD_UNBORN,
                "no commit to amend — HEAD is unborn",
            ));
        }
        Err(e) => return Err(map_git_err(e)),
    };
    if !head.is_branch() {
        // Detached HEAD has no branch to move; refuse like `reset_head_hard`.
        return Err(AppError::protocol(
            codes::git::RESET_DETACHED_HEAD,
            "detached HEAD — checkout a branch before amending",
        ));
    }
    let branch_ref = head.name().unwrap_or("HEAD");
    let old_commit = head.peel_to_commit().map_err(map_git_err)?;
    if let Some(expected) = expected {
        let (branch, oid) = match expected {
            AmendExpectation::Head(branch, oid) => (branch, oid),
            AmendExpectation::Reviewed {
                branch, head_oid, ..
            } => (branch, head_oid),
        };
        if head.shorthand().ok() != Some(branch) || old_commit.id().to_string() != oid {
            return Err(amend_target_changed());
        }
        if let AmendExpectation::Reviewed { expected, .. } = expected
            && (repo.state() != git2::RepositoryState::Clean
                || commit_target_with_index(repo, &index)? != *expected)
        {
            return Err(commit_target_changed());
        }
    }

    let tree_oid = index.write_tree().map_err(map_git_err)?;
    let tree = repo.find_tree(tree_oid).map_err(map_git_err)?;

    // Git treats a shallow boundary commit as a root for --amend. Outside
    // that boundary, a missing parent is an error instead of a dropped edge.
    let shallow_root = if repo.is_shallow() {
        let shallow = std::fs::read_to_string(repo.commondir().join("shallow"))
            .map_err(|error| map_git_err(git2::Error::from_str(&error.to_string())))?;
        let old_oid = old_commit.id().to_string();
        shallow.lines().any(|boundary| boundary.trim() == old_oid)
    } else {
        false
    };
    let parents = if shallow_root {
        Vec::new()
    } else {
        (0..old_commit.parent_count())
            .map(|i| old_commit.parent(i))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(map_git_err)?
    };
    let parents: Vec<_> = parents.iter().collect();
    let original_author = old_commit.author();
    let committer = commit_signature(repo)?;
    let oid = repo
        .commit(None, &original_author, &committer, trimmed, &tree, &parents)
        .map_err(map_git_err)?;

    // Move the branch to the rewritten commit, recording a dedicated
    // `commit (amend)` reflog entry (what `git commit --amend` writes) so
    // the undo panel classifies and can restore the pre-amend commit.
    // libgit2 mirrors the update into HEAD's reflog too when the branch is
    // checked out (same as git), so the Reflog panel sees it without extra
    // bookkeeping here.
    let reflog_msg = format!("commit (amend): {}", trimmed.lines().next().unwrap_or(""));
    repo.reference_matching(branch_ref, oid, true, old_commit.id(), &reflog_msg)
        .map_err(|error| {
            if error.code() == git2::ErrorCode::Modified {
                amend_target_changed()
            } else {
                map_git_err(error)
            }
        })?;

    Ok(oid.to_string())
}

/// Discard unstaged worktree changes for `paths` (≡ `git restore <path>`).
///
/// Paths tracked in the index are restored from the index (covers modified
/// and deleted-in-worktree files); untracked files are removed from disk.
pub fn discard_worktree_changes(repo: &Repository, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut index = repo.index().map_err(map_git_err)?;
    let workdir = repo.workdir().ok_or_else(|| {
        AppError::protocol(codes::git::BARE_REPO, "bare repository has no worktree")
    })?;

    let mut tracked: Vec<String> = Vec::new();
    for path in paths {
        // Shared guard: same bar as resolve/stage (see worktree_guard).
        ensure_path_in_workdir(workdir, path)?;
        let abs = workdir.join(path);

        let status = repo.status_file(Path::new(path)).map_err(map_git_err)?;
        if status.contains(Status::CONFLICTED) {
            // Stage 0 is absent during a conflict — deleting here would
            // destroy one side of it.
            return Err(AppError::protocol_with(
                codes::git::DISCARD_CONFLICTED,
                format!("resolve conflicts before discarding: {path}"),
                &[("path", path.clone())],
            ));
        }
        if status.contains(Status::WT_NEW) {
            match std::fs::remove_file(&abs) {
                Ok(()) => {}
                // Already gone — treat as discarded.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(AppError::unknown_with(
                        codes::git::FS_ERROR,
                        format!("fs: {e}"),
                        &[("error", e.to_string())],
                    ));
                }
            }
        } else if !status.is_empty() {
            tracked.push(path.clone());
        }
        // Empty status = clean at HEAD, nothing to discard.
    }

    if !tracked.is_empty() {
        // Restore worktree copies from the index without touching it.
        let mut opts = git2::build::CheckoutBuilder::new();
        opts.force()
            .update_index(false)
            .disable_pathspec_match(true);
        for path in &tracked {
            opts.path(path.as_str()).map_err(map_git_err)?;
        }
        repo.checkout_index(Some(&mut index), Some(&mut opts))
            .map_err(map_git_err)?;
    }
    Ok(())
}

/// Append `pattern` to the repo-root `.gitignore`. Idempotent per line.
/// Note: `.gitignore` only affects untracked paths (standard Git behavior).
pub fn ignore_path(repo: &Repository, pattern: &str) -> Result<()> {
    if pattern.trim().is_empty() || pattern.contains('\n') {
        return Err(AppError::protocol(
            codes::git::INVALID_IGNORE_PATTERN,
            "invalid ignore pattern",
        ));
    }
    let workdir = repo.workdir().ok_or_else(|| {
        AppError::protocol(codes::git::BARE_REPO, "bare repository has no worktree")
    })?;
    let gitignore = workdir.join(".gitignore");
    // Missing file is the normal first-run case — treat as empty. Any other
    // read error (e.g. non-UTF-8 bytes) must abort rather than overwrite the
    // user's existing rules with an almost-empty file below.
    let existing = match std::fs::read_to_string(&gitignore) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            return Err(AppError::unknown_with(
                codes::git::READ_GITIGNORE,
                format!("fs: read .gitignore: {e}"),
                &[("error", e.to_string())],
            ));
        }
    };

    if existing.lines().any(|line| line == pattern) {
        return Ok(());
    }
    let mut next = existing;
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    next.push_str(pattern);
    next.push('\n');
    std::fs::write(&gitignore, next).map_err(|e| {
        AppError::unknown_with(
            codes::git::WRITE_GITIGNORE,
            format!("fs: write .gitignore: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conflict::{is_merge_in_progress, resolve_conflict};
    use crate::test_helpers::{build_conflicted_merge, build_linear_repo};
    use std::fs;

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }

    /// `core.autocrlf` turns LF into CRLF on checkout on Windows; compare
    /// line-ending-insensitively.
    fn normalize(text: &str) -> String {
        text.replace("\r\n", "\n")
    }

    #[test]
    fn line_counts_keep_staged_and_worktree_changes_separate() {
        let (path, repo) = build_linear_repo(1);
        fs::write(path.join("file0.txt"), "v0\nstaged\n").unwrap();
        stage_paths(&repo, &["file0.txt".into()]).unwrap();
        fs::write(path.join("file0.txt"), "v0\nworking\ncopy\n").unwrap();
        fs::write(path.join("new[1].txt"), "untracked\nnew\n").unwrap();
        fs::write(path.join("binary.bin"), b"\0\xff\0").unwrap();
        fs::write(path.join("large.txt"), vec![b'a'; 512 * 1024 + 1]).unwrap();

        let snapshot = status(&repo, "r-1").unwrap();
        let counts = line_counts(&repo, &snapshot.files).unwrap();
        assert_eq!(counts.get(&(true, "file0.txt".into())), Some(&(1, 0)));
        assert_eq!(counts.get(&(false, "file0.txt".into())), Some(&(2, 1)));
        assert_eq!(counts.get(&(false, "new[1].txt".into())), Some(&(2, 0)));
        assert!(!counts.contains_key(&(false, "binary.bin".into())));
        assert!(!counts.contains_key(&(false, "large.txt".into())));
        assert_eq!(status(&repo, "r-1").unwrap(), snapshot);
        cleanup(&path);
    }

    #[test]
    fn commit_while_merging_records_second_parent_and_cleans_up() {
        let (path, repo, feature_tip) = build_conflicted_merge();

        // Resolving the last conflict does not end the merge by itself.
        resolve_conflict(&repo, "file0.txt", "resolved\n").unwrap();
        assert!(is_merge_in_progress(&repo));

        let sha = commit(&repo, "merge feature").unwrap();
        let done = repo
            .find_commit(git2::Oid::from_str(&sha).unwrap())
            .unwrap();

        // The commit is a real merge commit: HEAD + the merged branch tip.
        assert_eq!(done.parent_count(), 2);
        assert_eq!(done.parent_id(1).unwrap(), feature_tip);
        // Merge state files are gone, so the UI banner can settle.
        assert!(!is_merge_in_progress(&repo));
        assert!(!repo.path().join("MERGE_MSG").exists());

        cleanup(&path);
    }

    #[test]
    fn commit_while_merging_allows_tree_identical_to_head() {
        let (path, repo, feature_tip) = build_conflicted_merge();

        // All-"ours" resolution: the tree ends up identical to HEAD's, and
        // the empty-commit refusal must not block finishing the merge.
        resolve_conflict(&repo, "file0.txt", "main\n").unwrap();
        let sha = commit(&repo, "merge feature").unwrap();
        let done = repo
            .find_commit(git2::Oid::from_str(&sha).unwrap())
            .unwrap();

        assert_eq!(done.parent_count(), 2);
        assert_eq!(done.parent_id(1).unwrap(), feature_tip);
        assert!(!is_merge_in_progress(&repo));

        cleanup(&path);
    }

    #[test]
    fn commit_refuses_empty_tree_without_merge() {
        let (path, repo) = build_linear_repo(1);

        // No MERGE_HEAD: tree == HEAD tree stays a refused empty commit.
        let err = commit(&repo, "empty").unwrap_err();
        assert_eq!(err.code(), codes::git::NOTHING_TO_COMMIT);

        cleanup(&path);
    }

    #[test]
    fn commit_with_unparseable_merge_head_fails_and_keeps_state() {
        let (path, repo, _feature_tip) = build_conflicted_merge();
        resolve_conflict(&repo, "file0.txt", "resolved\n").unwrap();
        fs::write(repo.path().join("MERGE_HEAD"), "not-an-oid\n").unwrap();

        // Fail-safe: committing fails, the merge state is untouched.
        let err = commit(&repo, "merge feature").unwrap_err();
        assert_eq!(err.code(), codes::git::GIT_ERROR);
        assert!(is_merge_in_progress(&repo));

        cleanup(&path);
    }

    #[test]
    fn commit_refuses_octopus_merge_head() {
        let (path, repo, feature_tip) = build_conflicted_merge();
        resolve_conflict(&repo, "file0.txt", "resolved\n").unwrap();
        let tip = feature_tip.to_string();
        fs::write(repo.path().join("MERGE_HEAD"), format!("{tip}\n{tip}\n")).unwrap();

        let err = commit(&repo, "merge feature").unwrap_err();
        assert_eq!(err.code(), codes::git::GIT_ERROR);
        assert!(err.message().contains("octopus"));
        assert!(is_merge_in_progress(&repo));

        cleanup(&path);
    }

    #[test]
    fn amend_replaces_head_and_reflogs_amend() {
        let (path, repo) = build_linear_repo(2);
        let old_head = repo.head().unwrap().peel_to_commit().unwrap();
        let old_sha = old_head.id();
        let old_parent = old_head.parent_id(0).unwrap();

        fs::write(path.join("late.txt"), "forgotten\n").unwrap();
        stage_paths(&repo, &["late.txt".into()]).unwrap();
        let new_sha = amend_commit(&repo, "amended: two files").unwrap();

        let head = repo.head().unwrap().peel_to_commit().unwrap();
        assert_ne!(head.id(), old_sha, "HEAD must move to the rewritten commit");
        assert_eq!(head.id().to_string(), new_sha);
        assert_eq!(
            head.parent_id(0).unwrap(),
            old_parent,
            "parents must be preserved"
        );
        assert_eq!(head.message().unwrap(), "amended: two files");
        // The forgotten file is now part of HEAD and the worktree is clean.
        assert!(status(&repo, "r-1").unwrap().files.is_empty());

        let log = repo.reflog("HEAD").unwrap();
        let entry = log.get(0).unwrap();
        assert!(
            entry
                .message()
                .ok()
                .flatten()
                .is_some_and(|msg| msg.starts_with("commit (amend):"))
        );
        assert_eq!(entry.id_old(), old_sha);
        assert_eq!(entry.id_new().to_string(), new_sha);
        let branch_log = repo.reflog("refs/heads/main").unwrap();
        let branch_entry = branch_log.get(0).unwrap();
        assert!(
            branch_entry
                .message()
                .ok()
                .flatten()
                .is_some_and(|msg| msg.starts_with("commit (amend):"))
        );

        cleanup(&path);
    }

    #[test]
    fn amend_preserves_author_and_refreshes_committer() {
        let (path, repo) = build_linear_repo(1);
        let old_head = repo.head().unwrap().peel_to_commit().unwrap();
        let old_author = old_head.author();

        fs::write(path.join("late.txt"), "x\n").unwrap();
        stage_paths(&repo, &["late.txt".into()]).unwrap();
        amend_commit(&repo, "amended: author kept").unwrap();

        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let author = head.author();
        assert_eq!(author.name(), old_author.name(), "author name preserved");
        assert_eq!(author.email(), old_author.email(), "author email preserved");
        assert_eq!(
            author.when().seconds(),
            old_author.when().seconds(),
            "author time preserved (git --amend semantics)"
        );

        cleanup(&path);
    }

    #[test]
    fn amend_with_empty_index_only_rewrites_message() {
        let (path, repo) = build_linear_repo(2);
        let old_head = repo.head().unwrap().peel_to_commit().unwrap();
        let old_tree = old_head.tree().unwrap().id();

        // Nothing staged — message-only amend is a legal `--amend` use.
        amend_commit(&repo, "amended: fix typo").unwrap();

        let head = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(head.tree().unwrap().id(), old_tree, "tree unchanged");
        assert_eq!(head.message().unwrap(), "amended: fix typo");

        cleanup(&path);
    }

    #[test]
    fn amend_refuses_unborn_and_detached_and_merge() {
        let (path, repo) = build_linear_repo(1);

        // Detached HEAD.
        let tip = repo.head().unwrap().peel_to_commit().unwrap();
        repo.set_head_detached(tip.id()).unwrap();
        let err = amend_commit(&repo, "nope").unwrap_err();
        assert_eq!(err.code(), codes::git::RESET_DETACHED_HEAD);

        // Merge in progress.
        repo.set_head("refs/heads/main").unwrap();
        fs::write(repo.path().join("MERGE_HEAD"), format!("{}\n", tip.id())).unwrap();
        let err = amend_commit(&repo, "nope").unwrap_err();
        assert_eq!(err.code(), codes::git::AMEND_MERGE_IN_PROGRESS);

        cleanup(&path);
    }

    #[test]
    fn amend_refuses_empty_message() {
        let (path, repo) = build_linear_repo(1);
        let err = amend_commit(&repo, "   ").unwrap_err();
        assert_eq!(err.code(), codes::git::COMMIT_MESSAGE_EMPTY);
        cleanup(&path);
    }

    #[test]
    fn amend_refuses_to_rewrite_a_different_branch_or_head() {
        let (path, repo) = build_linear_repo(2);
        let tip = repo.head().unwrap().peel_to_commit().unwrap();
        let previous = tip.parent_id(0).unwrap().to_string();
        let head = tip.id().to_string();
        for (branch, oid) in [("other", head.as_str()), ("main", previous.as_str())] {
            let error = amend_commit_at(&repo, "revised", branch, oid).unwrap_err();
            assert_eq!(error.code(), codes::git::AMEND_TARGET_CHANGED);
            assert_eq!(repo.head().unwrap().target(), Some(tip.id()));
        }
        amend_commit_at(&repo, "revised", "main", &head).unwrap();
        assert_eq!(
            repo.head()
                .unwrap()
                .peel_to_commit()
                .unwrap()
                .message()
                .unwrap(),
            "revised"
        );
        cleanup(&path);
    }

    #[test]
    fn reviewed_amend_rejects_a_changed_index() {
        let (path, repo) = build_linear_repo(2);
        let head = repo.head().unwrap().target().unwrap();
        let reviewed = commit_target(&repo).unwrap();
        fs::write(path.join("staged-later.txt"), "unreviewed staged change\n").unwrap();
        stage_paths(&repo, &["staged-later.txt".into()]).unwrap();

        let error =
            amend_reviewed(&repo, "revised", "main", &head.to_string(), &reviewed).unwrap_err();
        assert_eq!(error.code(), codes::git::COMMIT_TARGET_CHANGED);
        assert_eq!(repo.head().unwrap().target(), Some(head));
        assert!(
            repo.index()
                .unwrap()
                .get_path(Path::new("staged-later.txt"), 0)
                .is_some()
        );

        let reviewed = commit_target(&repo).unwrap();
        amend_reviewed(&repo, "revised", "main", &head.to_string(), &reviewed).unwrap();
        let amended = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(amended.message().unwrap(), "revised");
        assert!(
            amended
                .tree()
                .unwrap()
                .get_path(Path::new("staged-later.txt"))
                .is_ok()
        );
        cleanup(&path);
    }

    #[test]
    fn confirmed_amend_respects_checkout_and_index_locks() {
        let (path, repo) = build_linear_repo(2);
        let original = repo.head().unwrap().target().unwrap();
        let oid = original.to_string();
        let index_lock = repo.path().join("index.lock");

        fs::write(&index_lock, b"other process").unwrap();
        assert!(amend_commit_at(&repo, "revised", "main", &oid).is_err());
        assert_eq!(fs::read(&index_lock).unwrap(), b"other process");
        fs::remove_file(&index_lock).unwrap();

        let mut checkout = repo.transaction().unwrap();
        checkout.lock_ref("HEAD").unwrap();
        assert!(amend_commit_at(&repo, "revised", "main", &oid).is_err());
        assert!(!index_lock.exists());
        assert_eq!(repo.head().unwrap().target(), Some(original));
        drop(checkout);

        let revised = amend_commit_at(&repo, "revised", "main", &oid).unwrap();
        let log = repo.reflog("HEAD").unwrap();
        let entry = log.get(0).unwrap();
        assert!(
            entry
                .message()
                .ok()
                .flatten()
                .is_some_and(|msg| msg.starts_with("commit (amend):"))
        );
        assert_eq!(entry.id_old().to_string(), oid);
        assert_eq!(entry.id_new().to_string(), revised);
        assert!(!index_lock.exists());
        cleanup(&path);
    }

    #[test]
    fn amend_uses_a_root_only_at_a_recorded_shallow_boundary() {
        let (path, repo) = build_linear_repo(1);
        let tree = repo.head().unwrap().peel_to_commit().unwrap().tree_id();
        let missing = "1234567890123456789012345678901234567890";
        let parent = git2::Oid::from_str(missing).unwrap();
        assert!(!repo.odb().unwrap().exists(parent));
        let raw = format!(
            "tree {tree}\nparent {missing}\nauthor Fixture <test@example.invalid> 1704067200 +0000\n\
             committer Fixture <test@example.invalid> 1704067200 +0000\n\nshallow tip\n"
        );
        let tip = repo
            .odb()
            .unwrap()
            .write(git2::ObjectType::Commit, raw.as_bytes())
            .unwrap();
        repo.reference("refs/heads/main", tip, true, "shallow test tip")
            .unwrap();
        assert!(amend_commit_at(&repo, "new message", "main", &tip.to_string()).is_err());
        assert_eq!(repo.head().unwrap().target(), Some(tip));
        fs::write(repo.commondir().join("shallow"), format!("{tip}\n")).unwrap();
        let repo = Repository::open(&path).unwrap();
        amend_commit_at(&repo, "new message", "main", &tip.to_string()).unwrap();
        let revised = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(revised.parent_count(), 0);
        assert_eq!(revised.message().unwrap(), "new message");
        cleanup(&path);
    }

    #[test]
    fn status_sees_modified_and_untracked() {
        let (path, repo) = build_linear_repo(2);
        fs::write(path.join("file1.txt"), "changed\n").unwrap();
        fs::write(path.join("new.txt"), "fresh\n").unwrap();

        let wc = status(&repo, "r-1").unwrap();
        cleanup(&path);

        assert!(
            wc.files
                .iter()
                .any(|f| f.path == "file1.txt" && !f.staged && f.kind == FileStatusKind::Modified),
            "expected unstaged modified file1.txt, got {:?}",
            wc.files
        );
        assert!(
            wc.files
                .iter()
                .any(|f| f.path == "new.txt" && !f.staged && f.kind == FileStatusKind::Untracked),
            "expected untracked new.txt, got {:?}",
            wc.files
        );
    }

    #[test]
    fn stage_then_commit_roundtrip() {
        let (path, repo) = build_linear_repo(1);
        fs::write(path.join("extra.txt"), "x\n").unwrap();
        stage_paths(&repo, &["extra.txt".into()]).unwrap();
        let wc = status(&repo, "r-1").unwrap();
        assert!(wc.files.iter().any(|f| f.path == "extra.txt" && f.staged));

        let sha = commit(&repo, "add extra").unwrap();
        assert_eq!(sha.len(), 40);
        let wc = status(&repo, "r-1").unwrap();
        assert!(
            wc.files.is_empty(),
            "clean after commit, got {:?}",
            wc.files
        );
        cleanup(&path);
    }

    #[test]
    fn guarded_commit_requires_the_reviewed_index_and_reference() {
        let (path, repo) = build_linear_repo(1);
        let parent = repo.head().unwrap().peel_to_commit().unwrap();
        let original = parent.id();
        fs::write(path.join("review.txt"), "first").unwrap();
        stage_paths(&repo, &["review.txt".into()]).unwrap();
        let expected = commit_target(&repo).unwrap();

        fs::write(path.join("review.txt"), "second").unwrap();
        stage_paths(&repo, &["review.txt".into()]).unwrap();
        assert_eq!(
            commit_at(&repo, "reviewed", &expected).unwrap_err().code(),
            codes::git::COMMIT_TARGET_CHANGED
        );
        assert_eq!(repo.head().unwrap().target(), Some(original));

        let expected = commit_target(&repo).unwrap();
        repo.branch("same-tip", &parent, false).unwrap();
        repo.set_head("refs/heads/same-tip").unwrap();
        assert_eq!(
            commit_at(&repo, "reviewed", &expected).unwrap_err().code(),
            codes::git::COMMIT_TARGET_CHANGED
        );

        let expected = commit_target(&repo).unwrap();
        let sha = commit_at(&repo, "reviewed", &expected).unwrap();
        assert_eq!(repo.head().unwrap().target().unwrap().to_string(), sha);
        assert_eq!(
            repo.find_reference("refs/heads/same-tip")
                .unwrap()
                .peel_to_commit()
                .unwrap()
                .parent_id(0)
                .unwrap(),
            original
        );
        cleanup(&path);
    }

    #[test]
    fn unstage_returns_to_untracked() {
        let (path, repo) = build_linear_repo(1);
        fs::write(path.join("u.txt"), "u\n").unwrap();
        stage_paths(&repo, &["u.txt".into()]).unwrap();
        unstage_paths(&repo, &["u.txt".into()]).unwrap();
        let wc = status(&repo, "r-1").unwrap();
        cleanup(&path);
        assert!(
            wc.files.iter().any(|f| f.path == "u.txt" && !f.staged),
            "expected unstaged after unstage: {:?}",
            wc.files
        );
    }

    #[cfg(unix)]
    #[test]
    fn unstage_treats_a_wildcard_filename_literally() {
        let (path, repo) = build_linear_repo(1);
        fs::write(path.join("a*.txt"), "literal").unwrap();
        fs::write(path.join("abc.txt"), "other").unwrap();
        stage_paths(&repo, &["a*.txt".into(), "abc.txt".into()]).unwrap();

        unstage_paths(&repo, &["a*.txt".into()]).unwrap();
        let wc = status(&repo, "r-1").unwrap();
        cleanup(&path);

        assert!(
            wc.files
                .iter()
                .any(|file| file.path == "a*.txt" && !file.staged)
        );
        assert!(
            wc.files
                .iter()
                .any(|file| file.path == "abc.txt" && file.staged)
        );
    }

    #[test]
    fn unstaging_both_sides_of_a_rename_keeps_the_worktree_rename() {
        let (path, repo) = build_linear_repo(1);
        fs::rename(path.join("file0.txt"), path.join("moved.txt")).unwrap();
        let rename = status(&repo, "r-1")
            .unwrap()
            .files
            .into_iter()
            .find(|file| !file.staged && file.kind == FileStatusKind::Renamed)
            .expect("unstaged rename");
        assert_eq!(rename.path, "moved.txt");
        assert_eq!(rename.old_path.as_deref(), Some("file0.txt"));
        let paths = [rename.path, rename.old_path.unwrap()];
        stage_paths(&repo, &paths).unwrap();
        let index = repo.index().unwrap();
        assert!(index.get_path(Path::new("moved.txt"), 0).is_some());
        assert!(index.get_path(Path::new("file0.txt"), 0).is_none());
        unstage_paths(&repo, &paths).unwrap();
        let wc = status(&repo, "r-1").unwrap();

        assert!(!wc.files.iter().any(|file| file.staged));
        assert!(path.join("moved.txt").exists());
        assert!(!path.join("file0.txt").exists());
        cleanup(&path);
    }

    #[test]
    fn discard_restores_modified_file_from_index() {
        let (path, repo) = build_linear_repo(2);
        fs::write(path.join("file1.txt"), "hacked\n").unwrap();

        discard_worktree_changes(&repo, &["file1.txt".into()]).unwrap();

        let restored = fs::read_to_string(path.join("file1.txt")).unwrap();
        let wc = status(&repo, "r-1").unwrap();
        cleanup(&path);
        assert_eq!(
            normalize(&restored),
            "v1\n",
            "worktree should match index content"
        );
        assert!(
            !wc.files.iter().any(|f| f.path == "file1.txt" && !f.staged),
            "no unstaged entry expected after discard: {:?}",
            wc.files
        );
    }

    #[test]
    fn discard_removes_untracked_file() {
        let (path, repo) = build_linear_repo(1);
        fs::write(path.join("fresh.txt"), "x\n").unwrap();

        discard_worktree_changes(&repo, &["fresh.txt".into()]).unwrap();

        let gone = !path.join("fresh.txt").exists();
        let wc = status(&repo, "r-1").unwrap();
        cleanup(&path);
        assert!(gone, "untracked file should be deleted");
        assert!(!wc.files.iter().any(|f| f.path == "fresh.txt"));
    }

    #[test]
    fn discard_restores_deleted_worktree_file() {
        let (path, repo) = build_linear_repo(1);
        fs::remove_file(path.join("file0.txt")).unwrap();
        assert!(!path.join("file0.txt").exists());

        discard_worktree_changes(&repo, &["file0.txt".into()]).unwrap();

        let restored = fs::read_to_string(path.join("file0.txt")).unwrap();
        cleanup(&path);
        assert_eq!(
            normalize(&restored),
            "v0\n",
            "deleted file should be recreated"
        );
    }

    #[test]
    fn ignore_appends_pattern_and_hides_path_from_status() {
        let (path, repo) = build_linear_repo(1);
        fs::write(path.join("gen.tmp"), "junk\n").unwrap();

        ignore_path(&repo, "*.tmp").unwrap();
        ignore_path(&repo, "*.tmp").unwrap(); // idempotent

        let gitignore = fs::read_to_string(path.join(".gitignore")).unwrap();
        let wc = status(&repo, "r-1").unwrap();
        cleanup(&path);
        assert_eq!(gitignore.lines().filter(|l| *l == "*.tmp").count(), 1);
        assert!(!wc.files.iter().any(|f| f.path == "gen.tmp"));
    }

    #[test]
    fn discard_restores_partial_staged_state_from_index() {
        let (path, repo) = build_linear_repo(2); // file1.txt = "v1\n" at HEAD
        fs::write(path.join("file1.txt"), "v2\n").unwrap();
        stage_paths(&repo, &["file1.txt".into()]).unwrap();
        fs::write(path.join("file1.txt"), "v3\n").unwrap();

        discard_worktree_changes(&repo, &["file1.txt".into()]).unwrap();

        let restored = fs::read_to_string(path.join("file1.txt")).unwrap();
        let wc = status(&repo, "r-1").unwrap();
        cleanup(&path);
        assert_eq!(
            normalize(&restored),
            "v2\n",
            "discard restores the staged version"
        );
        assert!(
            wc.files.iter().any(|f| f.path == "file1.txt" && f.staged),
            "staged v2 entry must survive discard: {:?}",
            wc.files
        );
    }

    #[test]
    fn discard_rejects_paths_outside_worktree() {
        let (path, repo) = build_linear_repo(1);

        let err = discard_worktree_changes(&repo, &["../outside.txt".into()])
            .expect_err("path escaping worktree must be rejected");
        cleanup(&path);
        assert_eq!(err.category(), "Protocol");
    }

    #[test]
    fn stage_paths_rejects_escaping_paths() {
        let (path, repo) = build_linear_repo(1);
        for evil in [
            "../outside.txt",
            "sub/../../outside.txt",
            "/abs/path.txt",
            "..\\win-outside.txt",
            "C:evil.txt",
        ] {
            let err =
                stage_paths(&repo, &[evil.into()]).expect_err("escaping path must be rejected");
            assert_eq!(
                err.code(),
                codes::git::PATH_ESCAPES_WORKTREE,
                "wrong code for {evil}"
            );
        }
        // Sibling repo-layout neighbour must not have been staged/written.
        assert!(repo.statuses(None).unwrap().is_empty());
        cleanup(&path);
    }

    #[test]
    fn stage_all_stages_modifications_untracked_and_deletions_while_respecting_gitignore() {
        let (path, repo) = build_linear_repo(2);
        fs::write(path.join(".gitignore"), "*.ignored\n").unwrap();
        fs::write(path.join("file0.txt"), "modified\n").unwrap();
        fs::remove_file(path.join("file1.txt")).unwrap();
        fs::write(path.join("brand_new.txt"), "new\n").unwrap();
        fs::write(path.join("skip.ignored"), "ignored\n").unwrap();

        stage_all(&repo).unwrap();
        let wc = status(&repo, "r-1").unwrap();
        cleanup(&path);

        assert!(
            wc.files.iter().all(|f| f.staged),
            "all dirty entries should be staged: {:?}",
            wc.files
        );
        assert!(
            wc.files
                .iter()
                .any(|f| f.path == "file0.txt" && f.kind == FileStatusKind::Modified)
        );
        assert!(
            wc.files
                .iter()
                .any(|f| f.path == "file1.txt" && f.kind == FileStatusKind::Deleted)
        );
        assert!(
            wc.files
                .iter()
                .any(|f| f.path == "brand_new.txt" && f.kind == FileStatusKind::Added)
        );
        assert!(!wc.files.iter().any(|f| f.path == "skip.ignored"));
    }

    #[test]
    fn stage_snapshot_paths_keeps_later_unseen_changes_out_of_the_index() {
        let (path, repo) = build_linear_repo(5);
        fs::create_dir(path.join("nested")).unwrap();
        fs::write(path.join("file0.txt"), "first staged version\n").unwrap();
        fs::write(path.join("file3.txt"), "keep this staged version\n").unwrap();
        stage_paths(&repo, &["file0.txt".into(), "file3.txt".into()]).unwrap();
        fs::write(path.join("file0.txt"), "reviewed unstaged version\n").unwrap();
        fs::remove_file(path.join("file1.txt")).unwrap();
        fs::rename(path.join("file2.txt"), path.join("nested/renamed.txt")).unwrap();
        fs::write(path.join("nested/reviewed[1].txt"), "reviewed\n").unwrap();

        let snapshot = status(&repo, "r-1").unwrap();
        assert!(snapshot.files.iter().any(|file| {
            !file.staged
                && file.old_path.as_deref() == Some("file2.txt")
                && file.path == "nested/renamed.txt"
        }));
        let paths: Vec<_> = snapshot
            .files
            .into_iter()
            .filter(|file| !file.staged)
            .flat_map(|file| [Some(file.path), file.old_path].into_iter().flatten())
            .collect();

        fs::write(path.join(".unseen"), "outside the displayed snapshot\n").unwrap();
        fs::write(path.join("nested/reviewed1.txt"), "also unseen\n").unwrap();
        fs::write(path.join("file3.txt"), "unseen edit above staged content\n").unwrap();
        fs::remove_file(path.join("file4.txt")).unwrap();

        stage_snapshot_paths(&repo, &paths).unwrap();

        let index = repo.index().unwrap();
        let entry = |name| index.get_path(Path::new(name), 0);
        for (name, expected) in [
            ("file0.txt", "reviewed unstaged version\n"),
            ("file3.txt", "keep this staged version\n"),
            ("nested/renamed.txt", "v2\n"),
            ("nested/reviewed[1].txt", "reviewed\n"),
        ] {
            let blob = repo.find_blob(entry(name).unwrap().id).unwrap();
            assert_eq!(blob.content(), expected.as_bytes(), "{name}");
        }
        assert!(entry("file4.txt").is_some(), "unseen deletion was staged");
        for name in ["file1.txt", "file2.txt", ".unseen", "nested/reviewed1.txt"] {
            assert!(entry(name).is_none(), "unexpected index entry: {name}");
        }
        drop(index);
        cleanup(&path);
    }

    #[test]
    fn stage_snapshot_paths_preserves_conflict_stages_and_scopes_the_fallback() {
        let (path, repo) = build_linear_repo(2);
        let sig = git2::Signature::now("Test", "test@local").unwrap();
        crate::test_helpers::diverge_on_file0(&repo, &sig, false, |_| {});
        let merged = crate::merge::merge_branch(&repo, "feature", false).unwrap();
        assert!(!merged.conflicts.is_empty());
        let conflict = Path::new("file0.txt");
        let stages =
            |index: &Index| [1, 2, 3].map(|stage| index.get_path(conflict, stage).unwrap().id);
        let before = stages(&repo.index().unwrap());

        fs::rename(path.join("file1.txt"), path.join("moved.txt")).unwrap();
        fs::write(path.join("unseen.txt"), "outside the displayed snapshot\n").unwrap();

        // The first selected path became conflicted after it was displayed.
        stage_snapshot_paths(
            &repo,
            &["file0.txt".into(), "file1.txt".into(), "moved.txt".into()],
        )
        .unwrap();

        let index = repo.index().unwrap();
        assert_eq!(stages(&index), before);
        assert!(index.get_path(conflict, 0).is_none());
        assert!(index.get_path(Path::new("file1.txt"), 0).is_none());
        assert!(index.get_path(Path::new("moved.txt"), 0).is_some());
        assert!(index.get_path(Path::new("unseen.txt"), 0).is_none());
        drop(index);
        cleanup(&path);
    }

    #[test]
    fn status_skips_worktree_rename_detection_above_candidate_budget() {
        let (path, repo) = build_linear_repo(1);
        // Rename one tracked file, plus add enough untracked files to exceed
        // MAX_WORKTREE_RENAME_CANDIDATES so rename matching is bypassed.
        fs::rename(path.join("file0.txt"), path.join("moved0.txt")).unwrap();
        for i in 0..MAX_WORKTREE_RENAME_CANDIDATES {
            fs::write(path.join(format!("extra_{i:04}.txt")), "x\n").unwrap();
        }

        let wc = status(&repo, "r-1").unwrap();
        cleanup(&path);

        assert!(
            !wc.files
                .iter()
                .any(|f| !f.staged && f.kind == FileStatusKind::Renamed),
            "worktree rename detection should be skipped above candidate budget"
        );
        assert!(
            wc.files
                .iter()
                .any(|f| f.path == "file0.txt" && !f.staged && f.kind == FileStatusKind::Deleted)
        );
        assert!(
            wc.files.iter().any(|f| f.path == "moved0.txt"
                && !f.staged
                && f.kind == FileStatusKind::Untracked)
        );
    }

    #[test]
    fn stage_all_with_conflicts_preserves_conflicts_and_stages_renamed_worktree_edits() {
        let (path, repo) = build_linear_repo(2); // file0.txt = "v0\n", file1.txt = "v1\n"
        let sig = git2::Signature::now("Test", "test@local").unwrap();
        crate::test_helpers::diverge_on_file0(&repo, &sig, false, |_| {});
        let merged = crate::merge::merge_branch(&repo, "feature", false).unwrap();
        assert!(
            !merged.conflicts.is_empty(),
            "expected conflict on file0.txt"
        );
        assert!(repo.index().unwrap().has_conflicts());

        // Stage a rename of file1.txt -> renamed1.txt, then edit renamed1.txt in
        // worktree (producing INDEX_RENAMED + WT_MODIFIED) and add an untracked file.
        fs::rename(path.join("file1.txt"), path.join("renamed1.txt")).unwrap();
        stage_paths(&repo, &["file1.txt".into(), "renamed1.txt".into()]).unwrap();
        fs::write(path.join("renamed1.txt"), "v1\nedited after rename\n").unwrap();
        fs::write(path.join("extra.txt"), "brand new\n").unwrap();

        stage_all(&repo).unwrap();

        let index = repo.index().unwrap();
        assert!(
            index.has_conflicts(),
            "stage_all must not clear unresolved conflict entries"
        );
        let wc = status(&repo, "r-1").unwrap();
        cleanup(&path);

        assert!(
            !wc.files
                .iter()
                .any(|f| !f.staged && f.path == "renamed1.txt"),
            "worktree edit on staged-renamed path must be staged: {:?}",
            wc.files
        );
        assert!(
            wc.files
                .iter()
                .any(|f| f.staged && f.path == "extra.txt" && f.kind == FileStatusKind::Added),
            "untracked file must be staged during conflict fallback: {:?}",
            wc.files
        );
    }
}

/// Force-move the current branch to `oid` and refresh index + worktree
/// (`git reset --hard <oid>`). Recovery operation for the M2 undo panel —
/// user-confirmed upstream; detached HEAD is refused because there is no
/// branch to move.
pub fn reset_head_hard(repo: &Repository, oid_str: &str) -> Result<()> {
    let oid = git2::Oid::from_str(oid_str).map_err(|e| {
        AppError::protocol_with(
            codes::git::INVALID_OID,
            format!("invalid oid: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    let target = repo.find_commit(oid).map_err(|_| {
        AppError::protocol_with(
            codes::git::COMMIT_NOT_FOUND,
            format!("commit not found: {oid_str}"),
            &[("oid", oid_str.to_string())],
        )
    })?;

    let head = repo.head().map_err(map_git_err)?;
    if !head.is_branch() {
        return Err(AppError::protocol(
            codes::git::RESET_DETACHED_HEAD,
            "detached HEAD — checkout a branch before resetting",
        ));
    }
    repo.reset(&target.into_object(), git2::ResetType::Hard, None)
        .map_err(map_git_err)?;
    Ok(())
}

#[cfg(test)]
mod reset_tests {
    use super::*;
    use crate::test_helpers::build_linear_repo;
    use std::fs;

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn reset_hard_moves_branch_and_worktree() {
        let (path, repo) = build_linear_repo(3);
        let tip = repo.head().unwrap().peel_to_commit().unwrap();
        let older = tip.parent(0).unwrap();

        reset_head_hard(&repo, &older.id().to_string()).unwrap();

        let head = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(head.id(), older.id(), "branch ref must move back");
        assert!(
            !repo.workdir().unwrap().join("file2.txt").exists(),
            "worktree must match the older tree"
        );
        cleanup(&path);
    }

    #[test]
    fn reset_hard_appends_reflog_entry() {
        let (path, repo) = build_linear_repo(3);
        let tip = repo.head().unwrap().peel_to_commit().unwrap();
        let older = tip.parent(0).unwrap();

        reset_head_hard(&repo, &older.id().to_string()).unwrap();

        let log = repo.reflog("HEAD").unwrap();
        let entry = log.get(0).unwrap();
        assert!(
            entry
                .message()
                .ok()
                .flatten()
                .is_some_and(|msg| msg.starts_with("reset:"))
        );
        assert_eq!(entry.id_new(), older.id());
        cleanup(&path);
    }

    #[test]
    fn reset_hard_discards_dirty_worktree() {
        let (path, repo) = build_linear_repo(2);
        let tip = repo.head().unwrap().peel_to_commit().unwrap();
        let older = tip.parent(0).unwrap();
        fs::write(
            repo.workdir().unwrap().join("file1.txt"),
            "dirty edit
",
        )
        .unwrap();
        fs::write(
            repo.workdir().unwrap().join("stray.txt"),
            "stray
",
        )
        .unwrap();

        reset_head_hard(&repo, &older.id().to_string()).unwrap();

        // file1.txt was added by the reverted commit — it must be gone.
        assert!(
            !repo.workdir().unwrap().join("file1.txt").exists(),
            "file added by the reset-away commit must disappear"
        );
        // git semantics: reset --hard reverts tracked files but leaves
        // untracked files alone (that is `git clean`'s job).
        assert!(
            repo.workdir().unwrap().join("stray.txt").exists(),
            "untracked files survive a hard reset"
        );
        cleanup(&path);
    }

    #[test]
    fn reset_hard_refuses_detached_head() {
        let (path, repo) = build_linear_repo(2);
        let tip = repo.head().unwrap().peel_to_commit().unwrap();
        let older = tip.parent(0).unwrap();
        repo.set_head_detached(older.id()).unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();

        let err = reset_head_hard(&repo, &tip.id().to_string()).unwrap_err();
        assert_eq!(err.category(), "Protocol");
        cleanup(&path);
    }

    #[test]
    fn create_fixup_commit_formats_message_and_commits_staged_changes() {
        let (path, repo) = build_linear_repo(2);
        let target = repo
            .revparse_single("HEAD~1")
            .unwrap()
            .peel_to_commit()
            .unwrap();
        let target_summary = target.summary().ok().flatten().unwrap().to_owned();
        let workdir = repo.workdir().unwrap();
        std::fs::write(workdir.join("fix.txt"), "patched\n").unwrap();
        stage_paths(&repo, &["fix.txt".into()]).unwrap();

        let expected = commit_target(&repo).unwrap();
        let new_sha = create_fixup_commit_at(&repo, &target.id().to_string(), &expected).unwrap();
        let created = repo
            .find_commit(git2::Oid::from_str(&new_sha).unwrap())
            .unwrap();
        assert_eq!(
            created.summary().ok().flatten().unwrap(),
            format!("fixup! {target_summary}")
        );
        cleanup(&path);
    }

    #[test]
    fn create_fixup_commit_rejects_unreachable_and_merge_commits() {
        let (path, repo) = build_linear_repo(2);
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let parent = head.parent(0).unwrap();

        // Create a side branch with an unreachable commit.
        repo.branch("side", &parent, false).unwrap();
        repo.set_head("refs/heads/side").unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        std::fs::write(repo.workdir().unwrap().join("side.txt"), "side\n").unwrap();
        stage_paths(&repo, &["side.txt".into()]).unwrap();
        let side_sha = commit(&repo, "side commit").unwrap();

        // Switch back to main and stage a change.
        repo.set_head("refs/heads/main").unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        std::fs::write(repo.workdir().unwrap().join("fix.txt"), "fix\n").unwrap();
        stage_paths(&repo, &["fix.txt".into()]).unwrap();

        let err = create_fixup_commit(&repo, &side_sha).unwrap_err();
        assert_eq!(err.code(), codes::git::FIXUP_UNREACHABLE_COMMIT);

        // Create a merge commit and verify it is rejected as a fixup target.
        let side_commit = repo
            .find_commit(git2::Oid::from_str(&side_sha).unwrap())
            .unwrap();
        let main_head = repo.head().unwrap().peel_to_commit().unwrap();
        let sig = crate::git2_adapter::commit_signature(&repo).unwrap();
        let tree = main_head.tree().unwrap();
        let merge_oid = repo
            .commit(
                Some("HEAD"),
                &sig,
                &sig,
                "Merge branch 'side'",
                &tree,
                &[&main_head, &side_commit],
            )
            .unwrap();
        let err = create_fixup_commit(&repo, &merge_oid.to_string()).unwrap_err();
        assert_eq!(err.code(), codes::git::FIXUP_MERGE_COMMIT);
        cleanup(&path);
    }

    #[test]
    fn create_fixup_commit_at_handles_head_empty_index_and_stale_target() {
        let (path, repo) = build_linear_repo(2);
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let head_sha = head.id().to_string();
        let head_summary = head.summary().ok().flatten().unwrap().to_owned();

        let empty_expected = commit_target(&repo).unwrap();
        let err = create_fixup_commit_at(&repo, &head_sha, &empty_expected).unwrap_err();
        assert_eq!(err.code(), codes::git::NOTHING_TO_COMMIT);

        std::fs::write(repo.workdir().unwrap().join("fix.txt"), "patched\n").unwrap();
        stage_paths(&repo, &["fix.txt".into()]).unwrap();
        let err = create_fixup_commit_at(&repo, &head_sha, &empty_expected).unwrap_err();
        assert_eq!(err.code(), codes::git::COMMIT_TARGET_CHANGED);

        let fresh_expected = commit_target(&repo).unwrap();
        let new_sha = create_fixup_commit_at(&repo, &head_sha, &fresh_expected).unwrap();
        let created = repo
            .find_commit(git2::Oid::from_str(&new_sha).unwrap())
            .unwrap();
        assert_eq!(
            created.summary().ok().flatten().unwrap(),
            format!("fixup! {head_summary}")
        );
        cleanup(&path);
    }

    #[test]
    fn create_fixup_commit_rejects_paused_interactive_rebase() {
        let (path, repo) = build_linear_repo(3);
        let first = repo.revparse_single("HEAD~2").unwrap().id();
        repo.branch("base", &repo.find_commit(first).unwrap(), false)
            .unwrap();
        let mut todos = crate::interactive_rebase::plan_interactive_rebase(&repo, "base").unwrap();
        todos[0].action = crate::interactive_rebase::InteractiveRebaseAction::Edit;
        let res =
            crate::interactive_rebase::execute_interactive_rebase(&repo, "base", &todos).unwrap();
        assert_eq!(
            res.kind,
            crate::interactive_rebase::InteractiveRebaseKind::PausedForEdit
        );

        let paused_head = repo.head().unwrap().peel_to_commit().unwrap().id();
        std::fs::write(repo.workdir().unwrap().join("paused-fix.txt"), "fix\n").unwrap();
        stage_paths(&repo, &["paused-fix.txt".into()]).unwrap();
        let target = commit_target(&repo).unwrap();

        let err = create_fixup_commit(&repo, &paused_head.to_string()).unwrap_err();
        assert_eq!(err.code(), codes::git::IREBASE_BLOCKED);

        let err = create_fixup_commit_at(&repo, &paused_head.to_string(), &target).unwrap_err();
        assert_eq!(err.code(), codes::git::IREBASE_BLOCKED);
        assert_eq!(
            repo.head().unwrap().peel_to_commit().unwrap().id(),
            paused_head
        );
        cleanup(&path);
    }
}
