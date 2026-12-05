//! Commit log walking and lane assignment for the History graph.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use git2::{Delta, Diff, FileMode, Oid, Repository};

use crate::git2_adapter::{map_git_err, raw_git_error};
use gitwave_domain::branch::{BranchInfo, BranchKind};
use gitwave_domain::error::{AppError, Result};
use gitwave_domain::error_codes as codes;
use gitwave_domain::history::{
    CommitDetails, CommitPage, CommitRef, CommitRefKind, CommitSummary, FileStatus, FileSummary,
    PrCommit,
};

use super::branch::utf8_branch_name;

/// Guardrail budgets for commit detail inspection. Listing changed file paths
/// always stays fast because it only walks tree deltas; fuzzy rename similarity
/// and per-file line stats are skipped when a commit exceeds these limits.
const COMMIT_DETAILS_MAX_RENAME_FILES: usize = 1_000;
const COMMIT_DETAILS_MAX_LINE_STAT_FILES: usize = 256;
const COMMIT_DETAILS_MAX_FILE_BYTES: u64 = 512 * 1024;
const COMMIT_DETAILS_MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024;

/// Full details for a single commit (inspector header): identity, full
/// message, parents, and the changed-file list vs its first parent with
/// bounded rename tracking and line stats. `sha` accepts any revspec git can
/// resolve.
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

    let delta_count = diff.deltas().len();
    if delta_count <= COMMIT_DETAILS_MAX_RENAME_FILES {
        // Enable rename/copy detection so deltas carry Renamed + old_path.
        diff.find_similar(None).map_err(map_git_err)?;
    }
    let exact_pairs = if delta_count > COMMIT_DETAILS_MAX_RENAME_FILES
        && repo
            .config()
            .ok()
            .and_then(|config| config.get_bool("diff.renames").ok())
            != Some(false)
    {
        exact_rename_pairs(&diff)
    } else {
        HashMap::new()
    };

    let final_count = diff.deltas().len();
    let collect_stats = final_count <= COMMIT_DETAILS_MAX_LINE_STAT_FILES;
    let odb = if collect_stats {
        Some(repo.odb().map_err(map_git_err)?)
    } else {
        None
    };
    let mut remaining_bytes = COMMIT_DETAILS_MAX_TOTAL_BYTES;
    let mut files = Vec::with_capacity(final_count);

    for (index, delta) in diff.deltas().enumerate() {
        let paired_delta = exact_pairs
            .get(&index)
            .and_then(|other| diff.get_delta(*other));
        let kind = match delta.status() {
            Delta::Added if paired_delta.is_some() => FileStatus::Renamed,
            Delta::Deleted if paired_delta.is_some() => continue,
            Delta::Added => FileStatus::Added,
            Delta::Deleted => FileStatus::Deleted,
            Delta::Renamed => FileStatus::Renamed,
            Delta::Copied => FileStatus::Copied,
            Delta::Untracked => FileStatus::Untracked,
            _ => FileStatus::Modified,
        };
        let old_file = paired_delta.as_ref().unwrap_or(&delta).old_file();
        let old_path = old_file
            .path_bytes()
            .filter(|_| matches!(kind, FileStatus::Renamed | FileStatus::Copied))
            .map(String::from_utf8_lossy);
        let old_path_is_lossy = matches!(old_path, Some(std::borrow::Cow::Owned(_)));
        let old_path = old_path.map(std::borrow::Cow::into_owned);
        let path = delta
            .new_file()
            .path()
            .or_else(|| delta.old_file().path())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();

        let old_id = delta.old_file().id();
        let same_content =
            paired_delta.is_some() || (!old_id.is_zero() && old_id == delta.new_file().id());
        let mut line_counts = same_content.then_some((0, 0));
        if line_counts.is_none()
            && !delta.flags().contains(git2::DiffFlags::BINARY)
            && let Some(odb) = odb.as_ref()
            && let Some(cost) = delta_line_stat_bytes(odb, &delta)
            && let Some(left) = remaining_bytes.checked_sub(cost)
        {
            remaining_bytes = left;
            if let Some(patch) = git2::Patch::from_diff(&diff, index).map_err(map_git_err)?
                && !patch.delta().flags().contains(git2::DiffFlags::BINARY)
            {
                let (_, added, removed) = patch.line_stats().map_err(map_git_err)?;
                line_counts = Some((added as u32, removed as u32));
            }
        }

        let (additions, deletions) = line_counts.unwrap_or_default();
        files.push(FileSummary {
            path,
            old_path,
            old_path_is_lossy,
            kind,
            additions,
            deletions,
            line_counts_known: line_counts.is_some(),
        });
    }

    Ok(CommitDetails {
        sha: commit.id().to_string(),
        author: author.name().unwrap_or("").to_string(),
        author_email: author.email().unwrap_or("").to_string(),
        time: commit.time().seconds(),
        message_full: commit.message().unwrap_or("").trim().to_string(),
        parents,
        files,
    })
}

