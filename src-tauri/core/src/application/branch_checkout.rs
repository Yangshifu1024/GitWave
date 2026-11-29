//! Prepare and apply a branch switch in the repository selected by the caller.
mod changes;
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::{self, ErrorKind},
    path::Path,
};

use git2::{
    build::CheckoutBuilder, BranchType, DiffOptions, ObjectType, Oid, Repository, RepositoryState,
    StashApplyOptions, Tree,
};

use super::use_cases::{selected_repo_path, workspace_sync_lock, AppContext};
use crate::domain::branch::{BranchKind, CheckoutRemoteOutcome};
use crate::domain::error::{AppError, Result};
use crate::domain::error_codes::git as errors;
use crate::domain::stash::StashAction;
use crate::infrastructure::git::{
    branch, git2_adapter::commit_signature, interactive_rebase, stash, working_copy, worktree_guard,
};
use changes::Changes;

#[derive(Debug, PartialEq, Eq)]
pub enum CheckoutBlock {
    Merge,
    Rebase,
    Worktree(String),
    Unmerged,
    Operation,
}

#[derive(Debug)]
pub enum CheckoutPreparation {
    Current,
    Blocked {
        local_name: String,
        reason: CheckoutBlock,
    },
    Ready(CheckoutPlan),
}

#[derive(Debug, PartialEq, Eq)]
pub struct CheckoutPlan {
    workspace: String,
    repo_id: String,
    path: String,
    kind: BranchKind,
    name: String,
    state: CheckoutState,
    changes: Option<Changes>,
}

#[derive(Clone, Copy)]
pub enum CheckoutChoice {
    Discard,
    StashAndSwitch,
}

#[derive(Debug)]
pub struct CheckoutOutcome {
    pub branch: CheckoutRemoteOutcome,
    pub stash: CheckoutStash,
}

#[derive(Debug)]
pub enum CheckoutStash {
    None,
    Discarded,
    Reapplied,
    Kept(AppError),
}

impl CheckoutPlan {
    pub fn local_name(&self) -> &str {
        &self.state.local_name
    }

    pub fn change_count(&self) -> usize {
        self.state.change_count
    }
}

#[derive(Debug, PartialEq, Eq)]
struct CheckoutState {
    local_name: String,
    head: Option<Oid>,
    head_ref: Option<Vec<u8>>,
    selected_tip: Oid,
    local_tip: Option<Oid>,
    change_count: usize,
}

enum Probe {
    Current,
    Blocked(String, CheckoutBlock),
    Ready(CheckoutState),
}

pub fn prepare_checkout(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    kind: BranchKind,
    name: &str,
) -> Result<CheckoutPreparation> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    Ok(match probe(&repo, repo_id, kind, name)? {
        Probe::Current => CheckoutPreparation::Current,
        Probe::Blocked(local_name, reason) => CheckoutPreparation::Blocked { local_name, reason },
        Probe::Ready(state) => CheckoutPreparation::Ready(CheckoutPlan {
            workspace: workspace.into(),
            repo_id: repo_id.into(),
            path,
            kind,
            name: name.into(),
            changes: (state.change_count != 0)
                .then(|| Changes::read(&repo))
                .transpose()?,
            state,
        }),
    })
}

/// All checks run again under the workspace operation lock. The prepared
/// selection cannot be redirected by a tab switch, repo relink or ref update.
pub fn checkout_clean(ctx: &AppContext, plan: &CheckoutPlan) -> Result<CheckoutRemoteOutcome> {
    execute_checkout(ctx, plan, None, &mut false).map(|outcome| outcome.branch)
}

pub fn checkout_dirty(
    ctx: &AppContext,
    plan: &CheckoutPlan,
    choice: CheckoutChoice,
    stash_message: &str,
) -> Result<CheckoutOutcome> {
    if plan.changes.is_none() {
        return Err(checkout_changed());
    }
    let mut backup_created = false;
    execute_checkout(
        ctx,
        plan,
        Some((choice, stash_message)),
        &mut backup_created,
    )
    .map_err(|error| {
        if backup_created {
            AppError::unknown_with(
                errors::CHECKOUT_BACKUP_KEPT,
                format!("The switch did not complete. Your changes were kept in a stash: {error}"),
                &[("error", error.to_string())],
            )
        } else {
            error
        }
    })
}

