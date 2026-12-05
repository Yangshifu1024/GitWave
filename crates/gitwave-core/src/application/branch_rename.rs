//! Rename a prepared local branch, preserving a recovery reference until the
//! reference move and the staged branch configuration have both completed.
use gitwave_git::git2_adapter::raw_git_error;
use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Path, PathBuf},
};

use gitwave_git::backend::{Branch, ConfigLevel, ErrorCode, Oid, Repository, Transaction};

mod reflog;
use reflog::{absent_path, SavedLog};

use super::{
    branch_config::{filesystem_error, lock_file},
    use_cases::{selected_repo_path, workspace_sync_lock, AppContext},
};
use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git as errors,
    },
    infrastructure::git::{git2_adapter::commit_signature, worktree_guard::GitFileLock},
};

#[derive(Debug)]
pub struct RenamePlan {
    workspace: String,
    repo_id: String,
    path: String,
    name: String,
    tip: Oid,
}

impl RenamePlan {
    pub fn local_name(&self) -> &str {
        &self.name
    }
}

pub fn prepare_rename(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    name: &str,
) -> Result<RenamePlan> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    if !Branch::name_is_valid(name).map_err(raw_git_error)? {
        return Err(invalid_name(name));
    }
    let reference = format!("refs/heads/{name}");
    let tip = direct_target(&repo, &reference)?.ok_or_else(changed)?;
    Ok(RenamePlan {
        workspace: workspace.into(),
        repo_id: repo_id.into(),
        path,
        name: name.into(),
        tip,
    })
}

pub fn rename_prepared(ctx: &AppContext, plan: &RenamePlan, name: &str) -> Result<()> {
    let workspace = workspace_sync_lock(&plan.workspace);
    let _guard = workspace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if selected_repo_path(ctx, &plan.workspace, &plan.repo_id)? != plan.path {
        return Err(changed());
    }
    if !Branch::name_is_valid(name).map_err(raw_git_error)? {
        return Err(invalid_name(name));
    }
    let selected = ctx.open_repo(&plan.path)?;
    let main = Repository::open(selected.commondir()).map_err(raw_git_error)?;
    let source = format!("refs/heads/{}", plan.name);
    let dest = format!("refs/heads/{name}");
    let mut worktree_locks = HashMap::new();
    if !main.is_bare() {
        lock_file(main.path(), "index", &mut worktree_locks)?;
    }
    let mut head = main.transaction().map_err(raw_git_error)?;
    head.lock_ref("HEAD").map_err(raw_git_error)?;
    let mut original = main.transaction().map_err(raw_git_error)?;
    original.lock_ref(&source).map_err(raw_git_error)?;
    if direct_target(&main, &source)? != Some(plan.tip) {
        return Err(changed());
    }
    require_available(&main, &dest)?;
    lock_linked_worktrees(&main, &mut worktree_locks)?;
    check_linked_worktrees(&main, &source, &plan.name)?;
    let current = main
        .find_reference("HEAD")
        .map_err(raw_git_error)?
        .symbolic_target_bytes()
        == Some(source.as_bytes());
    let moves_namespace = contains_branch(&source, &dest) || contains_branch(&dest, &source);
    let mut destination = None;
    if moves_namespace {
        probe_namespace_target(&main, &source, &dest)?;
    } else {
        let mut target = main.transaction().map_err(raw_git_error)?;
        target.lock_ref(&dest).map_err(raw_git_error)?;
        require_available(&main, &dest)?;
        destination = Some(target);
    }

    let mut locks = HashMap::new();
    let config_path = lock_file(main.commondir(), "config", &mut locks)?;
    let mut aliases = [false; 2];
    for (repo, aliased) in [&selected, &main].into_iter().zip(&mut aliases) {
        *aliased = repo
            .config()
            .map_err(raw_git_error)?
            .open_level(ConfigLevel::Worktree)
            .is_ok()
            && lock_file(repo.path(), "config.worktree", &mut locks)? == config_path;
    }
    let config = stage_config(
        [(&selected, aliases[0]), (&main, aliases[1])],
        &config_path,
        &plan.name,
        name,
    )?;
    let config_lock = locks.get_mut(&config_path).expect("config is locked");

    let scratch = tempfile::Builder::new()
        .prefix("gitwave-rename-")
        .tempdir_in(main.commondir())
        .map_err(filesystem_error)?;
    let message = format!("branch: renamed {source} to {dest}");
    let backup = RenameBackup {
        repo: &main,
        source: &source,
        dest: &dest,
        tip: plan.tip,
        current,
        message: &message,
        source_log: SavedLog::capture(
            main.commondir(),
            &source,
            scratch.path().join("source-log"),
        )?,
        dest_log: SavedLog::capture(main.commondir(), &dest, scratch.path().join("dest-log"))?,
        head_log: current
            .then(|| SavedLog::capture(main.path(), "HEAD", scratch.path().join("head-log")))
            .transpose()?,
    };
    lock_linked_worktrees(&main, &mut worktree_locks)?;
    check_linked_worktrees(&main, &source, &plan.name)?;
    let recovery = format!(
        "refs/gitwave/rename/{}",
        scratch
            .path()
            .file_name()
            .expect("temporary name")
            .to_string_lossy()
    );
    let mut preserved = main
        .reference(&recovery, plan.tip, false, "branch rename recovery")
        .map_err(raw_git_error)?;

    let mut progress = MoveProgress::default();
    let result = (|| -> Result<()> {
        let _destination = backup.move_refs(head, original, destination, &mut progress)?;
        if let Some(config) = config {
            config_lock
                .publish(&config, &config_path)
                .map_err(filesystem_error)?;
        }
        Ok(())
    })();
    let result = match result {
        Ok(()) => Ok(()),
        Err(error) => {
            if let Err(restore) = backup.restore(&progress) {
                let metadata = scratch.keep().to_string_lossy().into_owned();
                return Err(AppError::unknown_with(
                    errors::RENAME_RECOVERY_KEPT,
                    format!("Branch rename did not finish. The original commit is saved at {recovery} and reflog copies at {metadata}. {error}. {restore}"),
                    &[("reference", recovery), ("metadata", metadata), ("error", format!("{error}. {restore}"))],
                ));
            }
            Err(error)
        }
    };
    if let Err(error) = preserved.delete() {
        tracing::warn!(%recovery, %error, "branch rename recovery reference could not be removed");
    }
    result
}

