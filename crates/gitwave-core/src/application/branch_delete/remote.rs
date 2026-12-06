//! Delete confirmed remote-tracking branch counterparts.
mod network;

use gitwave_git::git2_adapter::raw_git_error;
use network::HistoryNetworkDeletePlan;

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

use gitwave_git::backend::{Config, Direction, ErrorCode, Oid, Remote, Repository};
use same_file::Handle;

use super::{
    delete_reference, delete_reference_checked, filesystem_error, lock_file, read_target,
    BranchDeletion, BranchTarget, DeletePlan, GitFileLock,
};
use crate::{
    application::use_cases::{selected_repo_path, workspace_sync_lock, AppContext},
    domain::{
        error::{AppError, Result},
        error_codes::git::{
            DELETE_CHANGED, DELETE_REMOTE_BRANCH_FAILED, DELETE_REMOTE_CHANGED, SYNC_CANCELLED,
        },
    },
    infrastructure::git::{
        branch::utf8_branch_name,
        credentials::InlineAuth,
        git2_adapter::open_sha1,
        history::is_remote_head,
        remote::{effective_push_url, file_push_path, CancelFlag},
    },
};

pub struct FileRemoteDeletePlan {
    workspace: String,
    repo_id: String,
    path: String,
    source: Handle,
    branch: String,
    reference: String,
    counterparts: Vec<Counterpart>,
    complete: bool,
}

struct Counterpart {
    remote: String,
    tracking: String,
    tip: Oid,
    fetch_url: String,
    push_url: String,
    directory: Destination,
}

struct Destination {
    path: PathBuf,
    identity: Handle,
}

impl FileRemoteDeletePlan {
    pub fn counterparts(&self) -> impl ExactSizeIterator<Item = &str> {
        self.counterparts
            .iter()
            .map(|target| target.remote.as_str())
    }

    /// Whether the original branch list's remote counterparts can all use
    /// the guarded file transport. An empty set offers no remote deletion.
    pub fn can_delete_all(&self) -> bool {
        self.complete && !self.counterparts.is_empty()
    }
}

pub fn prepare_file_remote_deletions(
    ctx: &AppContext,
    local: &DeletePlan,
) -> Result<FileRemoteDeletePlan> {
    let path = selected_repo_path(ctx, &local.workspace, &local.repo_id)?;
    if path != local.path {
        return Err(super::changed());
    }
    let repo = ctx.open_repo(&path)?;
    if !local.matches_directory(&repo) {
        return Err(super::changed());
    }
    let source = Handle::from_path(repo.commondir()).map_err(filesystem_error)?;
    let branch = local.local_name();
    let reference = format!("refs/heads/{branch}");
    let mut counterparts = Vec::new();
    let config = repo.config().map_err(raw_git_error)?;
    for name in repo.remotes().map_err(raw_git_error)?.iter().flatten() {
        let tracking = format!("refs/remotes/{name}/{branch}");
        let Some(BranchTarget::Direct(tip)) = read_target(&repo, &tracking)? else {
            continue;
        };
        if let Some(target) = capture_counterpart(&repo, &config, name, tracking, &reference, tip)?
        {
            counterparts.push(target);
        }
    }
    let mut matching = 0;
    let mut complete = true;
    for branch in repo
        .branches(Some(gitwave_git::backend::BranchType::Remote))
        .map_err(raw_git_error)?
    {
        let (branch, _) = branch.map_err(raw_git_error)?;
        let Some(name) = utf8_branch_name(&branch)
            .map_err(raw_git_error)?
            .filter(|name| !is_remote_head(name))
        else {
            continue;
        };
        let Some(remote) = counterpart_remote(&repo, branch.get(), name, local.local_name()) else {
            continue;
        };
        matching += 1;
        complete &= counterparts.iter().any(|target| target.remote == remote);
    }
    complete &= matching == counterparts.len();
    Ok(FileRemoteDeletePlan {
        workspace: local.workspace.clone(),
        repo_id: local.repo_id.clone(),
        path,
        source,
        branch: branch.to_owned(),
        reference,
        counterparts,
        complete,
    })
}

pub struct HistoryRemoteDeletePlan(HistoryRemoteTransport);

pub struct BranchRemoteDeletePlans {
    counterparts: Vec<HistoryRemoteDeletePlan>,
    complete: bool,
}

impl BranchRemoteDeletePlans {
    pub fn can_delete_all(&self) -> bool {
        self.complete && !self.counterparts.is_empty()
    }