fn execute_checkout(
    ctx: &AppContext,
    plan: &CheckoutPlan,
    action: Option<(CheckoutChoice, &str)>,
    backup_created: &mut bool,
) -> Result<CheckoutOutcome> {
    if action.is_none() && plan.change_count() != 0 {
        return Err(dirty_checkout());
    }
    let sync_lock = workspace_sync_lock(&plan.workspace);
    let _serialized = sync_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if selected_repo_path(ctx, &plan.workspace, &plan.repo_id)? != plan.path {
        return Err(checkout_changed());
    }
    let mut repo = ctx.open_repo(&plan.path)?;
    // Keep the source and destination ref locks held through the separate
    // HEAD transaction. Failure to lock HEAD must precede worktree writes.
    let refs = Repository::open(repo.path())?;
    let mut head = refs.transaction()?;
    let mut locked_refs = refs.transaction()?;
    head.lock_ref("HEAD")?;
    let local = format!("refs/heads/{}", plan.local_name());
    if let Some(source) = &plan.state.head_ref {
        locked_refs.lock_ref(std::str::from_utf8(source).map_err(|_| checkout_changed())?)?;
    }
    if plan.kind == BranchKind::Remote {
        locked_refs.lock_ref(&format!("refs/remotes/{}", plan.name))?;
    }
    if plan.state.local_tip.is_some() {
        locked_refs.lock_ref(&local)?;
    }
    let mut index = repo.index()?;
    let index_path = index.path().ok_or_else(checkout_changed)?.to_owned();
    let mut index_lock =
        worktree_guard::GitFileLock::acquire(&index_path).map_err(filesystem_error)?;
    index.read(true)?;
    match probe(&repo, &plan.repo_id, plan.kind, &plan.name)? {
        Probe::Ready(current) if current == plan.state => {}
        Probe::Ready(current) if action.is_none() && current.change_count > 0 => {
            return Err(dirty_checkout());
        }
        _ => return Err(checkout_changed()),
    }
    if let Some(changes) = &plan.changes {
        if Changes::read(&repo)? != *changes {
            return Err(checkout_changed());
        }
    } else {
        worktree_guard::ensure_clean(&repo)?;
    }
    let target = plan.state.local_tip.unwrap_or(plan.state.selected_tip);
    check_head_reflog(&repo)?;
    let from = repo
        .head()
        .ok()
        .and_then(|head| head.shorthand().ok().map(str::to_owned));
    let message = format!(
        "checkout: moving from {} to {}",
        from.as_deref().unwrap_or("(unborn)"),
        plan.local_name(),
    );
    head.set_symbolic_target("HEAD", &local, Some(&commit_signature(&repo)?), &message)?;
    let created = plan.state.local_tip.is_none();
    if created {
        // Fail before creating a local ref if the existing config transaction
        // cannot run. If the config changes during the subsequent write,
        // remove only the new branch while we still own its ref lock.
        drop(
            worktree_guard::GitFileLock::acquire(&repo.commondir().join("config"))
                .map_err(filesystem_error)?,
        );
    }
    // Run libgit2's checkout against a private index. This reserves Git's
    // real index lock before any file changes and preserves checkout metadata.
    let private = tempfile::tempdir_in(repo.path()).map_err(filesystem_error)?;
    let path = private.path().join("index");
    let backup = private.path().join("original-index");
    match fs::copy(&index_path, &path) {
        Ok(_) => {
            fs::copy(&path, &backup).map_err(filesystem_error)?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(filesystem_error(error)),
    }
    repo.set_index(&mut git2::Index::open(&path)?)?;
    let backup_entry = match action {
        Some((_, stash_message)) => {
            let source = source_tree(&repo, plan.state.head)?;
            let destination = repo.find_commit(target)?.tree()?;
            let changes = plan.changes.as_ref().ok_or_else(checkout_changed)?;
            changes.guard_paths(&repo, &source, &destination)?;
            drop((source, destination));
            let oid = stash::backup_stash(&mut repo, stash_message)?;
            let entry = stash::list_stashes(&mut repo)?
                .into_iter()
                .next()
                .filter(|entry| entry.oid == oid)
                .ok_or_else(checkout_changed)?;
            let backup = stash::LockedStash::open(&refs, &entry)?;
            *backup_created = true;
            Some(backup)
        }
        None => None,
    };
    let commit = repo.find_commit(target)?;
    if created {
        repo.branch(plan.local_name(), &commit, false)?;
        locked_refs.lock_ref(&local)?;
        if repo.refname_to_id(&local)? != target {
            return Err(checkout_changed());
        }
        if let Err(error) = branch::set_branch_upstream(&repo, plan.local_name(), Some(&plan.name))
        {
            locked_refs.remove(&local)?;
            locked_refs.commit()?;
            return Err(error);
        }
    }
    let destination_tree = commit.tree()?;
    let source_tree = source_tree(&repo, plan.state.head)?;
    let mut options = CheckoutBuilder::new();
    options.overwrite_ignored(false);
    if let Some(changes) = &plan.changes {
        if Changes::read(&repo)? != *changes {
            return Err(checkout_changed());
        }
        changes.guard_paths(&repo, &source_tree, &destination_tree)?;
        changes.remove_untracked(&repo)?;
        options.force();
    }
    if let Err(error) = repo.checkout_tree(commit.as_object(), Some(&mut options)) {
        let recovery = undo_clean_checkout(&repo, &source_tree, &destination_tree);
        return Err(checkout_error(error.into(), recovery));
    }
    if action.is_some() {
        // libgit2 can leave staged additions for files already absent from
        // the worktree. The published index must describe the target tree.
        let mut index = repo.index()?;
        if index.write_tree()? != destination_tree.id() {
            index.read_tree(&destination_tree)?;
            index.write()?;
        }
    }
    if let Err(error) = index_lock.publish(&path, &index_path) {
        let recovery = undo_clean_checkout(&repo, &source_tree, &destination_tree);
        return Err(checkout_error(filesystem_error(error), recovery));
    }
    if let Err(error) = head.commit() {
        // HEAD may already have been retargeted, or another Git process may
        // have staged changes since index publication. Do not undo either.
        let recovery = (|| -> Result<()> {
            let mut head = refs.transaction()?;
            head.lock_ref("HEAD")?;
            let current = repo.find_reference("HEAD")?;
            if current.symbolic_target_bytes() != plan.state.head_ref.as_deref()
                || current.resolve().ok().and_then(|head| head.target()) != plan.state.head
            {
                return Err(checkout_changed());
            }
            let mut index_lock =
                worktree_guard::GitFileLock::acquire(&index_path).map_err(filesystem_error)?;
            if Oid::hash_file(ObjectType::Blob, &index_path)?
                != Oid::hash_file(ObjectType::Blob, &path)?
            {
                return Err(checkout_changed());
            }
            let worktree = undo_clean_checkout(&repo, &source_tree, &destination_tree);
            let index = if backup.is_file() {
                index_lock.publish(&backup, &index_path)
            } else {
                fs::remove_file(&index_path)
            };
            worktree.and(index.map_err(filesystem_error))
        })();
        return Err(checkout_error(error.into(), recovery));
    }
    drop((commit, source_tree, destination_tree));
    let stash = match (action, backup_entry) {
        (Some((choice, _)), Some(backup)) => {
            let result = settle_stash(
                &mut repo,
                &refs,
                &index_path,
                &local,
                target,
                backup,
                choice,
            );
            match result {
                Err(error) => CheckoutStash::Kept(error),
                Ok(()) if matches!(choice, CheckoutChoice::Discard) => CheckoutStash::Discarded,
                Ok(()) => CheckoutStash::Reapplied,
            }
        }
        _ => CheckoutStash::None,
    };
    Ok(CheckoutOutcome {
        branch: CheckoutRemoteOutcome {
            created,
            already_current: false,
            local_name: plan.local_name().to_owned(),
        },
        stash,
    })
}

fn settle_stash(
    repo: &mut Repository,
    refs: &Repository,
    index: &Path,
    local: &str,
    target: Oid,
    backup: stash::LockedStash<'_>,
    choice: CheckoutChoice,
) -> Result<()> {
    let mut head = refs.transaction()?;
    head.lock_ref("HEAD")?;
    if repo.find_reference("HEAD")?.symbolic_target_bytes() != Some(local.as_bytes())
        || repo.refname_to_id("HEAD")? != target
    {
        return Err(checkout_changed());
    }
    repo.set_index(&mut git2::Index::open(index)?)?;
    match choice {
        CheckoutChoice::Discard => {
            worktree_guard::ensure_clean(repo)?;
            backup.finish(repo, StashAction::Drop, None)
        }
        CheckoutChoice::StashAndSwitch => {
            let mut checkout = CheckoutBuilder::new();
            checkout.overwrite_ignored(false);
            let mut options = StashApplyOptions::new();
            options.checkout_options(checkout);
            backup.finish(repo, StashAction::Pop, Some(&mut options))
        }
    }
}

fn source_tree(repo: &Repository, head: Option<Oid>) -> Result<Tree<'_>> {
    match head {
        Some(head) => Ok(repo.find_commit(head)?.tree()?),
        None => Ok(repo.find_tree(repo.treebuilder(None)?.write()?)?),
    }
}