/// Match unique add/delete candidates without reading blobs. Leave duplicate
/// candidates as-is because an exact OID alone cannot pick the old or new path.
fn exact_rename_pairs(diff: &Diff<'_>) -> HashMap<usize, usize> {
    #[derive(Default)]
    struct Match {
        added: Option<usize>,
        deleted: Option<usize>,
        ambiguous: bool,
    }

    let mut matches: HashMap<(Oid, u32), Match> = HashMap::new();
    for (index, delta) in diff.deltas().enumerate() {
        let file = match delta.status() {
            Delta::Added => delta.new_file(),
            Delta::Deleted => delta.old_file(),
            _ => continue,
        };
        if file.id().is_zero() || matches!(file.mode(), FileMode::Tree | FileMode::Unreadable) {
            continue;
        }
        let matched = matches.entry((file.id(), file.mode().into())).or_default();
        let slot = if delta.status() == Delta::Added {
            &mut matched.added
        } else {
            &mut matched.deleted
        };
        matched.ambiguous |= slot.replace(index).is_some();
    }
    matches
        .into_values()
        .filter_map(|matched| {
            if matched.ambiguous {
                return None;
            }
            let (added, deleted) = matched.added.zip(matched.deleted)?;
            Some([(added, deleted), (deleted, added)])
        })
        .flatten()
        .collect()
}