fn contains_branch(parent: &str, child: &str) -> bool {
    child
        .strip_prefix(parent)
        .is_some_and(|suffix| suffix.starts_with('/'))
}

fn require_available(repo: &Repository, name: &str) -> Result<()> {
    match repo.find_reference(name) {
        Ok(_) => Err(git_error(
            gitwave_git::backend::Error::new(
                ErrorCode::Exists,
                gitwave_git::backend::ErrorClass::Reference,
                format!("failed to write reference '{name}': a reference with that name already exists."),
            )
            .to_string(),
        )),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(()),
        Err(error) => Err(raw_git_error(error)),
    }
}

fn probe_namespace_target(repo: &Repository, source: &str, dest: &str) -> Result<()> {
    let path = repo.commondir().join(dest);
    if contains_branch(source, dest) {
        // Creating a child directory before removing its packed parent can
        // cause the backend's loose deletion to fail after deleting the pack entry.
        let mut lock = path.into_os_string();
        lock.push(".lock");
        return match fs::symlink_metadata(lock) {
            Ok(_) => Err(git_error(format!("reference '{dest}' is locked"))),
            Err(error) if absent_path(&error) => Ok(()),
            Err(error) => Err(filesystem_error(error)),
        };
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(filesystem_error)?;
    }
    let _lock = GitFileLock::acquire(&path).map_err(filesystem_error)?;
    Ok(())
}

fn lock_linked_worktrees(
    repo: &Repository,
    locks: &mut HashMap<PathBuf, GitFileLock>,
) -> Result<()> {
    let linked = repo.commondir().join("worktrees");
    for name in repo.worktrees().map_err(raw_git_error)?.iter().flatten() {
        let path = linked.join(name);
        // Git can write the index and worktree before requesting HEAD.
        lock_file(&path, "index", locks)?;
        lock_file(&path, "HEAD", locks)?;
    }
    Ok(())
}

