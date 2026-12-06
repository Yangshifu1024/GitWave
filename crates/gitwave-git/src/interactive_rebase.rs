//! UI-driven interactive rebase (no `git rebase -i`).
//!
//! Todo actions: pick / reword / edit / squash / fixup / drop.

use std::fs;
use std::path::PathBuf;

use git2::{Oid, Repository, ResetType};

use crate::git2_adapter::{commit_signature, map_git_err, raw_git_error};
use crate::worktree_guard::{GitFileLock, classify_dirty, ensure_clean};
use gitwave_domain::error::{AppError, Result};
use gitwave_domain::error_codes as codes;

mod replay;
pub use replay::{CalculatedReplay, RebaseReplay, calculate_replay, resume_replay};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractiveRebaseAction {
    Pick,
    Reword,
    Edit,
    Squash,
    Fixup,
    Drop,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct InteractiveRebaseTodo {
    pub oid: String,
    pub summary: String,
    pub action: InteractiveRebaseAction,
    /// Override message for `reword` (and optional squash combined message).
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractiveRebaseKind {
    Clean,
    AlreadyUpToDate,
    Conflicts,
    /// Stopped after an `edit` action; call continue to finish remaining todos.
    PausedForEdit,
    /// A replay conflict occurred and the branch was automatically rolled
    /// back to its pre-execute tip: no real conflicts exist on disk, there
    /// is nothing to resolve and nothing to continue.
    AutoAborted,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct InteractiveRebaseResult {
    pub kind: InteractiveRebaseKind,
    pub conflicts: Vec<String>,
    pub new_head: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PauseState {
    pub upstream: String,
    pub remaining: Vec<InteractiveRebaseTodo>,
    /// Branch tip before `execute` moved it — abort/conflict restore target.
    /// `#[serde(default)]` keeps pre-existing pause files readable.
    #[serde(default)]
    pub original_head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    binding: Option<PauseBinding>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct PauseBinding {
    branch_chain: Vec<String>,
    head: String,
    #[serde(default)]
    completed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_head: Option<String>,
}

impl PauseState {
    pub fn completed(&self) -> bool {
        self.binding
            .as_ref()
            .is_some_and(|binding| binding.completed)
    }
}

pub fn pause_path(repo: &Repository) -> PathBuf {
    repo.path().join("gitwave-interactive-rebase.json")
}

fn lock_pause(repo: &Repository) -> Result<GitFileLock> {
    GitFileLock::acquire(&pause_path(repo)).map_err(|error| {
        AppError::unknown_with(
            codes::git::WRITE_PAUSE,
            format!("lock pause: {error}"),
            &[("error", error.to_string())],
        )
    })
}

pub fn prepare_pause_contents(
    upstream: &str,
    remaining: Vec<InteractiveRebaseTodo>,
    original: Option<Oid>,
    paused: Oid,
    branch_chain: &[String],
    completed: bool,
    previous: Oid,
) -> Result<Vec<u8>> {
    serialize_pause(&PauseState {
        upstream: upstream.to_owned(),
        remaining,
        original_head: original.map(|oid| oid.to_string()),
        binding: Some(PauseBinding {
            branch_chain: branch_chain.to_vec(),
            head: paused.to_string(),
            completed,
            previous_head: Some(previous.to_string()),
        }),
    })
}

pub fn parse_pause_contents(bytes: &[u8]) -> Result<PauseState> {
    serde_json::from_slice(bytes).map_err(|e| {
        AppError::unknown_with(
            codes::git::PARSE_PAUSE,
            format!("parse pause state: {e}"),
            &[("error", e.to_string())],
        )
    })
}

fn serialize_pause(state: &PauseState) -> Result<Vec<u8>> {
    serde_json::to_vec_pretty(state).map_err(|e| {
        AppError::unknown_with(
            codes::git::SERIALIZE_PAUSE,
            format!("serialize pause: {e}"),
            &[("error", e.to_string())],
        )
    })
}

fn write_pause(repo: &Repository, state: &PauseState) -> Result<()> {
    let json = serialize_pause(state)?;
    fs::write(pause_path(repo), json).map_err(|e| {
        AppError::unknown_with(
            codes::git::WRITE_PAUSE,
            format!("write pause: {e}"),
            &[("error", e.to_string())],
        )
    })?;
    Ok(())
}

/// Best-effort restore after a failed replay: put the branch back where
/// `execute` found it and drop the pause file, so a conflict never leaves a
/// half-rebased branch behind.
///
/// Restore failures are logged, not swallowed: the caller turns this into
/// `AutoAborted`, so a silent half-rollback here would lie about the repo
/// being back in its original state.
fn restore_original(repo: &Repository, original: Option<Oid>) {
    if let Some(orig) = original {
        if let Ok(obj) = repo.find_object(orig, None)
            && let Err(e) = repo.reset(&obj, ResetType::Hard, None)
        {
            tracing::warn!(error = %e, "rollback reset failed during rebase restore");
        }
        if let Err(e) = repo.cleanup_state() {
            tracing::warn!(error = %e, "cleanup_state failed during rebase restore");
        }
    }
    if let Err(e) = fs::remove_file(pause_path(repo))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = %e, "pause file removal failed during rebase restore");
    }
}

/// Fold the current index into HEAD, keeping message and parents
/// (≡ `git commit --amend --no-edit` of staged changes). Used by `continue`
/// so Edit-pause modifications land in the paused commit instead of being
/// silently mixed into the replayed todos.
fn amend_head_with_index(repo: &Repository) -> Result<()> {
    let head = repo
        .head()
        .map_err(map_git_err)?
        .peel_to_commit()
        .map_err(map_git_err)?;
    let mut index = repo.index().map_err(map_git_err)?;
    let tree_oid = index.write_tree().map_err(map_git_err)?;
    let tree = repo.find_tree(tree_oid).map_err(map_git_err)?;
    let author = head.author();
    let committer = commit_signature(repo)?;
    head.amend(
        Some("HEAD"),
        Some(&author),
        Some(&committer),
        None,
        None,
        Some(&tree),
    )
    .map_err(map_git_err)?;
    Ok(())
}

fn resolve_upstream(repo: &Repository, upstream: &str) -> Result<Oid> {
    let obj = repo.revparse_single(upstream).map_err(map_git_err)?;
    Ok(obj
        .peel(git2::ObjectType::Commit)
        .map_err(map_git_err)?
        .id())
}

/// Commits reachable from HEAD but not from `upstream`, oldest-first.
pub fn plan_interactive_rebase(
    repo: &Repository,
    upstream: &str,
) -> Result<Vec<InteractiveRebaseTodo>> {
    let our_oid = repo
        .head()
        .map_err(map_git_err)?
        .target()
        .ok_or_else(|| AppError::protocol(codes::git::HEAD_UNBORN, "HEAD is unborn"))?;
    let upstream_oid = resolve_upstream(repo, upstream)?;
    plan_between(repo, our_oid, upstream_oid)
}

pub fn plan_between(
    repo: &Repository,
    our_oid: Oid,
    upstream_oid: Oid,
) -> Result<Vec<InteractiveRebaseTodo>> {
    if our_oid == upstream_oid {
        return Ok(Vec::new());
    }

    let mut walk = repo.revwalk().map_err(map_git_err)?;
    walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::REVERSE)
        .map_err(map_git_err)?;
    walk.push(our_oid).map_err(map_git_err)?;
    walk.hide(upstream_oid).map_err(map_git_err)?;

    let mut todos = Vec::new();
    for oid_res in walk {
        let oid = oid_res.map_err(map_git_err)?;
        let commit = repo.find_commit(oid).map_err(map_git_err)?;
        let summary = commit
            .summary()
            .ok()
            .flatten()
            .unwrap_or("(no message)")
            .to_string();
        todos.push(InteractiveRebaseTodo {
            oid: oid.to_string(),
            summary,
            action: InteractiveRebaseAction::Pick,
            message: None,
        });
    }
    Ok(todos)
}

fn collect_index_conflicts(index: &git2::Index) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for c in index.conflicts().map_err(map_git_err)? {
        let ic = c.map_err(map_git_err)?;
        if let Some(e) = ic.our.or(ic.their).or(ic.ancestor) {
            out.push(String::from_utf8_lossy(&e.path).into_owned());
        }
    }
    Ok(out)
}

fn abort_cherry_pick_state(repo: &Repository) {
    let _ = repo.cleanup_state();
}

fn cherry_pick_onto_head(repo: &Repository, commit_oid: Oid) -> Result<()> {
    let commit = repo.find_commit(commit_oid).map_err(map_git_err)?;
    let mut opts = git2::CherrypickOptions::new();
    repo.cherrypick(&commit, Some(&mut opts))
        .map_err(map_git_err)?;
    let conflicts = collect_index_conflicts(&repo.index().map_err(map_git_err)?)?;
    if !conflicts.is_empty() {
        abort_cherry_pick_state(repo);
        return Err(replay_conflict(commit_oid, &conflicts));
    }
    Ok(())
}

fn replay_conflict(oid: Oid, paths: &[String]) -> AppError {
    let oid = oid.to_string()[..7].to_owned();
    let paths = paths.join(", ");
    AppError::protocol_with(
        codes::git::APPLY_CONFLICT,
        format!("conflict while applying {oid}: {paths}"),
        &[("commit", oid), ("conflicts", paths)],
    )
}

fn commit_index(repo: &Repository, parents: &[&git2::Commit], message: &str) -> Result<Oid> {
    let mut index = repo.index().map_err(map_git_err)?;
    let tree_oid = index.write_tree().map_err(map_git_err)?;
    let tree = repo.find_tree(tree_oid).map_err(map_git_err)?;
    let sig = commit_signature(repo)?;
    let oid = repo
        .commit(Some("HEAD"), &sig, &sig, message, &tree, parents)
        .map_err(map_git_err)?;
    abort_cherry_pick_state(repo);
    Ok(oid)
}

fn message_for(todo: &InteractiveRebaseTodo, commit: &git2::Commit<'_>) -> String {
    if let Some(ref m) = todo.message
        && !m.trim().is_empty()
    {
        return m.clone();
    }
    commit.message().unwrap_or("").to_string()
}

fn combined_message(
    todo: &InteractiveRebaseTodo,
    head: &git2::Commit<'_>,
    commit: &git2::Commit<'_>,
) -> String {
    let previous = head.message().unwrap_or("");
    if todo.action == InteractiveRebaseAction::Fixup {
        previous.to_owned()
    } else if let Some(message) = &todo.message {
        message.clone()
    } else {
        format!(
            "{}\n\n{}",
            previous.trim_end(),
            commit.message().unwrap_or("").trim_end()
        )
    }
}

fn validate_first_action(first: Option<&InteractiveRebaseTodo>) -> Result<()> {
    if first.is_some_and(|todo| {
        matches!(
            todo.action,
            InteractiveRebaseAction::Squash | InteractiveRebaseAction::Fixup
        )
    }) {
        return Err(AppError::protocol(
            codes::git::SQUASH_FIRST_COMMIT,
            "cannot squash/fixup the first commit in the todo list",
        ));
    }
    Ok(())
}

/// Reset HEAD to `upstream` and replay `todos` in order.
///
/// Refuses a dirty worktree before the first reset (both paths below move
/// HEAD with `ResetType::Hard`, which would silently discard uncommitted
/// edits). The pre-execute tip is persisted in the pause file so abort — or
/// a mid-replay conflict — can put the branch back.
pub fn execute_interactive_rebase(
    repo: &Repository,
    upstream: &str,
    todos: &[InteractiveRebaseTodo],
) -> Result<InteractiveRebaseResult> {
    let _pause = lock_pause(repo)?;
    if interactive_rebase_paused(repo) {
        return Err(AppError::protocol(
            codes::git::IREBASE_BLOCKED,
            "Finish the current Git operation before rebasing.",
        ));
    }
    let upstream_oid = resolve_upstream(repo, upstream)?;
    ensure_clean(repo)?;
    let original = repo
        .head()
        .map_err(map_git_err)?
        .target()
        .ok_or_else(|| AppError::protocol(codes::git::HEAD_UNBORN, "HEAD is unborn"))?;
    let active: Vec<&InteractiveRebaseTodo> = todos
        .iter()
        .filter(|t| t.action != InteractiveRebaseAction::Drop)
        .collect();
    // Validate before anything destructive: the replay-time check would fire
    // only after the branch was already reset onto upstream.
    validate_first_action(active.first().copied())?;
    if active.is_empty() {
        // All dropped → move HEAD to upstream.
        let obj = repo.find_object(upstream_oid, None).map_err(map_git_err)?;
        repo.reset(&obj, ResetType::Hard, None)
            .map_err(map_git_err)?;
        let _ = fs::remove_file(pause_path(repo));
        return Ok(InteractiveRebaseResult {
            kind: InteractiveRebaseKind::Clean,
            conflicts: Vec::new(),
            new_head: Some(upstream_oid.to_string()),
        });
    }

    // Persist the pause BEFORE the destructive reset so abort (and crash
    // recovery) can restore the pre-execute tip. The Edit arm below rewrites
    // it with the updated `remaining`.
    let remaining: Vec<InteractiveRebaseTodo> = active.iter().map(|t| (*t).clone()).collect();
    write_pause(
        repo,
        &PauseState {
            upstream: upstream.to_string(),
            remaining,
            original_head: Some(original.to_string()),
            binding: None,
        },
    )?;

    // Hard reset to upstream base, then cherry-pick each todo.
    let obj = repo.find_object(upstream_oid, None).map_err(map_git_err)?;
    repo.reset(&obj, ResetType::Hard, None)
        .map_err(map_git_err)?;

    replay_todos(repo, upstream, &active, Some(original), None)
}

fn replay_todos(
    repo: &Repository,
    upstream: &str,
    todos: &[&InteractiveRebaseTodo],
    original: Option<Oid>,
    binding: Option<&PauseBinding>,
) -> Result<InteractiveRebaseResult> {
    let mut i = 0;
    while i < todos.len() {
        let todo = todos[i];
        let oid = Oid::from_str(&todo.oid).map_err(|e| {
            AppError::protocol_with(
                codes::git::BAD_OID,
                format!("bad oid {}: {e}", todo.oid),
                &[("oid", todo.oid.clone()), ("error", e.to_string())],
            )
        })?;
        let commit = repo.find_commit(oid).map_err(map_git_err)?;

        match todo.action {
            InteractiveRebaseAction::Drop => {
                i += 1;
            }
            InteractiveRebaseAction::Pick | InteractiveRebaseAction::Reword => {
                if let Err(e) = cherry_pick_onto_head(repo, oid) {
                    restore_original(repo, original);
                    return auto_aborted_from_err(e);
                }
                let head = repo
                    .head()
                    .map_err(map_git_err)?
                    .peel_to_commit()
                    .map_err(map_git_err)?;
                let msg = message_for(todo, &commit);
                let new_oid = commit_index(repo, &[&head], &msg)?;
                let _ = new_oid;
                i += 1;
            }
            InteractiveRebaseAction::Edit => {
                if let Err(e) = cherry_pick_onto_head(repo, oid) {
                    restore_original(repo, original);
                    return auto_aborted_from_err(e);
                }
                let head = repo
                    .head()
                    .map_err(map_git_err)?
                    .peel_to_commit()
                    .map_err(map_git_err)?;
                let msg = message_for(todo, &commit);
                let new_oid = commit_index(repo, &[&head], &msg)?;
                let remaining: Vec<InteractiveRebaseTodo> =
                    todos[i + 1..].iter().map(|t| (*t).clone()).collect();
                // Always (re)write, even when `remaining` is empty: `execute`
                // pre-wrote a pause covering all todos, and leaving it behind
                // would let Continue replay already-landed commits. An empty
                // `remaining` still pauses (user may amend), and Continue
                // finishes it as a no-op replay.
                write_pause(
                    repo,
                    &PauseState {
                        upstream: upstream.to_string(),
                        remaining,
                        original_head: original.map(|o| o.to_string()),
                        binding: binding.map(|binding| PauseBinding {
                            branch_chain: binding.branch_chain.clone(),
                            head: new_oid.to_string(),
                            completed: false,
                            previous_head: None,
                        }),
                    },
                )?;
                return Ok(InteractiveRebaseResult {
                    kind: InteractiveRebaseKind::PausedForEdit,
                    conflicts: Vec::new(),
                    new_head: Some(new_oid.to_string()),
                });
            }
            InteractiveRebaseAction::Squash | InteractiveRebaseAction::Fixup => {
                // Squash/fixup into the previous commit: must not be first.
                if i == 0 {
                    return Err(AppError::protocol(
                        codes::git::SQUASH_FIRST_COMMIT,
                        "cannot squash/fixup the first commit in the todo list",
                    ));
                }
                if let Err(e) = cherry_pick_onto_head(repo, oid) {
                    restore_original(repo, original);
                    return auto_aborted_from_err(e);
                }
                // Amend HEAD: same parents as HEAD, new tree from index, maybe combined msg.
                let head = repo
                    .head()
                    .map_err(map_git_err)?
                    .peel_to_commit()
                    .map_err(map_git_err)?;
                let parents: Vec<git2::Commit> = head.parents().collect();
                let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
                let mut index = repo.index().map_err(map_git_err)?;
                let tree_oid = index.write_tree().map_err(map_git_err)?;
                let tree = repo.find_tree(tree_oid).map_err(map_git_err)?;
                let sig = commit_signature(repo)?;
                let msg = combined_message(todo, &head, &commit);
                // Detach and replace HEAD commit.
                repo.commit(Some("HEAD"), &sig, &sig, &msg, &tree, &parent_refs)
                    .map_err(map_git_err)?;
                abort_cherry_pick_state(repo);
                i += 1;
            }
        }
    }

    let new_head = repo
        .head()
        .ok()
        .and_then(|h| h.target())
        .map(|o| o.to_string());
    if let Err(e) = fs::remove_file(pause_path(repo)) {
        // A surviving pause file would let Continue replay the very commits
        // this Clean result already landed — the failure must surface.
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err(AppError::unknown_with(
                codes::git::CLEANUP_PAUSE,
                format!("remove pause file: {e}"),
                &[("error", e.to_string())],
            ));
        }
    }
    Ok(InteractiveRebaseResult {
        kind: InteractiveRebaseKind::Clean,
        conflicts: Vec::new(),
        new_head,
    })
}

