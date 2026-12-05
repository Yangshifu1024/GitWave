//! Prepare and apply a checkout in the repository selected by the caller.
mod branch_target;
mod changes;
pub mod commit_rewrite;
pub mod merge;
pub mod rebase;
mod reference_chain;
pub mod reset;
use gitwave_git::git2_adapter::raw_git_error;
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::{self, ErrorKind},
    path::Path,
};

use gitwave_git::backend::{
    build::CheckoutBuilder, BranchType, DiffOptions, ObjectType, Oid, Repository, RepositoryState,
    StashApplyOptions, Transaction, Tree,
};
use same_file::Handle;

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
    Ready(Box<CheckoutPlan>),
}

#[derive(Debug, PartialEq, Eq)]
pub struct CheckoutPlan {
    workspace: String,
    repo_id: String,
    path: String,
    directory: CheckoutDirectory,
    target: CheckoutTarget,
    state: Box<CheckoutState>,
    changes: Option<Changes>,
}

#[derive(Debug, PartialEq, Eq)]
enum CheckoutTarget {
    Branch { kind: BranchKind, name: String },
    Detached(Oid),
}

impl CheckoutTarget {
    fn local_ref(&self, name: &str) -> Option<String> {
        matches!(self, Self::Branch { .. }).then(|| format!("refs/heads/{name}"))
    }
}

#[derive(Debug, PartialEq, Eq)]
struct CheckoutDirectory {
    common: Handle,
    git: Handle,
    worktree: Handle,
}

impl CheckoutDirectory {
    fn read(repo: &Repository) -> Result<Self> {
        let worktree = repo.workdir().ok_or_else(checkout_changed)?;
        Ok(Self {
            common: Handle::from_path(repo.commondir()).map_err(filesystem_error)?,
            git: Handle::from_path(repo.path()).map_err(filesystem_error)?,
            worktree: Handle::from_path(worktree).map_err(filesystem_error)?,
        })
    }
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
    pub fn repo_path(&self) -> &str {
        &self.path
    }
    pub fn local_name(&self) -> &str {
        &self.state.local_name
    }

    pub fn change_count(&self) -> usize {
        self.state.change_count
    }

    pub fn is_detached(&self) -> bool {
        matches!(self.target, CheckoutTarget::Detached(_))
    }

    fn open_checked(&self, ctx: &AppContext) -> Result<Repository> {
        if selected_repo_path(ctx, &self.workspace, &self.repo_id)? != self.path {
            return Err(checkout_changed());
        }
        let repo = ctx.open_repo(&self.path).map_err(|_| checkout_changed())?;
        self.check_directory(&repo)?;
        Ok(repo)
    }