fn check_linked_worktrees(repo: &Repository, reference: &str, name: &str) -> Result<()> {
    let linked = repo.commondir().join("worktrees");
    for worktree in repo.worktrees().map_err(raw_git_error)?.iter().flatten() {
        let head = match fs::read(linked.join(worktree).join("HEAD")) {
            Ok(head) => head,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(filesystem_error(error)),
        };
        if head.trim_ascii().strip_prefix(b"ref: ") == Some(reference.as_bytes()) {
            return Err(AppError::protocol_with(
                errors::RENAME_IN_WORKTREE,
                format!("cannot rename {name}: checked out in worktree {worktree}"),
                &[("name", name.to_owned()), ("worktree", worktree.to_owned())],
            ));
        }
    }
    Ok(())
}

fn stage_config(
    configs: [(&Repository, bool); 2],
    path: &Path,
    old: &str,
    new: &str,
) -> Result<Option<tempfile::TempPath>> {
    let old = format!("branch.{old}");
    let new = format!("branch.{new}");
    let mut values = BTreeMap::<String, Vec<String>>::new();
    for (index, (repo, aliased)) in configs.into_iter().enumerate() {
        let config = repo.config().map_err(raw_git_error)?;
        let mut entries = config.entries(None).map_err(raw_git_error)?;
        while let Some(result) = entries.next() {
            let entry = result.map_err(raw_git_error)?;
            let key = entry.name().map_err(raw_git_error)?;
            let Some((section, field)) = key.rsplit_once('.') else {
                continue;
            };
            if section != old && section != new {
                continue;
            }
            if aliased && entry.level() == ConfigLevel::Worktree && entry.include_depth() == 0 {
                continue;
            }
            if entry.level() != ConfigLevel::Local || entry.include_depth() != 0 {
                return Err(AppError::protocol(
                    errors::RENAME_CONFIG_CONFLICT,
                    "Branch settings come from another configuration file.",
                ));
            }
            if index == 1 && section == old {
                let value = if entry.has_value() {
                    entry.value().map_err(raw_git_error)?.to_owned()
                } else {
                    "true".into()
                };
                values.entry(field.into()).or_default().push(value);
            }
        }
    }
    if values.is_empty() {
        return Ok(None);
    }
    let temp = tempfile::Builder::new()
        .prefix(".gitwave-config-")
        .tempfile_in(configs[1].0.commondir())
        .map_err(filesystem_error)?
        .into_temp_path();
    fs::copy(path, &temp).map_err(filesystem_error)?;
    let mut config = gitwave_git::backend::Config::open(&temp).map_err(raw_git_error)?;
    for (field, entries) in values {
        for value in entries {
            // The expression cannot match an existing value, so Git appends.
            config
                .set_multivar(&format!("{new}.{field}"), "a^", &value)
                .map_err(raw_git_error)?;
        }
        config
            .remove_multivar(&format!("{old}.{field}"), ".*")
            .map_err(raw_git_error)?;
    }
    Ok(Some(temp))
}

struct RenameBackup<'a> {
    repo: &'a Repository,
    source: &'a str,
    dest: &'a str,
    tip: Oid,
    current: bool,
    message: &'a str,
    source_log: SavedLog,
    dest_log: SavedLog,
    head_log: Option<SavedLog>,
}

#[derive(Default)]
struct MoveProgress {
    source_removed: bool,
    dest_log_written: Option<Oid>,
    source_log_removed: bool,
    dest_written: bool,
    head_written: bool,
}