    pub fn counterparts(&self) -> &[HistoryRemoteDeletePlan] {
        &self.counterparts
    }
}

/// Bind the remote counterparts offered by a local branch delete dialog.
/// Preparing the batch never contacts a remote or changes a reference.
pub fn prepare_branch_remote_deletions(
    ctx: &AppContext,
    local: &DeletePlan,
) -> Result<BranchRemoteDeletePlans> {
    let path = selected_repo_path(ctx, &local.workspace, &local.repo_id)?;
    if path != local.path {
        return Err(super::changed());
    }
    let repo = ctx.open_repo(&path)?;
    if !local.matches_directory(&repo)
        || read_target(&repo, &local.deletion.reference)?.as_ref() != Some(&local.deletion.target)
    {
        return Err(super::changed());
    }
    let mut plans = BranchRemoteDeletePlans {
        counterparts: Vec::new(),
        complete: true,
    };
    let configured = repo.remotes().map_err(raw_git_error)?;
    let mut names = HashSet::new();
    for branch in repo
        .branches(Some(gitwave_git::backend::BranchType::Remote))
        .map_err(raw_git_error)?
    {
        let (branch, _) = branch.map_err(raw_git_error)?;
        let Some(displayed) = utf8_branch_name(&branch)
            .map_err(raw_git_error)?
            .filter(|name| !is_remote_head(name))
        else {
            continue;
        };
        let local_name = local.local_name();
        let canonical_owner = displayed
            .strip_suffix(local_name)
            .and_then(|prefix| prefix.strip_suffix('/'))
            .filter(|owner| configured.iter().flatten().any(|name| name == *owner));
        let Some(expected_owner) = canonical_owner
            .or_else(|| counterpart_remote(&repo, branch.get(), displayed, local_name))
        else {
            continue;
        };
        let Some(tip) = branch.get().target() else {
            plans.complete = false;
            continue;
        };
        let plan =
            resolve_history_remote_ref(&repo, displayed, &tip.to_string()).and_then(|selected| {
                if selected.remote != expected_owner || selected.branch != local_name {
                    return Err(remote_changed(expected_owner));
                }
                prepare_remote_delete(&repo, &local.workspace, &local.repo_id, &path, selected)
            });
        match plan {
            Ok(plan) if names.insert(plan.remote().to_owned()) => plans.counterparts.push(plan),
            _ => plans.complete = false,
        }
    }
    Ok(plans)
}

enum HistoryRemoteTransport {
    File(FileRemoteDeletePlan),
    Network(HistoryNetworkDeletePlan),
}

impl HistoryRemoteDeletePlan {
    pub fn remote(&self) -> &str {
        match &self.0 {
            HistoryRemoteTransport::File(plan) => &plan.counterparts[0].remote,
            HistoryRemoteTransport::Network(plan) => plan.remote(),
        }
    }

    pub fn execute(
        &self,
        ctx: &AppContext,
        cancel: Option<CancelFlag>,
        auth: Option<&InlineAuth>,
    ) -> Result<()> {
        match &self.0 {
            HistoryRemoteTransport::File(plan) => {
                delete_prepared_file_remote(ctx, plan, self.remote(), cancel)
            }
            HistoryRemoteTransport::Network(plan) => plan.execute(ctx, cancel, auth),
        }
    }
}

/// Bind a History badge before presenting its deletion confirmation.
pub fn prepare_history_remote_delete(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    displayed: &str,
    displayed_tip: &str,
) -> Result<HistoryRemoteDeletePlan> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let selected = resolve_history_remote_ref(&repo, displayed, displayed_tip)?;
    prepare_remote_delete(&repo, workspace, repo_id, &path, selected)
}