    fn check_directory(&self, repo: &Repository) -> Result<()> {
        if CheckoutDirectory::read(repo).is_ok_and(|directory| directory == self.directory) {
            Ok(())
        } else {
            Err(checkout_changed())
        }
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
    prepare_target(
        ctx,
        workspace,
        repo_id,
        CheckoutTarget::Branch {
            kind,
            name: name.into(),
        },
    )
}

/// A History badge identifies a branch at the displayed commit.
pub fn prepare_checkout_at_tip(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    kind: BranchKind,
    name: &str,
    tip: &str,
) -> Result<CheckoutPreparation> {
    let expected = Oid::from_str(tip).map_err(raw_git_error)?;
    let preparation = prepare_checkout(ctx, workspace, repo_id, kind, name)?;
    if matches!(&preparation, CheckoutPreparation::Ready(plan) if plan.state.selected_tip != expected)
    {
        return Err(checkout_changed());
    }
    Ok(preparation)
}

/// Prepare a checkout of the selected commit without updating any branch ref.
pub fn prepare_commit_checkout(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    oid: &str,
) -> Result<CheckoutPreparation> {
    prepare_target(
        ctx,
        workspace,
        repo_id,
        CheckoutTarget::Detached(Oid::from_str(oid).map_err(raw_git_error)?),
    )
}

fn prepare_target(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    target: CheckoutTarget,
) -> Result<CheckoutPreparation> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let directory = CheckoutDirectory::read(&repo)?;
    Ok(match probe(&repo, repo_id, &target)? {
        Probe::Current => CheckoutPreparation::Current,
        Probe::Blocked(local_name, reason) => CheckoutPreparation::Blocked { local_name, reason },
        Probe::Ready(state) => {
            let plan = CheckoutPlan {
                workspace: workspace.into(),
                repo_id: repo_id.into(),
                path,
                directory,
                target,
                changes: (state.change_count != 0)
                    .then(|| Changes::read(&repo))
                    .transpose()?,
                state: Box::new(state),
            };
            plan.open_checked(ctx)?;
            CheckoutPreparation::Ready(Box::new(plan))
        }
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
    let mut repo = plan.open_checked(ctx)?;
    // Keep the source and destination ref locks held through the separate
    // HEAD transaction. Failure to lock HEAD must precede worktree writes.
    let refs = Repository::open(repo.path()).map_err(raw_git_error)?;
    let mut head = refs.transaction().map_err(raw_git_error)?;
    let mut locked_refs = refs.transaction().map_err(raw_git_error)?;
    head.lock_ref("HEAD").map_err(raw_git_error)?;
    let local = plan.target.local_ref(plan.local_name());
    if let Some(source) = &plan.state.head_ref {
        if matches!(plan.target, CheckoutTarget::Detached(_)) {
            lock_checkout_source(&mut locked_refs, &refs, source)?;
        } else {
            locked_refs
                .lock_ref(std::str::from_utf8(source).map_err(|_| checkout_changed())?)
                .map_err(raw_git_error)?;
        }
    }
    if let CheckoutTarget::Branch {
        kind: BranchKind::Remote,
        name,
    } = &plan.target
    {
        locked_refs
            .lock_ref(&format!("refs/remotes/{name}"))
            .map_err(raw_git_error)?;
    }
    if let Some(local) = local.as_deref().filter(|_| plan.state.local_tip.is_some()) {
        locked_refs.lock_ref(local).map_err(raw_git_error)?;
    }
    let mut index = repo.index().map_err(raw_git_error)?;
    let index_path = index.path().ok_or_else(checkout_changed)?.to_owned();
    let mut index_lock =
        worktree_guard::GitFileLock::acquire(&index_path).map_err(filesystem_error)?;
    index.read(true).map_err(raw_git_error)?;
    plan.open_checked(ctx)?;
    match probe(&repo, &plan.repo_id, &plan.target)? {
        Probe::Ready(current) if current == *plan.state => {}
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
    let head_log = lock_head_reflog(&repo)?;
    let signature = commit_signature(&repo)?;
    if let Some(local) = &local {
        let from = repo
            .head()
            .ok()
            .and_then(|head| head.shorthand().ok().map(str::to_owned));
        let message = format!(
            "checkout: moving from {} to {}",
            from.as_deref().unwrap_or("(unborn)"),
            plan.local_name(),
        );
        head.set_symbolic_target("HEAD", local, Some(&signature), &message)
            .map_err(raw_git_error)?;
    } else {
        let from = if let Some(source) = &plan.state.head_ref {
            let name = std::str::from_utf8(source).map_err(|_| checkout_changed())?;
            ["refs/heads/", "refs/remotes/", "refs/tags/"]
                .iter()
                .find_map(|prefix| name.strip_prefix(prefix))
                .unwrap_or(name)
                .to_owned()
        } else {
            plan.state.head.ok_or_else(checkout_changed)?.to_string()
        };
        let message = format!("checkout: moving from {from} to {target}");
        head.set_target("HEAD", target, Some(&signature), &message)
            .map_err(raw_git_error)?;
    }
    let created = local.is_some() && plan.state.local_tip.is_none();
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
    repo.set_index(&mut gitwave_git::backend::Index::open(&path).map_err(raw_git_error)?)
        .map_err(raw_git_error)?;
    let backup_entry = match action {
        Some((_, stash_message)) => {
            let source = source_tree(&repo, plan.state.head)?;
            let destination = repo
                .find_commit(target)
                .map_err(raw_git_error)?
                .tree()
                .map_err(raw_git_error)?;
            let changes = plan.changes.as_ref().ok_or_else(checkout_changed)?;
            changes.guard_paths(&repo, &source, &destination)?;
            drop((source, destination));
            plan.open_checked(ctx)?;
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
    let commit = repo.find_commit(target).map_err(raw_git_error)?;
    if let (Some(local), CheckoutTarget::Branch { name, .. }) =
        (local.as_deref().filter(|_| created), &plan.target)
    {
        if action.is_none() {
            plan.open_checked(ctx)?;
        }
        plan.check_directory(&repo)?;
        repo.branch(plan.local_name(), &commit, false)
            .map_err(raw_git_error)?;
        locked_refs.lock_ref(local).map_err(raw_git_error)?;
        if repo.refname_to_id(local).map_err(raw_git_error)? != target {
            return Err(checkout_changed());
        }
        if let Err(error) = branch::set_branch_upstream(&repo, plan.local_name(), Some(name)) {
            locked_refs.remove(local).map_err(raw_git_error)?;
            locked_refs.commit().map_err(raw_git_error)?;
            return Err(error);
        }
    }
    let destination_tree = commit.tree().map_err(raw_git_error)?;
    let source_tree = source_tree(&repo, plan.state.head)?;
    let mut options = CheckoutBuilder::new();
    options.overwrite_ignored(false);
    if let Some(changes) = &plan.changes {
        if Changes::read(&repo)? != *changes {
            return Err(checkout_changed());
        }
        changes.guard_paths(&repo, &source_tree, &destination_tree)?;
        plan.check_directory(&repo)?;
        changes.remove_untracked(&repo)?;
        options.force();
    }
    if action.is_none() && !created {
        plan.open_checked(ctx)?;
    }
    // Once a write has started, stay with the original Git and worktree
    // directories even if the registered alias is changed elsewhere.
    plan.check_directory(&repo)?;
    if let Err(error) = repo.checkout_tree(commit.as_object(), Some(&mut options)) {
        let recovery = plan
            .check_directory(&repo)
            .and_then(|_| undo_clean_checkout(&repo, &source_tree, &destination_tree));
        return Err(checkout_error(raw_git_error(error), recovery));
    }
    if action.is_some() {
        // libgit2 can leave staged additions for files already absent from
        // the worktree. The published index must describe the target tree.
        let mut index = repo.index().map_err(raw_git_error)?;
        if index.write_tree().map_err(raw_git_error)? != destination_tree.id() {
            index.read_tree(&destination_tree).map_err(raw_git_error)?;
            index.write().map_err(raw_git_error)?;
        }
    }
    plan.check_directory(&repo)?;
    if let Err(error) = index_lock.publish(&path, &index_path) {
        let recovery = plan
            .check_directory(&repo)
            .and_then(|_| undo_clean_checkout(&repo, &source_tree, &destination_tree));
        return Err(checkout_error(filesystem_error(error), recovery));
    }
    plan.check_directory(&repo)?;
    if let Err(error) = head.commit() {
        // HEAD may already have been retargeted, or another Git process may
        // have staged changes since index publication. Do not undo either.
        let recovery = (|| -> Result<()> {
            plan.check_directory(&repo)?;
            let mut head = refs.transaction().map_err(raw_git_error)?;
            head.lock_ref("HEAD").map_err(raw_git_error)?;
            let current = repo.find_reference("HEAD").map_err(raw_git_error)?;
            if current.symbolic_target_bytes() != plan.state.head_ref.as_deref()
                || current.resolve().ok().and_then(|head| head.target()) != plan.state.head
            {
                return Err(checkout_changed());
            }
            let mut index_lock =
                worktree_guard::GitFileLock::acquire(&index_path).map_err(filesystem_error)?;
            if Oid::hash_file(ObjectType::Blob, &index_path).map_err(raw_git_error)?
                != Oid::hash_file(ObjectType::Blob, &path).map_err(raw_git_error)?
            {
                return Err(checkout_changed());
            }
            let worktree = undo_clean_checkout(&repo, &source_tree, &destination_tree);
            worktree.and(restore_index(&mut index_lock, &backup, &index_path))
        })();
        return Err(checkout_error(raw_git_error(error), recovery));
    }
    drop((head_log, commit, source_tree, destination_tree));
    let stash = match (action, backup_entry) {
        (Some((choice, _)), Some(backup)) => {
            let result = plan.check_directory(&repo).and_then(|_| {
                settle_stash(
                    &mut repo,
                    &refs,
                    &index_path,
                    local.as_deref(),
                    target,
                    backup,
                    choice,
                )
            });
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

fn lock_checkout_source(
    transaction: &mut Transaction<'_>,
    repo: &Repository,
    source: &[u8],
) -> Result<()> {
    let mut source = source.to_vec();
    // Git may resolve HEAD through symbolic refs. Hold the whole source chain
    // while it defines the source tree and the reflog's starting state.
    for _ in 0..16 {
        let name = std::str::from_utf8(&source).map_err(|_| checkout_changed())?;
        transaction.lock_ref(name).map_err(raw_git_error)?;
        match repo.find_reference(name) {
            Ok(reference) => match reference.symbolic_target_bytes() {
                Some(next) => source = next.to_vec(),
                None => return Ok(()),
            },
            Err(error) if error.code() == gitwave_git::backend::ErrorCode::NotFound => {
                return Ok(())
            }
            Err(error) => return Err(raw_git_error(error)),
        }
    }
    Err(checkout_changed())
}

fn settle_stash(
    repo: &mut Repository,
    refs: &Repository,
    index: &Path,
    local: Option<&str>,
    target: Oid,
    backup: stash::LockedStash<'_>,
    choice: CheckoutChoice,
) -> Result<()> {
    let mut head = refs.transaction().map_err(raw_git_error)?;
    head.lock_ref("HEAD").map_err(raw_git_error)?;
    if repo
        .find_reference("HEAD")
        .map_err(raw_git_error)?
        .symbolic_target_bytes()
        != local.map(str::as_bytes)
        || repo.refname_to_id("HEAD").map_err(raw_git_error)? != target
    {
        return Err(checkout_changed());
    }
    repo.set_index(&mut gitwave_git::backend::Index::open(index).map_err(raw_git_error)?)
        .map_err(raw_git_error)?;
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
        Some(head) => Ok(repo
            .find_commit(head)
            .map_err(raw_git_error)?
            .tree()
            .map_err(raw_git_error)?),
        None => Ok(repo
            .find_tree(
                repo.treebuilder(None)
                    .map_err(raw_git_error)?
                    .write()
                    .map_err(raw_git_error)?,
            )
            .map_err(raw_git_error)?),
    }
}

fn undo_clean_checkout(repo: &Repository, source: &Tree<'_>, destination: &Tree<'_>) -> Result<()> {
    undo_checkout_paths(repo, source, destination, false, |_| true)
}

fn undo_checkout_paths(
    repo: &Repository,
    source: &Tree<'_>,
    destination: &Tree<'_>,
    literal_bytes: bool,
    mut includes: impl FnMut(&Path) -> bool,
) -> Result<()> {
    let changes = repo
        .diff_tree_to_tree(Some(source), Some(destination), None)
        .map_err(raw_git_error)?;
    let mut options = DiffOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(true);
    let different_from_destination = repo
        .diff_tree_to_workdir(Some(destination), Some(&mut options))
        .map_err(raw_git_error)?;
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
        .disable_filters(literal_bytes)
        .disable_pathspec_match(true)
        .update_index(false);
    if literal_bytes {
        // The paused-rebase rollback reinstates each saved file's original
        // permissions. Do not expose recreated files in the meantime.
        recover.file_perm(0o600);
    }
    let mut any = false;
    for delta in changes.deltas() {
        if let Some(path) = delta.old_file().path().or_else(|| delta.new_file().path())
            && !protected_parents.contains(path)
            && !path
                .ancestors()
                .any(|ancestor| protected.contains(ancestor))
            && includes(path)
        {
            recover.path(path).map_err(raw_git_error)?;
            any = true;
        }
    }
    if any {
        repo.checkout_tree(source.as_object(), Some(&mut recover))
            .map_err(raw_git_error)?;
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

fn restore_index(
    lock: &mut worktree_guard::GitFileLock,
    backup: &Path,
    target: &Path,
) -> Result<()> {
    match fs::metadata(backup) {
        Ok(_) => lock.publish(backup, target).map_err(filesystem_error),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            fs::remove_file(target).map_err(filesystem_error)
        }
        Err(error) => Err(filesystem_error(error)),
    }
}

fn lock_head_reflog(repo: &Repository) -> Result<worktree_guard::GitFileLock> {
    let path = repo.path().join("logs").join("HEAD");
    lock_reflog(&path)
}

fn lock_reflog(path: &Path) -> Result<worktree_guard::GitFileLock> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(filesystem_error(io::Error::new(
                ErrorKind::InvalidInput,
                "reflog is not a regular file",
            )));
        }
        Ok(metadata) if metadata.permissions().readonly() => {
            return Err(filesystem_error(io::Error::new(
                ErrorKind::PermissionDenied,
                "reflog is read-only",
            )));
        }
        Ok(_) => {
            OpenOptions::new()
                .append(true)
                .open(path)
                .map_err(filesystem_error)?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            if let Some(directory) = path.parent() {
                fs::create_dir_all(directory).map_err(filesystem_error)?;
            }
        }
        Err(error) => return Err(filesystem_error(error)),
    }
    worktree_guard::GitFileLock::acquire(path).map_err(filesystem_error)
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

fn probe(repo: &Repository, repo_id: &str, target: &CheckoutTarget) -> Result<Probe> {
    let local_name = match target {
        CheckoutTarget::Branch {
            kind: BranchKind::Local,
            name,
        } => name.clone(),
        CheckoutTarget::Branch {
            kind: BranchKind::Remote,
            name,
        } => branch::local_name_for_remote(repo, name)?,
        CheckoutTarget::Detached(oid) => oid.to_string()[..7].to_owned(),
    };
    let head_ref = repo
        .find_reference("HEAD")
        .map_err(raw_git_error)?
        .symbolic_target_bytes()
        .map(<[u8]>::to_vec);
    let local_ref = target.local_ref(&local_name);
    let current = match target {
        CheckoutTarget::Branch { kind, .. } => {
            head_ref.as_deref() == local_ref.as_deref().map(str::as_bytes)
                || (*kind == BranchKind::Remote && local_name == "HEAD")
        }
        CheckoutTarget::Detached(oid) => repo.refname_to_id("HEAD").ok() == Some(*oid),
    };
    if current {
        return Ok(Probe::Current);
    }

    if let Some(reason) = checkout_block(repo, local_ref.as_deref())? {
        return Ok(Probe::Blocked(local_name, reason));
    }

    let selected_tip = match target {
        CheckoutTarget::Branch { kind, name } => repo
            .find_branch(
                name,
                if *kind == BranchKind::Remote {
                    BranchType::Remote
                } else {
                    BranchType::Local
                },
            )
            .map_err(raw_git_error)?
            .get()
            .peel_to_commit()
            .map_err(raw_git_error)?
            .id(),
        CheckoutTarget::Detached(oid) => repo.find_commit(*oid).map_err(raw_git_error)?.id(),
    };
    let local_tip = match local_ref {
        Some(reference) => match repo.refname_to_id(&reference) {
            Ok(oid) => Some(oid),
            Err(error) if error.code() == gitwave_git::backend::ErrorCode::NotFound => None,
            Err(error) => return Err(raw_git_error(error)),
        },
        None => None,
    };
    let copy = working_copy::status(repo, repo_id)?;
    let head = if copy.sha.is_empty() {
        None
    } else {
        Some(Oid::from_str(&copy.sha).map_err(raw_git_error)?)
    };
    if matches!(target, CheckoutTarget::Detached(_)) && head.is_none() && !copy.files.is_empty() {
        return Err(dirty_checkout());
    }

    Ok(Probe::Ready(CheckoutState {
        local_name,
        head,
        head_ref,
        selected_tip,
        local_tip,
        change_count: copy.files.len(),
    }))
}

fn checkout_block(repo: &Repository, local_ref: Option<&str>) -> Result<Option<CheckoutBlock>> {
    checkout_block_with_pause(repo, local_ref, true)
}

fn checkout_block_with_pause(
    repo: &Repository,
    local_ref: Option<&str>,
    check_pause: bool,
) -> Result<Option<CheckoutBlock>> {
    match repo.state() {
        RepositoryState::Merge => return Ok(Some(CheckoutBlock::Merge)),
        RepositoryState::Rebase
        | RepositoryState::RebaseInteractive
        | RepositoryState::RebaseMerge
        | RepositoryState::ApplyMailboxOrRebase => return Ok(Some(CheckoutBlock::Rebase)),
        RepositoryState::Clean => {}
        _ => return Ok(Some(CheckoutBlock::Operation)),
    }
    if check_pause && interactive_rebase::interactive_rebase_paused(repo) {
        return Ok(Some(CheckoutBlock::Rebase));
    }

    if let Some(local_ref) = local_ref
        && let Some(occupant) = occupied_worktree(repo, local_ref)?
    {
        return Ok(Some(CheckoutBlock::Worktree(occupant)));
    }

    if repo.index().map_err(raw_git_error)?.has_conflicts() {
        return Ok(Some(CheckoutBlock::Unmerged));
    }
    Ok(None)
}

fn occupied_worktree(repo: &Repository, local_ref: &str) -> Result<Option<String>> {
    if repo.is_worktree() {
        let main = Repository::open(repo.commondir()).map_err(raw_git_error)?;
        if !main.is_bare()
            && main
                .find_reference("HEAD")
                .map_err(raw_git_error)?
                .symbolic_target_bytes()
                == Some(local_ref.as_bytes())
        {
            return Ok(Some("(main)".into()));
        }
    }
    let linked = repo.commondir().join("worktrees");
    for name in repo.worktrees().map_err(raw_git_error)?.iter().flatten() {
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
            return Ok(Some(name.to_owned()));
        }
    }
    Ok(None)
}