impl<'repo> RenameBackup<'repo> {
    fn move_refs(
        &self,
        mut head: Transaction<'repo>,
        original: Transaction<'repo>,
        destination: Option<Transaction<'repo>>,
        progress: &mut MoveProgress,
    ) -> Result<(Transaction<'repo>, Transaction<'repo>)> {
        // Keep the source lock through its verified removal. Independent
        // names can coexist, so publish the destination first in that case.
        let (mut dest, pending_source) = match destination {
            Some(dest) => (dest, Some(original)),
            None => {
                self.remove_source(original, progress)?;
                let mut dest = self.repo.transaction().map_err(raw_git_error)?;
                dest.lock_ref(self.dest).map_err(raw_git_error)?;
                require_available(self.repo, self.dest)?;
                (dest, None)
            }
        };
        if let Some(log) = &self.source_log.copy {
            self.dest_log.write(log)?;
            progress.dest_log_written = self.dest_log.fingerprint()?;
        }
        let signature = commit_signature(self.repo)?;
        dest.set_target(self.dest, self.tip, Some(&signature), self.message)
            .map_err(raw_git_error)?;
        let outcome = dest.commit();
        if outcome.is_ok() {
            progress.dest_written = true;
        }
        outcome.map_err(raw_git_error)?;
        let mut destination = self.repo.transaction().map_err(raw_git_error)?;
        destination.lock_ref(self.dest).map_err(raw_git_error)?;
        if !self.owns_destination()? {
            return Err(changed());
        }
        if let Some(original) = pending_source {
            self.remove_source(original, progress)?;
        }
        let head = if self.current {
            head.set_symbolic_target("HEAD", self.dest, Some(&signature), self.message)
                .map_err(raw_git_error)?;
            let outcome = head.commit();
            progress.head_written = outcome.is_ok() || self.has_move_message("HEAD");
            outcome.map_err(raw_git_error)?;
            let mut guard = self.repo.transaction().map_err(raw_git_error)?;
            guard.lock_ref("HEAD").map_err(raw_git_error)?;
            if self
                .repo
                .find_reference("HEAD")
                .map_err(raw_git_error)?
                .symbolic_target_bytes()
                != Some(self.dest.as_bytes())
                || (!self.has_move_message("HEAD")
                    && self.head_log.as_ref().is_some_and(|log| log.copy.is_some()))
            {
                return Err(changed());
            }
            guard
        } else {
            head
        };
        Ok((destination, head))
    }

    fn remove_source(
        &self,
        mut original: Transaction<'repo>,
        progress: &mut MoveProgress,
    ) -> Result<()> {
        // The reflog stays pinned until the source has been deleted. The
        // reference backend leaves old reflogs behind on plain deletion.
        let log = self
            .source_log
            .copy
            .as_ref()
            .map(|_| GitFileLock::acquire(&self.source_log.path))
            .transpose()
            .map_err(filesystem_error)?;
        if !self.source_log.matches_saved()? {
            return Err(changed());
        }
        if log.is_some() {
            fs::remove_file(&self.source_log.path).map_err(filesystem_error)?;
            progress.source_log_removed = true;
        }
        drop(log);
        self.source_log.prune_empty_parents()?;
        original.remove(self.source).map_err(raw_git_error)?;
        progress.source_removed = true;
        original.commit().map_err(raw_git_error)?;
        Ok(())
    }

    fn has_move_message(&self, reference: &str) -> bool {
        self.repo.reflog(reference).is_ok_and(|log| {
            log.get(0)
                .is_some_and(|entry| entry.message_bytes() == Some(self.message.as_bytes()))
        })
    }

    fn owns_destination(&self) -> Result<bool> {
        if direct_target(self.repo, self.dest)? != Some(self.tip) {
            return Ok(false);
        }
        Ok(self.has_move_message(self.dest)
            || (self.source_log.copy.is_none() && self.dest_log.fingerprint()?.is_none()))
    }