fn undo_clean_checkout(repo: &Repository, source: &Tree<'_>, destination: &Tree<'_>) -> Result<()> {
    let changes = repo.diff_tree_to_tree(Some(source), Some(destination), None)?;
    let mut options = DiffOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(true);
    let different_from_destination =
        repo.diff_tree_to_workdir(Some(destination), Some(&mut options))?;
    let mut protected = BTreeSet::new();
    let mut protected_parents = BTreeSet::new();
    for delta in different_from_destination.deltas() {
        for path in [delta.old_file().path(), delta.new_file().path()]
            .into_iter()
            .flatten()
        {
            protected.insert(path.to_owned());
            protected_parents.extend(path.ancestors().skip(1).map(Path::to_owned));
        }
    }

    // Recover only paths that the failed checkout may have written and
    // that still match its target. Concurrent edits stay in the worktree.
    let mut recover = CheckoutBuilder::new();
    recover
        .force()
        .remove_untracked(true)
        .overwrite_ignored(false)
        .disable_pathspec_match(true)
        .update_index(false);
    let mut any = false;
    for delta in changes.deltas() {
        if let Some(path) = delta.old_file().path().or_else(|| delta.new_file().path()) {
            if !protected_parents.contains(path)
                && !path
                    .ancestors()
                    .any(|ancestor| protected.contains(ancestor))
            {
                recover.path(path);
                any = true;
            }
        }
    }
    if any {
        repo.checkout_tree(source.as_object(), Some(&mut recover))?;
    }
    Ok(())
}