fn prepare_remote_delete(
    repo: &Repository,
    workspace: &str,
    repo_id: &str,
    path: &str,
    selected: HistoryRemoteRef,
) -> Result<HistoryRemoteDeletePlan> {
    let remote = repo.find_remote(&selected.remote).map_err(raw_git_error)?;
    let push_url = effective_push_url(&remote, &selected.remote)?;
    if network::is_network_url(&push_url) {
        let plan = HistoryNetworkDeletePlan::prepare(
            repo,
            workspace,
            repo_id,
            path.to_owned(),
            selected,
            remote.url().map_err(raw_git_error)?.to_owned(),
            push_url,
        )?;
        return Ok(HistoryRemoteDeletePlan(HistoryRemoteTransport::Network(
            plan,
        )));
    }
    let HistoryRemoteRef {
        remote,
        branch,
        reference,
        tracking,
        tip,
    } = selected;
    let source = Handle::from_path(repo.commondir()).map_err(filesystem_error)?;
    let counterpart = capture_counterpart(
        repo,
        &repo.config().map_err(raw_git_error)?,
        &remote,
        tracking,
        &reference,
        tip,
    )?
    .ok_or_else(|| delete_failed("the selected branch has no eligible file remote"))?;
    if counterpart.directory.identity == source {
        return Err(delete_failed(
            "the push destination is the selected local repository",
        ));
    }

    let plan = FileRemoteDeletePlan {
        workspace: workspace.to_owned(),
        repo_id: repo_id.to_owned(),
        path: path.to_owned(),
        source,
        branch,
        reference,
        counterparts: vec![counterpart],
        complete: true,
    };
    Ok(HistoryRemoteDeletePlan(HistoryRemoteTransport::File(plan)))
}

fn counterpart_remote<'a>(
    repo: &Repository,
    reference: &gitwave_git::backend::Reference<'_>,
    displayed: &'a str,
    branch: &str,
) -> Option<&'a str> {
    let ownership = repo.branch_remote_name(reference.name().ok()?).ok();
    let owner = ownership.as_ref().and_then(|name| name.as_str().ok());
    let (remote, short) = owner
        .and_then(|remote| {
            // Return the part of the displayed ref that identifies its owner.
            let (prefix, suffix) = displayed.split_at_checked(remote.len())?;
            if prefix != remote {
                return None;
            }
            suffix.strip_prefix('/').map(|short| (prefix, short))
        })
        .or_else(|| displayed.split_once('/'))?;
    (short == branch).then_some(remote)
}

struct HistoryRemoteRef {
    remote: String,
    branch: String,
    reference: String,
    tracking: String,
    tip: Oid,
}

fn resolve_history_remote_ref(
    repo: &Repository,
    displayed: &str,
    displayed_tip: &str,
) -> Result<HistoryRemoteRef> {
    let tracking = format!("refs/remotes/{displayed}");
    if is_remote_head(displayed) || !gitwave_git::backend::Reference::is_valid_name(&tracking) {
        return Err(remote_changed(displayed));
    }
    let tip = Oid::from_str(displayed_tip).map_err(raw_git_error)?;
    if read_target(repo, &tracking)? != Some(BranchTarget::Direct(tip)) {
        return Err(remote_changed(displayed));
    }
    let owner = repo
        .branch_remote_name(&tracking)
        .map_err(|_| remote_changed(displayed))?;
    let remote = owner.as_str().map_err(|_| remote_changed(displayed))?;
    let branch = displayed
        .strip_prefix(remote)
        .and_then(|suffix| suffix.strip_prefix('/'))
        .ok_or_else(|| remote_changed(displayed))?;
    let reference = format!("refs/heads/{branch}");
    Ok(HistoryRemoteRef {
        remote: remote.to_owned(),
        branch: branch.to_owned(),
        reference,
        tracking,
        tip,
    })
}

fn capture_counterpart(
    repo: &Repository,
    config: &Config,
    name: &str,
    tracking: String,
    reference: &str,
    tip: Oid,
) -> Result<Option<Counterpart>> {
    if !remote_delete_config_supported(config, name)? {
        return Ok(None);
    }
    let remote = repo.find_remote(name).map_err(raw_git_error)?;
    if !owns_tracking_ref(repo, name, &tracking) || !tracks_branch(&remote, &tracking, reference)? {
        return Ok(None);
    }
    let push_url = effective_push_url(&remote, name)?;
    let Some(directory) =
        file_push_path(repo, &push_url).and_then(|path| Destination::capture(path).ok())
    else {
        return Ok(None);
    };
    Ok(Some(Counterpart {
        remote: name.to_owned(),
        tracking,
        tip,
        fetch_url: remote.url().map_err(raw_git_error)?.to_owned(),
        push_url,
        directory,
    }))
}