/// A replay conflict auto-rolled the branch back to its pre-execute tip:
/// surface as `AutoAborted` (not `Conflicts`) so the UI never asks the user
/// to resolve conflicts that do not exist on disk.
fn auto_aborted_from_err(e: AppError) -> Result<InteractiveRebaseResult> {
    Ok(InteractiveRebaseResult {
        kind: InteractiveRebaseKind::AutoAborted,
        conflicts: vec![replay_error_message(&e)],
        new_head: None,
    })
}

fn replay_error_message(error: &AppError) -> String {
    match error {
        AppError::Protocol { message, .. } | AppError::Unknown { message, .. } => message.clone(),
        other => format!("{other:?}"),
    }
}

pub fn verify_pause_binding(
    repo: &Repository,
    state: &PauseState,
    allow_original: bool,
) -> Result<()> {
    let Some(binding) = &state.binding else {
        return Ok(());
    };
    let changed = || {
        AppError::version_conflict(
            codes::git::IREBASE_TARGET_CHANGED,
            "The branch or commit from the interactive rebase pause changed.",
        )
    };
    let mut reference = repo.find_reference("HEAD").map_err(|_| changed())?;
    for name in &binding.branch_chain {
        if reference.symbolic_target_bytes() != Some(name.as_bytes()) {
            return Err(changed());
        }
        reference = repo.find_reference(name).map_err(|_| changed())?;
    }
    let expected = binding.head.parse::<Oid>().map_err(|_| changed())?;
    let original = state
        .original_head
        .as_deref()
        .and_then(|oid| oid.parse::<Oid>().ok());
    let current = reference.target().ok_or_else(changed)?;
    if current == expected {
        return Ok(());
    }
    let previous = binding
        .previous_head
        .as_deref()
        .and_then(|oid| oid.parse::<Oid>().ok());
    if previous == Some(current) || original == Some(current) {
        return if allow_original {
            Ok(())
        } else {
            Err(AppError::protocol(
                codes::git::IREBASE_PAUSE_INCOMPLETE,
                "This rebase pause did not finish. Discard the pause to restore the original branch.",
            ))
        };
    }
    Err(changed())
}

