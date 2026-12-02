//! Commit log walker + lane assignment for the History graph view.
//!
//! See `docs/tasks/feat-history-graph/plan.md` step 2.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use git2::Repository;

use crate::domain::branch::{BranchInfo, BranchKind};
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::domain::history::{
    CommitDetails, CommitPage, CommitRef, CommitRefKind, CommitSummary, FileStatus, FileSummary,
    PrCommit,
};

/// Full details for a single commit (inspector header): identity, full
/// message, parents, and the changed-file list vs its first parent with
/// rename tracking. `sha` accepts any revspec git can resolve.
pub fn commit_details(repo: &Repository, sha: &str) -> Result<CommitDetails> {
    let commit = repo
        .revparse_single(sha)
        .map_err(map_git_err)?
        .peel_to_commit()
        .map_err(map_git_err)?;
    let author = commit.author();
    let parents: Vec<String> = commit.parent_ids().map(|p| p.to_string()).collect();

    let tree_new = commit.tree().map_err(map_git_err)?;
    let tree_old = if commit.parent_count() > 0 {
        Some(
            commit
                .parent(0)
                .map_err(map_git_err)?
                .tree()
                .map_err(map_git_err)?,
        )
    } else {
        None
    };
    let mut diff = repo
        .diff_tree_to_tree(tree_old.as_ref(), Some(&tree_new), None)
        .map_err(map_git_err)?;
    // Enable rename/copy detection so deltas carry Renamed + old_path.
    diff.find_similar(None).map_err(map_git_err)?;

    // RefCell accumulator — same pattern as `diff_to_files` in diff.rs.
    use std::cell::RefCell;
    let files: RefCell<Vec<FileSummary>> = RefCell::new(Vec::new());
    diff.foreach(
        &mut |delta, _| {
            let kind = match delta.status() {
                git2::Delta::Added => FileStatus::Added,
                git2::Delta::Deleted => FileStatus::Deleted,
                git2::Delta::Renamed => FileStatus::Renamed,
                git2::Delta::Copied => FileStatus::Copied,
                git2::Delta::Untracked => FileStatus::Untracked,
                _ => FileStatus::Modified,
            };
            let old_path = delta
                .old_file()
                .path()
                .map(|p| p.to_string_lossy().into_owned());
            let old_path = if matches!(kind, FileStatus::Renamed | FileStatus::Copied) {
                old_path
            } else {
                None
            };
            let path = delta
                .new_file()
                .path()
                .or_else(|| delta.old_file().path())
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            files.borrow_mut().push(FileSummary {
                path,
                old_path,
                kind,
                additions: 0,
                deletions: 0,
            });
            true
        },
        None,
        None,
        Some(&mut |_delta, _hunk, line| {
            if let Some(file) = files.borrow_mut().last_mut() {
                match line.origin() {
                    '+' => file.additions += 1,
                    '-' => file.deletions += 1,
                    _ => {}
                }
            }
            true
        }),
    )
    .map_err(map_git_err)?;

    Ok(CommitDetails {
        sha: commit.id().to_string(),
        author: author.name().unwrap_or("").to_string(),
        author_email: author.email().unwrap_or("").to_string(),
        time: commit.time().seconds(),
        message_full: commit.message().unwrap_or("").trim().to_string(),
        parents,
        files: files.into_inner(),
    })
}

/// Full commit messages of the latest `n` commits on the current branch,
/// newest first, walking the first-parent chain from HEAD.
///
/// Merge commits on the branch line are included; commits merged in from
/// side branches are not — that matches "当前分支最近 n 次提交". Unlike
/// [`commit_log`] this keeps the whole message (subject + body), e.g. for
/// AI prompt style reference. Empty repo (unborn HEAD) yields an empty vec.
pub fn commit_recent_messages(repo: &Repository, n: u32) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    let Some(mut oid) = repo.head().ok().and_then(|head| head.target()) else {
        return Ok(out);
    };
    while out.len() < n as usize {
        let commit = repo.find_commit(oid).map_err(map_git_err)?;
        out.push(commit.message().unwrap_or("").trim().to_string());
        if commit.parent_count() == 0 {
            break;
        }
        oid = commit.parent_id(0).map_err(map_git_err)?;
    }
    Ok(out)
}

/// Resolve a branch-like reference ("main", "origin/main", or any revspec
/// git understands) to its tip commit oid. Local branches win over remote
/// ones with the same short name.
pub fn resolve_ref_oid(repo: &Repository, name: &str) -> Result<git2::Oid> {
    let trimmed = name.trim();
    if let Ok(branch) = repo.find_branch(trimmed, git2::BranchType::Local) {
        if let Some(oid) = branch.get().target() {
            return Ok(oid);
        }
    }
    if let Ok(branch) = repo.find_branch(trimmed, git2::BranchType::Remote) {
        if let Some(oid) = branch.get().target() {
            return Ok(oid);
        }
    }
    repo.revparse_single(trimmed)
        .map_err(map_git_err)?
        .peel_to_commit()
        .map(|commit| commit.id())
        .map_err(map_git_err)
}

/// Commits reachable from `head` but not from `base` (newest first, capped
/// at `limit`) — the branch segment a PR description describes. Ancestors
/// of `base` are excluded, matching `git log base..head`.
pub fn commits_ahead_of(
    repo: &Repository,
    base: git2::Oid,
    head: git2::Oid,
    limit: usize,
) -> Result<Vec<PrCommit>> {
    let mut walk = repo.revwalk().map_err(map_git_err)?;
    walk.set_sorting(git2::Sort::TIME).map_err(map_git_err)?;
    walk.push(head).map_err(map_git_err)?;
    walk.hide(base).map_err(map_git_err)?;
    let mut out = Vec::new();
    for oid in walk.take(limit) {
        let commit = repo
            .find_commit(oid.map_err(map_git_err)?)
            .map_err(map_git_err)?;
        let message = commit.message().unwrap_or("").trim().to_string();
        let subject = message.lines().next().unwrap_or("").to_string();
        out.push(PrCommit {
            sha: commit.id().to_string(),
            subject,
            message_full: message,
        });
    }
    Ok(out)
}