fn checkout_error(error: AppError, recovery: Result<()>) -> AppError {
    match recovery {
        Ok(()) => error,
        Err(recovery) => {
            let message = format!("{error}; could not restore the checkout: {recovery}");
            AppError::unknown_with(errors::GIT_ERROR, &message, &[("error", message.clone())])
        }
    }
}

fn check_head_reflog(repo: &Repository) -> Result<()> {
    let path = repo.path().join("logs").join("HEAD");
    match fs::metadata(&path) {
        Ok(metadata) if metadata.permissions().readonly() => {
            return Err(filesystem_error(io::Error::new(
                ErrorKind::PermissionDenied,
                "HEAD reflog is read-only",
            )));
        }
        Ok(_) => {
            OpenOptions::new()
                .append(true)
                .open(&path)
                .map_err(filesystem_error)?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            if let Some(directory) = path.parent() {
                fs::create_dir_all(directory).map_err(filesystem_error)?;
            }
        }
        Err(error) => return Err(filesystem_error(error)),
    }
    let _check = worktree_guard::GitFileLock::acquire(&path).map_err(filesystem_error)?;
    Ok(())
}

fn filesystem_error(error: io::Error) -> AppError {
    AppError::unknown_with(
        errors::FS_ERROR,
        error.to_string(),
        &[("error", error.to_string())],
    )
}