fn delta_line_stat_bytes(odb: &git2::Odb<'_>, delta: &git2::DiffDelta<'_>) -> Option<u64> {
    let mut total = 0u64;
    for file in [delta.old_file(), delta.new_file()] {
        let id = file.id();
        if id.is_zero() {
            continue;
        }
        let (size, kind) = odb.read_header(id).ok()?;
        let bytes = size as u64;
        if kind != git2::ObjectType::Blob || bytes > COMMIT_DETAILS_MAX_FILE_BYTES {
            return None;
        }
        total = total.checked_add(bytes)?;
    }
    Some(total)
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
    if let Ok(branch) = repo.find_branch(trimmed, git2::BranchType::Local)
        && let Some(oid) = branch.get().target()
    {
        return Ok(oid);
    }
    if let Ok(branch) = repo.find_branch(trimmed, git2::BranchType::Remote)
        && let Some(oid) = branch.get().target()
    {
        return Ok(oid);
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
    if let Ok(head) = repo.head()
        && !head.is_branch()
        && let Some(oid) = head.target()
        && walk.push(oid).is_ok()
    {
        pushed += 1;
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

/// Incremental lane allocator for topologically sorted commits (newest first).
///
/// In topological order every child appears before all of its parents, so a
/// commit is a true tip (no child in the walked DAG) iff its SHA has not yet
/// been recorded in `seen_parents`. That lets paged history allocate lanes in
/// O(1) per new commit without cloning or recomputing the entire walked prefix.
#[derive(Default)]
struct LaneAssigner {
    columns: Vec<Option<(String, Option<String>)>>,
    seen_parents: HashSet<String>,
}

impl LaneAssigner {
    fn push(&mut self, c: Raw, refs_by_sha: &HashMap<String, Vec<CommitRef>>) -> CommitSummary {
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
        // line and must never be pushed onto a fresh lane. Removing once visited
        // keeps `seen_parents` bounded to the active frontier.
        let is_tip = !self.seen_parents.remove(&c.sha);

        let matching: Vec<usize> = self
            .columns
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.as_ref().is_some_and(|(sha, _)| sha == c.sha.as_str()))
            .map(|(i, _)| i)
            .collect();

        let lane: usize = if !matching.is_empty() {
            let own = matching.iter().copied().find(|i| {
                self.columns[*i]
                    .as_ref()
                    .and_then(|(_, tag)| tag.as_deref())
                    .is_some_and(|tag| branch_refs.contains(&tag))
            });
            match own {
                Some(i) => i,
                // True tip of a stacked branch: the reserved line belongs to
                // a different branch — start a fresh lane.
                None if !branch_refs.is_empty() && is_tip => {
                    self.columns.push(None);
                    self.columns.len() - 1
                }
                None => matching[0],
            }
        } else {
            // First free lane. Branch tips pin their parent reservation on it
            // below, so sibling tips each end up on their own lane while
            // freed lanes get reused (Fork-style).
            self.columns
                .iter()
                .position(|slot| slot.is_none())
                .unwrap_or_else(|| {
                    self.columns.push(None);
                    self.columns.len() - 1
                })
        };

        if lane >= self.columns.len() {
            self.columns.resize(lane + 1, None);
        }

        // Lineage flowing down this lane: the commit's primary branch ref,
        // or the lane's existing tag for plain (ref-less) commits.
        let lineage = primary_branch(&refs)
            .map(str::to_string)
            .or_else(|| self.columns[lane].as_ref().and_then(|(_, tag)| tag.clone()));

        // This commit occupies `lane`; clear every column that was waiting for it
        // (merge of multiple tips into one commit).
        for slot in self.columns.iter_mut() {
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
            self.seen_parents.insert(parent.clone());
            if pi == 0 {
                self.columns[lane] = Some((parent.clone(), lineage.clone()));
                continue;
            }
            let already = self
                .columns
                .iter()
                .any(|slot| slot.as_ref().is_some_and(|(sha, _)| sha == parent.as_str()));
            if already {
                continue;
            }
            let free = self
                .columns
                .iter()
                .position(|slot| slot.is_none())
                .unwrap_or_else(|| {
                    self.columns.push(None);
                    self.columns.len() - 1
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
            self.columns[free] = Some((parent.clone(), parent_tag));
        }

        CommitSummary {
            sha: c.sha,
            author: c.author,
            author_email: c.author_email,
            time: c.time,
            message_summary: c.message_summary,
            lane: lane as u32,
            parents: c.parents,
            refs,
        }
    }
}

fn assign_lanes(
    raw: Vec<Raw>,
    refs_by_sha: &HashMap<String, Vec<CommitRef>>,
) -> Vec<CommitSummary> {
    let mut assigner = LaneAssigner::default();
    let mut out = Vec::with_capacity(raw.len());
    for commit in raw {
        out.push(assigner.push(commit, refs_by_sha));
    }
    out
}

const SNAPSHOT_LIMIT: usize = 100_000;
const SEARCH_SCAN_BUDGET: usize = 2_000;
const SNAPSHOT_CACHE_SIZE: usize = 4;
const FILTERED_CACHE_SIZE: usize = 8;

type RefEntry = (Box<[u8]>, Option<git2::Oid>, Option<Box<[u8]>>);

#[derive(PartialEq, Eq)]
struct HistoryFingerprint {
    refs: Vec<RefEntry>,
    head: Option<(Box<[u8]>, Option<git2::Oid>)>,
}

struct HistoryDecodeState {
    laid_out: Vec<CommitSummary>,
    search_text: Vec<String>,
    assigner: LaneAssigner,
}

struct HistoryBase {
    repo_path: std::path::PathBuf,
    fingerprint: HistoryFingerprint,
    oids: Vec<git2::Oid>,
    truncated: bool,
    refs: HashMap<String, Vec<CommitRef>>,
    state: Mutex<HistoryDecodeState>,
}

#[derive(Clone)]
struct HistorySnapshot {
    id: u64,
    filter: Option<String>,
    base: Arc<HistoryBase>,
}

#[derive(Default)]
struct HistoryCache {
    unfiltered: VecDeque<HistorySnapshot>,
    filtered: VecDeque<HistorySnapshot>,
}

impl HistoryCache {
    fn queue_mut(&mut self, filtered: bool) -> &mut VecDeque<HistorySnapshot> {
        if filtered {
            &mut self.filtered
        } else {
            &mut self.unfiltered
        }
    }

    fn take_cursor(
        &mut self,
        id: u64,
        filter: &Option<String>,
        repo_path: &std::path::Path,
        fingerprint: &HistoryFingerprint,
    ) -> Option<HistorySnapshot> {
        let queue = self.queue_mut(filter.is_some());
        let position = queue.iter().position(|s| {
            s.id == id
                && s.filter == *filter
                && s.matches_repo_and_fingerprint(repo_path, fingerprint)
        })?;
        let snapshot = queue.remove(position)?;
        queue.push_back(snapshot.clone());
        Some(snapshot)
    }

    fn find_base(
        &self,
        repo_path: &std::path::Path,
        fingerprint: &HistoryFingerprint,
    ) -> Option<Arc<HistoryBase>> {
        self.unfiltered
            .iter()
            .rev()
            .chain(self.filtered.iter().rev())
            .find(|s| s.matches_repo_and_fingerprint(repo_path, fingerprint))
            .map(|s| Arc::clone(&s.base))
    }

    fn insert(&mut self, snapshot: HistorySnapshot) {
        let filtered = snapshot.filter.is_some();
        let cap = if filtered {
            FILTERED_CACHE_SIZE
        } else {
            SNAPSHOT_CACHE_SIZE
        };
        let queue = self.queue_mut(filtered);
        queue.push_back(snapshot);
        while queue.len() > cap {
            queue.pop_front();
        }
    }
}

fn history_cursor_error() -> AppError {
    AppError::protocol(
        codes::git::HISTORY_CURSOR_EXPIRED,
        "history cursor expired; reload history",
    )
}

fn history_fingerprint(repo: &Repository) -> Result<HistoryFingerprint> {
    let mut refs = Vec::new();
    for reference in repo.references().map_err(map_git_err)? {
        let reference = reference.map_err(map_git_err)?;
        refs.push((
            reference.name_bytes().into(),
            reference.target(),
            reference.symbolic_target_bytes().map(Into::into),
        ));
    }
    refs.sort_unstable();
    let head = repo
        .head()
        .ok()
        .map(|head| (head.name_bytes().into(), head.target()));
    Ok(HistoryFingerprint { refs, head })
}

impl HistoryBase {
    fn new(repo: &Repository, fingerprint: HistoryFingerprint) -> Result<Self> {
        let mut walk = repo.revwalk().map_err(map_git_err)?;
        walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)
            .map_err(map_git_err)?;
        for item in repo.branches(None).map_err(map_git_err)? {
            let (branch, _) = item.map_err(map_git_err)?;
            if let Some(oid) = branch.get().target() {
                walk.push(oid).map_err(map_git_err)?;
            }
        }
        if let Ok(head) = repo.head()
            && !head.is_branch()
            && let Some(oid) = head.target()
        {
            walk.push(oid).map_err(map_git_err)?;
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
            repo_path: repo.path().to_path_buf(),
            fingerprint,
            oids,
            truncated,
            refs,
            state: Mutex::new(HistoryDecodeState {
                laid_out: Vec::new(),
                search_text: Vec::new(),
                assigner: LaneAssigner::default(),
            }),
        })
    }

    fn decode_through(
        &self,
        state: &mut HistoryDecodeState,
        repo: &Repository,
        index: usize,
    ) -> Result<()> {
        while state.laid_out.len() <= index {
            let commit = repo
                .find_commit(self.oids[state.laid_out.len()])
                .map_err(map_git_err)?;
            let author = commit.author();
            let message = commit.message().unwrap_or("");
            let sha = commit.id().to_string();
            let author_name = author.name().unwrap_or("");
            let author_email = author.email().unwrap_or("");
            state
                .search_text
                .push(format!("{sha}\n{author_name}\n{author_email}\n{message}").to_lowercase());
            let raw = Raw {
                sha,
                author: author_name.to_string(),
                author_email: author_email.to_string(),
                time: commit.time().seconds(),
                message_summary: message.lines().next().unwrap_or("").to_string(),
                parents: commit.parent_ids().map(|p| p.to_string()).collect(),
            };
            let summary = state.assigner.push(raw, &self.refs);
            state.laid_out.push(summary);
        }
        Ok(())
    }
}

impl HistorySnapshot {
    fn from_base(filter: Option<String>, base: Arc<HistoryBase>) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            filter,
            base,
        }
    }

    #[cfg(test)]
    fn decoded_len(&self) -> usize {
        self.base
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .laid_out
            .len()
    }

    fn matches_repo_and_fingerprint(
        &self,
        repo_path: &std::path::Path,
        fingerprint: &HistoryFingerprint,
    ) -> bool {
        self.base.repo_path == repo_path && self.base.fingerprint == *fingerprint
    }

    fn page(&self, repo: &Repository, start: usize, limit: usize) -> Result<CommitPage> {
        let mut state = self
            .base
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if start > self.base.oids.len() {
            return Err(history_cursor_error());
        }
        let mut index = start;
        let mut commits = Vec::with_capacity(limit);
        let end = self
            .base
            .oids
            .len()
            .min(start.saturating_add(SEARCH_SCAN_BUDGET));
        while index < end && commits.len() < limit {
            self.base.decode_through(&mut state, repo, index)?;
            if self
                .filter
                .as_ref()
                .is_none_or(|needle| state.search_text[index].contains(needle))
            {
                commits.push(state.laid_out[index].clone());
            }
            index += 1;
        }
        let has_more = index < self.base.oids.len();
        Ok(CommitPage {
            commits,
            next_cursor: has_more.then(|| format!("{}:{index}", self.id)),
            has_more,
            scanned: index as u32,
            snapshot_size: self.base.oids.len() as u32,
            snapshot_truncated: self.base.truncated,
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
    static CACHE: OnceLock<Mutex<HistoryCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HistoryCache::default()));
    commit_log_page_cached(repo, limit, filter, cursor, cache)
}

fn commit_log_page_cached(
    repo: &Repository,
    limit: u32,
    filter: Option<&str>,
    cursor: Option<&str>,
    cache: &Mutex<HistoryCache>,
) -> Result<CommitPage> {
    let filter = filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let fingerprint = history_fingerprint(repo)?;
    let (snapshot, start, is_new) = if let Some(cursor) = cursor {
        let (id, offset) = cursor.split_once(':').ok_or_else(history_cursor_error)?;
        let id: u64 = id.parse().map_err(|_| history_cursor_error())?;
        let offset: usize = offset.parse().map_err(|_| history_cursor_error())?;
        let snapshot = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_cursor(id, &filter, repo.path(), &fingerprint)
            .ok_or_else(history_cursor_error)?;
        (snapshot, offset, false)
    } else {
        let existing_base = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .find_base(repo.path(), &fingerprint);
        let base = match existing_base {
            Some(base) => base,
            None => Arc::new(HistoryBase::new(repo, fingerprint)?),
        };
        (HistorySnapshot::from_base(filter, base), 0, true)
    };
    let result = snapshot.page(repo, start, limit.clamp(1, 500) as usize)?;
    if is_new {
        cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(snapshot);
    }
    Ok(result)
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
            let Some(name) = branch.name().ok().map(|s| s.to_string()) else {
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
            let Some(name) = branch.name().ok().map(|s| s.to_string()) else {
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
    for branch_result in repo
        .branches(Some(git2::BranchType::Local))
        .map_err(raw_git_error)?
    {
        // `branches()` yields `Result<(Branch<'_>, BranchType), _>`, so we
        // destructure the tuple.
        let (branch, _kind) = branch_result.map_err(map_git_err)?;
        let Some(name) = utf8_branch_name(&branch)
            .map_err(raw_git_error)?
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let name = name.to_owned();
        local_names.push(name.clone());
        let is_current = branch.is_head();
        let upstream_name = branch
            .upstream()
            .ok()
            .and_then(|u| u.name().ok().map(|s| s.to_string()));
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
    if let Ok(head_ref) = repo.find_reference("HEAD")
        && let Some(name) = head_ref
            .symbolic_target()
            .ok()
            .flatten()
            .and_then(|t| t.strip_prefix("refs/heads/"))
        && !name.is_empty()
        && !local_names.contains(&name.to_string())
    {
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

    // Remote branches
    for branch_result in repo
        .branches(Some(git2::BranchType::Remote))
        .map_err(raw_git_error)?
    {
        let (branch, _kind) = branch_result.map_err(map_git_err)?;
        let Some(name) = utf8_branch_name(&branch)
            .map_err(raw_git_error)?
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        if is_remote_head(name) {
            continue;
        }
        let last_commit_sha = branch
            .get()
            .target()
            .map(|oid| oid.to_string())
            .unwrap_or_default();
        let last_commit_time = branch_tip_time(repo, &last_commit_sha);
        out.push(BranchInfo {
            name: name.to_owned(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_helpers::{build_linear_repo, build_merge_repo, init_empty_repo};
    use std::fs;

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn cursor_pages_match_full_graph_without_redecoding_prefix() {
        let (path, repo) = build_merge_repo();
        let expected = commit_log(&repo, 500, None).unwrap();
        let cache = Mutex::new(HistoryCache::default());
        let mut cursor = None;
        let mut actual = Vec::new();
        loop {
            let page = commit_log_page_cached(&repo, 2, None, cursor.as_deref(), &cache).unwrap();
            assert!(page.commits.len() <= 2);
            let decoded = cache
                .lock()
                .unwrap()
                .unfiltered
                .back()
                .unwrap()
                .decoded_len();
            assert_eq!(decoded, page.scanned as usize);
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
    fn search_reuses_cached_snapshot_base_across_filters() {
        let (path, repo) = build_linear_repo(5);
        let cache = Mutex::new(HistoryCache::default());
        let _ = commit_log_page_cached(&repo, 2, None, None, &cache).unwrap();
        let first_base = Arc::clone(&cache.lock().unwrap().unfiltered.back().unwrap().base);

        let filtered = commit_log_page_cached(&repo, 10, Some("commit 3"), None, &cache).unwrap();
        assert_eq!(filtered.commits.len(), 1);
        assert_eq!(filtered.commits[0].message_summary, "commit 3");
        let filtered_base = Arc::clone(&cache.lock().unwrap().filtered.back().unwrap().base);
        assert!(
            Arc::ptr_eq(&first_base, &filtered_base),
            "different filter on unchanged refs must reuse the cached HistoryBase"
        );
        drop(repo);
        cleanup(&path);
    }

    #[test]
    fn filtered_searches_do_not_evict_unfiltered_cursor() {
        let (path, repo) = build_linear_repo(5);
        let cache = Mutex::new(HistoryCache::default());
        let page1 = commit_log_page_cached(&repo, 2, None, None, &cache).unwrap();
        let cursor = page1.next_cursor.as_deref().expect("cursor after page 1");

        // Issue more filtered searches than SNAPSHOT_CACHE_SIZE + FILTERED_CACHE_SIZE.
        for i in 0..(SNAPSHOT_CACHE_SIZE + FILTERED_CACHE_SIZE + 2) {
            let query = format!("query-{i}");
            let _ = commit_log_page_cached(&repo, 10, Some(&query), None, &cache).unwrap();
        }

        let page2 = commit_log_page_cached(&repo, 2, None, Some(cursor), &cache)
            .expect("filtered searches must not evict the unfiltered history cursor");
        assert_eq!(page2.commits.len(), 2);
        drop(repo);
        cleanup(&path);
    }

    #[test]
    fn commit_details_skips_line_stats_for_oversized_blob_and_huge_file_count() {
        use crate::test_helpers::make_commit;
        let (path, repo) = build_linear_repo(1);
        repo.config()
            .unwrap()
            .set_bool("diff.renames", true)
            .unwrap();
        let parent = repo.head().unwrap().target().unwrap();
        let sig = git2::Signature::now("Test", "test@local").unwrap();

        // 1) Oversized single blob (> COMMIT_DETAILS_MAX_FILE_BYTES)
        let big_payload = vec![b'a'; (COMMIT_DETAILS_MAX_FILE_BYTES as usize) + 64];
        let big_blob = repo.blob(&big_payload).unwrap();
        let duplicate = repo
            .blob(b"One of two indistinguishable sources\n")
            .unwrap();
        let big_tree = {
            let mut builder = repo.treebuilder(None).unwrap();
            builder.insert("huge.txt", big_blob, 0o100644).unwrap();
            builder.insert("duplicate-a", duplicate, 0o100644).unwrap();
            builder.insert("duplicate-b", duplicate, 0o100644).unwrap();
            builder.write().unwrap()
        };
        let big_commit = make_commit(&repo, &sig, "add huge file", big_tree, &[parent]);

        let details = commit_details(&repo, &big_commit.to_string()).unwrap();
        let huge = details
            .files
            .iter()
            .find(|f| f.path == "huge.txt")
            .expect("huge.txt listed");
        assert_eq!(huge.kind, FileStatus::Added);
        assert_eq!(huge.line_counts(), None);

        // 2) Commit exceeding the line stat and fuzzy rename limits.
        let small_blob = repo.blob(b"line1\nline2\n").unwrap();
        let count = COMMIT_DETAILS_MAX_RENAME_FILES + 5;
        let many_tree = {
            let mut many_builder = repo.treebuilder(None).unwrap();
            for i in 0..count {
                many_builder
                    .insert(format!("f-{i:04}.txt"), small_blob, 0o100644)
                    .unwrap();
            }
            many_builder
                .insert("moved.txt", big_blob, 0o100644)
                .unwrap();
            many_builder
                .insert("duplicate-c", duplicate, 0o100644)
                .unwrap();
            many_builder.write().unwrap()
        };
        let many_commit = make_commit(&repo, &sig, "add many files", many_tree, &[big_commit]);

        let many_details = commit_details(&repo, &many_commit.to_string()).unwrap();
        assert_eq!(many_details.files.len(), count + 4);
        let moved = many_details
            .files
            .iter()
            .find(|file| file.path == "moved.txt")
            .unwrap();
        assert_eq!(moved.kind, FileStatus::Renamed);
        assert_eq!(moved.old_path.as_deref(), Some("huge.txt"));
        assert_eq!(moved.line_counts(), Some((0, 0)));
        let duplicate_c = many_details
            .files
            .iter()
            .find(|file| file.path == "duplicate-c")
            .unwrap();
        assert_eq!(duplicate_c.kind, FileStatus::Added);
        assert_eq!(duplicate_c.old_path, None);
        assert!(
            many_details
                .files
                .iter()
                .filter(|file| file.path != "moved.txt")
                .all(|file| file.line_counts().is_none()),
            "line stats must be skipped when changed files exceed budget"
        );

        drop(repo);
        cleanup(&path);
    }

    #[test]
    fn commit_details_respects_total_byte_budget() {
        use crate::test_helpers::make_commit;
        let (path, repo) = build_linear_repo(1);
        let parent = repo.head().unwrap().target().unwrap();
        let sig = git2::Signature::now("Test", "test@local").unwrap();

        // Each blob is 400 KiB (< 512 KiB per-file limit), so 12 files (~4.8 MiB)
        // exceed COMMIT_DETAILS_MAX_TOTAL_BYTES (4 MiB): early files receive stats
        // while later files past the cumulative budget are skipped cleanly.
        let mut payload = vec![b'a'; 400 * 1024];
        for i in (63..payload.len()).step_by(64) {
            payload[i] = b'\n';
        }
        let medium_blob = repo.blob(&payload).unwrap();
        let tree = {
            let mut builder = repo.treebuilder(None).unwrap();
            for i in 0..12 {
                builder
                    .insert(format!("m-{i:02}.txt"), medium_blob, 0o100644)
                    .unwrap();
            }
            builder.write().unwrap()
        };
        let commit = make_commit(&repo, &sig, "add 12 medium files", tree, &[parent]);

        let details = commit_details(&repo, &commit.to_string()).unwrap();
        let medium_files: Vec<_> = details
            .files
            .iter()
            .filter(|f| f.path.starts_with("m-"))
            .collect();
        assert_eq!(medium_files.len(), 12);
        let counted = medium_files
            .iter()
            .filter(|f| f.line_counts().is_some())
            .count();
        let skipped = medium_files
            .iter()
            .filter(|f| f.line_counts().is_none())
            .count();
        assert!(
            counted > 0,
            "files within total byte budget should be counted"
        );
        assert!(
            skipped > 0,
            "files exceeding total byte budget should skip line stats"
        );

        drop(repo);
        cleanup(&path);
    }

    #[test]
    fn cursor_is_bound_to_repo_filter_and_refs() {
        let (path, repo) = build_linear_repo(3);
        let (other_path, other) = build_linear_repo(1);
        let cache = Mutex::new(HistoryCache::default());
        let first = commit_log_page_cached(&repo, 1, None, None, &cache).unwrap();
        let cursor = first.next_cursor.as_deref();
        assert!(commit_log_page_cached(&other, 1, None, cursor, &cache).is_err());
        assert!(commit_log_page_cached(&repo, 1, Some("different"), cursor, &cache).is_err());
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        repo.branch("new-ref", &head, false).unwrap();
        assert!(commit_log_page_cached(&repo, 1, None, cursor, &cache).is_err());
        drop(head);
        drop(repo);
        drop(other);
        cleanup(&path);
        cleanup(&other_path);
    }

    #[test]
    fn sparse_search_continues_beyond_old_scan_cap_and_honors_limit() {
        use crate::test_helpers::make_commit;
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
        let cache = Mutex::new(HistoryCache::default());
        let mut cursor = None;
        let mut found = 0;
        let mut saw_empty_page = false;
        let mut previous_scanned = 0;
        loop {
            let page = commit_log_page_cached(&repo, 1, Some("needle"), cursor.as_deref(), &cache)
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
        let cache = Mutex::new(HistoryCache::default());
        let page = commit_log_page_cached(&empty, 10, None, None, &cache).unwrap();
        assert_eq!(page.scanned, 0);
        assert!(!page.has_more);
        let old = commit_log_page_cached(&repo, 1, None, None, &cache).unwrap();
        for _ in 0..SNAPSHOT_CACHE_SIZE {
            commit_log_page_cached(&repo, 1, None, None, &cache).unwrap();
        }
        assert_eq!(cache.lock().unwrap().unfiltered.len(), SNAPSHOT_CACHE_SIZE);
        assert!(
            commit_log_page_cached(&repo, 1, None, old.next_cursor.as_deref(), &cache).is_err()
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