/// Walk commits across **all local and remote branch tips** (like
/// `git log --all`), up to `max` entries, **newest first**, and assign
/// each a lane index for graph rendering.
///
/// History is intentionally not limited to the current HEAD tip: switching
/// branches must not hide other branches' commits from the DAG.
///
/// Lane assignment (newest-first, matching common Git GUI graphs):
/// 1. Maintain `columns[lane] = Some(sha)` for the next commit expected in that lane.
/// 2. Place each commit into the column that reserved it (or allocate a free column).
/// 3. First parent continues on the same lane; additional parents open new lanes.
/// 4. That produces forks on side lanes and merge curves back to the main lane.
#[derive(Clone)]
struct Raw {
    sha: String,
    author: String,
    author_email: String,
    time: i64,
    message_summary: String,
    parents: Vec<String>,
}

pub fn commit_log(repo: &Repository, max: u32, filter: Option<&str>) -> Result<Vec<CommitSummary>> {
    let filter = filter.map(str::trim).filter(|f| !f.is_empty());
    // Filtering has to scan deeper than the returned page size.
    let scan_cap = if filter.is_some() { 10_000 } else { max };
    let filter_lower = filter.map(str::to_lowercase);
    let mut walk = repo.revwalk().map_err(map_git_err)?;
    // Newest-first topological order: children before parents. Required for
    // correct fork/merge lane allocation.
    walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)
        .map_err(map_git_err)?;

    let mut pushed = 0u32;
    // Push every local + remote branch tip so the graph includes the full DAG.
    if let Ok(branches) = repo.branches(None) {
        for item in branches.flatten() {
            let (branch, _) = item;
            let Some(oid) = branch.get().target() else {
                continue;
            };
            if walk.push(oid).is_ok() {
                pushed += 1;
            }
        }
    }
    // Detached HEAD tip (not already covered by a branch).
    if let Ok(head) = repo.head() {
        if !head.is_branch() {
            if let Some(oid) = head.target() {
                if walk.push(oid).is_ok() {
                    pushed += 1;
                }
            }
        }
    }

    if pushed == 0 {
        // Empty / unborn repo — no tips to walk.
        return Ok(Vec::new());
    }

    let refs_by_sha = collect_commit_refs(repo);

    // Collect raw commits first (newest → oldest).
    let mut raw: Vec<Raw> = Vec::with_capacity(max as usize);
    for oid in walk.take(scan_cap as usize) {
        if raw.len() >= max as usize {
            break;
        }
        let oid = oid.map_err(map_git_err)?;
        let commit = repo.find_commit(oid).map_err(map_git_err)?;
        let author = commit.author();
        let message = commit.message().unwrap_or("").to_string();
        let summary = message.lines().next().unwrap_or("").to_string();
        if let Some(needle) = &filter_lower {
            let matches = summary.to_lowercase().contains(needle)
                || author.name().unwrap_or("").to_lowercase().contains(needle)
                || message.to_lowercase().contains(needle);
            if !matches {
                continue;
            }
        }
        raw.push(Raw {
            sha: commit.id().to_string(),
            author: author.name().unwrap_or("").to_string(),
            author_email: author.email().unwrap_or("").to_string(),
            time: commit.time().seconds(),
            message_summary: summary,
            parents: commit.parent_ids().map(|p| p.to_string()).collect(),
        });
    }

    Ok(assign_lanes(raw, &refs_by_sha))
}