pub fn continue_interactive_rebase(repo: &Repository) -> Result<InteractiveRebaseResult> {
    let _pause = lock_pause(repo)?;
    let path = pause_path(repo);
    let raw = fs::read_to_string(&path).map_err(|_| {
        AppError::protocol(
            codes::git::NOT_PAUSED,
            "no interactive rebase paused for edit",
        )
    })?;
    let state = parse_pause_contents(raw.as_bytes())?;
    verify_pause_binding(repo, &state, false)?;
    if state.completed() {
        fs::remove_file(path).map_err(|error| {
            AppError::unknown_with(
                codes::git::CLEANUP_PAUSE,
                error.to_string(),
                &[("error", error.to_string())],
            )
        })?;
        return Ok(InteractiveRebaseResult {
            kind: InteractiveRebaseKind::Clean,
            conflicts: Vec::new(),
            new_head: Some(
                repo.head()
                    .and_then(|head| head.peel_to_commit())
                    .map_err(raw_git_error)?
                    .id()
                    .to_string(),
            ),
        });
    }
    // The Edit pause is where the user amends: staged changes fold into the
    // paused commit (≡ `git commit --amend`), while unstaged/untracked
    // changes would be silently mixed into the replay — refuse those.
    let (staged, unstaged, untracked) = classify_dirty(repo)?;
    if unstaged || untracked {
        return Err(AppError::protocol(
            codes::git::DIRTY_WORKTREE,
            "working copy has unstaged or untracked changes — stage them in Working Copy or stash first (staged changes are amended into the paused commit on continue)",
        ));
    }
    if staged {
        amend_head_with_index(repo)?;
    }
    let original = state
        .original_head
        .as_deref()
        .and_then(|s| Oid::from_str(s).ok());
    let refs: Vec<&InteractiveRebaseTodo> = state.remaining.iter().collect();
    replay_todos(
        repo,
        &state.upstream,
        &refs,
        original,
        state.binding.as_ref(),
    )
}

