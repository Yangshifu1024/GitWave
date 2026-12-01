//! File-level diff operations. See
//! `docs/tasks/feat-history-graph/plan.md` step 5.

use std::collections::HashSet;
use std::io::Read;

use git2::{Diff, DiffDelta, DiffOptions, Oid, Repository, Tree};

use crate::domain::diff::{DiffHunk, DiffLine, DiffLineKind, FileDiff};
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::infrastructure::git::worktree_guard::ensure_path_in_workdir;

fn map_git_err(e: git2::Error) -> AppError {
    AppError::unknown_with(
        codes::git::GIT_ERROR,
        format!("git: {e}"),
        &[("error", e.to_string())],
    )
}

/// Summary of a diff with aggregate add/delete counts.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DiffSummary {
    pub files: Vec<FileDiff>,
    pub total_additions: u32,
    pub total_deletions: u32,
}

impl DiffSummary {
    pub(crate) fn new(files: Vec<FileDiff>) -> Self {
        let total_additions = files.iter().map(|f| f.additions).sum();
        let total_deletions = files.iter().map(|f| f.deletions).sum();
        Self {
            files,
            total_additions,
            total_deletions,
        }
    }

    pub fn merge(self, other: Self) -> Self {
        let mut files = self.files;
        files.extend(other.files);
        Self::new(files)
    }

    /// Like [`merge`](Self::merge) but drops entries from `other` whose path is
    /// already present in `self` — the first occurrence wins. Used by the stash
    /// diff, where the untracked-commit side may collide with the
    /// first-parent side and a duplicate path must never be emitted.
    pub fn merge_dedup_by_path(self, other: Self) -> Self {
        let mut files = self.files;
        let mut seen: HashSet<String> = files.iter().map(|f| f.path.clone()).collect();
        for file in other.files {
            if seen.insert(file.path.clone()) {
                files.push(file);
            }
        }
        Self::new(files)
    }

    pub fn mark_staged(mut self, staged: bool) -> Self {
        for file in &mut self.files {
            file.staged = Some(staged);
        }
        self
    }
}

/// Diff the working tree against the index (unstaged changes).
pub fn diff_workdir_to_index(repo: &Repository) -> Result<DiffSummary> {
    let mut opts = DiffOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .show_untracked_content(true)
        .context_lines(3);
    let diff = repo
        .diff_index_to_workdir(None, Some(&mut opts))
        .map_err(map_git_err)?;
    diff_to_summary(&diff)
}

/// Diff the index (staged) against HEAD tree.
pub fn diff_index_to_head(repo: &Repository) -> Result<DiffSummary> {
    let head_tree = match repo.head() {
        Ok(h) => Some(h.peel_to_tree().map_err(map_git_err)?),
        Err(e) if e.code() == git2::ErrorCode::UnbornBranch => None,
        Err(e) => return Err(map_git_err(e)),
    };
    let mut opts = DiffOptions::new();
    opts.context_lines(3);
    let diff = repo
        .diff_tree_to_index(head_tree.as_ref(), None, Some(&mut opts))
        .map_err(map_git_err)?;
    diff_to_summary(&diff)
}

/// Same diff as [`diff_index_to_head`] but with per-file hunks, for
/// consumers that need the actual patch text (AI commit-message prompt).
pub fn diff_index_to_head_files(repo: &Repository) -> Result<Vec<FileDiff>> {
    let head_tree = match repo.head() {
        Ok(h) => Some(h.peel_to_tree().map_err(map_git_err)?),
        Err(e) if e.code() == git2::ErrorCode::UnbornBranch => None,
        Err(e) => return Err(map_git_err(e)),
    };
    let mut opts = DiffOptions::new();
    opts.context_lines(3);
    let diff = repo
        .diff_tree_to_index(head_tree.as_ref(), None, Some(&mut opts))
        .map_err(map_git_err)?;
    diff_to_files(&diff)
}