    fn restore(&self, progress: &MoveProgress) -> Result<()> {
        if !(progress.source_removed
            || progress.source_log_removed
            || progress.dest_written
            || progress.dest_log_written.is_some()
            || progress.head_written)
        {
            return Ok(());
        }
        let mut head = self.repo.transaction().map_err(raw_git_error)?;
        head.lock_ref("HEAD").map_err(raw_git_error)?;
        let current = self.repo.find_reference("HEAD").map_err(raw_git_error)?;
        let current = current.symbolic_target_bytes();
        let on_destination = current == Some(self.dest.as_bytes());
        let on_source = current == Some(self.source.as_bytes());
        let shares_namespace =
            contains_branch(self.source, self.dest) || contains_branch(self.dest, self.source);
        if !shares_namespace {
            self.restore_source(progress)?;
        }
        if on_destination && (!progress.head_written || !self.owns_destination()?) {
            return Err(changed());
        }
        if progress.head_written
            && (on_source || on_destination)
            && !self.has_move_message("HEAD")
            && self.head_log.as_ref().is_some_and(|log| log.copy.is_some())
        {
            return Err(changed());
        }
        if shares_namespace {
            self.restore_destination(progress)?;
            self.restore_source(progress)?;
        }
        if progress.head_written && (on_source || on_destination) {
            if let Some(head_log) = &self.head_log {
                head_log.restore()?;
            }
            if on_destination {
                head.set_symbolic_target(
                    "HEAD",
                    self.source,
                    Some(&commit_signature(self.repo)?),
                    "branch rename rollback",
                )
                .map_err(raw_git_error)?;
                head.set_reflog("HEAD", self.repo.reflog("HEAD").map_err(raw_git_error)?)
                    .map_err(raw_git_error)?;
                head.commit().map_err(raw_git_error)?;
            }
        }
        if !shares_namespace {
            self.restore_destination(progress)?;
        }
        Ok(())
    }

    fn restore_source(&self, progress: &MoveProgress) -> Result<()> {
        if !progress.source_removed && !progress.source_log_removed {
            return Ok(());
        }
        let mut original = self.repo.transaction().map_err(raw_git_error)?;
        original.lock_ref(self.source).map_err(raw_git_error)?;
        match direct_target(self.repo, self.source)? {
            Some(tip) if tip == self.tip => {
                if progress.source_log_removed && self.source_log.fingerprint()?.is_none() {
                    self.source_log.restore()?;
                }
                return Ok(());
            }
            Some(_) => return Err(changed()),
            None => {}
        }
        let untouched = if progress.source_log_removed {
            self.source_log.fingerprint()?.is_none()
        } else {
            self.source_log.matches_saved()?
        };
        if !untouched {
            return Err(changed());
        }
        self.source_log.restore()?;
        original
            .set_target(
                self.source,
                self.tip,
                Some(&commit_signature(self.repo)?),
                "branch rename rollback",
            )
            .map_err(raw_git_error)?;
        let log = self.repo.reflog(self.source).map_err(raw_git_error)?;
        original
            .set_reflog(self.source, log)
            .map_err(raw_git_error)?;
        original.commit().map_err(raw_git_error)?;
        Ok(())
    }

    fn restore_destination(&self, progress: &MoveProgress) -> Result<()> {
        if !progress.dest_written && progress.dest_log_written.is_none() {
            return Ok(());
        }
        let mut target = self.repo.transaction().map_err(raw_git_error)?;
        target.lock_ref(self.dest).map_err(raw_git_error)?;
        if direct_target(self.repo, self.dest)?.is_none() {
            if self.dest_log.fingerprint()? == progress.dest_log_written
                || self.has_move_message(self.dest)
            {
                self.dest_log.restore()?;
                self.dest_log.prune_empty_parents()?;
            }
            return Ok(());
        }
        if !progress.dest_written || !self.owns_destination()? {
            return Err(changed());
        }
        check_linked_worktrees(self.repo, self.dest, self.dest)?;
        self.dest_log.restore()?;
        target.remove(self.dest).map_err(raw_git_error)?;
        target.commit().map_err(raw_git_error)?;
        self.dest_log.prune_empty_parents()?;
        Ok(())
    }
}

fn direct_target(repo: &Repository, reference: &str) -> Result<Option<Oid>> {
    match repo.find_reference(reference) {
        Ok(reference) => reference.target().map(Some).ok_or_else(changed),
        Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(raw_git_error(error)),
    }
}

fn changed() -> AppError {
    AppError::version_conflict(
        errors::RENAME_CHANGED,
        "The repository or branch changed. Open Rename again before applying.",
    )
}

fn invalid_name(name: &str) -> AppError {
    git_error(format!("invalid branch name: {name}"))
}

fn git_error(message: String) -> AppError {
    AppError::unknown_with(errors::GIT_ERROR, message.clone(), &[("error", message)])
}