pub fn abort_interactive_rebase_pause(repo: &Repository) -> Result<()> {
    let _pause = lock_pause(repo)?;
    let path = pause_path(repo);
    // A true abort: put the branch back where `execute` found it instead of
    // leaving the already-replayed commits behind. Pause files written
    // before `original_head` existed fall back to the old drop-only path.
    if let Ok(raw) = fs::read_to_string(&path)
        && let Ok(state) = serde_json::from_str::<PauseState>(&raw)
    {
        verify_pause_binding(repo, &state, !state.completed())?;
        if state.completed() {
            return fs::remove_file(path).map_err(|error| {
                AppError::unknown_with(
                    codes::git::CLEANUP_PAUSE,
                    error.to_string(),
                    &[("error", error.to_string())],
                )
            });
        }
        if let Some(orig) = state
            .original_head
            .as_deref()
            .and_then(|s| Oid::from_str(s).ok())
        {
            if let Ok(obj) = repo.find_object(orig, None) {
                repo.reset(&obj, ResetType::Hard, None)
                    .map_err(map_git_err)?;
            }
            let _ = repo.cleanup_state();
        }
        if state.binding.is_some() {
            return fs::remove_file(path).map_err(|error| {
                AppError::unknown_with(
                    codes::git::CLEANUP_PAUSE,
                    format!("remove pause file: {error}"),
                    &[("error", error.to_string())],
                )
            });
        }
    }
    let _ = fs::remove_file(path);
    Ok(())
}