/// Diff a commit against its first parent (or empty tree if root commit).
pub fn diff_commit_vs_parent(repo: &Repository, oid: Oid) -> Result<DiffSummary> {
    let commit = repo.find_commit(oid).map_err(map_git_err)?;
    let tree_new = commit.tree().map_err(map_git_err)?;

    let tree_old = if commit.parent_count() > 0 {
        let parent = commit.parent(0).map_err(map_git_err)?;
        Some(parent.tree().map_err(map_git_err)?)
    } else {
        None
    };

    let mut opts = DiffOptions::new();
    opts.context_lines(3);
    let diff = repo
        .diff_tree_to_tree(tree_old.as_ref(), Some(&tree_new), Some(&mut opts))
        .map_err(map_git_err)?;

    diff_to_summary(&diff)
}

/// Same diff as [`diff_commit_vs_parent`] but with per-file hunks, for
/// consumers that need the actual patch text (AI explain prompts).
pub fn diff_commit_vs_parent_files(repo: &Repository, oid: Oid) -> Result<Vec<FileDiff>> {
    let commit = repo.find_commit(oid).map_err(map_git_err)?;
    let tree_new = commit.tree().map_err(map_git_err)?;

    let tree_old = if commit.parent_count() > 0 {
        let parent = commit.parent(0).map_err(map_git_err)?;
        Some(parent.tree().map_err(map_git_err)?)
    } else {
        None
    };

    let mut opts = DiffOptions::new();
    opts.context_lines(3);
    let diff = repo
        .diff_tree_to_tree(tree_old.as_ref(), Some(&tree_new), Some(&mut opts))
        .map_err(map_git_err)?;

    diff_to_files(&diff)
}

/// Diff a tree against the empty tree, i.e. "every path in `tree` is a brand
/// new file", including per-file hunks.
///
/// Used by the stash diff to surface the contents of a `git stash -u`
/// untracked commit (a parentless commit whose tree is the only place those
/// files live once the stash has cleaned the working tree).
pub fn diff_tree_vs_empty(repo: &Repository, tree: &Tree<'_>) -> Result<Vec<FileDiff>> {
    let mut opts = DiffOptions::new();
    opts.context_lines(3);
    let diff = repo
        .diff_tree_to_tree(None, Some(tree), Some(&mut opts))
        .map_err(map_git_err)?;
    diff_to_files(&diff)
}

/// Diff two arbitrary commits (from_oid = old, to_oid = new).
pub fn diff_paths(repo: &Repository, from_oid: Oid, to_oid: Oid) -> Result<Vec<FileDiff>> {
    let from_commit = repo.find_commit(from_oid).map_err(map_git_err)?;
    let to_commit = repo.find_commit(to_oid).map_err(map_git_err)?;

    let tree_from = from_commit.tree().map_err(map_git_err)?;
    let tree_to = to_commit.tree().map_err(map_git_err)?;

    let mut opts = DiffOptions::new();
    opts.context_lines(3);
    let diff = repo
        .diff_tree_to_tree(Some(&tree_from), Some(&tree_to), Some(&mut opts))
        .map_err(map_git_err)?;

    diff_to_files(&diff)
}

fn diff_to_summary(diff: &Diff) -> Result<DiffSummary> {
    let files = diff_to_files(diff)?;
    Ok(DiffSummary::new(files))
}