pub fn delete_prepared_file_remote(
    ctx: &AppContext,
    plan: &FileRemoteDeletePlan,
    remote_name: &str,
    cancel: Option<CancelFlag>,
) -> Result<()> {
    let target = plan
        .counterparts
        .iter()
        .find(|target| target.remote == remote_name)
        .ok_or_else(|| remote_changed(remote_name))?;
    let workspace = workspace_sync_lock(&plan.workspace);
    let _guard = workspace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    check_cancel(&cancel)?;
    if selected_repo_path(ctx, &plan.workspace, &plan.repo_id)? != plan.path {
        return Err(remote_changed(remote_name));
    }
    let repo = ctx.open_repo(&plan.path)?;
    let mut config_locks = HashMap::new();
    lock_source_config(&repo, &mut config_locks)?;
    let mut tracking = repo.transaction().map_err(raw_git_error)?;
    tracking.lock_ref(&target.tracking).map_err(raw_git_error)?;
    if !source_matches(&repo, plan, target)? {
        return Err(remote_changed(remote_name));
    }
    let destination =
        open_file_repo(&target.directory.path).map_err(|_| remote_changed(remote_name))?;
    require_destination(&destination, target)?;
    if !destination.is_bare() {
        return Err(delete_failed("local push requires a bare repository"));
    }
    lock_file(destination.commondir(), "config", &mut config_locks)?;
    let deletion = BranchDeletion {
        name: plan.branch.clone(),
        reference: plan.reference.clone(),
        target: BranchTarget::Direct(target.tip),
    };
    let verify_destination = |destination: &Repository| -> Result<()> {
        require_destination(destination, target)?;
        if selected_repo_path(ctx, &plan.workspace, &plan.repo_id)? != plan.path
            || !source_matches(&repo, plan, target)?
        {
            return Err(remote_changed(remote_name));
        }
        let current =
            open_file_repo(&target.directory.path).map_err(|_| remote_changed(remote_name))?;
        require_destination(&current, target)?;
        require_local_receive_policy(destination)?;
        check_cancel(&cancel)
    };
    let mut absent_on_destination = false;
    {
        let mut destination_tx = destination.transaction().map_err(raw_git_error)?;
        destination_tx
            .lock_ref(&plan.reference)
            .map_err(raw_git_error)?;
        verify_destination(&destination)?;
        if read_target(&destination, &plan.reference)?.is_none() {
            absent_on_destination = true;
        }
    }
    if !absent_on_destination {
        delete_reference(&destination, &deletion, verify_destination).map_err(|error| {
            if error.code() == DELETE_CHANGED {
                remote_changed(remote_name)
            } else {
                error
            }
        })?;
    }
    drop((tracking, config_locks));
    if let Err(error) = remove_tracking_ref(&repo, plan, target) {
        tracing::warn!(%error, remote = remote_name, "remote branch was deleted but its tracking ref could not be pruned");
    }
    Ok(())
}

fn require_destination(repo: &Repository, target: &Counterpart) -> Result<()> {
    if Handle::from_path(repo.commondir())
        .is_ok_and(|identity| identity == target.directory.identity)
    {
        Ok(())
    } else {
        Err(remote_changed(&target.remote))
    }
}

fn source_matches(
    repo: &Repository,
    plan: &FileRemoteDeletePlan,
    target: &Counterpart,
) -> Result<bool> {
    if Handle::from_path(repo.commondir()).map_err(filesystem_error)? != plan.source
        || !remote_delete_config_supported(&repo.config().map_err(raw_git_error)?, &target.remote)?
    {
        return Ok(false);
    }
    let remote = match repo.find_remote(&target.remote) {
        Ok(remote) => remote,
        Err(error) if error.code() == ErrorCode::NotFound => return Ok(false),
        Err(error) => return Err(raw_git_error(error)),
    };
    Ok(remote.url().map_err(raw_git_error)? == target.fetch_url
        && effective_push_url(&remote, &target.remote)? == target.push_url
        && owns_tracking_ref(repo, &target.remote, &target.tracking)
        && tracks_branch(&remote, &target.tracking, &plan.reference)?
        && read_target(repo, &target.tracking)? == Some(BranchTarget::Direct(target.tip)))
}