pub fn interactive_rebase_paused(repo: &Repository) -> bool {
    pause_path(repo).exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_helpers::{build_linear_repo, make_commit, write_and_stage};
    use std::fs;

    fn replay_objects(
        repo: &Repository,
        starting_tip: Oid,
        todos: &[InteractiveRebaseTodo],
    ) -> Result<RebaseReplay> {
        let candidate = calculate_replay(repo, starting_tip, todos)?;
        candidate.verify_attributes()?;
        Ok(candidate.outcome)
    }

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }

    /// linear(3) with `base` at HEAD~2; returns (path, repo, pre-tip).
    fn edit_pause_setup() -> (std::path::PathBuf, Repository, Oid) {
        let (path, repo) = build_linear_repo(3);
        let tip = repo.head().unwrap().peel_to_commit().unwrap().id();
        let first = repo.revparse_single("HEAD~2").unwrap().id();
        repo.branch("base", &repo.find_commit(first).unwrap(), false)
            .unwrap();
        let mut todos = plan_interactive_rebase(&repo, "base").unwrap();
        assert_eq!(todos.len(), 2);
        todos[0].action = InteractiveRebaseAction::Edit;
        let res = execute_interactive_rebase(&repo, "base", &todos).unwrap();
        assert_eq!(res.kind, InteractiveRebaseKind::PausedForEdit);
        assert!(pause_path(&repo).exists());
        (path, repo, tip)
    }

    #[test]
    fn calculated_replay_matches_legacy_commit_results_without_changing_checkout() {
        use InteractiveRebaseAction::{Drop, Edit, Fixup, Pick, Reword, Squash};

        let (path, repo) = build_linear_repo(6);
        let original = repo.head().unwrap().target().unwrap();
        repo.reset(
            &repo.find_object(original, None).unwrap(),
            ResetType::Hard,
            None,
        )
        .unwrap();
        let base = repo.revparse_single("HEAD~5").unwrap().id();
        repo.branch("base", &repo.find_commit(base).unwrap(), false)
            .unwrap();
        let mut todos = plan_interactive_rebase(&repo, "base").unwrap();
        todos.swap(0, 1);
        for (todo, action) in todos.iter_mut().zip([Pick, Reword, Squash, Fixup, Drop]) {
            todo.action = action;
        }
        todos[1].message = Some("reworded".into());
        let metadata = [
            "HEAD",
            "index",
            "config",
            "logs/HEAD",
            "logs/refs/heads/main",
        ];
        let snapshot = || metadata.map(|name| fs::read(repo.path().join(name)).unwrap());
        let before = snapshot();

        let RebaseReplay::Complete { tip } = replay_objects(&repo, base, &todos).unwrap() else {
            panic!("calculation did not finish");
        };
        let complete = repo.find_commit(tip).unwrap();
        assert_eq!(complete.message().unwrap(), "reworded\n\ncommit 3");
        assert!(
            complete
                .tree()
                .unwrap()
                .get_path(std::path::Path::new("file5.txt"))
                .is_err()
        );

        let mut edited = todos.clone();
        edited[0].action = Edit;
        let RebaseReplay::Paused { tip, remaining } = replay_objects(&repo, base, &edited).unwrap()
        else {
            panic!("calculation did not stop at Edit");
        };
        let paused = repo.find_commit(tip).unwrap();
        let first = complete.parent(0).unwrap();
        assert_eq!(paused.tree_id(), first.tree_id());
        assert_eq!(paused.message(), first.message());
        assert_eq!(paused.parent_id(0).unwrap(), base);
        assert_eq!(
            remaining.iter().map(|todo| &todo.oid).collect::<Vec<_>>(),
            todos[1..4].iter().map(|todo| &todo.oid).collect::<Vec<_>>()
        );
        assert_eq!(snapshot(), before);
        assert_eq!(repo.head().unwrap().target(), Some(original));
        assert_eq!(fs::read(path.join("file5.txt")).unwrap(), b"v5\n");
        assert!(!interactive_rebase_paused(&repo));

        let mut pick_order = todos.clone();
        // The legacy executor cannot move HEAD to an amended commit using
        // commit(Some("HEAD")); compare its supported write path separately.
        pick_order[2].action = Pick;
        pick_order[3].action = Pick;
        let RebaseReplay::Complete { tip } = replay_objects(&repo, base, &pick_order).unwrap()
        else {
            panic!("pick sequence did not finish");
        };
        let calculated = repo.find_commit(tip).unwrap();
        let legacy = execute_interactive_rebase(&repo, "base", &pick_order).unwrap();
        assert_eq!(legacy.kind, InteractiveRebaseKind::Clean);
        let actual = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(calculated.tree_id(), actual.tree_id());
        assert_eq!(complete.tree_id(), actual.tree_id());
        let history = |mut commit: git2::Commit<'_>| {
            let mut history = Vec::new();
            while commit.id() != base {
                history.push((commit.message().unwrap().to_owned(), commit.tree_id()));
                commit = commit.parent(0).unwrap();
            }
            history
        };
        assert_eq!(calculated.author().name(), actual.author().name());
        assert_eq!(calculated.committer().email(), actual.committer().email());
        assert_eq!(history(calculated), history(actual));
        drop((complete, paused, first));
        drop(repo);
        cleanup(&path);
    }

    #[test]
    fn calculated_replay_reads_merge_attributes_from_the_candidate_parent() {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Rules {
            Upstream,
            FoldedUpstream,
            Topic,
            Ignored,
        }
        for (rules, name) in [
            (Rules::Upstream, "file0.txt"),
            (Rules::FoldedUpstream, "file0.txt"),
            (Rules::Topic, "file0.txt"),
            (Rules::Ignored, "file0.txt"),
            (Rules::Ignored, "nested/file0.txt"),
        ] {
            let (path, repo) = build_linear_repo(1);
            if rules == Rules::FoldedUpstream {
                if !path.join(".GIT").is_dir() {
                    // The tree lookup is also covered on case-sensitive volumes.
                    drop(repo);
                    cleanup(&path);
                    continue;
                }
                repo.config()
                    .unwrap()
                    .set_bool("core.ignorecase", false)
                    .unwrap();
            }
            let signature = repo.signature().unwrap();
            let root = repo.refname_to_id("HEAD").unwrap();
            let tree = write_and_stage(&repo, name, "base\n");
            let base = make_commit(&repo, &signature, "base", tree, &[root]);
            repo.reset(
                &repo.find_object(base, None).unwrap(),
                ResetType::Hard,
                None,
            )
            .unwrap();
            let attributes = "[attr]rebase-union merge=union\nfile0.txt rebase-union\n";
            repo.branch("upstream", &repo.find_commit(base).unwrap(), false)
                .unwrap();
            let mut upstream = base;
            for (branch, text, uses_union) in [
                (
                    "refs/heads/upstream",
                    "upstream\n",
                    rules == Rules::Upstream,
                ),
                ("refs/heads/main", "topic\n", rules == Rules::Topic),
            ] {
                repo.set_head(branch).unwrap();
                repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
                    .unwrap();
                let mut tree = write_and_stage(&repo, name, text);
                if uses_union {
                    tree = write_and_stage(&repo, ".gitattributes", attributes);
                }
                if branch == "refs/heads/upstream" && rules == Rules::FoldedUpstream {
                    tree = write_and_stage(&repo, ".GITATTRIBUTES", "file0.txt merge=union\n");
                }
                let tip = make_commit(&repo, &signature, text.trim_end(), tree, &[base]);
                repo.reset(&repo.find_object(tip, None).unwrap(), ResetType::Hard, None)
                    .unwrap();
                if branch == "refs/heads/upstream" {
                    upstream = tip;
                }
            }
            if rules == Rules::Ignored {
                let directory = std::path::Path::new(name).parent().unwrap();
                let rule_file = directory.join(".gitattributes");
                let info = repo.path().join("info");
                fs::create_dir_all(&info).unwrap();
                fs::write(info.join("exclude"), ".gitattributes\n").unwrap();
                fs::write(path.join(&rule_file), "file0.txt merge=union\n").unwrap();
                assert!(repo.is_path_ignored(rule_file).unwrap());
            }

            let todos = plan_interactive_rebase(&repo, "upstream").unwrap();
            let original = repo.refname_to_id("HEAD").unwrap();
            let replay = replay_objects(&repo, upstream, &todos).unwrap();
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
            assert_eq!(fs::read(path.join(name)).unwrap(), b"topic\n");
            let legacy = execute_interactive_rebase(&repo, "upstream", &todos).unwrap();
            match (rules != Rules::Topic, replay) {
                (true, RebaseReplay::Complete { tip }) => {
                    assert_eq!(legacy.kind, InteractiveRebaseKind::Clean);
                    let expected_tree = repo.find_commit(tip).unwrap().tree_id();
                    assert_eq!(
                        repo.head().unwrap().peel_to_commit().unwrap().tree_id(),
                        expected_tree
                    );
                    let merged = fs::read_to_string(path.join(name)).unwrap();
                    assert!(merged.contains("upstream\n") && merged.contains("topic\n"));
                }
                (false, RebaseReplay::AutoAborted { reason }) => {
                    assert_eq!(legacy.kind, InteractiveRebaseKind::AutoAborted);
                    assert_eq!(legacy.conflicts, [reason]);
                }
                (_, replay) => panic!("unexpected calculation: {replay:?}"),
            }
            drop(repo);
            cleanup(&path);
        }
    }

    #[test]
    fn attr_macros_survive_repeated_gitattributes_eviction_and_reload() {
        use git2::{AttrCheckFlags, ResetType};
        use std::path::Path;

        let (path, repo) = build_linear_repo(1);
        let signature = repo.signature().unwrap();
        let without_attrs = repo.refname_to_id("HEAD").unwrap();
        let tree = write_and_stage(
            &repo,
            ".gitattributes",
            "[attr]rebase-union merge=union custom-driver=keep\n\
             [attr]rebase-binary -diff\n\
             [attr]rebase-nested rebase-union rebase-binary extra=ok\n\
             file0.txt rebase-nested\n",
        );
        let with_attrs = make_commit(
            &repo,
            &signature,
            "add macro gitattributes",
            tree,
            &[without_attrs],
        );

        let with_obj = repo.find_object(with_attrs, None).unwrap();
        let without_obj = repo.find_object(without_attrs, None).unwrap();

        for round in 0..32 {
            repo.reset(&with_obj, ResetType::Hard, None).unwrap();
            assert_eq!(
                repo.get_attr(
                    Path::new("file0.txt"),
                    "merge",
                    AttrCheckFlags::FILE_THEN_INDEX
                )
                .unwrap(),
                Some("union")
            );
            assert_eq!(
                repo.get_attr(
                    Path::new("file0.txt"),
                    "custom-driver",
                    AttrCheckFlags::FILE_THEN_INDEX
                )
                .unwrap(),
                Some("keep")
            );
            assert_eq!(
                repo.get_attr(
                    Path::new("file0.txt"),
                    "extra",
                    AttrCheckFlags::FILE_THEN_INDEX
                )
                .unwrap(),
                Some("ok")
            );
            assert_eq!(
                git2::AttrValue::from_string(
                    repo.get_attr(
                        Path::new("file0.txt"),
                        "diff",
                        AttrCheckFlags::FILE_THEN_INDEX
                    )
                    .unwrap()
                ),
                git2::AttrValue::False
            );

            repo.reset(&without_obj, ResetType::Hard, None).unwrap();
            assert_eq!(
                repo.get_attr(
                    Path::new("file0.txt"),
                    "merge",
                    AttrCheckFlags::FILE_THEN_INDEX
                )
                .unwrap(),
                None
            );

            // Churn 4 KiB heap blocks between evicting `.gitattributes` and reloading it
            // so a dangling `git_attr_file->pool` pointer in `attrcache->macros` fails fast.
            let churn: Vec<Vec<u8>> = (0..8).map(|i| vec![(round + i) as u8; 4096]).collect();
            std::hint::black_box(churn);
        }

        drop(with_obj);
        drop(without_obj);
        drop(repo);
        cleanup(&path);
    }

    #[test]
    fn calculated_replay_does_not_restore_an_ignored_attributes_file_after_checkout_overwrites_it()
    {
        use git2::build::CheckoutBuilder;
        use std::path::Path;

        let (path, repo) = build_linear_repo(1);
        let signature = repo.signature().unwrap();
        let root = repo.refname_to_id("HEAD").unwrap();
        let tree = write_and_stage(&repo, ".gitattributes", "# tracked rules\n");
        let common = make_commit(&repo, &signature, "add tracked attributes", tree, &[root]);
        repo.branch("upstream", &repo.find_commit(common).unwrap(), false)
            .unwrap();
        repo.set_head("refs/heads/upstream").unwrap();
        let tree = write_and_stage(&repo, "file0.txt", "upstream\n");
        let upstream = make_commit(&repo, &signature, "upstream edit", tree, &[common]);
        repo.set_head("refs/heads/main").unwrap();
        repo.checkout_head(Some(CheckoutBuilder::new().force()))
            .unwrap();
        fs::remove_file(path.join(".gitattributes")).unwrap();
        let mut index = repo.index().unwrap();
        index.remove_path(Path::new(".gitattributes")).unwrap();
        index.write().unwrap();
        let tree = index.write_tree().unwrap();
        let removed = make_commit(&repo, &signature, "remove tracked rules", tree, &[common]);
        let tree = write_and_stage(&repo, "file0.txt", "topic\n");
        let topic = make_commit(&repo, &signature, "topic edit", tree, &[removed]);
        repo.reset(
            &repo.find_object(topic, None).unwrap(),
            ResetType::Hard,
            None,
        )
        .unwrap();
        let info = repo.path().join("info");
        fs::create_dir_all(&info).unwrap();
        fs::write(info.join("exclude"), ".gitattributes\n").unwrap();
        fs::write(path.join(".gitattributes"), "file0.txt merge=union\n").unwrap();

        let todos = plan_interactive_rebase(&repo, "upstream").unwrap();
        let RebaseReplay::AutoAborted { reason } = replay_objects(&repo, upstream, &todos).unwrap()
        else {
            panic!("the tracked attributes must overwrite the ignored rules before replay");
        };
        assert_eq!(
            fs::read(path.join(".gitattributes")).unwrap(),
            b"file0.txt merge=union\n"
        );
        let legacy = execute_interactive_rebase(&repo, "upstream", &todos).unwrap();
        assert_eq!(legacy.kind, InteractiveRebaseKind::AutoAborted);
        assert_eq!(legacy.conflicts, [reason]);
        drop((index, repo));
        cleanup(&path);
    }

    #[cfg(unix)]
    #[test]
    fn calculated_replay_rejects_rules_behind_a_worktree_symlink() {
        use git2::build::CheckoutBuilder;
        use std::{os::unix::fs::symlink, path::Path};

        let (path, repo) = build_linear_repo(1);
        let signature = repo.signature().unwrap();
        let root = repo.refname_to_id("HEAD").unwrap();
        let tree = write_and_stage(&repo, "sub/f", "base\n");
        let common = make_commit(&repo, &signature, "base", tree, &[root]);
        repo.branch("upstream", &repo.find_commit(common).unwrap(), false)
            .unwrap();
        repo.set_head("refs/heads/upstream").unwrap();
        let tree = write_and_stage(&repo, "sub/f", "upstream\n");
        let upstream = make_commit(&repo, &signature, "upstream edit", tree, &[common]);
        repo.set_head("refs/heads/main").unwrap();
        repo.checkout_head(Some(CheckoutBuilder::new().force()))
            .unwrap();
        let tree = write_and_stage(&repo, "sub/f", "topic\n");
        let edited = make_commit(&repo, &signature, "topic edit", tree, &[common]);
        fs::remove_file(path.join("sub/f")).unwrap();
        let mut index = repo.index().unwrap();
        index.remove_path(Path::new("sub/f")).unwrap();
        index.write().unwrap();
        let tree = index.write_tree().unwrap();
        let topic = make_commit(&repo, &signature, "remove sub", tree, &[edited]);
        repo.reset(
            &repo.find_object(topic, None).unwrap(),
            ResetType::Hard,
            None,
        )
        .unwrap();
        match fs::remove_dir(path.join("sub")) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => panic!("{error}"),
        }
        fs::create_dir(path.join("local-rules")).unwrap();
        fs::write(path.join("local-rules/.gitattributes"), "f merge=union\n").unwrap();
        let info = repo.path().join("info");
        fs::create_dir_all(&info).unwrap();
        fs::write(info.join("exclude"), "/local-rules/\n/sub\n").unwrap();
        symlink("local-rules", path.join("sub")).unwrap();
        ensure_clean(&repo).unwrap();

        let todos = plan_interactive_rebase(&repo, "upstream").unwrap();
        let error = replay_objects(&repo, upstream, &todos).unwrap_err();
        assert_eq!(error.code(), codes::git::IREBASE_ATTRIBUTES_UNSUPPORTED);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), topic);
        assert_eq!(
            fs::read_link(path.join("sub")).unwrap(),
            Path::new("local-rules")
        );
        fs::remove_file(path.join("sub")).unwrap();
        fs::write(
            info.join("exclude"),
            "/local-rules/\n/sub\n/.gitattributes\n",
        )
        .unwrap();
        symlink("local-rules/.gitattributes", path.join(".gitattributes")).unwrap();
        ensure_clean(&repo).unwrap();
        let error = replay_objects(&repo, upstream, &todos).unwrap_err();
        assert_eq!(error.code(), codes::git::IREBASE_ATTRIBUTES_UNSUPPORTED);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), topic);
        fs::remove_file(path.join(".gitattributes")).unwrap();
        symlink("local-rules", path.join("sub")).unwrap();
        let legacy = execute_interactive_rebase(&repo, "upstream", &todos).unwrap();
        assert_eq!(legacy.kind, InteractiveRebaseKind::AutoAborted);
        drop((index, repo));
        cleanup(&path);
    }

    #[test]
    fn execute_refuses_dirty_worktree() {
        let (path, repo) = build_linear_repo(3);
        let tip = repo.head().unwrap().peel_to_commit().unwrap().id();
        let first = repo.revparse_single("HEAD~2").unwrap().id();
        repo.branch("base", &repo.find_commit(first).unwrap(), false)
            .unwrap();
        let todos = plan_interactive_rebase(&repo, "base").unwrap();
        fs::write(repo.workdir().unwrap().join("file0.txt"), "uncommitted\n").unwrap();
        let err = execute_interactive_rebase(&repo, "base", &todos).unwrap_err();
        assert_eq!(err.code(), codes::git::DIRTY_WORKTREE);
        assert_eq!(
            repo.head().unwrap().peel_to_commit().unwrap().id(),
            tip,
            "refused execute must not move HEAD"
        );
        assert!(
            !pause_path(&repo).exists(),
            "refused execute must not leave a pause file"
        );
        cleanup(&path);
    }

    #[test]
    fn execute_drop_all_refuses_dirty_worktree() {
        let (path, repo) = build_linear_repo(3);
        let tip = repo.head().unwrap().peel_to_commit().unwrap().id();
        let first = repo.revparse_single("HEAD~2").unwrap().id();
        repo.branch("base", &repo.find_commit(first).unwrap(), false)
            .unwrap();
        let mut todos = plan_interactive_rebase(&repo, "base").unwrap();
        for t in &mut todos {
            t.action = InteractiveRebaseAction::Drop;
        }
        fs::write(repo.workdir().unwrap().join("file0.txt"), "uncommitted\n").unwrap();
        let err = execute_interactive_rebase(&repo, "base", &todos).unwrap_err();
        assert_eq!(err.code(), codes::git::DIRTY_WORKTREE);
        assert_eq!(repo.head().unwrap().peel_to_commit().unwrap().id(), tip);
        cleanup(&path);
    }

    #[test]
    fn continue_amends_staged_edit_then_replays() {
        let (path, repo, _) = edit_pause_setup();
        // User fix during the pause, staged via Working Copy.
        fs::write(repo.workdir().unwrap().join("file1.txt"), "fixed\n").unwrap();
        {
            let mut index = repo.index().unwrap();
            index.add_path(std::path::Path::new("file1.txt")).unwrap();
            index.write().unwrap();
        }
        let res = continue_interactive_rebase(&repo).unwrap();
        assert_eq!(res.kind, InteractiveRebaseKind::Clean);
        assert!(!pause_path(&repo).exists());
        // Still exactly 2 commits over base: the fix amended the paused
        // commit instead of becoming an extra commit.
        let head = repo.head().unwrap().peel_to_commit().unwrap().id();
        let first = repo.revparse_single("base").unwrap().id();
        let mut walk = repo.revwalk().unwrap();
        walk.push(head).unwrap();
        walk.hide(first).unwrap();
        assert_eq!(walk.count(), 2);
        let tree = repo.find_commit(head).unwrap().tree().unwrap();
        let entry = tree.get_name("file1.txt").unwrap();
        let blob = repo.find_blob(entry.id()).unwrap();
        assert_eq!(blob.content(), b"fixed\n");
        cleanup(&path);
    }

    #[test]
    fn continue_clean_replays_remaining() {
        // Pause, then continue without touching anything: remaining todos
        // replay onto the paused tip.
        let (path, repo, _) = edit_pause_setup();
        let res = continue_interactive_rebase(&repo).unwrap();
        assert_eq!(res.kind, InteractiveRebaseKind::Clean);
        assert!(!pause_path(&repo).exists());
        let head = repo.head().unwrap().peel_to_commit().unwrap().id();
        let first = repo.revparse_single("base").unwrap().id();
        let mut walk = repo.revwalk().unwrap();
        walk.push(head).unwrap();
        walk.hide(first).unwrap();
        assert_eq!(walk.count(), 2);
        cleanup(&path);
    }

    #[test]
    fn continue_reads_legacy_pause_without_original_head() {
        // Pause files written before `original_head` existed must still
        // parse (serde default) and replay; only the restore step is skipped.
        let (path, repo) = build_linear_repo(3);
        let first = repo.revparse_single("HEAD~2").unwrap().id();
        repo.branch("base", &repo.find_commit(first).unwrap(), false)
            .unwrap();
        let todos = plan_interactive_rebase(&repo, "base").unwrap();
        let remaining: Vec<InteractiveRebaseTodo> = todos[1..].to_vec();
        let legacy = serde_json::json!({
            "upstream": "base",
            "remaining": remaining,
        });
        fs::write(
            pause_path(&repo),
            serde_json::to_string_pretty(&legacy).unwrap(),
        )
        .unwrap();
        let res = continue_interactive_rebase(&repo).unwrap();
        assert_eq!(res.kind, InteractiveRebaseKind::Clean);
        assert!(!pause_path(&repo).exists());
        cleanup(&path);
    }

    #[test]
    fn execute_rejects_squash_first_before_reset() {
        // The squash-first check must fire before the destructive reset, so
        // a bad plan can neither move the branch nor leave a pause behind.
        let (path, repo) = build_linear_repo(3);
        let tip = repo.head().unwrap().peel_to_commit().unwrap().id();
        let first = repo.revparse_single("HEAD~2").unwrap().id();
        repo.branch("base", &repo.find_commit(first).unwrap(), false)
            .unwrap();
        let mut todos = plan_interactive_rebase(&repo, "base").unwrap();
        todos[0].action = InteractiveRebaseAction::Squash;
        let err = execute_interactive_rebase(&repo, "base", &todos).unwrap_err();
        assert_eq!(err.code(), codes::git::SQUASH_FIRST_COMMIT);
        assert_eq!(repo.head().unwrap().peel_to_commit().unwrap().id(), tip);
        assert!(!pause_path(&repo).exists());
        cleanup(&path);
    }

    #[test]
    fn edit_last_todo_pauses_without_stale_state() {
        // Edit as the final todo: pause carries empty `remaining`, and
        // Continue finishes it instead of replaying landed commits.
        let (path, repo) = build_linear_repo(3);
        let first = repo.revparse_single("HEAD~2").unwrap().id();
        repo.branch("base", &repo.find_commit(first).unwrap(), false)
            .unwrap();
        let mut todos = plan_interactive_rebase(&repo, "base").unwrap();
        assert_eq!(todos.len(), 2);
        todos[1].action = InteractiveRebaseAction::Edit;
        let res = execute_interactive_rebase(&repo, "base", &todos).unwrap();
        assert_eq!(res.kind, InteractiveRebaseKind::PausedForEdit);
        let paused_tip = repo.head().unwrap().peel_to_commit().unwrap().id();
        let res = continue_interactive_rebase(&repo).unwrap();
        assert_eq!(res.kind, InteractiveRebaseKind::Clean);
        assert_eq!(
            repo.head().unwrap().peel_to_commit().unwrap().id(),
            paused_tip,
            "empty-remaining continue must not replay anything"
        );
        assert!(!pause_path(&repo).exists());
        cleanup(&path);
    }

    #[test]
    fn continue_refuses_unstaged_changes() {
        let (path, repo, _) = edit_pause_setup();
        fs::write(repo.workdir().unwrap().join("file1.txt"), "unstaged\n").unwrap();
        let err = continue_interactive_rebase(&repo).unwrap_err();
        assert_eq!(err.code(), codes::git::DIRTY_WORKTREE);
        assert!(
            pause_path(&repo).exists(),
            "refused continue must keep the pause"
        );
        cleanup(&path);
    }

    #[test]
    fn continue_refuses_untracked_file() {
        let (path, repo, _) = edit_pause_setup();
        fs::write(repo.workdir().unwrap().join("scratch.txt"), "new\n").unwrap();
        let err = continue_interactive_rebase(&repo).unwrap_err();
        assert_eq!(err.code(), codes::git::DIRTY_WORKTREE);
        cleanup(&path);
    }

    #[test]
    fn abort_restores_original_head() {
        let (path, repo, tip) = edit_pause_setup();
        // Simulate user edits during the pause — none may survive abort.
        fs::write(repo.workdir().unwrap().join("file1.txt"), "doomed\n").unwrap();
        abort_interactive_rebase_pause(&repo).unwrap();
        assert_eq!(
            repo.head().unwrap().peel_to_commit().unwrap().id(),
            tip,
            "abort must put the branch back where execute found it"
        );
        assert_eq!(
            fs::read_to_string(repo.workdir().unwrap().join("file1.txt")).unwrap(),
            "v1\n"
        );
        assert!(!pause_path(&repo).exists());
        cleanup(&path);
    }

    #[test]
    fn execute_conflict_restores_original_head() {
        let sig = git2::Signature::now("Test", "test@local").unwrap();
        let (path, repo) = build_linear_repo(1);
        let base = repo.head().unwrap().peel_to_commit().unwrap().id();
        // Upstream moves file0 one way…
        repo.branch("upstream", &repo.find_commit(base).unwrap(), false)
            .unwrap();
        repo.set_head("refs/heads/upstream").unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::default().force()))
            .unwrap();
        let tree = write_and_stage(&repo, "file0.txt", "upstream\n");
        make_commit(&repo, &sig, "upstream edit", tree, &[base]);
        // …main moves it the other way.
        repo.set_head("refs/heads/main").unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::default().force()))
            .unwrap();
        let tree = write_and_stage(&repo, "file0.txt", "main\n");
        let tip = make_commit(&repo, &sig, "main edit", tree, &[base]);

        let todos = plan_interactive_rebase(&repo, "upstream").unwrap();
        assert_eq!(todos.len(), 1);
        let upstream = repo.refname_to_id("refs/heads/upstream").unwrap();
        let replay = replay_objects(&repo, upstream, &todos).unwrap();
        let RebaseReplay::AutoAborted { reason } = replay else {
            panic!("calculation did not report the replay conflict");
        };
        assert_eq!(repo.head().unwrap().target(), Some(tip));
        assert!(!pause_path(&repo).exists());
        let res = execute_interactive_rebase(&repo, "upstream", &todos).unwrap();
        assert_eq!(res.kind, InteractiveRebaseKind::AutoAborted);
        assert_eq!(res.conflicts, [reason]);
        assert_eq!(
            repo.head().unwrap().peel_to_commit().unwrap().id(),
            tip,
            "conflict must restore the pre-execute tip, not a half-rebased branch"
        );
        assert!(
            !pause_path(&repo).exists(),
            "conflict restore must drop the pause file"
        );
        assert_eq!(
            fs::read_to_string(repo.workdir().unwrap().join("file0.txt")).unwrap(),
            "main\n"
        );
        cleanup(&path);
    }

    #[test]
    fn plan_lists_commits_oldest_first() {
        let (path, repo) = build_linear_repo(3);
        let root = {
            let tip = repo.head().unwrap().peel_to_commit().unwrap();
            let mut c = tip;
            while c.parent_count() > 0 {
                c = c.parent(0).unwrap();
            }
            c.id()
        };
        // Hide nothing except empty: plan against root's parent doesn't work.
        // Create branch at first commit and plan onto it from tip.
        let first = repo.revparse_single("HEAD~2").unwrap().id();
        repo.branch("base", &repo.find_commit(first).unwrap(), false)
            .unwrap();
        let todos = plan_interactive_rebase(&repo, "base").unwrap();
        assert_eq!(todos.len(), 2);
        assert!(
            todos
                .iter()
                .all(|t| t.action == InteractiveRebaseAction::Pick)
        );
        let _ = root;
        cleanup(&path);
    }

    #[test]
    fn drop_all_resets_to_upstream() {
        let (path, repo) = build_linear_repo(3);
        let first = repo.revparse_single("HEAD~2").unwrap().id();
        repo.branch("base", &repo.find_commit(first).unwrap(), false)
            .unwrap();
        let mut todos = plan_interactive_rebase(&repo, "base").unwrap();
        for t in &mut todos {
            t.action = InteractiveRebaseAction::Drop;
        }
        assert!(matches!(replay_objects(&repo, first, &todos).unwrap(),
            RebaseReplay::Complete { tip } if tip == first));
        let res = execute_interactive_rebase(&repo, "base", &todos).unwrap();
        assert_eq!(res.kind, InteractiveRebaseKind::Clean);
        assert_eq!(repo.head().unwrap().peel_to_commit().unwrap().id(), first);
        cleanup(&path);
    }

    #[test]
    fn reword_changes_message() {
        let (path, repo) = build_linear_repo(3);
        let first = repo.revparse_single("HEAD~2").unwrap().id();
        repo.branch("base", &repo.find_commit(first).unwrap(), false)
            .unwrap();
        let mut todos = plan_interactive_rebase(&repo, "base").unwrap();
        assert_eq!(todos.len(), 2);
        todos[0].action = InteractiveRebaseAction::Reword;
        todos[0].message = Some("rewritten one".into());
        let res = execute_interactive_rebase(&repo, "base", &todos).unwrap();
        assert_eq!(res.kind, InteractiveRebaseKind::Clean);
        let tip = repo.head().unwrap().peel_to_commit().unwrap();
        let parent = tip.parent(0).unwrap();
        assert_eq!(parent.message().unwrap().trim(), "rewritten one");
        cleanup(&path);
    }
}