fn dirty_checkout() -> AppError {
    AppError::protocol(
        errors::DIRTY_WORKTREE,
        "working copy has uncommitted changes",
    )
}

fn checkout_changed() -> AppError {
    AppError::version_conflict(
        errors::CHECKOUT_CHANGED,
        "The repository changed. Select the branch again before switching.",
    )
}

fn probe(repo: &Repository, repo_id: &str, kind: BranchKind, name: &str) -> Result<Probe> {
    let local_name = match kind {
        BranchKind::Local => name.to_owned(),
        BranchKind::Remote => branch::local_name_for_remote(repo, name)?,
    };
    let head_ref = repo
        .find_reference("HEAD")?
        .symbolic_target_bytes()
        .map(<[u8]>::to_vec);
    let local_ref = format!("refs/heads/{local_name}");
    if head_ref.as_deref() == Some(local_ref.as_bytes())
        || (kind == BranchKind::Remote && local_name == "HEAD")
    {
        return Ok(Probe::Current);
    }

    if let Some(reason) = checkout_block(repo, &local_ref)? {
        return Ok(Probe::Blocked(local_name, reason));
    }

    let selected_tip = repo
        .find_branch(
            name,
            if kind == BranchKind::Remote {
                BranchType::Remote
            } else {
                BranchType::Local
            },
        )?
        .get()
        .peel_to_commit()?
        .id();
    let local_tip = match repo.refname_to_id(&local_ref) {
        Ok(oid) => Some(oid),
        Err(error) if error.code() == git2::ErrorCode::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let copy = working_copy::status(repo, repo_id)?;
    let head = if copy.sha.is_empty() {
        None
    } else {
        Some(Oid::from_str(&copy.sha)?)
    };

    Ok(Probe::Ready(CheckoutState {
        local_name,
        head,
        head_ref,
        selected_tip,
        local_tip,
        change_count: copy.files.len(),
    }))
}

fn checkout_block(repo: &Repository, local_ref: &str) -> Result<Option<CheckoutBlock>> {
    match repo.state() {
        RepositoryState::Merge => return Ok(Some(CheckoutBlock::Merge)),
        RepositoryState::Rebase
        | RepositoryState::RebaseInteractive
        | RepositoryState::RebaseMerge
        | RepositoryState::ApplyMailboxOrRebase => return Ok(Some(CheckoutBlock::Rebase)),
        RepositoryState::Clean => {}
        _ => return Ok(Some(CheckoutBlock::Operation)),
    }
    if interactive_rebase::interactive_rebase_paused(repo) {
        return Ok(Some(CheckoutBlock::Rebase));
    }

    if repo.is_worktree() {
        let main = Repository::open(repo.commondir())?;
        if !main.is_bare()
            && main.find_reference("HEAD")?.symbolic_target_bytes() == Some(local_ref.as_bytes())
        {
            return Ok(Some(CheckoutBlock::Worktree("(main)".into())));
        }
    }
    let linked = repo.commondir().join("worktrees");
    for name in repo.worktrees()?.iter().flatten().flatten() {
        // The registered HEAD remains available when a linked worktree lives
        // on an unmounted volume or its directory was temporarily moved.
        let head = match fs::read(linked.join(name).join("HEAD")) {
            Ok(head) => head,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(AppError::unknown_with(
                    errors::GIT_ERROR,
                    format!("read linked worktree {name}: {error}"),
                    &[("error", error.to_string())],
                ))
            }
        };
        if head.trim_ascii().strip_prefix(b"ref: ") == Some(local_ref.as_bytes()) {
            return Ok(Some(CheckoutBlock::Worktree(name.to_owned())));
        }
    }

    if repo.index()?.has_conflicts() {
        return Ok(Some(CheckoutBlock::Unmerged));
    }
    Ok(None)
}