fn remote_delete_config_supported(config: &Config, remote: &str) -> Result<bool> {
    match config.get_string(&format!("remote.{remote}.receivepack")) {
        Ok(command) if command != "git-receive-pack" => return Ok(false),
        Ok(_) => {}
        Err(error) if error.code() == ErrorCode::NotFound => {}
        Err(error) => return Err(raw_git_error(error)),
    }
    for suffix in ["url", "pushurl"] {
        let key = format!("remote.{remote}.{suffix}");
        let mut entries = match config.multivar(&key, None) {
            Ok(entries) => entries,
            Err(error) if error.code() == ErrorCode::NotFound => continue,
            Err(error) => return Err(raw_git_error(error)),
        };
        let mut first: Option<Vec<u8>> = None;
        while let Some(entry) = entries.next() {
            let entry = entry.map_err(raw_git_error)?;
            if !entry.has_value() {
                return Ok(false);
            }
            let value = entry.value_bytes();
            if value.is_empty() || first.as_deref().is_some_and(|first| first != value) {
                return Ok(false);
            }
            if first.is_none() {
                first = Some(value.to_vec());
            }
        }
    }
    Ok(true)
}

fn owns_tracking_ref(repo: &Repository, remote: &str, tracking: &str) -> bool {
    repo.branch_remote_name(tracking)
        .is_ok_and(|name| name.as_str().ok() == Some(remote))
}

fn tracks_branch(remote: &Remote<'_>, tracking: &str, reference: &str) -> Result<bool> {
    let mut matches = false;
    for fetch in remote
        .refspecs()
        .filter(|spec| spec.direction() == Direction::Fetch)
    {
        if let Some(excluded) = fetch.str().map_err(raw_git_error)?.strip_prefix('^') {
            let excludes_reference = match excluded.split_once('*') {
                Some((prefix, suffix)) => reference
                    .strip_prefix(prefix)
                    .is_some_and(|remainder| remainder.ends_with(suffix)),
                None => excluded == reference,
            };
            if excludes_reference {
                return Ok(false);
            }
        } else if fetch.dst_matches(tracking) {
            if fetch
                .rtransform(tracking)
                .map_err(raw_git_error)?
                .as_str()
                .map_err(raw_git_error)?
                != reference
            {
                return Ok(false);
            }
            matches = true;
        }
    }
    Ok(matches)
}

impl Destination {
    fn capture(path: PathBuf) -> Result<Self> {
        let repo = open_file_repo(&path)?;
        if !repo.is_bare() {
            return Err(delete_failed("local push requires a bare repository"));
        }
        let identity = Handle::from_path(repo.commondir()).map_err(filesystem_error)?;
        Ok(Self { path, identity })
    }
}

fn open_file_repo(path: &Path) -> Result<Repository> {
    // Do not collapse ".." before resolving any preceding symlink.
    let physical = fs::canonicalize(path).map_err(filesystem_error)?;
    open_sha1(physical).map_err(raw_git_error)
}

fn require_local_receive_policy(repo: &Repository) -> Result<()> {
    let config = repo.config().map_err(raw_git_error)?;
    match config.get_bool("receive.denyDeletes") {
        Ok(true) => {
            return Err(delete_failed(
                "the destination has receive.denyDeletes enabled",
            ))
        }
        Ok(false) => {}
        Err(error) if error.code() == ErrorCode::NotFound => {}
        Err(error) => return Err(raw_git_error(error)),
    }
    for key in ["receive.hideRefs", "transfer.hideRefs"] {
        match config.get_entry(key) {
            Ok(_) => return Err(delete_failed("the destination has hidden-reference rules")),
            Err(error) if error.code() == ErrorCode::NotFound => {}
            Err(error) => return Err(raw_git_error(error)),
        }
    }
    match config.get_entry("receive.procReceiveRefs") {
        Ok(_) => {
            return Err(delete_failed(
                "the destination uses receive.procReceiveRefs",
            ))
        }
        Err(error) if error.code() == ErrorCode::NotFound => {}
        Err(error) => return Err(raw_git_error(error)),
    }
    let hooks = match config.get_path("core.hooksPath") {
        Ok(path) => repo.path().join(path),
        Err(error) if error.code() == ErrorCode::NotFound => repo.path().join("hooks"),
        Err(error) => return Err(raw_git_error(error)),
    };
    for name in [
        "pre-receive",
        "update",
        "proc-receive",
        "reference-transaction",
        "post-receive",
        "post-update",
    ] {
        if is_hook(&hooks.join(name))? {
            return Err(delete_failed(
                "the destination has receive or reference-transaction hooks",
            ));
        }
    }
    Ok(())
}

fn is_hook(path: &Path) -> Result<bool> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                Ok(metadata.permissions().mode() & 0o111 != 0)
            }
            #[cfg(not(unix))]
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(false)
        }
        Err(error) => Err(filesystem_error(error)),
    }
}