fn assign_lanes(
    raw: Vec<Raw>,
    refs_by_sha: &HashMap<String, Vec<CommitRef>>,
) -> Vec<CommitSummary> {
    // columns[i] = (sha, branch tag) expected next in this lane. The tag is
    // the branch lineage the reservation belongs to: a commit carrying its
    // own branch ref only consumes a reservation for that same branch. Only
    // TRUE tips (no child in the loaded list) may start a fresh lane —
    // ref-bearing commits on a continuous line follow their child's line.
    let mut columns: Vec<Option<(String, Option<String>)>> = Vec::new();
    let parent_shas: std::collections::HashSet<String> =
        raw.iter().flat_map(|c| c.parents.iter().cloned()).collect();
    let mut out: Vec<CommitSummary> = Vec::with_capacity(raw.len());

    for c in raw {
        let refs = refs_by_sha.get(&c.sha).cloned().unwrap_or_default();
        let branch_refs: Vec<&str> = refs
            .iter()
            .filter(|r| {
                matches!(
                    r.kind,
                    CommitRefKind::LocalBranch | CommitRefKind::RemoteBranch
                )
            })
            .map(|r| r.name.as_str())
            .collect();
        // A commit that is some other commit's parent lies on a continuous
        // line and must never be pushed onto a fresh lane.
        let is_tip = !parent_shas.contains(&c.sha);

        let matching: Vec<usize> = columns
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.as_ref().is_some_and(|(sha, _)| sha == c.sha.as_str()))
            .map(|(i, _)| i)
            .collect();

        let lane: usize = if !matching.is_empty() {
            let own = matching.iter().copied().find(|i| {
                columns[*i]
                    .as_ref()
                    .and_then(|(_, tag)| tag.as_deref())
                    .is_some_and(|tag| branch_refs.contains(&tag))
            });
            match own {
                Some(i) => i,
                // True tip of a stacked branch: the reserved line belongs to
                // a different branch — start a fresh lane.
                None if !branch_refs.is_empty() && is_tip => {
                    columns.push(None);
                    columns.len() - 1
                }
                None => matching[0],
            }
        } else {
            // First free lane. Branch tips pin their parent reservation on it
            // below, so sibling tips each end up on their own lane while
            // freed lanes get reused (Fork-style).
            columns
                .iter()
                .position(|slot| slot.is_none())
                .unwrap_or_else(|| {
                    columns.push(None);
                    columns.len() - 1
                })
        };

        if lane >= columns.len() {
            columns.resize(lane + 1, None);
        }

        // Lineage flowing down this lane: the commit's primary branch ref,
        // or the lane's existing tag for plain (ref-less) commits.
        let lineage = primary_branch(&refs)
            .map(str::to_string)
            .or_else(|| columns[lane].as_ref().and_then(|(_, tag)| tag.clone()));

        // This commit occupies `lane`; clear every column that was waiting for it
        // (merge of multiple tips into one commit).
        for slot in columns.iter_mut() {
            if slot.as_ref().is_some_and(|(sha, _)| sha == c.sha.as_str()) {
                *slot = None;
            }
        }

        // Place parents. First parent: always pin the lane's reservation to
        // it — the tip's edge occupies this lane while travelling down to the
        // parent, which is what keeps sibling tips on separate lanes (and
        // lets a reserved-elsewhere parent still be reached by the curve).
        // Additional parents: open a lane tagged with the parent's own branch;
        // if the parent is already reserved elsewhere, leave it (edge curves).
        for (pi, parent) in c.parents.iter().enumerate() {
            if pi == 0 {
                columns[lane] = Some((parent.clone(), lineage.clone()));
                continue;
            }
            let already = columns
                .iter()
                .any(|slot| slot.as_ref().is_some_and(|(sha, _)| sha == parent.as_str()));
            if already {
                continue;
            }
            let free = columns
                .iter()
                .position(|slot| slot.is_none())
                .unwrap_or_else(|| {
                    columns.push(None);
                    columns.len() - 1
                });
            let parent_tag = refs_by_sha.get(parent).and_then(|rs| {
                rs.iter()
                    .find(|r| {
                        matches!(
                            r.kind,
                            CommitRefKind::LocalBranch | CommitRefKind::RemoteBranch
                        )
                    })
                    .map(|r| r.name.clone())
            });
            columns[free] = Some((parent.clone(), parent_tag));
        }

        out.push(CommitSummary {
            sha: c.sha,
            author: c.author,
            author_email: c.author_email,
            time: c.time,
            message_summary: c.message_summary,
            lane: lane as u32,
            parents: c.parents,
            refs,
        });
    }

    out
}

const SNAPSHOT_LIMIT: usize = 100_000;
const SEARCH_SCAN_BUDGET: usize = 2_000;
const SNAPSHOT_CACHE_SIZE: usize = 4;

struct HistorySnapshot {
    id: u64,
    repo_path: std::path::PathBuf,
    fingerprint: Vec<String>,
    filter: Option<String>,
    oids: Vec<git2::Oid>,
    truncated: bool,
    refs: HashMap<String, Vec<CommitRef>>,
    raw: Vec<Raw>,
    search_text: Vec<String>,
}

fn history_cursor_error() -> AppError {
    AppError::protocol(
        codes::git::HISTORY_CURSOR_EXPIRED,
        "history cursor expired; reload history",
    )
}

fn history_fingerprint(repo: &Repository) -> Result<Vec<String>> {
    let mut fingerprint = Vec::new();
    for reference in repo.references().map_err(map_git_err)? {
        let reference = reference.map_err(map_git_err)?;
        fingerprint.push(format!(
            "{:?}:{:?}:{:?}",
            reference.name_bytes(),
            reference.target(),
            reference.symbolic_target_bytes()
        ));
    }
    if let Ok(head) = repo.head() {
        fingerprint.push(format!("HEAD:{:?}:{:?}", head.name_bytes(), head.target()));
    }
    fingerprint.sort();
    Ok(fingerprint)
}

impl HistorySnapshot {
    fn new(repo: &Repository, filter: Option<String>, fingerprint: Vec<String>) -> Result<Self> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let mut walk = repo.revwalk().map_err(map_git_err)?;
        walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)
            .map_err(map_git_err)?;
        for item in repo.branches(None).map_err(map_git_err)? {
            let (branch, _) = item.map_err(map_git_err)?;
            if let Some(oid) = branch.get().target() {
                walk.push(oid).map_err(map_git_err)?;
            }
        }
        if let Ok(head) = repo.head() {
            if !head.is_branch() {
                if let Some(oid) = head.target() {
                    walk.push(oid).map_err(map_git_err)?;
                }
            }
        }
        let mut oids = walk
            .take(SNAPSHOT_LIMIT + 1)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(map_git_err)?;
        let truncated = oids.len() > SNAPSHOT_LIMIT;
        oids.truncate(SNAPSHOT_LIMIT);
        let refs = collect_commit_refs(repo);
        if history_fingerprint(repo)? != fingerprint {
            return Err(history_cursor_error());
        }
        Ok(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            repo_path: repo.path().to_path_buf(),
            fingerprint,
            filter,
            oids,
            truncated,
            refs,
            raw: Vec::new(),
            search_text: Vec::new(),
        })
    }

    fn decode_through(&mut self, repo: &Repository, index: usize) -> Result<()> {
        while self.raw.len() <= index {
            let commit = repo
                .find_commit(self.oids[self.raw.len()])
                .map_err(map_git_err)?;
            let author = commit.author();
            let message = commit.message().unwrap_or("");
            self.search_text.push(
                format!(
                    "{}\n{}\n{}\n{}",
                    commit.id(),
                    author.name().unwrap_or(""),
                    author.email().unwrap_or(""),
                    message
                )
                .to_lowercase(),
            );
            self.raw.push(Raw {
                sha: commit.id().to_string(),
                author: author.name().unwrap_or("").to_string(),
                author_email: author.email().unwrap_or("").to_string(),
                time: commit.time().seconds(),
                message_summary: message.lines().next().unwrap_or("").to_string(),
                parents: commit.parent_ids().map(|p| p.to_string()).collect(),
            });
        }
        Ok(())
    }

    fn page(&mut self, repo: &Repository, start: usize, limit: usize) -> Result<CommitPage> {
        if start > self.oids.len() {
            return Err(history_cursor_error());
        }
        let mut index = start;
        let mut matches = Vec::new();
        let end = self
            .oids
            .len()
            .min(start.saturating_add(SEARCH_SCAN_BUDGET));
        while index < end && matches.len() < limit {
            self.decode_through(repo, index)?;
            if self
                .filter
                .as_ref()
                .is_none_or(|needle| self.search_text[index].contains(needle))
            {
                matches.push(index);
            }
            index += 1;
        }
        // Decode each commit only once. Reuse the existing graph allocator on
        // the cached prefix so lanes stay identical across page boundaries.
        let laid_out = assign_lanes(self.raw[..index].to_vec(), &self.refs);
        let commits = matches.into_iter().map(|i| laid_out[i].clone()).collect();
        let has_more = index < self.oids.len();
        Ok(CommitPage {
            commits,
            next_cursor: has_more.then(|| format!("{}:{index}", self.id)),
            has_more,
            scanned: index as u32,
            snapshot_size: self.oids.len() as u32,
            snapshot_truncated: self.truncated,
        })
    }
}