fn path_from_delta(delta: &DiffDelta<'_>) -> String {
    delta
        .new_file()
        .path()
        .or_else(|| delta.old_file().path())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn sha_opt(id: git2::Oid) -> Option<String> {
    let s = id.to_string();
    if s.chars().all(|c| c == '0') {
        None
    } else {
        Some(s)
    }
}

/// Walk the diff and build per-file `FileDiff` values **including hunks**.
fn diff_to_files(diff: &Diff) -> Result<Vec<FileDiff>> {
    // `Diff::foreach` takes four callbacks that all need to mutate the same
    // accumulator; RefCell lets them share it without overlapping &mut borrows.
    use std::cell::RefCell;

    let files: RefCell<Vec<FileDiff>> = RefCell::new(Vec::new());

    diff.foreach(
        &mut |delta, _progress| -> bool {
            let path = path_from_delta(&delta);
            let old_sha = sha_opt(delta.old_file().id());
            let new_sha = sha_opt(delta.new_file().id());
            files.borrow_mut().push(FileDiff {
                path,
                old_sha,
                new_sha,
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
                staged: None,
                untracked: None,
            });
            true
        },
        None,
        Some(&mut |_delta, hunk| -> bool {
            if let Some(file) = files.borrow_mut().last_mut() {
                file.hunks.push(DiffHunk {
                    old_start: hunk.old_start(),
                    old_lines: hunk.old_lines(),
                    new_start: hunk.new_start(),
                    new_lines: hunk.new_lines(),
                    lines: Vec::new(),
                });
            }
            true
        }),
        Some(&mut |_delta, _hunk, line| -> bool {
            let mut files = files.borrow_mut();
            let Some(file) = files.last_mut() else {
                return true;
            };
            let content = std::str::from_utf8(line.content())
                .unwrap_or("")
                .trim_end_matches(['\r', '\n'])
                .to_string();

            let (kind, old_line_no, new_line_no) = match line.origin() {
                '+' => {
                    file.additions += 1;
                    (
                        DiffLineKind::Added,
                        None,
                        Some(line.new_lineno().unwrap_or(0)),
                    )
                }
                '-' => {
                    file.deletions += 1;
                    (
                        DiffLineKind::Removed,
                        Some(line.old_lineno().unwrap_or(0)),
                        None,
                    )
                }
                ' ' => (DiffLineKind::Context, line.old_lineno(), line.new_lineno()),
                _ => return true,
            };

            if let Some(hunk) = file.hunks.last_mut() {
                hunk.lines.push(DiffLine {
                    kind,
                    content,
                    old_line_no,
                    new_line_no,
                });
            }
            true
        }),
    )
    .map_err(map_git_err)?;

    Ok(files.into_inner())
}

/// Raw bytes of one file version for the image diff view (F016): `Some(oid)`
/// reads the blob at that revision, `None` reads the working-tree file. The
/// latter is mandatory for the workdir side of an unstaged diff: libgit2
/// hashes worktree content into the delta OID but never writes that blob to
/// the ODB, so the hash cannot be looked up (see the ghost-OID test below).
pub fn read_file_content(
    repo: &Repository,
    path: &str,
    oid: Option<Oid>,
    limit: usize,
) -> Result<Vec<u8>> {
    let too_large = |size: u64| {
        AppError::protocol_with(
            codes::usecases::IMAGE_TOO_LARGE,
            format!("image too large: {size} bytes"),
            &[("path", path.to_string())],
        )
    };
    if let Some(oid) = oid {
        let (size, kind) = repo
            .odb()
            .and_then(|odb| odb.read_header(oid))
            .map_err(map_git_err)?;
        if kind == git2::ObjectType::Blob && size > limit {
            return Err(too_large(size as u64));
        }
        let blob = repo.find_blob(oid).map_err(map_git_err)?;
        return Ok(blob.content().to_vec());
    }
    let wd = repo
        .workdir()
        .ok_or_else(|| AppError::protocol(codes::git::BARE_REPO, "bare repo has no workdir"))?;
    // Opening the file below would otherwise follow `..` / absolute paths anywhere
    // on disk.
    ensure_path_in_workdir(wd, path)?;
    let fs_error = |e: std::io::Error| {
        AppError::unknown_with(
            codes::git::FS_ERROR,
            format!("read {path}: {e}"),
            &[("error", e.to_string())],
        )
    };
    let root =
        cap_std::fs::Dir::open_ambient_dir(wd, cap_std::ambient_authority()).map_err(fs_error)?;
    let mut options = cap_std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt as _;
        // An open FIFO can block before metadata is available.
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = root.open_with(path, &options).map_err(fs_error)?;
    let metadata = file.metadata().map_err(fs_error)?;
    if !metadata.is_file() {
        return Err(fs_error(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "working-copy image is not a regular file",
        )));
    }
    let size = metadata.len();
    if size > limit as u64 {
        return Err(too_large(size));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take((limit as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(fs_error)?;
    if bytes.len() > limit {
        return Err(too_large(bytes.len() as u64));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::diff::FileDiff;
    use crate::infrastructure::git::test_helpers::build_linear_repo;
    use std::fs;

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }

    /// rustix 1.1 does not export `mkfifoat` on Apple, because it builds that
    /// call on `mknodat`, which Apple does not provide. The system `mkfifo`
    /// creates the same FIFO so this test still compiles and runs there.
    /// Windows does not link rustix, so the helper stays on Unix.
    #[cfg(unix)]
    fn make_fifo(path: &std::path::Path) {
        #[cfg(not(target_vendor = "apple"))]
        {
            rustix::fs::mkfifoat(rustix::fs::CWD, path, rustix::fs::Mode::RUSR).unwrap();
        }
        #[cfg(target_vendor = "apple")]
        {
            let status = std::process::Command::new("mkfifo")
                .arg(path)
                .status()
                .expect("mkfifo");
            assert!(status.success(), "mkfifo exited {status}");
        }
    }

    #[test]
    fn diff_commit_vs_parent_returns_file_diff() {
        let (path, repo) = build_linear_repo(2);
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let parent_oid = head.parent_id(0).unwrap();

        let summary = diff_commit_vs_parent(&repo, parent_oid).unwrap();
        cleanup(&path);

        assert!(!summary.files.is_empty(), "expected at least one file diff");
        let file = &summary.files[0];
        assert!(file.additions > 0 || file.deletions > 0);
    }

    #[test]
    fn diff_commit_vs_parent_includes_hunks() {
        let (path, repo) = build_linear_repo(2);
        let head = repo.head().unwrap().peel_to_commit().unwrap();

        let summary = diff_commit_vs_parent(&repo, head.id()).unwrap();
        cleanup(&path);

        assert!(!summary.files.is_empty());
        let file = &summary.files[0];
        assert!(
            !file.hunks.is_empty(),
            "expected hunk detail, got empty hunks"
        );
        assert!(
            file.hunks.iter().any(|h| !h.lines.is_empty()),
            "expected hunk lines"
        );
    }

    #[test]
    fn diff_paths_compares_two_commits() {
        let (path, repo) = build_linear_repo(3);
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let parent0 = head.parent(0).unwrap();
        let oid0 = parent0.parent(0).unwrap().id();
        let oid1 = head.id();

        let diffs = diff_paths(&repo, oid0, oid1).unwrap();
        cleanup(&path);

        assert!(
            !diffs.is_empty(),
            "expected at least one file diff between commits"
        );
        assert!(
            diffs.iter().any(|f| !f.hunks.is_empty()),
            "expected hunks between commits"
        );
    }

    #[test]
    fn diff_workdir_to_index_empty_on_clean_repo() {
        let (path, repo) = build_linear_repo(1);
        let summary = diff_workdir_to_index(&repo).unwrap();
        cleanup(&path);

        assert_eq!(summary.files.len(), 0);
    }

    #[test]
    fn untracked_file_diff_includes_full_content() {
        let (path, repo) = build_linear_repo(1);
        fs::write(path.join("new.txt"), "alpha\nbeta\ngamma\n").unwrap();

        let summary = diff_workdir_to_index(&repo).unwrap();
        cleanup(&path);

        let file = summary
            .files
            .iter()
            .find(|f| f.path == "new.txt")
            .expect("untracked new.txt should appear in workdir diff");
        assert_eq!(file.additions, 3, "expected every new line counted");
        assert_eq!(file.deletions, 0);
        let lines: Vec<&str> = file
            .hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .map(|l| l.content.as_str())
            .collect();
        assert_eq!(lines, ["alpha", "beta", "gamma"]);
    }

    #[test]
    fn staged_new_file_diff_includes_full_content() {
        let (path, repo) = build_linear_repo(1);
        fs::write(path.join("added.rs"), "fn main() {}\n").unwrap();
        {
            let mut index = repo.index().unwrap();
            index.add_path(std::path::Path::new("added.rs")).unwrap();
            index.write().unwrap();
        }

        let summary = diff_index_to_head(&repo).unwrap();
        cleanup(&path);

        let file = summary
            .files
            .iter()
            .find(|f| f.path == "added.rs")
            .expect("staged added.rs should appear in index diff");
        assert_eq!(file.additions, 1);
        let lines: Vec<&str> = file
            .hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .map(|l| l.content.as_str())
            .collect();
        assert_eq!(lines, ["fn main() {}"]);
    }

    #[test]
    fn untracked_file_in_new_directory_includes_full_content() {
        let (path, repo) = build_linear_repo(1);
        fs::create_dir_all(path.join("src")).unwrap();
        fs::write(path.join("src").join("lib.rs"), "pub fn f() {}\n").unwrap();

        let summary = diff_workdir_to_index(&repo).unwrap();
        cleanup(&path);

        let file = summary
            .files
            .iter()
            .find(|f| f.path.replace('\\', "/") == "src/lib.rs");
        if file.is_none() {
            panic!(
                "expected src/lib.rs, got {:?}",
                summary
                    .files
                    .iter()
                    .map(|f| f.path.as_str())
                    .collect::<Vec<_>>()
            );
        }
        let file = file.unwrap();
        assert_eq!(file.additions, 1);
        let lines: Vec<&str> = file
            .hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .map(|l| l.content.as_str())
            .collect();
        assert_eq!(lines, ["pub fn f() {}"]);
    }

    #[test]
    fn diff_summary_merge_concatenates_files_and_totals() {
        let file = |path: &str, additions: u32, deletions: u32| FileDiff {
            path: path.into(),
            old_sha: None,
            new_sha: None,
            additions,
            deletions,
            hunks: vec![],
            staged: None,
            untracked: None,
        };
        let merged = DiffSummary::new(vec![file("a.ts", 3, 1)])
            .merge(DiffSummary::new(vec![file("b.ts", 2, 4)]));
        assert_eq!(merged.files.len(), 2);
        assert_eq!(merged.total_additions, 5);
        assert_eq!(merged.total_deletions, 5);
    }

    #[test]
    fn merge_dedup_by_path_keeps_first_occurrence_and_updates_totals() {
        let file = |path: &str, additions: u32| FileDiff {
            path: path.into(),
            old_sha: None,
            new_sha: None,
            additions,
            deletions: 0,
            hunks: vec![],
            staged: None,
            untracked: None,
        };
        let merged = DiffSummary::new(vec![file("a.ts", 4)])
            .merge_dedup_by_path(DiffSummary::new(vec![file("a.ts", 99), file("b.ts", 2)]));
        assert_eq!(merged.files.len(), 2);
        assert_eq!(merged.files[0].path, "a.ts");
        assert_eq!(merged.files[0].additions, 4, "first occurrence wins");
        assert_eq!(merged.files[1].path, "b.ts");
        assert_eq!(merged.total_additions, 6);
    }

    #[test]
    fn merge_dedup_by_path_keeps_the_other_side_untracked_flag() {
        let file = |path: &str, untracked: Option<bool>| FileDiff {
            path: path.into(),
            old_sha: None,
            new_sha: None,
            additions: 1,
            deletions: 0,
            hunks: vec![],
            staged: None,
            untracked,
        };
        let merged = DiffSummary::new(vec![file("a.ts", None)])
            .merge_dedup_by_path(DiffSummary::new(vec![file("b.ts", Some(true))]));
        assert_eq!(merged.files[1].untracked, Some(true));
        assert_eq!(merged.total_additions, 2);
    }

    #[test]
    fn diff_tree_vs_empty_counts_every_line_as_added() {
        let (path, repo) = build_linear_repo(1);
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let tree = head.tree().unwrap();

        let files = diff_tree_vs_empty(&repo, &tree).unwrap();
        cleanup(&path);

        let file = files
            .iter()
            .find(|f| f.path == "file0.txt")
            .expect("file0.txt lives in the tree");
        assert_eq!(file.additions, 1);
        assert_eq!(file.deletions, 0);
        assert_eq!(file.old_sha, None, "empty-tree side has no old blob");
        let lines: Vec<&str> = file
            .hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .map(|l| l.content.as_str())
            .collect();
        assert_eq!(lines, ["v0"]);
    }

    #[test]
    fn mark_staged_tags_both_sides_when_same_path_merges() {
        let file = |path: &str, additions: u32| FileDiff {
            path: path.into(),
            old_sha: None,
            new_sha: None,
            additions,
            deletions: 0,
            hunks: vec![],
            staged: None,
            untracked: None,
        };
        let merged = DiffSummary::new(vec![file("a.ts", 4)])
            .mark_staged(true)
            .merge(DiffSummary::new(vec![file("a.ts", 1)]).mark_staged(false));
        assert_eq!(merged.files.len(), 2);
        assert_eq!(merged.files[0].staged, Some(true));
        assert_eq!(merged.files[1].staged, Some(false));
        assert_eq!(merged.total_additions, 5);
    }

    #[test]
    fn read_file_content_reads_committed_blob_and_workdir_file() {
        let (path, repo) = build_linear_repo(2);
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let entry = head
            .tree()
            .unwrap()
            .get_path(std::path::Path::new("file1.txt"))
            .unwrap();

        let blob_bytes = read_file_content(&repo, "file1.txt", Some(entry.id()), 1024).unwrap();
        assert_eq!(blob_bytes, b"v1\n");
        assert_eq!(
            read_file_content(&repo, "file1.txt", Some(entry.id()), 2)
                .unwrap_err()
                .code(),
            codes::usecases::IMAGE_TOO_LARGE
        );

        // The workdir side of an unstaged diff has no OID — the None branch
        // must read the working-tree bytes instead.
        fs::write(path.join("file1.txt"), "modified\n").unwrap();
        let workdir_bytes = read_file_content(&repo, "file1.txt", None, 1024).unwrap();
        assert_eq!(workdir_bytes, b"modified\n");
        assert_eq!(
            read_file_content(&repo, "file1.txt", None, 8)
                .unwrap_err()
                .code(),
            codes::usecases::IMAGE_TOO_LARGE
        );
        cleanup(&path);
    }

    #[test]
    fn read_file_content_rejects_escaping_workdir_path() {
        let (path, repo) = build_linear_repo(1);
        let result = read_file_content(&repo, "../outside.txt", None, 1024);
        cleanup(&path);
        assert!(result.is_err(), "path traversal must be rejected");
    }

    #[cfg(unix)]
    #[test]
    fn image_worktree_read_keeps_symlink_targets_inside_the_repository() {
        let (root, repo) = build_linear_repo(1);
        let other = tempfile::tempdir().unwrap();
        let image = other.path().join("photo.png");
        fs::write(&image, b"sample").unwrap();
        std::os::unix::fs::symlink(&image, root.join("photo.png")).unwrap();
        assert!(read_file_content(&repo, "photo.png", None, 1024).is_err());
        fs::write(root.join("local.png"), b"inside").unwrap();
        fs::remove_file(root.join("photo.png")).unwrap();
        std::os::unix::fs::symlink("local.png", root.join("photo.png")).unwrap();
        assert_eq!(
            read_file_content(&repo, "photo.png", None, 1024).unwrap(),
            b"inside"
        );
        make_fifo(&root.join("fifo.png"));
        assert!(read_file_content(&repo, "fifo.png", None, 1024).is_err());
        cleanup(&root);
    }

    /// libgit2 hashes worktree content into the unstaged delta's `new` OID
    /// without writing that blob to the ODB — a "ghost" OID. Consumers must
    /// not pass it to `find_blob` (this is why the F016 image diff reads the
    /// worktree for unstaged files instead).
    #[test]
    fn unstaged_workdir_new_sha_is_a_ghost_oid_not_in_odb() {
        let (path, repo) = build_linear_repo(1);

        // Tracked file modified in the worktree, change not staged…
        fs::write(path.join("file0.txt"), "modified\n").unwrap();
        // …and an untracked new file.
        fs::write(path.join("new.png"), "pretend image bytes\n").unwrap();

        let summary = diff_workdir_to_index(&repo).unwrap();

        for name in ["file0.txt", "new.png"] {
            let file = summary
                .files
                .iter()
                .find(|f| f.path == name)
                .unwrap_or_else(|| panic!("expected {name} in workdir diff"));
            let sha = file
                .new_sha
                .as_ref()
                .unwrap_or_else(|| panic!("{name}: libgit2 hashes workdir content"));
            let oid = Oid::from_str(sha).unwrap();
            assert!(
                repo.find_blob(oid).is_err(),
                "{name}: workdir-side OID must not be materialized in the ODB"
            );
        }
        cleanup(&path);
    }
}