fn check_cancel(cancel: &Option<CancelFlag>) -> Result<()> {
    if cancel
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
    {
        return Err(AppError::network_with(
            SYNC_CANCELLED,
            "sync cancelled by user",
            &[],
        ));
    }
    Ok(())
}

fn remove_tracking_ref(
    repo: &Repository,
    plan: &FileRemoteDeletePlan,
    target: &Counterpart,
) -> Result<()> {
    remove_matching_tracking_ref(
        repo,
        &target.tracking,
        target.tip,
        &plan.source,
        &target.remote,
        |repo| source_matches(repo, plan, target),
    )
}

fn remove_matching_tracking_ref(
    repo: &Repository,
    tracking: &str,
    tip: Oid,
    source: &Handle,
    remote_name: &str,
    matches_source: impl Fn(&Repository) -> Result<bool>,
) -> Result<()> {
    let mut config_locks = HashMap::new();
    lock_source_config(repo, &mut config_locks)?;
    if !matches_source(repo)? {
        return Ok(());
    }
    let main = Repository::open(repo.commondir()).map_err(raw_git_error)?;
    let deletion = BranchDeletion {
        name: tracking
            .strip_prefix("refs/remotes/")
            .unwrap_or(tracking)
            .to_owned(),
        reference: tracking.to_owned(),
        target: BranchTarget::Direct(tip),
    };
    delete_reference_checked(
        &main,
        &deletion,
        |main| {
            if Handle::from_path(main.commondir()).is_ok_and(|current| &current == source) {
                Ok(())
            } else {
                Err(remote_changed(remote_name))
            }
        },
        || {
            if matches_source(repo)? {
                Ok(())
            } else {
                Err(remote_changed(remote_name))
            }
        },
    )
}

fn lock_source_config(repo: &Repository, locks: &mut HashMap<PathBuf, GitFileLock>) -> Result<()> {
    lock_file(repo.commondir(), "config", locks)?;
    if repo
        .config()
        .map_err(raw_git_error)?
        .open_level(gitwave_git::backend::ConfigLevel::Worktree)
        .is_ok()
    {
        lock_file(repo.path(), "config.worktree", locks)?;
    }
    Ok(())
}

fn remote_changed(remote: &str) -> AppError {
    AppError::protocol_with(
        DELETE_REMOTE_CHANGED,
        format!("the branch or push target on {remote} changed"),
        &[("remote", remote.to_owned())],
    )
}

fn delete_failed(detail: &str) -> AppError {
    AppError::network_with(
        DELETE_REMOTE_BRANCH_FAILED,
        format!("delete remote branch failed: {detail}"),
        &[("error", detail.to_owned())],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_push_paths_use_the_selected_worktree() {
        let root = tempfile::tempdir().unwrap();
        let worktree = root.path().join("worktree");
        let repo = Repository::init(&worktree).unwrap();
        let destination = file_push_path(&repo, "push.git").unwrap();
        assert_eq!(destination.file_name().unwrap(), "push.git");
        assert_eq!(
            destination.parent().unwrap().canonicalize().unwrap(),
            worktree.canonicalize().unwrap(),
        );
        assert!(file_push_path(&repo, "ssh://host/push.git").is_none());
        assert!(file_push_path(&repo, "file://host/push.git").is_none());
    }

    #[test]
    fn valueless_push_url_is_not_a_confirmable_destination() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config");
        fs::write(&path, b"[remote \"origin\"]\nurl = push.git\npushurl\n").unwrap();
        let config = Config::open(&path).unwrap();
        assert!(!remote_delete_config_supported(&config, "origin").unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn file_url_preserves_the_symlink_before_the_parent_component() {
        let root = tempfile::tempdir().unwrap();
        let real_dir = root.path().join("real/child");
        fs::create_dir_all(&real_dir).unwrap();
        std::os::unix::fs::symlink(&real_dir, root.path().join("alias")).unwrap();
        let destination = root.path().join("real/push.git");
        Repository::init_bare(&destination).unwrap();
        let decoy = root.path().join("push.git");
        Repository::init_bare(&decoy).unwrap();
        let repo = Repository::init(root.path().join("worktree")).unwrap();
        let url = format!("file://{}/alias/../push.git", root.path().display());
        let path = file_push_path(&repo, &url).unwrap();
        let expected = Handle::from_path(destination).unwrap();
        assert_eq!(Destination::capture(path).unwrap().identity, expected);
    }
}