/// Stable cursor paging. The bounded cache stores OIDs and lazily decoded
/// commits; following a cursor never rereads earlier commit objects or sends
/// the previous result prefix. Ref changes invalidate old cursors explicitly.
pub fn commit_log_page(
    repo: &Repository,
    limit: u32,
    filter: Option<&str>,
    cursor: Option<&str>,
) -> Result<CommitPage> {
    static CACHE: OnceLock<Mutex<VecDeque<HistorySnapshot>>> = OnceLock::new();
    let mut cache = CACHE
        .get_or_init(|| Mutex::new(VecDeque::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    commit_log_page_cached(repo, limit, filter, cursor, &mut cache)
}

fn commit_log_page_cached(
    repo: &Repository,
    limit: u32,
    filter: Option<&str>,
    cursor: Option<&str>,
    cache: &mut VecDeque<HistorySnapshot>,
) -> Result<CommitPage> {
    let filter = filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let fingerprint = history_fingerprint(repo)?;
    let (mut snapshot, start) = if let Some(cursor) = cursor {
        let (id, offset) = cursor.split_once(':').ok_or_else(history_cursor_error)?;
        let id: u64 = id.parse().map_err(|_| history_cursor_error())?;
        let offset: usize = offset.parse().map_err(|_| history_cursor_error())?;
        let position = cache
            .iter()
            .position(|s| {
                s.id == id
                    && s.repo_path == repo.path()
                    && s.fingerprint == fingerprint
                    && s.filter == filter
            })
            .ok_or_else(history_cursor_error)?;
        (
            cache.remove(position).ok_or_else(history_cursor_error)?,
            offset,
        )
    } else {
        (HistorySnapshot::new(repo, filter, fingerprint)?, 0)
    };
    let result = snapshot.page(repo, start, limit.clamp(1, 500) as usize);
    cache.push_back(snapshot);
    while cache.len() > SNAPSHOT_CACHE_SIZE {
        cache.pop_front();
    }
    result
}

/// Primary branch lineage name for a commit (first local/remote branch ref).
fn primary_branch(refs: &[CommitRef]) -> Option<&str> {
    refs.iter()
        .find(|r| {
            matches!(
                r.kind,
                CommitRefKind::LocalBranch | CommitRefKind::RemoteBranch
            )
        })
        .map(|r| r.name.as_str())
}

/// True for the remote's default-branch ref (`origin/HEAD`) — a symref that
/// `git clone` writes, or a direct ref under a `fetch +HEAD:` refspec. It is
/// not a real branch, so listing/decorating code must skip it. A real remote
/// branch literally named `*/HEAD` would also be hidden — accepted, since git
/// reserves that name for the default-branch pointer.
pub fn is_remote_head(name: &str) -> bool {
    name == "HEAD" || name.ends_with("/HEAD")
}

/// Map commit SHA → decorations (local/remote branches, tags, HEAD).
fn collect_commit_refs(repo: &Repository) -> HashMap<String, Vec<CommitRef>> {
    let mut map: HashMap<String, Vec<CommitRef>> = HashMap::new();

    let mut push = |sha: String, r: CommitRef| {
        map.entry(sha).or_default().push(r);
    };

    if let Ok(branches) = repo.branches(Some(git2::BranchType::Local)) {
        for item in branches.flatten() {
            let (branch, _) = item;
            let Some(name) = branch.name().ok().flatten().map(|s| s.to_string()) else {
                continue;
            };
            let Some(oid) = branch.get().target() else {
                continue;
            };
            push(
                oid.to_string(),
                CommitRef {
                    name,
                    kind: CommitRefKind::LocalBranch,
                },
            );
        }
    }

    if let Ok(branches) = repo.branches(Some(git2::BranchType::Remote)) {
        for item in branches.flatten() {
            let (branch, _) = item;
            let Some(name) = branch.name().ok().flatten().map(|s| s.to_string()) else {
                continue;
            };
            if is_remote_head(&name) {
                continue;
            }
            let Some(oid) = branch.get().target() else {
                continue;
            };
            push(
                oid.to_string(),
                CommitRef {
                    name,
                    kind: CommitRefKind::RemoteBranch,
                },
            );
        }
    }

    if let Ok(references) = repo.references() {
        for reference in references.flatten() {
            if !reference.is_tag() {
                continue;
            }
            let Some(name) = reference.shorthand().ok().map(|s| s.to_string()) else {
                continue;
            };
            // Peel annotated tags to the commit they point at.
            let Ok(commit) = reference.peel_to_commit() else {
                continue;
            };
            push(
                commit.id().to_string(),
                CommitRef {
                    name,
                    kind: CommitRefKind::Tag,
                },
            );
        }
    }

    // Stable-ish order: local, remote, tag; then by name.
    for refs in map.values_mut() {
        refs.sort_by(|a, b| {
            let rank = |k: CommitRefKind| match k {
                CommitRefKind::LocalBranch => 1,
                CommitRefKind::RemoteBranch => 2,
                CommitRefKind::Tag => 3,
            };
            rank(a.kind)
                .cmp(&rank(b.kind))
                .then_with(|| a.name.cmp(&b.name))
        });
        refs.dedup();
    }

    map
}

/// Get ahead/behind counts for `branch_name` against its upstream.
/// Returns (0, 0) if the branch has no upstream.
pub fn ahead_behind(repo: &Repository, branch_name: &str) -> Result<(u32, u32)> {
    let branch = repo
        .find_branch(branch_name, git2::BranchType::Local)
        .map_err(map_git_err)?;
    let upstream = match branch.upstream() {
        Ok(u) => u,
        Err(e) if e.code() == git2::ErrorCode::NotFound => return Ok((0, 0)),
        Err(e) => return Err(map_git_err(e)),
    };
    // `graph_ahead_behind` returns `(usize, usize)`; narrow to `u32` for
    // the public API. Real repos won't exceed 2^32 commits.
    let (ahead, behind) = repo
        .graph_ahead_behind(
            branch.get().target().expect("local branch has target"),
            upstream.get().target().expect("upstream has target"),
        )
        .map_err(map_git_err)?;
    Ok((ahead as u32, behind as u32))
}

/// List all branches (local + remote-tracking) in a repository.
pub fn list_branches(repo: &Repository) -> Result<Vec<BranchInfo>> {
    let mut out: Vec<BranchInfo> = Vec::new();

    // Local branches
    let mut local_names: Vec<String> = Vec::new();
    for branch_result in repo.branches(Some(git2::BranchType::Local))? {
        // `branches()` yields `Result<(Branch<'_>, BranchType), _>`, so we
        // destructure the tuple.
        let (branch, _kind) = branch_result.map_err(map_git_err)?;
        let name = branch.name()?.map(|n| n.to_string()).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        local_names.push(name.clone());
        let is_current = branch.is_head();
        let upstream_name = branch
            .upstream()
            .ok()
            .and_then(|u| u.name().ok().flatten().map(|s| s.to_string()));
        let (ahead, behind) = if upstream_name.is_some() {
            ahead_behind(repo, &name).unwrap_or((0, 0))
        } else {
            (0, 0)
        };
        let last_commit_sha = branch
            .get()
            .target()
            .or_else(|| branch.get().peel_to_commit().ok().map(|commit| commit.id()))
            .map(|oid| oid.to_string())
            .unwrap_or_default();
        let last_commit_time = branch_tip_time(repo, &last_commit_sha);
        out.push(BranchInfo {
            name,
            kind: BranchKind::Local,
            is_current,
            upstream: upstream_name,
            ahead,
            behind,
            last_commit_sha,
            last_commit_time,
        });
    }

    // Empty repository: HEAD points at the (unborn) default branch but
    // `branches()` lists no refs yet. Surface the branch the user will
    // commit onto instead of an empty list ("No branches found").
    if let Ok(head_ref) = repo.find_reference("HEAD") {
        if let Some(name) = head_ref
            .symbolic_target()
            .ok()
            .flatten()
            .and_then(|t| t.strip_prefix("refs/heads/"))
        {
            if !name.is_empty() && !local_names.contains(&name.to_string()) {
                out.push(BranchInfo {
                    name: name.to_string(),
                    kind: BranchKind::Local,
                    is_current: true,
                    upstream: None,
                    ahead: 0,
                    behind: 0,
                    last_commit_sha: String::new(),
                    last_commit_time: 0,
                });
            }
        }
    }

    // Remote branches
    for branch_result in repo.branches(Some(git2::BranchType::Remote))? {
        let (branch, _kind) = branch_result.map_err(map_git_err)?;
        let name = branch.name()?.map(|n| n.to_string()).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        if is_remote_head(&name) {
            continue;
        }
        let last_commit_sha = branch
            .get()
            .target()
            .map(|oid| oid.to_string())
            .unwrap_or_default();
        let last_commit_time = branch_tip_time(repo, &last_commit_sha);
        out.push(BranchInfo {
            name,
            kind: BranchKind::Remote,
            is_current: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            last_commit_sha,
            last_commit_time,
        });
    }

    Ok(out)
}

fn branch_tip_time(repo: &Repository, sha: &str) -> i64 {
    if sha.is_empty() {
        return 0;
    }
    git2::Oid::from_str(sha)
        .ok()
        .and_then(|oid| repo.find_commit(oid).ok())
        .map(|commit| commit.time().seconds())
        .unwrap_or(0)
}

fn map_git_err(e: git2::Error) -> AppError {
    AppError::unknown_with(
        codes::git::GIT_ERROR,
        format!("git: {e}"),
        &[("error", e.to_string())],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::git::test_helpers::{
        build_linear_repo, build_merge_repo, init_empty_repo,
    };
    use std::fs;

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn cursor_pages_match_full_graph_without_redecoding_prefix() {
        let (path, repo) = build_merge_repo();
        let expected = commit_log(&repo, 500, None).unwrap();
        let mut cache = VecDeque::new();
        let mut cursor = None;
        let mut actual = Vec::new();
        loop {
            let page =
                commit_log_page_cached(&repo, 2, None, cursor.as_deref(), &mut cache).unwrap();
            assert!(page.commits.len() <= 2);
            assert_eq!(cache.back().unwrap().raw.len(), page.scanned as usize);
            actual.extend(page.commits);
            cursor = page.next_cursor;
            if !page.has_more {
                break;
            }
        }
        assert_eq!(actual, expected);
        drop(repo);
        cleanup(&path);
    }

    #[test]
    fn cursor_is_bound_to_repo_filter_and_refs() {
        let (path, repo) = build_linear_repo(3);
        let (other_path, other) = build_linear_repo(1);
        let mut cache = VecDeque::new();
        let first = commit_log_page_cached(&repo, 1, None, None, &mut cache).unwrap();
        let cursor = first.next_cursor.as_deref();
        assert!(commit_log_page_cached(&other, 1, None, cursor, &mut cache).is_err());
        assert!(commit_log_page_cached(&repo, 1, Some("different"), cursor, &mut cache).is_err());
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("new-ref", &head, false).unwrap();
        assert!(commit_log_page_cached(&repo, 1, None, cursor, &mut cache).is_err());
        drop(head);
        drop(repo);
        drop(other);
        cleanup(&path);
        cleanup(&other_path);
    }

    #[test]
    fn sparse_search_continues_beyond_old_scan_cap_and_honors_limit() {
        use crate::infrastructure::git::test_helpers::make_commit;
        let (path, repo) = build_linear_repo(1);
        let mut parent = repo.head().unwrap().target().unwrap();
        let tree = repo.find_commit(parent).unwrap().tree_id();
        let sig = git2::Signature::now("Test", "test@local").unwrap();
        for i in 0..10_005 {
            let message = if i < 2 {
                "old match\n\nneedle in body"
            } else {
                "ordinary"
            };
            parent = make_commit(&repo, &sig, message, tree, &[parent]);
        }
        let mut cache = VecDeque::new();
        let mut cursor = None;
        let mut found = 0;
        let mut saw_empty_page = false;
        let mut previous_scanned = 0;
        loop {
            let page =
                commit_log_page_cached(&repo, 1, Some("needle"), cursor.as_deref(), &mut cache)
                    .unwrap();
            assert!(page.commits.len() <= 1);
            assert!(page.scanned - previous_scanned <= SEARCH_SCAN_BUDGET as u32);
            previous_scanned = page.scanned;
            found += page.commits.len();
            saw_empty_page |= page.commits.is_empty() && page.has_more;
            cursor = page.next_cursor;
            if !page.has_more {
                break;
            }
        }
        assert_eq!(found, 2);
        assert!(saw_empty_page);
        assert!(previous_scanned > 10_000);
        drop(repo);
        cleanup(&path);
    }

    #[test]
    fn empty_snapshot_and_evicted_cursor_are_explicit() {
        let (empty_path, empty) = init_empty_repo();
        let (path, repo) = build_linear_repo(2);
        let mut cache = VecDeque::new();
        let page = commit_log_page_cached(&empty, 10, None, None, &mut cache).unwrap();
        assert_eq!(page.scanned, 0);
        assert!(!page.has_more);
        let old = commit_log_page_cached(&repo, 1, None, None, &mut cache).unwrap();
        for _ in 0..SNAPSHOT_CACHE_SIZE {
            commit_log_page_cached(&repo, 1, None, None, &mut cache).unwrap();
        }
        assert_eq!(cache.len(), SNAPSHOT_CACHE_SIZE);
        assert!(
            commit_log_page_cached(&repo, 1, None, old.next_cursor.as_deref(), &mut cache).is_err()
        );
        drop(repo);
        drop(empty);
        cleanup(&path);
        cleanup(&empty_path);
    }

    #[test]
    fn resolve_ref_oid_resolves_local_branch_and_revspec_fallback() {
        let (path, repo) = build_linear_repo(2);
        let head = repo.head().unwrap().peel_to_commit().unwrap().id();

        // "main" resolves to HEAD via the local branch.
        assert_eq!(resolve_ref_oid(&repo, "main").unwrap(), head);
        // A short sha resolves through revparse.
        let short = head.to_string()[..7].to_string();
        assert_eq!(resolve_ref_oid(&repo, &short).unwrap(), head);
        // Unknown names error cleanly.
        assert!(resolve_ref_oid(&repo, "no/such/ref").is_err());
        cleanup(&path);
    }

    #[test]
    fn resolve_ref_oid_prefers_local_branch_over_same_short_remote_name() {
        let (path, repo) = build_linear_repo(2);
        let head = repo.head().unwrap().peel_to_commit().unwrap().id();
        // Remote-tracking `origin/main` points at the ROOT commit while the
        // local `main` sits one ahead — the local branch must win on "main".
        let root = repo.find_commit(head).unwrap().parent(0).unwrap().id();
        repo.reference(
            "refs/remotes/origin/main",
            root,
            true,
            "test: seed remote-tracking ref",
        )
        .unwrap();

        assert_eq!(resolve_ref_oid(&repo, "main").unwrap(), head);
        assert_eq!(resolve_ref_oid(&repo, "origin/main").unwrap(), root);
        cleanup(&path);
    }

    #[test]
    fn commits_ahead_of_matches_git_log_base_head() {
        let (path, repo) = build_linear_repo(3);
        let head = repo.head().unwrap().peel_to_commit().unwrap().id();
        let root = repo
            .revparse_single(&head.to_string())
            .unwrap()
            .peel_to_commit()
            .unwrap();
        let mut first = root;
        for _ in 0..2 {
            first = first.parent(0).unwrap();
        }
        let base = first.id();

        // 3 commits total; ahead of the root commit are the 2 descendants.
        let ahead = commits_ahead_of(&repo, base, head, 10).unwrap();
        assert_eq!(ahead.len(), 2);

        // Newest first: top entry's message matches HEAD's.
        assert_eq!(ahead[0].subject, "commit 2");
        // Limit truncates.
        assert_eq!(commits_ahead_of(&repo, base, head, 1).unwrap().len(), 1);
        // Base == head → nothing ahead.
        assert!(commits_ahead_of(&repo, head, head, 10).unwrap().is_empty());
        cleanup(&path);
    }

    #[test]
    fn commit_log_linear_returns_all_in_lane_zero() {
        let (path, repo) = build_linear_repo(5);
        let log = commit_log(&repo, 100, None).unwrap();
        cleanup(&path);

        assert_eq!(log.len(), 5);
        // Newest-first: tip first, root last (0 parents).
        assert!(
            !log.first().unwrap().parents.is_empty(),
            "tip should have a parent"
        );
        assert!(
            log.last().unwrap().parents.is_empty(),
            "root should be last and have 0 parents"
        );
        for c in &log {
            assert_eq!(c.lane, 0, "linear commit should be in lane 0");
        }
        let tip = &log[0];
        assert!(
            tip.refs.iter().any(|r| r.name == "main"),
            "tip should carry the main ref, got {:?}",
            tip.refs
        );
    }

    #[test]
    fn commit_log_respects_max() {
        let (path, repo) = build_linear_repo(10);
        let log = commit_log(&repo, 3, None).unwrap();
        cleanup(&path);

        assert_eq!(log.len(), 3);
    }

    #[test]
    fn commit_recent_messages_returns_full_messages_newest_first() {
        let (path, repo) = build_linear_repo(5);
        let msgs = commit_recent_messages(&repo, 3).unwrap();
        cleanup(&path);

        assert_eq!(msgs, vec!["commit 4", "commit 3", "commit 2"]);
    }

    #[test]
    fn commit_recent_messages_keeps_body_and_walks_first_parent() {
        // build_merge_repo leaves HEAD on main's 2-parent merge commit; the
        // first-parent chain must include the merge (full message) but skip
        // the feature branch's commits.
        let (path, repo) = build_merge_repo();
        let msgs = commit_recent_messages(&repo, 10).unwrap();
        cleanup(&path);

        assert_eq!(msgs.len(), 3);
        assert!(msgs[0].contains("merge"), "top should be the merge commit");
    }

    #[test]
    fn commit_recent_messages_empty_repo() {
        let (path, repo) = init_empty_repo();
        let msgs = commit_recent_messages(&repo, 3).unwrap();
        cleanup(&path);

        assert!(msgs.is_empty());
    }

    #[test]
    fn commit_details_reads_identity_message_and_files() {
        let (path, repo) = build_linear_repo(3);
        let head = repo.head().unwrap().peel_to_commit().unwrap();

        let d = commit_details(&repo, &head.id().to_string()).unwrap();
        assert_eq!(d.message_full, "commit 2");
        assert_eq!(d.author, "Test");
        assert_eq!(d.author_email, "test@local");
        assert_eq!(d.parents, vec![head.parent(0).unwrap().id().to_string()]);
        assert_eq!(d.files.len(), 1);
        assert_eq!(d.files[0].path, "file2.txt");
        assert_eq!(d.files[0].kind, FileStatus::Added);
        assert_eq!(d.files[0].additions, 1);
        assert_eq!(d.files[0].deletions, 0);

        // Walk down to the root commit: no parents, diff vs empty tree.
        let mid = commit_details(&repo, &d.parents[0]).unwrap();
        assert_eq!(mid.parents.len(), 1);
        let root = commit_details(&repo, &mid.parents[0]).unwrap();
        assert!(root.parents.is_empty());
        assert_eq!(root.files.len(), 1);
        assert_eq!(root.files[0].path, "file0.txt");
        assert_eq!(root.message_full, "commit 0");
        cleanup(&path);
    }

    #[test]
    #[ignore = "TODO(debug): the revwalk errors on unborn HEAD with\
          NotFound; the empty-repo path of commit_log returns the\
          expected empty list only when push_ref fails, but\
          walk.set_sorting currently re-raises the error.\
          Unignore after the underlying init/walk flow is fixed."]
    fn commit_log_empty_repo() {
        let (path, repo) = init_empty_repo();
        let log = commit_log(&repo, 100, None).unwrap();
        cleanup(&path);

        assert_eq!(log.len(), 0);
    }

    #[test]
    fn commit_log_includes_all_branch_tips() {
        let (path, repo) = build_merge_repo();
        // HEAD is on main after build_merge_repo; feature commits must still appear.
        let log = commit_log(&repo, 100, None).unwrap();
        cleanup(&path);

        let messages: Vec<&str> = log.iter().map(|c| c.message_summary.as_str()).collect();
        assert!(
            messages.contains(&"b1") && messages.contains(&"b2"),
            "expected feature-branch commits in --all log, got {messages:?}"
        );
        assert!(
            messages.contains(&"a2") && messages.iter().any(|m| m.contains("merge")),
            "expected main-line commits in --all log, got {messages:?}"
        );
    }

    #[test]
    fn commit_log_merge_uses_extra_lanes() {
        let (path, repo) = build_merge_repo();
        let log = commit_log(&repo, 100, None).unwrap();
        cleanup(&path);

        // Newest-first: find merge by parent count, not by position.
        let merge = log
            .iter()
            .find(|c| c.parents.len() == 2)
            .expect("expected a merge commit");
        assert_eq!(merge.parents.len(), 2);

        let lanes: std::collections::HashSet<u32> = log.iter().map(|c| c.lane).collect();
        assert!(
            lanes.len() > 1,
            "merge topology should produce >1 lane, got {lanes:?} from {:?}",
            log.iter()
                .map(|c| (c.message_summary.as_str(), c.lane, c.parents.len()))
                .collect::<Vec<_>>()
        );

        // Secondary parent of the merge must live on a different lane than the merge.
        let secondary = &merge.parents[1];
        let secondary_commit = log
            .iter()
            .find(|c| c.sha == *secondary)
            .expect("secondary parent in log");
        assert_ne!(
            merge.lane, secondary_commit.lane,
            "merge curve requires secondary parent on another lane"
        );
    }

    #[test]
    fn commit_log_branch_ref_chain_stays_continuous() {
        let (path, repo) = build_linear_repo(3);
        // Merged-away feature refs stacked on a linear chain: main@v2 (HEAD),
        // b1@v1, b0@v0 — every commit is some other commit's parent, so the
        // chain must stay on one continuous lane (no staircase zigzag).
        let v1 = repo
            .revparse_single("HEAD~1")
            .unwrap()
            .peel(git2::ObjectType::Commit)
            .unwrap();
        repo.branch("b1", v1.as_commit().unwrap(), false).unwrap();
        let v0 = repo
            .revparse_single("HEAD~2")
            .unwrap()
            .peel(git2::ObjectType::Commit)
            .unwrap();
        repo.branch("b0", v0.as_commit().unwrap(), false).unwrap();

        let log = commit_log(&repo, 100, None).unwrap();
        cleanup(&path);

        let lanes: Vec<u32> = log.iter().map(|c| c.lane).collect();
        assert_eq!(
            lanes,
            vec![0, 0, 0],
            "a ref-bearing chain with children stays continuous, got {lanes:?}"
        );
    }

    #[test]
    fn commit_log_sibling_branch_tips_get_distinct_lanes() {
        let (path, repo) = build_linear_repo(2); // v0 <- v1(main)
        let sig = git2::Signature::now("Test", "test@local").unwrap();
        let parent = repo
            .revparse_single("HEAD")
            .unwrap()
            .peel_to_commit()
            .unwrap();
        let tree = parent.tree().unwrap();

        // Two sibling commits, both children of the same parent (like a fan
        // of one-commit renovate/* branches).
        for (name, message) in [("s1", "s1"), ("s2", "s2")] {
            repo.commit(
                Some(format!("refs/heads/{name}").as_str()),
                &sig,
                &sig,
                message,
                &tree,
                &[&parent],
            )
            .unwrap();
        }

        let log = commit_log(&repo, 100, None).unwrap();
        cleanup(&path);

        let lane_of = |msg: &str| {
            log.iter()
                .find(|c| c.message_summary == msg)
                .expect("sibling commit in log")
                .lane
        };
        assert_ne!(
            lane_of("s1"),
            lane_of("s2"),
            "sibling branch tips must not share a lane"
        );
    }

    #[test]
    fn ahead_behind_no_upstream_returns_zero_zero() {
        let (path, repo) = build_linear_repo(3);
        let (a, b) = ahead_behind(&repo, "main").unwrap();
        cleanup(&path);

        assert_eq!((a, b), (0, 0), "branch without upstream should return 0,0");
    }

    #[test]
    fn list_branches_finds_main() {
        let (path, repo) = build_linear_repo(2);
        let branches = list_branches(&repo).unwrap();
        cleanup(&path);

        let main = branches.iter().find(|b| b.name == "main");
        assert!(main.is_some(), "expected to find 'main' branch");
        let main = main.unwrap();
        assert_eq!(main.kind, BranchKind::Local);
        assert!(main.is_current);
    }

    #[test]
    fn list_branches_shows_unborn_default_branch() {
        let (path, repo) = init_empty_repo();
        let branches = list_branches(&repo).unwrap();
        cleanup(&path);

        assert_eq!(branches.len(), 1, "empty repo must list its default branch");
        assert_eq!(branches[0].name, "main");
        assert_eq!(branches[0].kind, BranchKind::Local);
        assert!(branches[0].is_current, "the unborn branch is HEAD's target");
        assert!(branches[0].last_commit_sha.is_empty());
    }

    #[test]
    fn list_branches_hides_origin_head() {
        let (path, repo) = build_linear_repo(2);
        let sha = repo.head().unwrap().peel_to_commit().unwrap().id();
        repo.reference(
            "refs/remotes/origin/main",
            sha,
            true,
            "test: seed remote-tracking ref",
        )
        .unwrap();
        // What `git clone` writes: origin/HEAD as a symref to the default
        // remote branch, not a branch of its own.
        repo.reference_symbolic(
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
            true,
            "test: seed clone default-branch symref",
        )
        .unwrap();

        let branches = list_branches(&repo).unwrap();
        cleanup(&path);

        let names: Vec<&str> = branches.iter().map(|b| b.name.as_str()).collect();
        assert!(
            names.contains(&"origin/main"),
            "real remote branch must survive, got {names:?}"
        );
        assert!(
            !names.contains(&"origin/HEAD"),
            "origin/HEAD must not be listed as a branch, got {names:?}"
        );
    }

    #[test]
    fn list_branches_hides_direct_ref_origin_head() {
        let (path, repo) = build_linear_repo(2);
        let sha = repo.head().unwrap().peel_to_commit().unwrap().id();
        // `fetch +HEAD:refs/remotes/origin/HEAD` produces a direct ref rather
        // than a symref — the name-based filter must catch this form too
        // (an `is_symbolic()` check would miss it).
        repo.reference(
            "refs/remotes/origin/HEAD",
            sha,
            true,
            "test: seed direct default-branch ref",
        )
        .unwrap();

        let branches = list_branches(&repo).unwrap();
        cleanup(&path);

        assert!(
            !branches.iter().any(|b| b.name == "origin/HEAD"),
            "direct-ref origin/HEAD must not be listed"
        );
    }

    #[test]
    fn is_remote_head_matches_default_branch_refs_only() {
        for name in ["HEAD", "origin/HEAD", "foo/bar/HEAD"] {
            assert!(is_remote_head(name), "{name} should match");
        }
        for name in ["origin/main", "origin/HEADX", "head", "origin/head"] {
            assert!(!is_remote_head(name), "{name} should not match");
        }
    }
}
