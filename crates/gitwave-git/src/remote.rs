//! Fetch / push / pull against a named remote (default `origin`).

mod http_delete;
mod push_target;

pub use push_target::file_push_path;
pub use push_target::{PushDestination, prepare_branch_push_destination};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteDeleteOutcome {
    Deleted,
    AlreadyAbsent,
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::{collections::HashSet, fs, io, path::Path};

use git2::{
    AutotagOption, BranchType, FetchOptions, Oid, ProxyOptions, PushOptions, Repository,
    StatusOptions,
};
use serde::Serialize;

use crate::credentials::{
    CredentialProvider, CredentialStorageSlot, GitCredentialHelper, InlineAuth,
    InlineCredentialProvider, SshAgentCredential, http_credential_origin, run_with_credentials,
};
use crate::git2_adapter::raw_git_error;
use gitwave_domain::error::{AppError, ErrorCode, ErrorParams, Result};
use gitwave_domain::error_codes as codes;

use crate::proxy::{self, ProxySnapshot};

/// Shared cancellation flag for one network sync operation. The command
/// layer flips it on timeout or user cancel; libgit2 observes it at its
/// transport checkpoints (transfer-progress callback, credential fill
/// wait) and aborts.
pub type CancelFlag = Arc<AtomicBool>;

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncOperation {
    Fetch,
    Pull,
    Push,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgress {
    pub operation: SyncOperation,
    pub received_objects: u64,
    pub total_objects: u64,
    pub received_bytes: u64,
    /// Command-invocation id stamped at the IPC boundary (`lib.rs`), so the
    /// frontend can attribute events to one operation instance. Empty when
    /// constructed; always stamped before emit.
    #[serde(default)]
    pub request_id: String,
}

/// Result of a push that recovered from non-fast-forward tag refspecs:
/// `skipped_tags` names the local tags diverged from the remote and left
/// unpushed (empty in the common all-at-once case).
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushOutcome {
    pub skipped_tags: Vec<String>,
}

fn map_git_err(e: git2::Error) -> AppError {
    match e.code() {
        git2::ErrorCode::Auth => AppError::credential_with(
            codes::git::AUTH_FAILED,
            format!("auth failed: {e}"),
            &[("error", e.to_string())],
        ),
        _ => super::git2_adapter::map_git_err(e),
    }
}

fn provider_for_url(
    url: &str,
    cancel: Option<CancelFlag>,
    storage: Option<CredentialStorageSlot>,
    proxy: &ProxySnapshot,
) -> Arc<dyn CredentialProvider> {
    if url.starts_with("git@") || url.starts_with("ssh://") {
        Arc::new(SshAgentCredential::new())
    } else {
        Arc::new(
            GitCredentialHelper::for_operation(url.to_string(), proxy.clone())
                .with_cancel(cancel)
                .with_storage(storage),
        )
    }
}

/// Pick the credential strategy for one operation: in-app entered
/// credentials (F012) win — they only cover HTTPS user/pass, so SSH URLs
/// keep agent auth — otherwise the URL decides as before.
pub(super) fn provider_for_operation(
    url: &str,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
    proxy: &ProxySnapshot,
) -> Arc<dyn CredentialProvider> {
    provider_for_operation_in(url, cancel, auth, None, proxy)
}

pub(super) fn provider_for_operation_in(
    url: &str,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
    storage: Option<CredentialStorageSlot>,
    proxy: &ProxySnapshot,
) -> Arc<dyn CredentialProvider> {
    match auth {
        Some(a) if url.starts_with("http") => Arc::new(
            InlineCredentialProvider::for_operation(url.to_string(), a, proxy.clone())
                .with_storage(storage),
        ),
        _ => provider_for_url(url, cancel, storage, proxy),
    }
}

fn remote_url(repo: &Repository, remote_name: &str) -> Result<String> {
    let remote = repo.find_remote(remote_name).map_err(map_git_err)?;
    configured_url(&remote, remote_name)
}

fn configured_url(remote: &git2::Remote<'_>, remote_name: &str) -> Result<String> {
    remote.url().ok().map(str::to_string).ok_or_else(|| {
        AppError::protocol_with(
            codes::git::REMOTE_NO_URL,
            format!("remote '{remote_name}' has no URL"),
            &[("name", remote_name.to_string())],
        )
    })
}

pub fn effective_push_url(remote: &git2::Remote<'_>, remote_name: &str) -> Result<String> {
    match remote.pushurl().map_err(map_git_err)? {
        Some(url) => Ok(url.to_owned()),
        None => configured_url(remote, remote_name),
    }
}

pub(super) fn restrict_auth_origin(
    auth: Option<&InlineAuth>,
    actual: Option<&str>,
    code: ErrorCode,
) -> Result<bool> {
    let Some(expected) = auth.and_then(|auth| auth.remote_origin.as_deref()) else {
        return Ok(false);
    };
    if actual != Some(expected) {
        let detail = "the remote authentication server changed; start the operation again";
        return Err(AppError::credential_with(
            code,
            detail,
            &[("error", detail.to_owned())],
        ));
    }
    Ok(true)
}

fn auth_params(error: &git2::Error, remote: &str, origin: Option<&str>) -> ErrorParams {
    let mut params = vec![("error", error.to_string()), ("remote", remote.to_owned())];
    if let Some(origin) = origin {
        params.push(("credential_origin", origin.to_owned()));
    }
    params
}

/// Report a cancelled operation as such instead of whatever libgit2 error
/// the abort happened to surface as.
pub(super) fn cancelled_if_flagged<T>(cancel: Option<&AtomicBool>, result: Result<T>) -> Result<T> {
    if result.is_err() && cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(AppError::network_with(
            codes::git::SYNC_CANCELLED,
            "sync cancelled by user",
            &[],
        ));
    }
    result
}

fn attach_transfer_progress<'cb>(
    mut callbacks: git2::RemoteCallbacks<'cb>,
    operation: SyncOperation,
    on_progress: &'cb Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    request_id: &'cb str,
) -> git2::RemoteCallbacks<'cb> {
    // Attach whenever there is anything to observe: progress reporting or
    // the cancel checkpoint. Returning false from the callback is the only
    // lever libgit2 offers for aborting a transfer mid-flight.
    if on_progress.is_none() && cancel.is_none() {
        return callbacks;
    }
    // Mutex makes the shared `&Fn` Sync; push retries reuse the same boxed
    // closure, so it is borrowed rather than moved.
    let progress = on_progress.as_ref().map(Mutex::new);
    let cancel = cancel.unwrap_or_default();
    callbacks.transfer_progress(move |stats| {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        if let Some(progress) = progress.as_ref()
            && let Ok(guard) = progress.lock()
        {
            guard(SyncProgress {
                operation,
                received_objects: stats.received_objects() as u64,
                total_objects: stats.total_objects() as u64,
                received_bytes: stats.received_bytes() as u64,
                // One operation instance; the frontend matches by it.
                request_id: request_id.to_string(),
            });
        }
        true
    });
    callbacks
}

/// Both libgit2 fetch and push options accept the same proxy settings.
pub(super) trait ProxyOptionsCarrier<'cb> {
    fn set_proxy_options(&mut self, proxy: ProxyOptions<'cb>);
}

impl<'cb> ProxyOptionsCarrier<'cb> for FetchOptions<'cb> {
    fn set_proxy_options(&mut self, proxy: ProxyOptions<'cb>) {
        FetchOptions::proxy_options(self, proxy);
    }
}

impl<'cb> ProxyOptionsCarrier<'cb> for PushOptions<'cb> {
    fn set_proxy_options(&mut self, proxy: ProxyOptions<'cb>) {
        PushOptions::proxy_options(self, proxy);
    }
}

pub(super) fn attach_proxy<'cb>(
    options: &mut impl ProxyOptionsCarrier<'cb>,
    snapshot: &ProxySnapshot,
) -> std::result::Result<(), git2::Error> {
    let mut proxy = ProxyOptions::new();
    // git2 keeps the owned URL when setting AUTO. Our patched libgit2
    // consumes that field only as a fallback after repository config.
    if let Some(fallback) = snapshot.libgit2_fallback() {
        proxy.url(&fallback)?;
    }
    proxy.auto();
    options.set_proxy_options(proxy);
    Ok(())
}

/// Fetch from `remote_name` (typically `origin`). Does not update the working
/// tree. Prunes the remote's own tracking refs (`refs/remotes/<name>/*`) that
/// no longer exist upstream; tags stay add-only (`AutotagOption::Auto` never
/// deletes — the shared `refs/tags/*` namespace makes per-fetch tag pruning
/// unsafe with multiple remotes, cf. git's opt-in `--prune-tags`).
pub fn fetch(
    repo: &Repository,
    remote_name: &str,
    operation: SyncOperation,
    on_progress: Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
    request_id: &str,
) -> Result<()> {
    let mut remote = repo.find_remote(remote_name).map_err(map_git_err)?;
    let url = configured_url(&remote, remote_name)?;
    let credential_origin = http_credential_origin(&url);
    let restrict_redirects = restrict_auth_origin(
        auth,
        credential_origin.as_deref(),
        codes::git::FETCH_AUTH_FAILED,
    )?;
    let proxy = proxy::snapshot();
    let creds = provider_for_operation(&url, cancel.clone(), auth, &proxy);
    let mut fo = FetchOptions::new();
    if restrict_redirects {
        fo.follow_redirects(git2::RemoteRedirect::None);
    }
    let cb = attach_transfer_progress(
        creds.callbacks(),
        operation,
        &on_progress,
        cancel.clone(),
        request_id,
    );
    fo.remote_callbacks(cb);
    fo.download_tags(AutotagOption::Auto);
    fo.prune(git2::FetchPrune::On);
    attach_proxy(&mut fo, &proxy).map_err(map_git_err)?;
    cancelled_if_flagged(
        cancel.as_deref(),
        run_with_credentials(
            &*creds,
            || remote.fetch(&[] as &[&str], Some(&mut fo), None),
            |e| {
                AppError::credential_with(
                    codes::git::FETCH_AUTH_FAILED,
                    format!("fetch auth: {e}"),
                    // The failing remote's name rides along: the F012 prompt
                    // retry targets it alone (credentials are host-scoped).
                    &auth_params(e, remote_name, credential_origin.as_deref()),
                )
            },
            |e| {
                AppError::network_with(
                    codes::git::FETCH_FAILED,
                    format!("fetch failed: {e}"),
                    &[("error", e.to_string())],
                )
            },
        ),
    )
}

/// Expected remote branch state for `--force-with-lease` pushes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushLease {
    /// Remote branch must currently point to this OID.
    Expected(Oid),
    /// Remote branch must not exist yet (no local tracking ref was seen).
    MustNotExist,
}

impl PushLease {
    /// First 7 hex characters of the expected OID, or `None` when the remote
    /// branch must not exist yet.
    pub fn short_sha(self) -> Option<String> {
        match self {
            Self::Expected(oid) => Some(oid.to_string().chars().take(7).collect()),
            Self::MustNotExist => None,
        }
    }
}

/// Resolve the local remote-tracking ref for `(remote_name, branch)` as a
/// `--force-with-lease` expectation.
pub fn resolve_push_lease(repo: &Repository, remote_name: &str, branch: &str) -> Result<PushLease> {
    let remote = repo.find_remote(remote_name).map_err(map_git_err)?;
    let source = format!("refs/heads/{branch}");
    let tracking_ref = push_target::tracking_name(&remote, &source)?
        .unwrap_or_else(|| format!("refs/remotes/{remote_name}/{branch}"));
    match repo.refname_to_id(&tracking_ref) {
        Ok(oid) => Ok(PushLease::Expected(oid)),
        Err(error) if error.code() == git2::ErrorCode::NotFound => Ok(PushLease::MustNotExist),
        Err(error) => Err(map_git_err(error)),
    }
}

/// Options controlling [`push_with_options`].
#[derive(Debug, Clone, Default)]
pub struct PushRequest {
    /// Push local tags whose target is the pushed branch's tip commit.
    pub tags: bool,
    /// Force-update the remote branch with `--force-with-lease` semantics.
    pub force: bool,
    /// Push this local branch instead of the current HEAD branch
    /// (Fork-style "push any branch from its context menu").
    pub branch: Option<String>,
    /// Exact source objects shown by a confirmation dialog.
    pub confirmed: Option<ConfirmedPush>,
    /// Selected destination from a branch-sidebar confirmation.
    pub destination: Option<PushDestination>,
    /// Snapshotted lease for `--force-with-lease`. When `None` and `force` is
    /// `true`, resolved from the local remote-tracking ref at push time.
    pub lease: Option<PushLease>,
}

#[derive(Debug, Clone)]
pub struct ConfirmedPush {
    pub tip: String,
    pub tags: Vec<PushTag>,
}

#[derive(Debug, Clone)]
pub struct PushTag {
    pub name: String,
    pub oid: Oid,
}

pub fn push_tip_tags(repo: &Repository, tip: &str) -> Result<Vec<PushTag>> {
    let tip = Oid::from_str(tip).map_err(map_git_err)?;
    let mut tags = Vec::new();
    for tag in repo.references_glob("refs/tags/*").map_err(map_git_err)? {
        let tag = tag.map_err(map_git_err)?;
        let (Ok(name), Some(oid)) = (tag.shorthand(), tag.target()) else {
            continue;
        };
        if repo
            .find_object(oid, None)
            .and_then(|object| object.peel(git2::ObjectType::Commit))
            .is_ok_and(|commit| commit.id() == tip)
        {
            tags.push(PushTag {
                name: name.to_owned(),
                oid,
            });
        }
    }
    tags.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(tags)
}

/// Push the current branch (or [`PushRequest::branch`]) to `remote_name`
/// under the same branch name.
///
/// Batch pushes (branch + all tags) that get rejected as non-fast-forward
/// are retried in isolation — branch first, then tags one by one — so a
/// single diverged tag cannot take the whole push down: the survivors land
/// and the diverged ones are reported by name in [`PushOutcome`].
pub fn push_with_options(
    repo: &Repository,
    remote_name: &str,
    opts: PushRequest,
    on_progress: &Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
    request_id: &str,
) -> Result<PushOutcome> {
    let mut remote = repo.find_remote(remote_name).map_err(map_git_err)?;
    // Git can send to a different server than the configured Fetch URL.
    let url = effective_push_url(&remote, remote_name)?;
    let mut tracking = None;
    if let Some(destination) = &opts.destination {
        destination.check(
            repo,
            remote_name,
            &url,
            opts.branch.as_deref(),
            opts.confirmed.as_ref(),
        )?;
        if let Some(file) = destination.file_transport(repo)? {
            tracking = destination.tracking_update(repo, &remote)?;
            remote = file;
        }
    }
    let credential_origin = http_credential_origin(&url);
    let restrict_redirects = restrict_auth_origin(
        auth,
        credential_origin.as_deref(),
        codes::git::PUSH_AUTH_FAILED,
    )?;
    let proxy = proxy::snapshot();
    let creds = provider_for_operation(&url, cancel.clone(), auth, &proxy);
    let branch = match opts.branch.as_deref() {
        Some(name) => {
            // Pushing an explicit branch works regardless of where HEAD is.
            repo.find_branch(name, git2::BranchType::Local)
                .map_err(map_git_err)?;
            name.to_string()
        }
        None => {
            let head = repo.head().map_err(map_git_err)?;
            if !head.is_branch() {
                return Err(AppError::protocol(
                    codes::git::PUSH_DETACHED_HEAD,
                    "cannot push detached HEAD",
                ));
            }
            head.shorthand().unwrap_or("HEAD").to_string()
        }
    };
    let branch_force = if opts.force { "+" } else { "" };
    let destination = format!("refs/heads/{branch}");
    let branch_lease = if opts.force {
        Some(match opts.lease {
            Some(lease) => lease,
            None => resolve_push_lease(repo, remote_name, &branch)?,
        })
    } else {
        None
    };
    let source_oid = match &opts.confirmed {
        Some(confirmed) => Oid::from_str(&confirmed.tip).map_err(map_git_err)?,
        None => repo.refname_to_id(&destination).map_err(map_git_err)?,
    };
    let source = match &opts.confirmed {
        Some(_) => source_oid.to_string(),
        None => destination.clone(),
    };
    // An object-ID source pins what was reviewed, including across auth and
    // non-fast-forward retries, even if an external process changes a ref.
    let mut refspecs = vec![format!("{branch_force}{source}:{destination}")];
    if opts.tags {
        let tags = match &opts.confirmed {
            Some(confirmed) => confirmed.tags.clone(),
            None => {
                let tip = repo.refname_to_id(&destination).map_err(map_git_err)?;
                push_tip_tags(repo, &tip.to_string())?
            }
        };
        for tag in tags {
            let tag_destination = format!("refs/tags/{}", tag.name);
            let source = if opts.confirmed.is_some() {
                tag.oid.to_string()
            } else {
                tag_destination.clone()
            };
            // Tags never receive a leading `+`: force-pushing a branch must
            // not implicitly overwrite diverged remote tags.
            refspecs.push(format!("{source}:{tag_destination}"));
        }
    }

    enum PushAttemptError {
        LeaseStale,
        Git(git2::Error),
    }

    // Each attempt needs fresh callbacks, and the raw git2 error is needed
    // to steer the non-fast-forward recovery — hence this instead of
    // `run_with_credentials` (approve/reject lifecycle kept identical).
    // Reject is only allowed on the first attempt: by then the credential
    // has already authenticated once (the non-fast-forward check happens
    // after negotiation), so a later 401 is transient and must not erase
    // the helper's stored credential.
    let attempt_cancel = cancel.clone();
    let branch_destination = destination.clone();
    let branch_spec_suffix = format!(":{destination}");
    let mut push_once = move |specs: &[String],
                              allow_reject: bool|
          -> std::result::Result<(), PushAttemptError> {
        let check_cancel = || {
            if attempt_cancel
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Relaxed))
            {
                return Err(git2::Error::from_str("push cancelled by user"));
            }
            Ok(())
        };
        check_cancel().map_err(PushAttemptError::Git)?;
        let refs: Vec<&str> = specs.iter().map(String::as_str).collect();
        let checks_branch_lease =
            branch_lease.is_some() && specs.iter().any(|spec| spec.ends_with(&branch_spec_suffix));
        let lease_stale = std::cell::Cell::new(false);
        let mut rejected = Vec::new();
        let result = {
            let mut po = PushOptions::new();
            if restrict_redirects {
                po.follow_redirects(git2::RemoteRedirect::None);
            }
            let mut cb = creds.callbacks();
            cb.push_negotiation(|updates| {
                check_cancel()?;
                if let Some(expected_lease) = checks_branch_lease.then_some(branch_lease).flatten()
                {
                    let branch_update = updates.iter().find(|update| {
                        update
                            .dst_refname()
                            .is_ok_and(|name| name == branch_destination)
                    });
                    let matches = match (expected_lease, branch_update) {
                        (PushLease::Expected(expected), Some(update)) => {
                            !update.src().is_zero() && update.src() == expected
                        }
                        (PushLease::Expected(expected), None) => expected == source_oid,
                        (PushLease::MustNotExist, Some(update)) => update.src().is_zero(),
                        (PushLease::MustNotExist, None) => false,
                    };
                    if !matches {
                        lease_stale.set(true);
                        return Err(git2::Error::from_str("remote branch lease mismatch"));
                    }
                }
                Ok(())
            });
            if let Some(progress) = on_progress {
                cb.push_transfer_progress(move |current, total, bytes| {
                    progress(SyncProgress {
                        operation: SyncOperation::Push,
                        received_objects: current as u64,
                        total_objects: total as u64,
                        received_bytes: bytes as u64,
                        request_id: request_id.to_owned(),
                    });
                });
            }
            cb.push_update_reference(|name, status| {
                if let Some(reason) = status {
                    rejected.push(format!("{name}: {reason}"));
                }
                Ok(())
            });
            po.remote_callbacks(cb);
            attach_proxy(&mut po, &proxy).map_err(PushAttemptError::Git)?;
            remote.push(&refs, Some(&mut po))
        };
        if lease_stale.get() {
            return Err(PushAttemptError::LeaseStale);
        }
        match result {
            Ok(()) => {
                creds.approve();
                if rejected.is_empty() {
                    Ok(())
                } else {
                    Err(PushAttemptError::Git(git2::Error::from_str(
                        &rejected.join(", "),
                    )))
                }
            }
            Err(e) => {
                if e.code() == git2::ErrorCode::Auth && allow_reject {
                    creds.reject();
                }
                Err(PushAttemptError::Git(e))
            }
        }
    };
    let surface = |err: PushAttemptError| -> AppError {
        match err {
            PushAttemptError::LeaseStale => AppError::version_conflict_with(
                codes::git::PUSH_LEASE_STALE,
                format!("remote branch '{remote_name}/{branch}' changed since your last fetch"),
                &[
                    ("remote", remote_name.to_owned()),
                    ("branch", branch.clone()),
                ],
            ),
            PushAttemptError::Git(e) => match e.code() {
                git2::ErrorCode::NotFastForward => AppError::protocol_with(
                    codes::git::PUSH_NON_FAST_FORWARD,
                    format!("push rejected (non-fast-forward): {e}"),
                    &[("error", e.to_string())],
                ),
                git2::ErrorCode::Auth => AppError::credential_with(
                    codes::git::PUSH_AUTH_FAILED,
                    format!("push auth: {e}"),
                    &auth_params(&e, remote_name, credential_origin.as_deref()),
                ),
                _ => AppError::network_with(
                    codes::git::PUSH_FAILED,
                    format!("push failed: {e}"),
                    &[("error", e.to_string())],
                ),
            },
        }
    };
    let report = |err: PushAttemptError| -> AppError {
        cancelled_if_flagged::<AppError>(cancel.as_deref(), Err(surface(err))).unwrap_err()
    };

    // Fast path: branch + tags at once. Unchanged tags are remote no-ops, so
    // the common case stays a single network push.
    match push_once(&refspecs, true) {
        Ok(()) => {
            if let (Some(destination), Some(tracking)) = (&opts.destination, tracking)
                && let Err(error) = destination.update_tracking(repo, tracking)
            {
                tracing::warn!(%error, remote = remote_name, "pushed branch but could not refresh its tracking ref");
            }
            return Ok(PushOutcome::default());
        }
        // Recovery only makes sense for a tag-conflict rejection with tags
        // enabled; everything else surfaces mapped as-is.
        Err(PushAttemptError::Git(e))
            if e.code() == git2::ErrorCode::NotFastForward && opts.tags => {}
        Err(err) => return Err(report(err)),
    }

    // Branch first: its rejection is fatal and must not be masked by tag
    // recovery (tags stay unpushed so the retry after a real fix is clean).
    if let Err(err) = push_once(std::slice::from_ref(&refspecs[0]), false) {
        return Err(report(err));
    }
    if let (Some(destination), Some(tracking)) = (&opts.destination, tracking)
        && let Err(error) = destination.update_tracking(repo, tracking)
    {
        tracing::warn!(%error, remote = remote_name, "pushed branch but could not refresh its tracking ref");
    }

    let tag_count = refspecs.len() - 1;
    if tag_count == 0 {
        return Ok(PushOutcome::default());
    }
    if push_once(&refspecs[1..], false).is_ok() {
        return Ok(PushOutcome::default());
    }
    let mut skipped_tags = Vec::new();
    for spec in &refspecs[1..] {
        match push_once(std::slice::from_ref(spec), false) {
            Ok(()) => {}
            Err(PushAttemptError::Git(e)) if e.code() == git2::ErrorCode::NotFastForward => {
                let (_, name) = spec
                    .split_once(':')
                    .expect("push refspec has a destination");
                skipped_tags.push(name.trim_start_matches("refs/tags/").to_string());
            }
            Err(err) => return Err(report(err)),
        }
    }
    Ok(PushOutcome { skipped_tags })
}

/// Remote names configured on the repository.
pub fn list_remotes(repo: &Repository) -> Result<Vec<String>> {
    let remotes = repo.remotes().map_err(map_git_err)?;
    Ok(remotes.iter().flatten().map(str::to_string).collect())
}

/// One configured remote with its URLs (`git remote -v` equivalent).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoteInfo {
    pub name: String,
    pub fetch_url: Option<String>,
    pub push_url: Option<String>,
}

impl RemoteInfo {
    fn from_remote(name: &str, remote: &git2::Remote<'_>) -> Self {
        Self {
            name: name.to_owned(),
            fetch_url: remote.url().ok().map(str::to_owned),
            push_url: remote.pushurl().ok().flatten().map(str::to_owned),
        }
    }
}

/// Configured remotes with URLs, in config order.
pub fn list_remote_details(repo: &Repository) -> Result<Vec<RemoteInfo>> {
    let names = repo.remotes().map_err(map_git_err)?;
    let mut out = Vec::new();
    for name in names.iter().flatten() {
        let remote = repo.find_remote(name).map_err(map_git_err)?;
        out.push(RemoteInfo::from_remote(name, &remote));
    }
    Ok(out)
}

fn validate_remote_name(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(AppError::protocol(
            codes::git::REMOTE_NAME_EMPTY,
            "remote name cannot be empty",
        ));
    }
    Ok(())
}

fn validate_remote_url(url: &str) -> Result<()> {
    if url.trim().is_empty() {
        return Err(AppError::protocol(
            codes::git::REMOTE_URL_EMPTY,
            "remote URL cannot be empty",
        ));
    }
    Ok(())
}

fn remote_op_err(e: git2::Error) -> AppError {
    match e.code() {
        git2::ErrorCode::NotFound => AppError::protocol_with(
            codes::git::REMOTE_NOT_FOUND,
            format!("remote not found: {e}"),
            &[("error", e.to_string())],
        ),
        git2::ErrorCode::Exists => AppError::protocol_with(
            codes::git::REMOTE_EXISTS,
            format!("remote already exists: {e}"),
            &[("error", e.to_string())],
        ),
        _ => AppError::unknown_with(
            codes::git::REMOTE_OP_FAILED,
            format!("git remote: {e}"),
            &[("error", e.to_string())],
        ),
    }
}

/// Add a remote with a fetch URL (`git remote add`).
pub fn add_remote(repo: &Repository, name: &str, url: &str) -> Result<()> {
    validate_remote_name(name)?;
    validate_remote_url(url)?;
    if repo.find_remote(name.trim()).is_ok() {
        return Err(AppError::protocol_with(
            codes::git::REMOTE_DUPLICATE,
            format!("remote '{name}' already exists"),
            &[("name", name.to_string())],
        ));
    }
    repo.remote(name.trim(), url.trim())
        .map_err(remote_op_err)?;
    Ok(())
}

/// Update a remote's fetch URL (`git remote set-url`).
pub fn set_remote_url(repo: &Repository, name: &str, url: &str) -> Result<()> {
    validate_remote_name(name)?;
    validate_remote_url(url)?;
    repo.remote_set_url(name.trim(), url.trim())
        .map_err(remote_op_err)?;
    Ok(())
}

/// Update a remote's push URL (`git remote set-url --push`).
/// The push URL defaults to the fetch URL when unset.
pub fn set_remote_push_url(repo: &Repository, name: &str, url: Option<&str>) -> Result<()> {
    validate_remote_name(name)?;
    if let Some(u) = url {
        validate_remote_url(u)?;
    }
    // libgit2 clears the key by deleting it and reports NotFound when it is
    // already absent, so check the remote separately to keep "clear" idempotent.
    repo.find_remote(name.trim()).map_err(remote_op_err)?;
    match repo.remote_set_pushurl(name.trim(), url) {
        Ok(()) => Ok(()),
        Err(e) if url.is_none() && e.code() == git2::ErrorCode::NotFound => Ok(()),
        Err(e) => Err(remote_op_err(e)),
    }
}

/// Rename a remote (`git remote rename`).
pub fn rename_remote(repo: &Repository, name: &str, new_name: &str) -> Result<()> {
    validate_remote_name(name)?;
    validate_remote_name(new_name)?;
    repo.remote_rename(name.trim(), new_name.trim())
        .map_err(remote_op_err)?;
    Ok(())
}

/// Save the changed fields from a remote form. Reject stale snapshots and
/// known rename conflicts before changing configuration.
pub fn edit_remote(
    repo: &Repository,
    original: &RemoteInfo,
    name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
) -> Result<()> {
    validate_remote_name(name)?;
    validate_remote_url(fetch_url)?;
    if let Some(url) = push_url.filter(|url| Some(*url) != original.push_url.as_deref()) {
        validate_remote_url(url)?;
    }
    find_unchanged_remote(repo, original)?;
    let rename = name != original.name;
    if rename {
        if !git2::Remote::is_valid_name(name) {
            return Err(remote_op_err(git2::Error::from_str("invalid remote name")));
        }
        match repo.find_remote(name) {
            Ok(_) => {
                return Err(AppError::protocol_with(
                    codes::git::REMOTE_DUPLICATE,
                    format!("remote '{name}' already exists"),
                    &[("name", name.to_string())],
                ));
            }
            Err(e) if e.code() == git2::ErrorCode::NotFound => {}
            Err(e) => return Err(remote_op_err(e)),
        }
        check_remote_section_change(repo, &original.name, Some(name))?;
        check_remote_rename_refs(repo, &original.name, name)?;
    }
    if Some(fetch_url) != original.fetch_url.as_deref() {
        set_remote_url(repo, &original.name, fetch_url)?;
    }
    if push_url != original.push_url.as_deref() {
        set_remote_push_url(repo, &original.name, push_url)?;
    }
    if rename {
        rename_remote(repo, &original.name, name)?;
    }
    Ok(())
}

fn find_unchanged_remote<'repo>(
    repo: &'repo Repository,
    original: &RemoteInfo,
) -> Result<git2::Remote<'repo>> {
    let current = repo.find_remote(&original.name).map_err(remote_op_err)?;
    if &RemoteInfo::from_remote(&original.name, &current) != original {
        return Err(AppError::protocol_with(
            codes::git::REMOTE_CONFIG_CHANGED,
            format!("remote '{}' changed since the form opened", original.name),
            &[("name", original.name.clone())],
        ));
    }
    Ok(current)
}

fn check_remote_section_change(
    repo: &Repository,
    old_name: &str,
    new_name: Option<&str>,
) -> Result<()> {
    let old_prefix = format!("remote.{old_name}.");
    let new_prefix = new_name.map(|name| format!("remote.{name}."));
    let config = repo.config().map_err(remote_op_err)?;
    let mut entries = config.entries(None).map_err(remote_op_err)?;
    while let Some(entry) = entries.next() {
        let entry = entry.map_err(remote_op_err)?;
        let key = entry.name().map_err(remote_op_err)?;
        if new_name.is_none()
            && key.starts_with("branch.")
            && key.ends_with(".remote")
            && entry.has_value()
            && entry.value_bytes() == old_name.as_bytes()
        {
            check_removable_upstream_key(&config, key)?;
            let branch_key = &key[..key.len() - ".remote".len()];
            check_removable_upstream_key(&config, &format!("{branch_key}.merge"))?;
        }
        // libgit2's unanchored section match includes dotted subsections.
        let safe_source = key
            .strip_prefix(&old_prefix)
            .is_some_and(|setting| !setting.contains('.'))
            && entry.level() == git2::ConfigLevel::Local
            && entry.include_depth() == 0;
        if safe_source && !entry.has_value() {
            return Err(remote_op_err(git2::Error::from_str(
                "remote configuration contains an implicit value; use an explicit value before changing the remote",
            )));
        }
        if new_prefix
            .as_ref()
            .is_some_and(|prefix| key.starts_with(prefix))
            || (key.contains(&old_prefix) && !safe_source)
        {
            return Err(remote_op_err(git2::Error::from_str(
                "remote configuration sections overlap or are defined outside the local config",
            )));
        }
    }
    Ok(())
}

fn check_removable_upstream_key(config: &git2::Config, key: &str) -> Result<()> {
    let mut values = match config.multivar(key, None) {
        Ok(values) => values,
        Err(error) if error.code() == git2::ErrorCode::NotFound => return Ok(()),
        Err(error) => return Err(remote_op_err(error)),
    };
    if let Some(entry) = values.next() {
        let entry = entry.map_err(remote_op_err)?;
        if entry.level() != git2::ConfigLevel::Local
            || entry.include_depth() != 0
            || values.next().is_some()
        {
            return Err(remote_op_err(git2::Error::from_str(
                "branch upstream configuration is shared or has multiple values",
            )));
        }
    }
    Ok(())
}

fn ref_descendant(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|tail| tail.starts_with('/'))
}

fn check_remote_rename_refs(repo: &Repository, old_name: &str, new_name: &str) -> Result<()> {
    let collides = |a: &str, b: &str| ref_descendant(a, b) || ref_descendant(b, a);
    let mut other_remotes = Vec::new();
    for name in repo.remotes().map_err(remote_op_err)?.iter().flatten() {
        if name == old_name {
            continue;
        }
        if ref_descendant(name, old_name) || collides(name, new_name) {
            return Err(remote_op_err(git2::Error::from_str(
                "remote tracking namespaces overlap",
            )));
        }
        other_remotes.push(repo.find_remote(name).map_err(remote_op_err)?);
    }

    let old_prefix = format!("refs/remotes/{old_name}/");
    let new_namespace = format!("refs/remotes/{new_name}");
    let common = repo.commondir();
    for reference in repo
        .references_glob("refs/remotes/*")
        .map_err(remote_op_err)?
    {
        let reference = reference.map_err(remote_op_err)?;
        let name = reference.name().map_err(remote_op_err)?;
        if name == new_namespace || collides(name, &new_namespace) {
            return Err(remote_op_err(git2::Error::from_str(
                "destination tracking namespace is occupied",
            )));
        }
        if let Some(suffix) = name.strip_prefix(&old_prefix) {
            if other_remotes.iter().any(|remote| {
                remote.refspecs().any(|refspec| {
                    refspec.direction() == git2::Direction::Fetch && refspec.dst_matches(name)
                })
            }) {
                return Err(remote_op_err(git2::Error::from_str(
                    "a different remote fetches into the source tracking namespace",
                )));
            }
            let destination = format!("{new_namespace}/{suffix}");
            // Check actual paths too, including case aliases and orphaned reflogs.
            check_remote_rename_target(common, &common.join(&destination))?;
            check_remote_rename_target(common, &common.join("logs").join(&destination))?;
            // libgit2 changes the configuration section before locking tracking refs.
            if common.join("packed-refs.lock").exists()
                || common.join(format!("{name}.lock")).exists()
                || common.join(format!("{destination}.lock")).exists()
            {
                return Err(remote_op_err(git2::Error::from_str(
                    "remote tracking references are locked",
                )));
            }
        }
    }
    Ok(())
}

fn check_remote_rename_target(common: &Path, target: &Path) -> Result<()> {
    for path in target.ancestors().take_while(|path| *path != common) {
        match fs::symlink_metadata(path) {
            Ok(metadata) if path != target && metadata.is_dir() => {}
            Ok(_) => {
                return Err(remote_op_err(git2::Error::from_str(
                    "destination tracking reference or reflog is occupied",
                )));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(remote_op_err(git2::Error::from_str(&error.to_string()))),
        }
    }
    Ok(())
}

/// Delete a remote (`git remote remove`).
pub fn remove_remote(repo: &Repository, name: &str) -> Result<()> {
    validate_remote_name(name)?;
    repo.remote_delete(name.trim()).map_err(remote_op_err)?;
    Ok(())
}

/// Remove the remote confirmed by the user while protecting refs outside its
/// tracking namespace and refs also claimed by another remote.
pub fn remove_remote_checked(repo: &Repository, original: &RemoteInfo) -> Result<()> {
    let current = find_unchanged_remote(repo, original)?;
    check_remote_section_change(repo, &original.name, None)?;
    let tracking = format!("refs/remotes/{}/", original.name);
    let common = repo.commondir();
    if common.join("config.lock").exists() {
        return Err(remote_op_err(git2::Error::from_str(
            "repository config is locked",
        )));
    }
    let mut other_remotes = Vec::new();
    for name in repo.remotes().map_err(remote_op_err)?.iter().flatten() {
        if name != original.name {
            other_remotes.push(repo.find_remote(name).map_err(remote_op_err)?);
        }
    }
    let mut removed = HashSet::new();
    let mut retained_targets = Vec::new();
    for reference in repo.references().map_err(remote_op_err)? {
        let reference = reference.map_err(remote_op_err)?;
        let name = reference.name().map_err(remote_op_err)?;
        // libgit2 remote_delete uses every configured refspec destination.
        if !current.refspecs().any(|spec| spec.dst_matches(name)) {
            retained_targets.extend(reference.symbolic_target_bytes().map(<[u8]>::to_vec));
            continue;
        }
        if !name.starts_with(&tracking)
            || other_remotes
                .iter()
                .any(|remote| remote.refspecs().any(|spec| spec.dst_matches(name)))
        {
            return Err(remote_op_err(git2::Error::from_str(
                "remote refspec covers references outside its exclusive tracking namespace",
            )));
        }
        if common.join("packed-refs.lock").exists() || common.join(format!("{name}.lock")).exists()
        {
            return Err(remote_op_err(git2::Error::from_str(
                "remote tracking references are locked",
            )));
        }
        removed.insert(reference.name_bytes().to_vec());
    }
    if !removed.is_empty() {
        if retained_targets
            .iter()
            .any(|target| removed.contains(target))
        {
            return Err(remote_tracking_in_use());
        }
        check_remove_worktree_heads(repo, &removed)?;
    }
    remove_remote(repo, &original.name)
}

fn remote_tracking_in_use() -> AppError {
    remote_op_err(git2::Error::from_str(
        "a retained reference or worktree HEAD uses a tracking reference",
    ))
}

fn check_remove_worktree_heads(repo: &Repository, removed: &HashSet<Vec<u8>>) -> Result<()> {
    let check_head = |repo: &Repository| {
        let mut reference = repo.find_reference("HEAD").map_err(remote_op_err)?;
        let mut visited = HashSet::new();
        while let Some(target) = reference.symbolic_target().map_err(remote_op_err)? {
            if removed.contains(target.as_bytes()) {
                return Err(remote_tracking_in_use());
            }
            if !visited.insert(target.to_owned()) {
                break;
            }
            reference = match repo.find_reference(target) {
                Ok(reference) => reference,
                Err(error) if error.code() == git2::ErrorCode::NotFound => break,
                Err(error) => return Err(remote_op_err(error)),
            };
        }
        Ok(())
    };
    check_head(repo)?;
    if repo.is_worktree() {
        check_head(&Repository::open(repo.commondir()).map_err(remote_op_err)?)?;
    }
    for name in repo.worktrees().map_err(remote_op_err)?.iter() {
        let name = name.map_err(remote_op_err)?;
        let worktree = repo.find_worktree(name).map_err(remote_op_err)?;
        if !worktree.path().exists() {
            continue;
        }
        let worktree_repo = Repository::open_from_worktree(&worktree).map_err(remote_op_err)?;
        check_head(&worktree_repo)?;
    }
    Ok(())
}

/// Delete `branch_name` on `remote_name` by pushing a bare refspec, then
/// prune the stale local remote-tracking ref (best effort).
pub fn delete_remote_branch(
    repo: &Repository,
    remote_name: &str,
    branch_name: &str,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
) -> Result<()> {
    let url = remote_url(repo, remote_name)?;
    let proxy = proxy::snapshot();
    let creds = provider_for_operation(&url, cancel.clone(), auth, &proxy);
    let mut remote = repo.find_remote(remote_name).map_err(map_git_err)?;
    let refspec = format!(":refs/heads/{branch_name}");
    let no_progress: Option<Box<dyn Fn(SyncProgress) + Send>> = None;
    let mut po = PushOptions::new();
    // No progress events here (`no_progress`), so no instance id travels.
    let cb = attach_transfer_progress(
        creds.callbacks(),
        SyncOperation::Push,
        &no_progress,
        cancel.clone(),
        "",
    );
    po.remote_callbacks(cb);
    attach_proxy(&mut po, &proxy).map_err(map_git_err)?;
    cancelled_if_flagged(
        cancel.as_deref(),
        run_with_credentials(
            &*creds,
            || remote.push(&[refspec.as_str()], Some(&mut po)),
            |e| {
                AppError::credential_with(
                    codes::git::PUSH_AUTH_FAILED,
                    format!("push auth: {e}"),
                    &[("error", e.to_string())],
                )
            },
            |e| {
                AppError::network_with(
                    codes::git::DELETE_REMOTE_BRANCH_FAILED,
                    format!("delete remote branch failed: {e}"),
                    &[("error", e.to_string())],
                )
            },
        ),
    )?;
    if let Ok(mut tracking) =
        repo.find_reference(&format!("refs/remotes/{remote_name}/{branch_name}"))
    {
        let _ = tracking.delete();
    }
    Ok(())
}

pub fn validate_delete_push_url(push_url: &str) -> Result<()> {
    if http_credential_origin(push_url).is_some() {
        http_delete::exact_endpoint(push_url)?;
    }
    Ok(())
}

struct PushDeleteTarget<'a> {
    remote_name: &'a str,
    push_url: &'a str,
    anonymous_url: &'a str,
    reference: &'a str,
    expected: Option<Oid>,
    error_code: &'static str,
    verify_effective_url: bool,
    absent_when_empty_updates: bool,
    unacknowledged_detail: &'static str,
}

fn delete_remote_ref_via_push(
    repo: &Repository,
    target: PushDeleteTarget<'_>,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
) -> Result<RemoteDeleteOutcome> {
    let PushDeleteTarget {
        remote_name,
        push_url,
        anonymous_url,
        reference,
        expected,
        error_code,
        verify_effective_url,
        absent_when_empty_updates,
        unacknowledged_detail,
    } = target;
    let changed = || {
        AppError::version_conflict_with(
            codes::git::DELETE_REMOTE_CHANGED,
            format!("the branch or push target on {remote_name} changed"),
            &[("remote", remote_name.to_owned())],
        )
    };
    // Hide the configured fetch refspec from libgit2. The caller handles any
    // local tracking ref cleanup separately.
    let mut remote = repo.remote_anonymous(anonymous_url).map_err(map_git_err)?;
    if verify_effective_url && effective_push_url(&remote, remote_name)? != push_url {
        return Err(changed());
    }
    restrict_auth_origin(auth, None, codes::git::PUSH_AUTH_FAILED)?;
    let proxy = proxy::snapshot();
    let creds = provider_for_operation(push_url, cancel.clone(), auth, &proxy);
    let progress: Option<Box<dyn Fn(SyncProgress) + Send>> = None;
    let stale = std::cell::Cell::new(false);
    let already_absent = std::cell::Cell::new(false);
    let negotiated = std::cell::Cell::new(false);
    let accepted = std::cell::Cell::new(false);
    let rejected = std::cell::RefCell::new(None::<String>);
    let mut callbacks = attach_transfer_progress(
        creds.callbacks(),
        SyncOperation::Push,
        &progress,
        cancel.clone(),
        "",
    );
    callbacks.push_negotiation(|updates| {
        if cancel
            .as_deref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
        {
            return Err(git2::Error::from_str("cancelled"));
        }
        if updates.is_empty() && absent_when_empty_updates {
            already_absent.set(true);
            return Err(git2::Error::from_str("remote reference already absent"));
        }
        let [update] = updates else {
            if expected.is_some() {
                stale.set(true);
            }
            return Err(git2::Error::from_str("unexpected remote deletion"));
        };
        if update.dst_refname()? == reference && update.dst().is_zero() && update.src().is_zero() {
            already_absent.set(true);
            return Err(git2::Error::from_str("remote reference already absent"));
        }
        if update.dst_refname()? != reference
            || !update.dst().is_zero()
            || expected.is_some_and(|oid| update.src() != oid)
        {
            if expected.is_some() {
                stale.set(true);
            }
            return Err(git2::Error::from_str("unexpected remote reference update"));
        }
        negotiated.set(true);
        Ok(())
    });
    callbacks.push_update_reference(|name, status| {
        if name != reference {
            return Err(git2::Error::from_str(
                "unexpected remote reference response",
            ));
        }
        if let Some(status) = status {
            rejected.replace(Some(status.to_owned()));
            return Err(git2::Error::from_str(
                "the server rejected the reference deletion",
            ));
        }
        if accepted.replace(true) {
            return Err(git2::Error::from_str("duplicate remote reference response"));
        }
        Ok(())
    });
    let mut options = PushOptions::new();
    options.remote_callbacks(callbacks);
    // The confirmation binds this repository URL, including its path.
    options.follow_redirects(git2::RemoteRedirect::None);
    attach_proxy(&mut options, &proxy).map_err(map_git_err)?;
    let refspec = format!(":{reference}");
    let result = run_with_credentials(
        &*creds,
        || match remote.push(&[refspec.as_str()], Some(&mut options)) {
            Ok(()) => Ok(()),
            Err(_) if already_absent.get() => Ok(()),
            Err(e) => Err(e),
        },
        |e| {
            AppError::credential_with(
                codes::git::PUSH_AUTH_FAILED,
                format!("push auth: {e}"),
                &auth_params(e, remote_name, None),
            )
        },
        |e| {
            if stale.get() {
                changed()
            } else {
                let detail = rejected.borrow().clone().unwrap_or_else(|| e.to_string());
                AppError::network_with(error_code, detail.clone(), &[("error", detail)])
            }
        },
    );
    // After negotiation a lost response may hide a completed deletion.
    // Keep the transport error so callers do not drop local state prematurely.
    if negotiated.get() {
        result?;
    } else {
        cancelled_if_flagged(cancel.as_deref(), result)?;
    }
    if already_absent.get() {
        return Ok(RemoteDeleteOutcome::AlreadyAbsent);
    }
    if accepted.get() {
        return Ok(RemoteDeleteOutcome::Deleted);
    }
    Err(AppError::network_with(
        error_code,
        unacknowledged_detail,
        &[("error", unacknowledged_detail.to_owned())],
    ))
}

/// Delete exactly the advertised branch. The server checks the old OID
/// again when it applies the push. HTTP needs a separate transport because
/// libgit2 follows same-host redirects even in `None` mode.
pub fn delete_advertised_remote_branch(
    repo: &Repository,
    remote_name: &str,
    push_url: &str,
    reference: &str,
    expected: Oid,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
) -> Result<()> {
    if http_credential_origin(push_url).is_some() {
        return http_delete::delete(
            repo,
            http_delete::DeleteTarget {
                remote: remote_name,
                push_url,
                reference,
                expected: Some(expected),
                error_code: codes::git::DELETE_REMOTE_BRANCH_FAILED,
            },
            cancel,
            auth,
        )
        .map(|_| ());
    }
    delete_remote_ref_via_push(
        repo,
        PushDeleteTarget {
            remote_name,
            push_url,
            anonymous_url: push_url,
            reference,
            expected: Some(expected),
            error_code: codes::git::DELETE_REMOTE_BRANCH_FAILED,
            verify_effective_url: true,
            absent_when_empty_updates: false,
            unacknowledged_detail: "the server did not acknowledge the branch deletion",
        },
        cancel,
        auth,
    )
    .map(|_| ())
}

/// Delete `tag_name` (`refs/tags/<tag_name>`) on `remote_name`.
/// Treats an absent remote tag as idempotent (`RemoteDeleteOutcome::AlreadyAbsent`).
pub fn delete_remote_tag(
    repo: &Repository,
    remote_name: &str,
    tag_name: &str,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
) -> Result<RemoteDeleteOutcome> {
    if tag_name.trim().is_empty() {
        return Err(AppError::protocol(
            codes::git::TAG_NAME_EMPTY,
            "tag name cannot be empty",
        ));
    }
    let reference = format!("refs/tags/{tag_name}");
    if !git2::Reference::is_valid_name(&reference) {
        let detail = format!("invalid tag name: {tag_name}");
        return Err(AppError::protocol_with(
            codes::git::DELETE_REMOTE_TAG_FAILED,
            detail.clone(),
            &[("error", detail)],
        ));
    }
    if cancel
        .as_deref()
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
    {
        return Err(AppError::network_with(
            codes::git::SYNC_CANCELLED,
            "sync cancelled by user",
            &[],
        ));
    }
    let remote = repo.find_remote(remote_name).map_err(map_git_err)?;
    let push_url = effective_push_url(&remote, remote_name)?;
    drop(remote);
    if http_credential_origin(&push_url).is_some() {
        return http_delete::delete(
            repo,
            http_delete::DeleteTarget {
                remote: remote_name,
                push_url: &push_url,
                reference: &reference,
                expected: None,
                error_code: codes::git::DELETE_REMOTE_TAG_FAILED,
            },
            cancel,
            auth,
        );
    }
    let resolved_file = file_push_path(repo, &push_url);
    let anonymous_url = match resolved_file.as_ref().and_then(|path| path.to_str()) {
        Some(path) => path,
        None => &push_url,
    };
    delete_remote_ref_via_push(
        repo,
        PushDeleteTarget {
            remote_name,
            push_url: &push_url,
            anonymous_url,
            reference: &reference,
            expected: None,
            error_code: codes::git::DELETE_REMOTE_TAG_FAILED,
            verify_effective_url: false,
            absent_when_empty_updates: true,
            unacknowledged_detail: "the server did not acknowledge the tag deletion",
        },
        cancel,
        auth,
    )
}

/// Options controlling [`pull_with_options`].
#[derive(Debug, Clone, Default)]
pub struct PullOptions {
    /// Remote-tracking branch (short name, e.g. `main`) to pull from. `None`
    /// pulls the current branch's configured upstream, falling back to
    /// `<remote>/<branch>`.
    pub branch: Option<String>,
    /// Rebase local commits onto the pulled branch instead of refusing on
    /// divergence.
    pub rebase: bool,
    /// Stash local (including untracked) changes before pulling and reapply
    /// them afterwards.
    pub stash: bool,
    /// The local branch presented in the confirmation dialog, if pinned by the caller.
    pub expected_destination: Option<String>,
}

fn verify_pull_destination(head: &git2::Reference<'_>, expected: &str) -> Result<()> {
    let actual = if head.is_branch() {
        head.shorthand().unwrap_or("HEAD")
    } else {
        "(detached)"
    };
    if actual != expected {
        return Err(AppError::version_conflict_with(
            codes::git::PULL_DESTINATION_CHANGED,
            format!("pull destination changed from '{expected}' to '{actual}'"),
            &[
                ("expected", expected.to_owned()),
                ("actual", actual.to_owned()),
            ],
        ));
    }
    Ok(())
}

/// Whether the worktree (including untracked files) has any entry.
pub fn worktree_is_dirty(repo: &Repository) -> Result<bool> {
    let mut opts = StatusOptions::new();
    opts.include_untracked(true).recurse_untracked_dirs(true);
    let statuses = repo.statuses(Some(&mut opts)).map_err(map_git_err)?;
    Ok(!statuses.is_empty())
}

/// Fetch then integrate a remote branch into the current branch.
///
/// `opts.branch` selects the remote-tracking branch; divergence either
/// rebases (`opts.rebase`) or errors. With `opts.stash`, local changes are
/// stashed before the pull and reapplied after; a failed reapply keeps the
/// stash and says so.
pub fn pull_with_options(
    repo: &mut Repository,
    remote_name: &str,
    opts: PullOptions,
    on_progress: Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
    request_id: &str,
) -> Result<()> {
    // libgit2 cannot stash an index with unmerged entries. Refuse before
    // fetching or changing the worktree, regardless of the stash option.
    if repo.index().map_err(map_git_err)?.has_conflicts() {
        return Err(AppError::version_conflict(
            codes::git::PULL_UNMERGED_INDEX,
            "resolve the unmerged files in the index before pulling; finish or abort any merge/rebase in progress",
        ));
    }
    if repo.state() != git2::RepositoryState::Clean {
        return Err(AppError::version_conflict(
            codes::git::PULL_OPERATION_IN_PROGRESS,
            "finish or abort the current Git operation before pulling",
        ));
    }
    if let Some(expected) = opts.expected_destination.as_deref() {
        verify_pull_destination(&repo.head().map_err(map_git_err)?, expected)?;
    }

    let stashed = if opts.stash && worktree_is_dirty(repo)? {
        Some(crate::stash::save_stash(
            repo,
            Some("pull: auto stash"),
            true,
        )?)
    } else {
        None
    };

    let result = pull_integrate(
        repo,
        remote_name,
        &opts,
        on_progress,
        cancel,
        auth,
        request_id,
    );
    let Some(stashed) = stashed else {
        return result;
    };
    // A checkout outside the app can complete while the transport waits.
    // Leave the original stash in place instead of applying it to that branch.
    let changed_destination = opts.expected_destination.as_deref().and_then(|expected| {
        repo.head()
            .map_err(map_git_err)
            .and_then(|head| verify_pull_destination(&head, expected))
            .err()
    });
    // A different Git process may have added or removed a stash while the
    // transport waited. Only pop position 0 when it is still our own stash.
    let stash_changed = !repo
        .refname_to_id("refs/stash")
        .is_ok_and(|oid| oid.to_string() == stashed);
    if stash_changed {
        return Err(AppError::version_conflict(
            codes::git::PULL_STASH_LIST_CHANGED,
            "the stash list changed during Pull, so automatic restoration was skipped",
        ));
    }
    if let Some(error) = changed_destination {
        let code = if result.is_ok() {
            codes::git::STASH_REAPPLY_FAILED
        } else {
            codes::git::STASH_RESTORE_FAILED
        };
        return Err(AppError::unknown_with(
            code,
            format!("{error}; the stash was kept"),
            &[("error", error.to_string())],
        ));
    }
    match result {
        Ok(()) => crate::stash::pop_stash(repo, 0).map_err(|e| {
            AppError::unknown_with(
                codes::git::STASH_REAPPLY_FAILED,
                format!("pull completed; stash re-apply failed, the stash was kept: {e}"),
                &[("error", e.to_string())],
            )
        }),
        Err(e) => {
            // Best-effort restore so a failed pull doesn't swallow changes.
            if crate::stash::pop_stash(repo, 0).is_err() {
                return Err(AppError::unknown_with(
                    codes::git::STASH_RESTORE_FAILED,
                    format!("{e}; stash re-apply also failed, the stash was kept"),
                    &[("error", e.to_string())],
                ));
            }
            Err(e)
        }
    }
}

fn pull_integrate(
    repo: &Repository,
    remote_name: &str,
    opts: &PullOptions,
    on_progress: Option<Box<dyn Fn(SyncProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
    request_id: &str,
) -> Result<()> {
    fetch(
        repo,
        remote_name,
        SyncOperation::Pull,
        on_progress,
        cancel,
        auth,
        request_id,
    )?;

    let head = repo.head().map_err(map_git_err)?;
    if let Some(expected) = opts.expected_destination.as_deref() {
        verify_pull_destination(&head, expected)?;
    }
    if !head.is_branch() {
        return Err(AppError::protocol(
            codes::git::PULL_DETACHED_HEAD,
            "cannot pull with detached HEAD",
        ));
    }
    let local_name = head.shorthand().unwrap_or("HEAD").to_string();

    let configured_upstream = if opts.branch.is_none() {
        repo.find_branch(&local_name, BranchType::Local)
            .map_err(map_git_err)?
            .upstream()
            .ok()
            .and_then(|branch| branch.into_reference().name().ok().map(str::to_owned))
    } else {
        None
    };
    let target_ref = match configured_upstream {
        Some(reference) => reference,
        None => {
            let upstream = opts.branch.as_deref().unwrap_or(&local_name);
            let remote_ref = format!("refs/heads/{upstream}");
            let remote = repo.find_remote(remote_name).map_err(raw_git_error)?;
            let mut destinations = remote
                .refspecs()
                .filter(|spec| {
                    spec.direction() == git2::Direction::Fetch && spec.src_matches(&remote_ref)
                })
                .map(|spec| {
                    spec.transform(&remote_ref)
                        .and_then(|buf| buf.as_str().map(str::to_owned))
                });
            let destination = destinations.next().transpose().map_err(raw_git_error)?;
            match destination {
                Some(destination)
                    if destinations.all(|other| other.is_ok_and(|other| other == destination)) =>
                {
                    destination
                }
                _ => {
                    return Err(AppError::protocol_with(
                        codes::git::CANNOT_RESOLVE_REF,
                        format!(
                            "Fetch configuration for '{remote_name}' does not map '{remote_ref}' to a single tracking reference."
                        ),
                        &[("ref", remote_ref)],
                    ));
                }
            }
        }
    };

    let their_oid = repo
        .find_reference(&target_ref)
        .and_then(|reference| reference.peel_to_commit())
        .map(|commit| commit.id())
        .map_err(|e| {
            AppError::protocol_with(
                codes::git::CANNOT_RESOLVE_REF,
                format!("cannot resolve '{target_ref}': {e}"),
                &[("ref", target_ref.clone()), ("error", e.to_string())],
            )
        })?;
    let annotated = repo.find_annotated_commit(their_oid).map_err(map_git_err)?;

    let (analysis, _) = repo.merge_analysis(&[&annotated]).map_err(map_git_err)?;

    if analysis.is_up_to_date() {
        return Ok(());
    }

    // Both landing paths (fast-forward and the rebase finalize) end in a
    // force checkout that would silently drop uncommitted changes in files
    // they touch — refuse like git does ("your local changes would be
    // overwritten"). The stash checkbox pre-cleans the worktree before we
    // get here, so this only fires when the user declined it.
    if !opts.stash && worktree_is_dirty(repo)? {
        return Err(AppError::protocol(
            codes::git::PULL_DIRTY_WORKTREE,
            "pull needs a clean worktree; check 'Stash and reapply' or commit first",
        ));
    }

    // Fast-forward before the rebase branch: `git pull --rebase`
    // fast-forwards too when local has no unique commits, and the previous
    // order let the rebase path swallow this case as a silent no-op.
    if analysis.is_fast_forward() {
        let refname = format!("refs/heads/{local_name}");
        let mut reference = repo.find_reference(&refname).map_err(map_git_err)?;
        reference
            .set_target(their_oid, "pull: fast-forward")
            .map_err(map_git_err)?;
        repo.set_head(&refname).map_err(map_git_err)?;
        repo.checkout_head(Some(git2::build::CheckoutBuilder::default().force()))
            .map_err(map_git_err)?;
        return Ok(());
    }

    if opts.rebase {
        let result = crate::rebase::rebase_branch(repo, &target_ref)?;
        match result.kind {
            crate::rebase::RebaseKind::Conflicts => {
                return Err(AppError::version_conflict(
                    codes::git::PULL_REBASE_CONFLICTS,
                    "pull --rebase hit conflicts; local commits were left untouched",
                ));
            }
            crate::rebase::RebaseKind::AlreadyUpToDate => return Ok(()),
            crate::rebase::RebaseKind::FastForward => {
                // rebase_branch lands a strictly-behind result itself.
                // Unreachable in practice: the fast-forward block above
                // returns first, and this arm only exists for exhaustiveness.
                return Ok(());
            }
            crate::rebase::RebaseKind::Clean => {
                // In-memory rebase leaves refs and the workdir untouched;
                // land the rewritten head on the current branch here.
                let new_head = result.new_head.ok_or_else(|| {
                    AppError::protocol(
                        codes::git::REBASE_NO_NEW_HEAD,
                        "rebase finished without a new HEAD",
                    )
                })?;
                crate::rebase::finalize_rebase(repo, &new_head)?;
                return Ok(());
            }
        }
    }

    if analysis.is_normal() {
        return Err(AppError::version_conflict(
            codes::git::PULL_NEEDS_MERGE,
            "pull would require a merge; enable Rebase or use Merge from Branches",
        ));
    }

    Err(AppError::protocol(
        codes::git::PULL_UNEXPECTED,
        "pull: unexpected merge analysis",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }
    use crate::test_helpers::build_linear_repo;
    use std::fs;

    #[test]
    fn remote_crud_roundtrip() {
        let (path, repo) = crate::test_helpers::build_linear_repo(1);
        add_remote(&repo, "origin", "https://example.com/r.git").unwrap();
        assert_eq!(
            add_remote(&repo, "origin", "git@example.com:r2.git")
                .unwrap_err()
                .category(),
            "Protocol",
            "duplicate remote must be Protocol"
        );

        let details = list_remote_details(&repo).unwrap();
        assert_eq!(details.len(), 1);
        assert_eq!(details[0].name, "origin");
        assert_eq!(
            details[0].fetch_url.as_deref(),
            Some("https://example.com/r.git")
        );
        assert!(details[0].push_url.is_none());

        set_remote_url(&repo, "origin", "https://example.com/new.git").unwrap();
        set_remote_push_url(&repo, "origin", Some("git@example.com/push.git")).unwrap();
        let d = &list_remote_details(&repo).unwrap()[0];
        assert_eq!(d.fetch_url.as_deref(), Some("https://example.com/new.git"));
        assert_eq!(d.push_url.as_deref(), Some("git@example.com/push.git"));

        rename_remote(&repo, "origin", "origin2").unwrap();
        assert!(list_remote_details(&repo).unwrap()[0].name == "origin2");

        remove_remote(&repo, "origin2").unwrap();
        assert!(list_remote_details(&repo).unwrap().is_empty());
        cleanup(&path);
    }

    #[test]
    fn clearing_push_url_is_idempotent() {
        let (path, repo) = crate::test_helpers::build_linear_repo(1);
        add_remote(&repo, "origin", "https://example.com/r.git").unwrap();

        // No push URL configured: clearing is a no-op, not an error.
        set_remote_push_url(&repo, "origin", None).unwrap();
        assert!(list_remote_details(&repo).unwrap()[0].push_url.is_none());

        set_remote_push_url(&repo, "origin", Some("git@example.com/push.git")).unwrap();
        set_remote_push_url(&repo, "origin", None).unwrap();
        assert!(list_remote_details(&repo).unwrap()[0].push_url.is_none());

        // A missing remote must still fail.
        assert_eq!(
            set_remote_push_url(&repo, "nope", None)
                .unwrap_err()
                .category(),
            "Protocol"
        );
        cleanup(&path);
    }

    #[test]
    fn edit_remote_rejects_an_unusable_name_before_updating_urls() {
        let (path, repo) = build_linear_repo(1);
        add_remote(&repo, "origin", "https://example.com/old.git").unwrap();
        add_remote(&repo, "mirror", "https://example.com/mirror.git").unwrap();
        add_remote(&repo, "origin.backup", "https://example.com/backup.git").unwrap();
        set_remote_push_url(&repo, "origin", Some("git@example.com:old.git")).unwrap();
        let before = list_remote_details(&repo).unwrap();
        let origin = before
            .iter()
            .find(|remote| remote.name == "origin")
            .unwrap();
        for name in ["mirror", "invalid name", "unused"] {
            assert!(edit_remote(&repo, origin, name, "https://example.com/new.git", None).is_err());
            assert_eq!(list_remote_details(&repo).unwrap(), before);
        }
        cleanup(&path);
    }

    #[test]
    fn edit_remote_preserves_unchanged_url_aliases_and_clears_push_override() {
        let (path, repo) = build_linear_repo(1);
        add_remote(&repo, "origin", "alias:repo.git").unwrap();
        set_remote_push_url(&repo, "origin", Some("git@example.com:push.git")).unwrap();
        let mut config = repo.config().unwrap();
        config
            .set_str("url.https://example.com/.insteadOf", "alias:")
            .unwrap();
        let original = &list_remote_details(&repo).unwrap()[0];
        assert_eq!(
            original.fetch_url.as_deref(),
            Some("https://example.com/repo.git")
        );
        edit_remote(
            &repo,
            original,
            "mirror",
            original.fetch_url.as_deref().unwrap(),
            None,
        )
        .unwrap();
        assert_eq!(
            config.get_string("remote.mirror.url").unwrap(),
            "alias:repo.git"
        );
        assert!(list_remote_details(&repo).unwrap()[0].push_url.is_none());
        cleanup(&path);
    }

    #[test]
    fn edit_remote_rejects_stale_fields() {
        let (path, repo) = build_linear_repo(1);
        add_remote(&repo, "origin", "https://example.com/old.git").unwrap();
        let original = &list_remote_details(&repo).unwrap()[0];
        set_remote_url(&repo, "origin", "https://example.com/external.git").unwrap();
        let before = list_remote_details(&repo).unwrap();
        let error = edit_remote(
            &repo,
            original,
            "mirror",
            "https://example.com/new.git",
            None,
        )
        .unwrap_err();
        assert_eq!(error.code(), codes::git::REMOTE_CONFIG_CHANGED);
        assert_eq!(list_remote_details(&repo).unwrap(), before);
        cleanup(&path);
    }

    #[test]
    fn edit_remote_checks_tracking_ref_conflicts_before_writing_config() {
        let (path, repo) = build_linear_repo(1);
        add_remote(&repo, "origin", "https://example.com/old.git").unwrap();
        let tip = repo.head().unwrap().target().unwrap();
        let source = "refs/remotes/origin/team/main";
        let destination = "refs/remotes/mirror/team/main";
        repo.reference(source, tip, false, "source").unwrap();
        add_remote(&repo, "origin/team", "https://example.com/team.git").unwrap();
        let change = |original: &RemoteInfo| {
            edit_remote(
                &repo,
                original,
                "mirror",
                "https://example.com/new.git",
                None,
            )
        };
        let original = RemoteInfo::from_remote("origin", &repo.find_remote("origin").unwrap());
        assert!(change(&original).is_err());
        // Delete only the configuration so the test retains the same tracking ref.
        let mut config = repo.config().unwrap();
        config.remove("remote.origin/team.url").unwrap();
        config.remove("remote.origin/team.fetch").unwrap();
        add_remote(&repo, "backup", "https://example.com/backup.git").unwrap();
        config
            .set_str("remote.backup.fetch", "+refs/heads/*:refs/remotes/origin/*")
            .unwrap();
        assert!(change(&original).is_err());
        config.remove("remote.backup.url").unwrap();
        config.remove("remote.backup.fetch").unwrap();
        let mut occupied = repo
            .reference(destination, tip, false, "collision")
            .unwrap();
        assert!(change(&original).is_err());
        assert_eq!(
            repo.find_reference(destination).unwrap().target(),
            Some(tip)
        );
        occupied.delete().unwrap();
        let mut case_alias = repo
            .reference("refs/remotes/MIRROR/team", tip, false, "case alias")
            .unwrap();
        if repo.commondir().join("refs/remotes/mirror/team").is_file() {
            assert!(change(&original).is_err());
            assert_eq!(repo.find_reference(source).unwrap().target(), Some(tip));
        }
        case_alias.delete().unwrap();
        let reflog = repo.commondir().join("logs").join(destination);
        fs::create_dir_all(reflog.parent().unwrap()).unwrap();
        fs::write(&reflog, b"orphaned reflog").unwrap();
        assert!(change(&original).is_err());
        assert_eq!(fs::read(&reflog).unwrap(), b"orphaned reflog");
        fs::remove_file(reflog).unwrap();
        let lock = repo.commondir().join(format!("{source}.lock"));
        fs::write(&lock, []).unwrap();
        assert!(change(&original).is_err());
        assert_eq!(list_remote_details(&repo).unwrap(), vec![original.clone()]);
        assert_eq!(repo.find_reference(source).unwrap().target(), Some(tip));
        fs::remove_file(lock).unwrap();
        change(&original).unwrap();
        assert_eq!(
            repo.find_reference(destination).unwrap().target(),
            Some(tip)
        );
        assert!(repo.find_reference(source).is_err());
        assert_eq!(
            repo.find_remote("mirror").unwrap().url().unwrap(),
            "https://example.com/new.git"
        );
        cleanup(&path);
    }

    #[test]
    fn remove_remote_checked_preserves_local_refs_and_other_remotes() {
        let (path, repo) = build_linear_repo(1);
        let tip = repo.head().unwrap().target().unwrap();
        let source = "refs/remotes/origin/main";
        let unrelated = "refs/remotes/mirror/main";
        add_remote(&repo, "origin", "file:///origin.git").unwrap();
        add_remote(&repo, "mirror", "file:///mirror.git").unwrap();
        repo.reference(source, tip, false, "source").unwrap();
        repo.reference(unrelated, tip, false, "unrelated").unwrap();
        let original = RemoteInfo::from_remote("origin", &repo.find_remote("origin").unwrap());
        let mut config = repo.config().unwrap();
        let branch = repo.head().unwrap();
        let local_ref = branch.name().unwrap();
        config
            .set_str("branch.release/v1.0.remote", "origin")
            .unwrap();
        config
            .set_str("branch.release/v1.0.merge", "refs/heads/main")
            .unwrap();
        config
            .set_str("branch.release/v1.remote", "mirror")
            .unwrap();
        config
            .set_str("branch.release/v1.merge", "refs/heads/main")
            .unwrap();

        config
            .set_str("remote.origin.push", &format!("+{local_ref}:{local_ref}"))
            .unwrap();
        assert!(remove_remote_checked(&repo, &original).is_err());
        assert_eq!(repo.head().unwrap().target(), Some(tip));
        assert_eq!(repo.find_reference(source).unwrap().target(), Some(tip));
        config.remove("remote.origin.push").unwrap();

        config
            .set_str("remote.mirror.fetch", "+refs/heads/*:refs/remotes/origin/*")
            .unwrap();
        assert!(remove_remote_checked(&repo, &original).is_err());
        assert_eq!(repo.find_reference(source).unwrap().target(), Some(tip));
        config
            .set_str("remote.mirror.fetch", "+refs/heads/*:refs/remotes/mirror/*")
            .unwrap();

        let mut alias = repo
            .reference_symbolic("refs/heads/alias", source, false, "alias")
            .unwrap();
        assert!(remove_remote_checked(&repo, &original).is_err());
        assert_eq!(alias.resolve().unwrap().target(), Some(tip));
        alias.delete().unwrap();

        let config_path = repo.commondir().join("config");
        let original_config = fs::read(&config_path).unwrap();
        let mut implicit_config = original_config.clone();
        implicit_config.extend(b"\n[remote \"origin\"]\n\tprune\n");
        fs::write(&config_path, implicit_config).unwrap();
        assert!(remove_remote_checked(&repo, &original).is_err());
        assert_eq!(repo.find_reference(source).unwrap().target(), Some(tip));
        fs::write(&config_path, original_config).unwrap();

        let included = repo.commondir().join("included");
        fs::write(&included, b"[branch \"layered\"]\n\tremote = origin\n").unwrap();
        let before_include = fs::read(&config_path).unwrap();
        let mut layered = before_include.clone();
        layered
            .extend(b"\n[include]\n\tpath = included\n[branch \"layered\"]\n\tremote = mirror\n");
        fs::write(&config_path, &layered).unwrap();
        assert!(remove_remote_checked(&repo, &original).is_err());
        assert_eq!(
            config.get_string("branch.layered.remote").unwrap(),
            "mirror"
        );
        assert_eq!(repo.find_reference(source).unwrap().target(), Some(tip));
        assert_eq!(fs::read(&config_path).unwrap(), layered);
        fs::write(&config_path, before_include).unwrap();

        let lock = repo.commondir().join(format!("{source}.lock"));
        fs::write(&lock, []).unwrap();
        assert!(remove_remote_checked(&repo, &original).is_err());
        assert_eq!(repo.find_reference(source).unwrap().target(), Some(tip));
        fs::remove_file(lock).unwrap();
        assert_eq!(
            config.get_string("branch.release/v1.0.remote").unwrap(),
            "origin"
        );
        assert_eq!(
            config.get_string("branch.release/v1.remote").unwrap(),
            "mirror"
        );

        set_remote_url(&repo, "origin", "file:///replacement.git").unwrap();
        assert_eq!(
            remove_remote_checked(&repo, &original).unwrap_err().code(),
            codes::git::REMOTE_CONFIG_CHANGED
        );
        set_remote_url(&repo, "origin", "file:///origin.git").unwrap();
        remove_remote_checked(&repo, &original).unwrap();
        assert!(repo.find_remote("origin").is_err());
        assert!(repo.find_reference(source).is_err());
        assert!(config.get_string("branch.release/v1.0.remote").is_err());
        assert!(config.get_string("branch.release/v1.0.merge").is_err());
        assert_eq!(
            config.get_string("branch.release/v1.remote").unwrap(),
            "mirror"
        );
        assert_eq!(
            config.get_string("branch.release/v1.merge").unwrap(),
            "refs/heads/main"
        );
        assert_eq!(repo.find_reference(unrelated).unwrap().target(), Some(tip));
        assert_eq!(
            repo.find_remote("mirror").unwrap().url().unwrap(),
            "file:///mirror.git"
        );
        assert_eq!(repo.head().unwrap().target(), Some(tip));
        cleanup(&path);
    }

    #[test]
    fn remove_remote_preserves_non_tracking_branch_config() {
        let (path, repo) = build_linear_repo(1);
        add_remote(&repo, "origin", "file:///origin.git").unwrap();
        add_remote(&repo, "backup", "file:///backup.git").unwrap();
        let mut config = repo.config().unwrap();
        config.set_str("branch.topic.remote", "backup").unwrap();
        config
            .set_str("branch.topic.merge", "refs/heads/main")
            .unwrap();
        config
            .set_str("branch.topic.remote.note", "origin")
            .unwrap();

        remove_remote(&repo, "origin").unwrap();

        assert_eq!(config.get_string("branch.topic.remote").unwrap(), "backup");
        assert_eq!(
            config.get_string("branch.topic.merge").unwrap(),
            "refs/heads/main"
        );
        assert_eq!(
            config.get_string("branch.topic.remote.note").unwrap(),
            "origin"
        );
        cleanup(&path);
    }

    #[test]
    fn remove_remote_checked_protects_linked_worktree_head_chains() {
        let (path, repo) = build_linear_repo(1);
        let tip = repo.head().unwrap().target().unwrap();
        let tracking = "refs/remotes/origin/main";
        add_remote(&repo, "origin", "file:///origin.git").unwrap();
        repo.reference(tracking, tip, false, "tracking").unwrap();
        let original = RemoteInfo::from_remote("origin", &repo.find_remote("origin").unwrap());
        let linked_root = tempfile::tempdir().unwrap();
        let linked = repo
            .worktree("linked", &linked_root.path().join("linked"), None)
            .unwrap();
        let linked_repo = Repository::open_from_worktree(&linked).unwrap();
        let alias = "refs/worktree/tracking-alias";
        linked_repo
            .reference_symbolic(alias, tracking, false, "alias")
            .unwrap();
        linked_repo
            .reference_symbolic("HEAD", alias, true, "head alias")
            .unwrap();
        let error = remove_remote_checked(&repo, &original).unwrap_err();
        assert!(error.message().contains("worktree HEAD"));
        assert_eq!(linked_repo.head().unwrap().target(), Some(tip));
        assert_eq!(repo.find_reference(tracking).unwrap().target(), Some(tip));
        assert!(repo.find_remote("origin").is_ok());
        cleanup(&path);
    }

    #[test]
    fn remote_ops_validate_and_error_protocol() {
        let (path, repo) = crate::test_helpers::build_linear_repo(1);
        assert_eq!(
            add_remote(&repo, " ", "https://x.git")
                .unwrap_err()
                .category(),
            "Protocol"
        );
        assert_eq!(
            add_remote(&repo, "r", " ").unwrap_err().category(),
            "Protocol"
        );
        assert_eq!(
            remove_remote(&repo, "nope").unwrap_err().category(),
            "Protocol"
        );
        assert_eq!(
            rename_remote(&repo, "nope", "x").unwrap_err().category(),
            "Protocol"
        );
        cleanup(&path);
    }

    #[test]
    fn proxy_snapshots_preserve_git_configuration_and_bypass() {
        use crate::proxy;
        use gitwave_domain::app_settings::{ProxyMode, ProxySettings};
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::time::{Duration, Instant};

        const CHILD: &str = "GITWAVE_GIT_PROXY_SNAPSHOT_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "proxy_snapshots_preserve_git_configuration_and_bypass",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env_remove("NO_PROXY")
                .env_remove("no_proxy")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            return;
        }

        let route = |listener: &TcpListener| format!("http://{}", listener.local_addr().unwrap());
        let set_proxy = |listener: &TcpListener| {
            proxy::apply_settings(&ProxySettings {
                mode: ProxyMode::Manual,
                manual_url: Some(route(listener)),
            });
            proxy::snapshot()
        };
        let first_proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let second_proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let first = set_proxy(&first_proxy);
        let second = set_proxy(&second_proxy);

        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let target = "http://fixture:placeholder@gitwave-proxy.invalid/fixture.git";
        let mut remote = repo.remote("origin", target).unwrap();
        const NOT_FOUND: &str =
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let serve = |listener: TcpListener, responses: &'static [&'static str]| {
            listener.set_nonblocking(true).unwrap();
            std::thread::spawn(move || {
                responses
                    .iter()
                    .map(|response| {
                        let deadline = Instant::now() + Duration::from_secs(3);
                        let mut stream = loop {
                            match listener.accept() {
                                Ok((stream, _)) => break stream,
                                Err(error)
                                    if error.kind() == io::ErrorKind::WouldBlock
                                        && Instant::now() < deadline =>
                                {
                                    std::thread::sleep(Duration::from_millis(10));
                                }
                                Err(error) => panic!("expected a proxy test connection: {error}"),
                            }
                        };
                        stream.set_nonblocking(false).unwrap();
                        stream
                            .set_read_timeout(Some(Duration::from_secs(3)))
                            .unwrap();
                        let mut reader = BufReader::new(&mut stream);
                        let mut request = String::new();
                        loop {
                            let start = request.len();
                            if reader.read_line(&mut request).unwrap() == 0
                                || &request[start..] == "\r\n"
                            {
                                break;
                            }
                        }
                        reader.get_mut().write_all(response.as_bytes()).unwrap();
                        request
                    })
                    .collect::<Vec<_>>()
            })
        };
        let run = |remote: &mut git2::Remote<'_>,
                   listener: TcpListener,
                   snapshot: &proxy::ProxySnapshot,
                   expected: &str| {
            let server = serve(listener, &[NOT_FOUND]);
            let mut options = FetchOptions::new();
            attach_proxy(&mut options, snapshot).unwrap();
            // The fixture deliberately stops after observing the HTTP request.
            let error = remote
                .fetch(&[] as &[&str], Some(&mut options), None)
                .unwrap_err();
            let request = server
                .join()
                .unwrap_or_else(|_| panic!("expected {expected:?}: {error}"));
            assert!(request[0].starts_with(expected), "{request:?}");
        };
        run(
            &mut remote,
            first_proxy,
            &first,
            "GET http://gitwave-proxy.invalid/fixture.git/info/refs?",
        );
        run(
            &mut remote,
            second_proxy,
            &second,
            "GET http://gitwave-proxy.invalid/fixture.git/info/refs?",
        );

        let repo_proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        repo.config()
            .unwrap()
            .set_str("remote.origin.proxy", &route(&repo_proxy))
            .unwrap();
        drop(remote);
        repo.remote_set_url("origin", "http://[2001:db8::1]/fixture.git")
            .unwrap();
        let mut remote = repo.find_remote("origin").unwrap();
        run(
            &mut remote,
            repo_proxy,
            &second,
            "GET http://[2001:db8::1]/fixture.git/info/refs?",
        );
        drop(remote);

        let direct = TcpListener::bind("127.0.0.1:0").unwrap();
        repo.config()
            .unwrap()
            .remove("remote.origin.proxy")
            .unwrap();
        let direct_url = format!("{}/fixture.git", route(&direct));
        repo.remote_set_url("origin", &direct_url).unwrap();
        let mut remote = repo.find_remote("origin").unwrap();
        run(&mut remote, direct, &second, "GET /fixture.git/info/refs?");

        if let Ok(direct) = TcpListener::bind("[::1]:0") {
            let direct_url = format!("{}/fixture.git", route(&direct));
            repo.remote_set_url("origin", &direct_url).unwrap();
            let mut remote = repo.find_remote("origin").unwrap();
            run(&mut remote, direct, &second, "GET /fixture.git/info/refs?");
        }

        // Exercise the bundled HTTP client's authentication replay across
        // two proxies. WinHTTP handles its own CONNECT exchange.
        #[cfg(not(windows))]
        {
            const CHALLENGE: &str = concat!(
                "HTTP/1.1 407 Proxy Authentication Required\r\n",
                "Proxy-Authenticate: Basic realm=fixture\r\n",
                "Content-Length: 0\r\nConnection: close\r\n\r\n",
            );
            const REDIRECT: &str = concat!(
                "HTTP/1.1 302 Found\r\n",
                "Location: https://gitwave-secondary.invalid/fixture.git/info/refs?service=git-upload-pack\r\n",
                "Content-Length: 0\r\nConnection: close\r\n\r\n",
            );
            let first = TcpListener::bind("127.0.0.1:0").unwrap();
            let second = TcpListener::bind("127.0.0.1:0").unwrap();
            let proxy_url = |user_pass, listener: &TcpListener| {
                format!("http://{user_pass}@{}", listener.local_addr().unwrap())
            };
            proxy::apply_settings(&ProxySettings {
                mode: ProxyMode::Manual,
                manual_url: Some(proxy_url("alice:one", &first)),
            });
            repo.config()
                .unwrap()
                .set_str(
                    "http.https://gitwave-secondary.invalid.proxy",
                    &proxy_url("bob:two", &second),
                )
                .unwrap();
            let first = serve(first, &[CHALLENGE, REDIRECT]);
            let second = serve(second, &[CHALLENGE, NOT_FOUND]);
            repo.remote_set_url("origin", target).unwrap();
            let mut remote = repo.find_remote("origin").unwrap();
            let mut options = FetchOptions::new();
            options.follow_redirects(git2::RemoteRedirect::All);
            attach_proxy(&mut options, &proxy::snapshot()).unwrap();
            let error = remote
                .fetch(&[] as &[&str], Some(&mut options), None)
                .unwrap_err();
            let first = first
                .join()
                .unwrap_or_else(|_| panic!("first proxy: {error}"));
            let second = second
                .join()
                .unwrap_or_else(|_| panic!("second proxy: {error}"));
            let first_auth = "Proxy-Authorization: Basic YWxpY2U6b25l";
            let second_auth = "Proxy-Authorization: Basic Ym9iOnR3bw==";
            assert!(first[1].contains(first_auth), "{first:?}");
            assert!(
                second[0].starts_with("CONNECT gitwave-secondary.invalid:443 "),
                "{second:?}"
            );
            assert!(!second[0].contains("Proxy-Authorization:"), "{second:?}");
            assert!(second[1].contains(second_auth), "{second:?}");
        }
    }

    #[test]
    fn fetch_missing_remote_errors() {
        let (path, repo) = build_linear_repo(1);
        let err = fetch(
            &repo,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            None,
            "test-req",
        )
        .expect_err("no origin");
        let _ = fs::remove_dir_all(&path);
        assert_eq!(err.category(), "Unknown");
    }

    #[test]
    fn fetch_prunes_tracking_refs_deleted_on_remote() {
        let (server_path, local_path, server, local) = cloned_from_server();
        // A `feature` branch appears on the server and is fetched, so local
        // grows a refs/remotes/origin/feature tracking ref...
        server
            .reference(
                "refs/heads/feature",
                head_oid(&server),
                true,
                "create feature",
            )
            .unwrap();
        fetch(
            &local,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();
        assert!(local.find_reference("refs/remotes/origin/feature").is_ok());

        // ...then it is deleted upstream: the next fetch must prune the
        // stale tracking ref. Namespaced refs are unaffected.
        server
            .find_reference("refs/heads/feature")
            .unwrap()
            .delete()
            .unwrap();
        fetch(
            &local,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();
        assert!(
            local.find_reference("refs/remotes/origin/feature").is_err(),
            "stale tracking ref must be pruned"
        );
        assert!(local.find_reference("refs/remotes/origin/main").is_ok());

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn fetch_prunes_slashed_tracking_ref_when_up_to_date() {
        let (server_path, local_path, server, local) = cloned_from_server();
        let tip = head_oid(&server);
        server
            .reference(
                "refs/heads/cursor/debug-pull-rebase-stash-4642",
                tip,
                true,
                "create slashed branch",
            )
            .unwrap();
        fetch(
            &local,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();
        assert!(
            local
                .find_reference("refs/remotes/origin/cursor/debug-pull-rebase-stash-4642")
                .is_ok()
        );

        server
            .find_reference("refs/heads/cursor/debug-pull-rebase-stash-4642")
            .unwrap()
            .delete()
            .unwrap();
        // `main` has no new commits (`need_pack == 0`); prune and FETCH_HEAD
        // rewrite must still run.
        fetch(
            &local,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();
        assert!(
            local
                .find_reference("refs/remotes/origin/cursor/debug-pull-rebase-stash-4642")
                .is_err(),
            "slashed stale tracking ref must be pruned even when up to date"
        );
        assert!(
            !local
                .commondir()
                .join("refs/remotes/origin/cursor")
                .exists(),
            "empty tracking ref namespace directory must be removed"
        );
        let fetch_head = fs::read_to_string(local.commondir().join("FETCH_HEAD")).unwrap();
        assert!(
            !fetch_head.contains("cursor/debug-pull-rebase-stash-4642"),
            "FETCH_HEAD must no longer list deleted branch: {fetch_head}"
        );
        assert!(local.find_reference("refs/remotes/origin/main").is_ok());
        assert!(local.find_reference("refs/remotes/origin/HEAD").is_ok());

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn fetch_prunes_packed_tracking_ref() {
        let (server_path, local_path, server, local) = cloned_from_server();
        let tip = head_oid(&server);
        server
            .reference(
                "refs/heads/cursor/packed-branch",
                tip,
                true,
                "create packed",
            )
            .unwrap();
        fetch(
            &local,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();
        local.refdb().unwrap().compress().unwrap();
        assert!(
            !local
                .commondir()
                .join("refs/remotes/origin/cursor/packed-branch")
                .exists(),
            "compress() must move loose tracking ref into packed-refs"
        );
        assert!(
            local
                .find_reference("refs/remotes/origin/cursor/packed-branch")
                .is_ok()
        );

        server
            .find_reference("refs/heads/cursor/packed-branch")
            .unwrap()
            .delete()
            .unwrap();
        fetch(
            &local,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();
        assert!(
            local
                .find_reference("refs/remotes/origin/cursor/packed-branch")
                .is_err(),
            "packed stale tracking ref must be pruned"
        );
        assert!(local.find_reference("refs/remotes/origin/main").is_ok());

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn fetch_aborts_when_cancel_flag_is_set() {
        // A set cancel flag must abort at the transfer-progress checkpoint
        // (the callback returns false) and surface as git.sync_cancelled —
        // this is the lever behind both the timeout and the cancel button.
        let (server_path, local_path, server, local) = cloned_from_server();
        // Give the fetch something to receive so the transport reports
        // progress and reaches the checkpoint.
        let tree = write_and_stage(&server, "file1.txt", "v1\n");
        make_commit(&server, &sig(), "commit 1", tree, &[head_oid(&server)]);

        let cancel = Arc::new(AtomicBool::new(true)); // pre-set: cancel wins
        let err = fetch(
            &local,
            "origin",
            SyncOperation::Fetch,
            None,
            Some(cancel),
            None,
            "test-req",
        )
        .expect_err("cancelled fetch must abort");

        assert_eq!(err.code(), codes::git::SYNC_CANCELLED);
        assert_eq!(err.category(), "Network");

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn authenticated_fetch_rejects_a_changed_credential_origin() {
        let directory = tempfile::tempdir().unwrap();
        let repo = Repository::init(directory.path()).unwrap();
        repo.remote("origin", "https://other.invalid/repo.git")
            .unwrap();
        let auth = InlineAuth::new("fixture".into(), "fixture-token".into(), true)
            .for_remote_origin("https://original.invalid".into());
        let error = fetch(
            &repo,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            Some(&auth),
            "test-req",
        )
        .expect_err("credentials must not be used after the remote origin changes");
        assert_eq!(error.code(), codes::git::FETCH_AUTH_FAILED);
        assert!(error.message().contains("authentication server changed"));
    }

    #[test]
    fn authenticated_push_uses_the_configured_push_origin() {
        let directory = tempfile::tempdir().unwrap();
        let repo = Repository::init(directory.path()).unwrap();
        repo.remote("origin", "https://reader.invalid/repo.git")
            .unwrap();
        repo.remote_set_pushurl("origin", Some("https://writer.invalid/repo.git"))
            .unwrap();
        let auth = InlineAuth::new("fixture".into(), "fixture-token".into(), false)
            .for_remote_origin("https://reader.invalid".into());
        let error = push_with_options(
            &repo,
            "origin",
            PushRequest::default(),
            &None,
            None,
            Some(&auth),
            "test-req",
        )
        .expect_err("the Fetch origin cannot authorize a distinct Push endpoint");
        assert_eq!(error.code(), codes::git::PUSH_AUTH_FAILED);
        assert!(error.message().contains("authentication server changed"));
    }

    #[test]
    fn branch_push_does_not_follow_a_reconfigured_destination_or_moved_branch() {
        let (path, repo) = build_linear_repo(2);
        let directories = tempfile::tempdir_in(path.parent().unwrap()).unwrap();
        let clone_bare = |name| {
            let directory = directories.path().join(name);
            let repo = git2::build::RepoBuilder::new()
                .bare(true)
                .clone(path.to_str().unwrap(), &directory)
                .unwrap();
            (directory, repo)
        };
        let (intended_path, intended) = clone_bare("intended.git");
        let (other_path, other) = clone_bare("other.git");
        let (read_path, read) = clone_bare("fetch.git");
        #[cfg(unix)]
        let path_to_push = {
            let alias = directories.path().join("push.git");
            std::os::unix::fs::symlink(&intended_path, &alias).unwrap();
            alias
        };
        #[cfg(not(unix))]
        let path_to_push = intended_path.clone();
        let original_url = format!(
            "../{}/{}",
            directories.path().file_name().unwrap().to_str().unwrap(),
            path_to_push.file_name().unwrap().to_str().unwrap(),
        );
        repo.remote("origin", read_path.to_str().unwrap()).unwrap();
        repo.remote_set_pushurl("origin", Some(&original_url))
            .unwrap();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let topic = head.parent(0).unwrap();
        repo.branch("topic", &topic, false).unwrap();
        let tip = topic.id().to_string();
        let destination = prepare_branch_push_destination(&repo, "origin", "topic", &tip).unwrap();
        let push = || {
            push_with_options(
                &repo,
                "origin",
                PushRequest {
                    branch: Some("topic".into()),
                    confirmed: Some(ConfirmedPush {
                        tip: tip.clone(),
                        tags: Vec::new(),
                    }),
                    destination: Some(destination.clone()),
                    ..PushRequest::default()
                },
                &None,
                None,
                None,
                "branch-menu",
            )
        };
        repo.remote_set_pushurl("origin", Some(other_path.to_str().unwrap()))
            .unwrap();
        assert_eq!(push().unwrap_err().code(), codes::git::PUSH_CHANGED);
        assert!(other.find_reference("refs/heads/topic").is_err());
        repo.remote_set_pushurl("origin", Some(&original_url))
            .unwrap();

        let saved = directories.path().join("saved.git");
        fs::rename(&intended_path, &saved).unwrap();
        fs::rename(&other_path, &intended_path).unwrap();
        assert_eq!(push().unwrap_err().code(), codes::git::PUSH_CHANGED);
        #[cfg(unix)]
        {
            fs::remove_file(&path_to_push).unwrap();
            std::os::unix::fs::symlink(&saved, &path_to_push).unwrap();
            assert_eq!(push().unwrap_err().code(), codes::git::PUSH_CHANGED);
            fs::remove_file(&path_to_push).unwrap();
            std::os::unix::fs::symlink(&intended_path, &path_to_push).unwrap();
        }
        fs::rename(&intended_path, &other_path).unwrap();
        fs::rename(&saved, &intended_path).unwrap();
        assert!(other.find_reference("refs/heads/topic").is_err());

        let reference = "refs/heads/topic";
        repo.reference(reference, head.id(), true, "moved").unwrap();
        assert_eq!(push().unwrap_err().code(), codes::git::PUSH_CHANGED);
        assert!(intended.find_reference(reference).is_err());
        repo.reference(reference, topic.id(), true, "restored")
            .unwrap();
        repo.set_head_detached(head.id()).unwrap();
        push().unwrap();
        assert_eq!(intended.refname_to_id(reference).unwrap(), topic.id());
        assert!(read.find_reference(reference).is_err());
        assert_eq!(
            repo.refname_to_id("refs/remotes/origin/topic").unwrap(),
            topic.id()
        );
        assert_eq!(repo.head().unwrap().target(), Some(head.id()));
        assert!(repo.head_detached().unwrap());
        drop((topic, head));
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn force_push_uses_only_the_confirmed_objects() {
        let (path, repo) = build_linear_repo(3);
        let server_path = path.with_extension("bare");
        let server = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(path.to_str().unwrap(), &server_path)
            .unwrap();
        repo.remote("origin", server_path.to_str().unwrap())
            .unwrap();
        let latest = repo.head().unwrap().peel_to_commit().unwrap();
        let reviewed = latest.parent(0).unwrap();
        let initial = reviewed.parent_id(0).unwrap();
        let reviewed_tag = repo
            .tag(
                "reviewed",
                reviewed.as_object(),
                &repo.signature().unwrap(),
                "reviewed annotation",
                false,
            )
            .unwrap();
        let confirmed = ConfirmedPush {
            tip: reviewed.id().to_string(),
            tags: push_tip_tags(&repo, &reviewed.id().to_string()).unwrap(),
        };

        // The branch now points at a newer commit, the reviewed tag was
        // replaced, and a second tag was added to the reviewed commit.
        repo.tag_lightweight("reviewed", latest.as_object(), true)
            .unwrap();
        repo.tag_lightweight("added-later", reviewed.as_object(), false)
            .unwrap();
        server
            .reference("refs/heads/main", initial, true, "")
            .unwrap();
        repo.reference("refs/remotes/origin/main", initial, true, "")
            .unwrap();
        server
            .reference("refs/tags/added-later", initial, false, "")
            .unwrap();

        let outcome = push_with_options(
            &repo,
            "origin",
            PushRequest {
                tags: true,
                force: true,
                branch: Some("main".into()),
                confirmed: Some(confirmed),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "test-req",
        )
        .unwrap();
        assert!(outcome.skipped_tags.is_empty());
        assert_eq!(
            server.refname_to_id("refs/heads/main").unwrap(),
            reviewed.id()
        );
        assert_eq!(
            server.refname_to_id("refs/tags/reviewed").unwrap(),
            reviewed_tag
        );
        assert_eq!(
            server.refname_to_id("refs/tags/added-later").unwrap(),
            initial
        );

        drop(reviewed);
        drop(latest);
        drop(server);
        drop(repo);
        cleanup(&server_path);
        cleanup(&path);
    }

    #[test]
    fn force_with_lease_local_and_file_transports_enforce_expected_stale_and_absent() {
        for use_file_url in [false, true] {
            let (path, repo) = build_linear_repo(2);
            let server_dir = tempfile::tempdir().unwrap();
            let server_path = server_dir.path().join("origin.git");
            let server = git2::build::RepoBuilder::new()
                .bare(true)
                .clone(path.to_str().unwrap(), &server_path)
                .unwrap();
            let remote_url = if use_file_url {
                reqwest::Url::from_directory_path(&server_path)
                    .unwrap()
                    .to_string()
            } else {
                server_path.to_str().unwrap().to_owned()
            };
            repo.remote("origin", &remote_url).unwrap();
            fetch(
                &repo,
                "origin",
                SyncOperation::Fetch,
                None,
                None,
                None,
                "lease-setup",
            )
            .unwrap();

            let original_remote_tip = server.refname_to_id("refs/heads/main").unwrap();
            let base = repo
                .find_commit(original_remote_tip)
                .unwrap()
                .parent_id(0)
                .unwrap();
            let sig = Signature::now("Lease Tester", "lease@test.invalid").unwrap();

            // Rewrite local main (diverged from remote, simulating rebase/amend).
            let base_commit = repo.find_commit(base).unwrap();
            let rewritten_tree_id = write_and_stage(&repo, "rewritten.txt", "rewritten\n");
            let rewritten_tree = repo.find_tree(rewritten_tree_id).unwrap();
            let rewritten_tip = repo
                .commit(
                    None,
                    &sig,
                    &sig,
                    "rewritten commit",
                    &rewritten_tree,
                    &[&base_commit],
                )
                .unwrap();
            repo.reference("refs/heads/main", rewritten_tip, true, "rewrite")
                .unwrap();

            // Non-force push must still fail with PUSH_NON_FAST_FORWARD.
            let non_force_err = push_with_options(
                &repo,
                "origin",
                PushRequest {
                    branch: Some("main".into()),
                    ..PushRequest::default()
                },
                &None,
                None,
                None,
                "lease-non-force",
            )
            .unwrap_err();
            assert_eq!(non_force_err.code(), codes::git::PUSH_NON_FAST_FORWARD);
            assert_eq!(
                server.refname_to_id("refs/heads/main").unwrap(),
                original_remote_tip
            );

            // AC #2: remote == lease -> force-with-lease succeeds.
            let lease = resolve_push_lease(&repo, "origin", "main").unwrap();
            assert_eq!(lease, PushLease::Expected(original_remote_tip));
            push_with_options(
                &repo,
                "origin",
                PushRequest {
                    force: true,
                    branch: Some("main".into()),
                    lease: Some(lease),
                    ..PushRequest::default()
                },
                &None,
                None,
                None,
                "lease-match",
            )
            .unwrap();
            assert_eq!(
                server.refname_to_id("refs/heads/main").unwrap(),
                rewritten_tip
            );

            // AC #3a: collaborator advances remote after our last fetch -> rejected with PUSH_LEASE_STALE.
            let collab_tree_id = server.treebuilder(None).unwrap().write().unwrap();
            let collab_tree = server.find_tree(collab_tree_id).unwrap();
            let rewritten_on_server = server.find_commit(rewritten_tip).unwrap();
            let collab_tip = server
                .commit(
                    None,
                    &sig,
                    &sig,
                    "collaborator commit",
                    &collab_tree,
                    &[&rewritten_on_server],
                )
                .unwrap();
            server
                .reference("refs/heads/main", collab_tip, true, "collab push")
                .unwrap();
            let local_next_tree_id = write_and_stage(&repo, "next.txt", "next\n");
            let local_next_tree = repo.find_tree(local_next_tree_id).unwrap();
            let local_next_tip = repo
                .commit(
                    None,
                    &sig,
                    &sig,
                    "local rewrite 2",
                    &local_next_tree,
                    &[&base_commit],
                )
                .unwrap();
            repo.reference("refs/heads/main", local_next_tip, true, "rewrite 2")
                .unwrap();
            let stale_err = push_with_options(
                &repo,
                "origin",
                PushRequest {
                    force: true,
                    branch: Some("main".into()),
                    lease: Some(PushLease::Expected(rewritten_tip)),
                    ..PushRequest::default()
                },
                &None,
                None,
                None,
                "lease-stale-advanced",
            )
            .unwrap_err();
            assert_eq!(stale_err.code(), codes::git::PUSH_LEASE_STALE);
            assert_eq!(server.refname_to_id("refs/heads/main").unwrap(), collab_tip);

            // AC #3b: remote branch deleted after our last fetch -> rejected with PUSH_LEASE_STALE.
            server
                .find_reference("refs/heads/main")
                .unwrap()
                .delete()
                .unwrap();
            let deleted_err = push_with_options(
                &repo,
                "origin",
                PushRequest {
                    force: true,
                    branch: Some("main".into()),
                    lease: Some(PushLease::Expected(rewritten_tip)),
                    ..PushRequest::default()
                },
                &None,
                None,
                None,
                "lease-stale-deleted",
            )
            .unwrap_err();
            assert_eq!(deleted_err.code(), codes::git::PUSH_LEASE_STALE);
            assert!(server.find_reference("refs/heads/main").is_err());

            // AC #4a: no local tracking ref & remote absent -> creates remote branch.
            let fresh_commit = repo.find_commit(local_next_tip).unwrap();
            repo.branch("brand-new", &fresh_commit, false).unwrap();
            assert_eq!(
                resolve_push_lease(&repo, "origin", "brand-new").unwrap(),
                PushLease::MustNotExist
            );
            push_with_options(
                &repo,
                "origin",
                PushRequest {
                    force: true,
                    branch: Some("brand-new".into()),
                    ..PushRequest::default()
                },
                &None,
                None,
                None,
                "lease-absent-create",
            )
            .unwrap();
            assert_eq!(
                server.refname_to_id("refs/heads/brand-new").unwrap(),
                local_next_tip
            );

            // AC #4b: no local tracking ref & remote already exists -> rejected with PUSH_LEASE_STALE.
            repo.branch("already-there", &fresh_commit, false).unwrap();
            server
                .reference(
                    "refs/heads/already-there",
                    collab_tip,
                    true,
                    "remote exists",
                )
                .unwrap();
            assert_eq!(
                resolve_push_lease(&repo, "origin", "already-there").unwrap(),
                PushLease::MustNotExist
            );
            let exists_err = push_with_options(
                &repo,
                "origin",
                PushRequest {
                    force: true,
                    branch: Some("already-there".into()),
                    ..PushRequest::default()
                },
                &None,
                None,
                None,
                "lease-absent-exists",
            )
            .unwrap_err();
            assert_eq!(exists_err.code(), codes::git::PUSH_LEASE_STALE);
            assert_eq!(
                server.refname_to_id("refs/heads/already-there").unwrap(),
                collab_tip
            );

            drop(fresh_commit);
            drop(local_next_tree);
            drop(rewritten_on_server);
            drop(collab_tree);
            drop(rewritten_tree);
            drop(base_commit);
            drop(server);
            drop(repo);
            cleanup(&path);
        }
    }

    #[test]
    fn force_with_lease_never_overwrites_diverged_tags() {
        let (path, repo) = build_linear_repo(2);
        let server_dir = tempfile::tempdir().unwrap();
        let server_path = server_dir.path().join("origin.git");
        let server = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(path.to_str().unwrap(), &server_path)
            .unwrap();
        repo.remote("origin", server_path.to_str().unwrap())
            .unwrap();
        fetch(
            &repo,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            None,
            "tag-setup",
        )
        .unwrap();

        let original_tip = server.refname_to_id("refs/heads/main").unwrap();
        let base = repo
            .find_commit(original_tip)
            .unwrap()
            .parent_id(0)
            .unwrap();
        let sig = Signature::now("Tag Tester", "tag@test.invalid").unwrap();

        // Remote already has v1.0 pointing at original_tip.
        server
            .reference("refs/tags/v1.0", original_tip, false, "remote tag")
            .unwrap();

        // Local rewrites main and puts both diverged v1.0 and new v1.1 on the new tip.
        let base_commit = repo.find_commit(base).unwrap();
        let tree_id = write_and_stage(&repo, "rewrite.txt", "rewrite\n");
        let tree = repo.find_tree(tree_id).unwrap();
        let rewritten_tip = repo
            .commit(None, &sig, &sig, "rewritten", &tree, &[&base_commit])
            .unwrap();
        repo.reference("refs/heads/main", rewritten_tip, true, "rewrite")
            .unwrap();
        let rewritten_obj = repo.find_object(rewritten_tip, None).unwrap();
        repo.tag_lightweight("v1.0", &rewritten_obj, true).unwrap();
        repo.tag_lightweight("v1.1", &rewritten_obj, true).unwrap();

        let outcome = push_with_options(
            &repo,
            "origin",
            PushRequest {
                tags: true,
                force: true,
                branch: Some("main".into()),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "lease-tags",
        )
        .unwrap();
        assert_eq!(outcome.skipped_tags, vec!["v1.0".to_owned()]);
        assert_eq!(
            server.refname_to_id("refs/heads/main").unwrap(),
            rewritten_tip
        );
        assert_eq!(
            server.refname_to_id("refs/tags/v1.0").unwrap(),
            original_tip,
            "diverged remote tag must not be overwritten by branch force-with-lease"
        );
        assert_eq!(
            server.refname_to_id("refs/tags/v1.1").unwrap(),
            rewritten_tip,
            "non-diverged tag should still be pushed"
        );

        drop(rewritten_obj);
        drop(tree);
        drop(base_commit);
        drop(server);
        drop(repo);
        cleanup(&path);
    }

    #[test]
    fn resolve_push_lease_handles_ssh_remote_and_tracking_refs() {
        let (path, repo) = build_linear_repo(1);
        let tip = repo.head().unwrap().peel_to_commit().unwrap().id();
        repo.remote("origin", "ssh://git@example.invalid/team/repo.git")
            .unwrap();
        assert_eq!(
            resolve_push_lease(&repo, "origin", "main").unwrap(),
            PushLease::MustNotExist
        );
        assert_eq!(PushLease::MustNotExist.short_sha(), None);

        repo.reference("refs/remotes/origin/main", tip, true, "fetched")
            .unwrap();
        let lease = resolve_push_lease(&repo, "origin", "main").unwrap();
        assert_eq!(lease, PushLease::Expected(tip));
        assert_eq!(lease.short_sha().as_deref(), Some(&tip.to_string()[..7]));

        // Custom fetch refspec (+refs/heads/*:refs/remotes/custom/*)
        repo.remote_with_fetch(
            "custom-remote",
            "ssh://git@example.invalid/team/custom.git",
            "+refs/heads/*:refs/remotes/custom/*",
        )
        .unwrap();
        assert_eq!(
            resolve_push_lease(&repo, "custom-remote", "main").unwrap(),
            PushLease::MustNotExist
        );
        repo.reference("refs/remotes/custom/main", tip, true, "custom fetched")
            .unwrap();
        assert_eq!(
            resolve_push_lease(&repo, "custom-remote", "main").unwrap(),
            PushLease::Expected(tip)
        );

        drop(repo);
        cleanup(&path);
    }

    #[test]
    fn force_with_lease_up_to_date_branch_and_cancel_behave_correctly() {
        let (path, repo) = build_linear_repo(2);
        let server_dir = tempfile::tempdir().unwrap();
        let server_path = server_dir.path().join("origin.git");
        let server = git2::build::RepoBuilder::new()
            .bare(true)
            .clone(path.to_str().unwrap(), &server_path)
            .unwrap();
        repo.remote("origin", server_path.to_str().unwrap())
            .unwrap();
        fetch(
            &repo,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            None,
            "up-to-date-setup",
        )
        .unwrap();

        let tip = server.refname_to_id("refs/heads/main").unwrap();
        let tip_obj = repo.find_object(tip, None).unwrap();
        repo.tag_lightweight("v2.0", &tip_obj, true).unwrap();

        // Branch is already up-to-date (local == remote == expected): force-with-lease
        // with tags must succeed rather than misreporting PUSH_LEASE_STALE.
        let outcome = push_with_options(
            &repo,
            "origin",
            PushRequest {
                tags: true,
                force: true,
                branch: Some("main".into()),
                lease: Some(PushLease::Expected(tip)),
                ..PushRequest::default()
            },
            &None,
            None,
            None,
            "up-to-date-force-tags",
        )
        .unwrap();
        assert!(outcome.skipped_tags.is_empty());
        assert_eq!(server.refname_to_id("refs/tags/v2.0").unwrap(), tip);

        // Pre-set cancel flag must report SYNC_CANCELLED, not PUSH_LEASE_STALE.
        let cancel = Arc::new(AtomicBool::new(true));
        let err = push_with_options(
            &repo,
            "origin",
            PushRequest {
                force: true,
                branch: Some("main".into()),
                lease: Some(PushLease::MustNotExist),
                ..PushRequest::default()
            },
            &None,
            Some(cancel),
            None,
            "lease-cancelled",
        )
        .unwrap_err();
        assert_eq!(err.code(), codes::git::SYNC_CANCELLED);

        drop(tip_obj);
        drop(server);
        drop(repo);
        cleanup(&path);
    }

    // ─── pull --rebase regressions ───────────────────────────────────────
    // The rebase branch of `pull_integrate` used to drop the in-memory
    // rebase's `new_head` and return Ok, reporting success while the
    // branch never moved.

    use crate::test_helpers::{make_commit, write_and_stage};
    use git2::Signature;

    /// Server repo at commit 0 plus a clone of it (`origin` → server path,
    /// local branch `main`). Caller removes both paths.
    fn cloned_from_server() -> (
        std::path::PathBuf,
        std::path::PathBuf,
        Repository,
        Repository,
    ) {
        let (server_path, server) = build_linear_repo(1);
        let local_path = server_path.with_extension("clone");
        let local = Repository::clone(server_path.to_str().unwrap(), &local_path).unwrap();
        // Clone doesn't copy the server's repo config, so on Windows runners
        // the global `core.autocrlf=true` would make checkouts write CRLF
        // and break the exact-content assertions below (same reason
        // test_helpers::configure_user pins it on fresh repos).
        local
            .config()
            .unwrap()
            .set_str("core.autocrlf", "false")
            .unwrap();
        // The clone's own checkout already ran under the global config and
        // left CRLF files behind — re-checkout with the pin in effect so the
        // worktree is LF and `worktree_is_dirty` sees it as clean.
        local
            .checkout_head(Some(git2::build::CheckoutBuilder::default().force()))
            .unwrap();
        (server_path, local_path, server, local)
    }

    fn sig() -> Signature<'static> {
        Signature::now("Test", "test@local").unwrap()
    }

    fn head_oid(repo: &Repository) -> git2::Oid {
        repo.head().unwrap().peel_to_commit().unwrap().id()
    }

    #[test]
    fn pull_keeps_the_stash_when_destination_changes_during_fetch() {
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let initial = head_oid(&local);
        local
            .branch("external", &local.find_commit(initial).unwrap(), false)
            .unwrap();
        let tree = write_and_stage(&server, "remote.txt", "upstream\n");
        make_commit(&server, &sig(), "upstream", tree, &[initial]);
        fs::write(local_path.join("untracked.txt"), "keep in stash\n").unwrap();

        let path = local_path.clone();
        let switched = AtomicBool::new(false);
        let progress = Box::new(move |_: SyncProgress| {
            if !switched.swap(true, Ordering::Relaxed) {
                Repository::open(&path)
                    .unwrap()
                    .set_head("refs/heads/external")
                    .unwrap();
            }
        });
        let error = pull_with_options(
            &mut local,
            "origin",
            PullOptions {
                stash: true,
                expected_destination: Some("main".into()),
                ..PullOptions::default()
            },
            Some(progress),
            None,
            None,
            "changed-during-transfer",
        )
        .unwrap_err();
        assert_eq!(error.code(), codes::git::STASH_RESTORE_FAILED);
        assert_eq!(local.head().unwrap().shorthand().unwrap(), "external");
        assert_eq!(local.refname_to_id("refs/heads/main").unwrap(), initial);
        assert_eq!(head_oid(&local), initial);
        assert!(!local_path.join("untracked.txt").exists());
        assert!(!local_path.join("remote.txt").exists());
        assert!(local.refname_to_id("refs/stash").is_ok());
        crate::stash::pop_stash(&mut local, 0).unwrap();
        assert_eq!(
            fs::read_to_string(local_path.join("untracked.txt")).unwrap(),
            "keep in stash\n"
        );

        drop(local);
        drop(server);
        let _ = fs::remove_dir_all(&local_path);
        let _ = fs::remove_dir_all(&server_path);
    }

    #[test]
    fn pull_leaves_an_externally_added_stash_and_its_own_stash() {
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let initial = head_oid(&local);
        let tree = write_and_stage(&server, "remote.txt", "upstream\n");
        let upstream = make_commit(&server, &sig(), "upstream", tree, &[initial]);
        fs::write(local_path.join("original.txt"), "original\n").unwrap();
        let path = local_path.clone();
        let created = AtomicBool::new(false);
        let progress = Box::new(move |_: SyncProgress| {
            if !created.swap(true, Ordering::Relaxed) {
                let mut repo = Repository::open(&path).unwrap();
                fs::write(path.join("external.txt"), "external\n").unwrap();
                crate::stash::save_stash(&mut repo, Some("external stash"), true).unwrap();
            }
        });
        let error = pull_with_options(
            &mut local,
            "origin",
            PullOptions {
                stash: true,
                ..PullOptions::default()
            },
            Some(progress),
            None,
            None,
            "external-stash",
        )
        .unwrap_err();
        assert_eq!(error.code(), codes::git::PULL_STASH_LIST_CHANGED);
        assert_eq!(head_oid(&local), upstream);
        assert!(!local_path.join("original.txt").exists());
        assert!(!local_path.join("external.txt").exists());
        let stashes = crate::stash::list_stashes(&mut local).unwrap();
        assert_eq!(stashes.len(), 2);
        assert!(stashes[0].message.ends_with("external stash"));
        assert!(stashes[1].message.ends_with("pull: auto stash"));

        drop(local);
        drop(server);
        let _ = fs::remove_dir_all(&local_path);
        let _ = fs::remove_dir_all(&server_path);
    }

    /// One commit on each side of the clone: local adds `local.txt`,
    /// server adds `file1.txt`.
    fn diverge(server: &Repository, local: &Repository) -> git2::Oid {
        let local_tree = write_and_stage(local, "local.txt", "local\n");
        let _local_tip = make_commit(
            local,
            &sig(),
            "local commit",
            local_tree,
            &[head_oid(local)],
        );
        let server_tree = write_and_stage(server, "file1.txt", "v1\n");
        make_commit(server, &sig(), "commit 1", server_tree, &[head_oid(server)])
    }

    fn rebase_opts(stash: bool) -> PullOptions {
        PullOptions {
            branch: Some("main".into()),
            rebase: true,
            stash,
            expected_destination: None,
        }
    }

    #[test]
    fn pull_refuses_unmerged_index_before_stashing_or_fetching() {
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let local_tree = write_and_stage(&local, "file0.txt", "local\n");
        make_commit(
            &local,
            &sig(),
            "local edit",
            local_tree,
            &[head_oid(&local)],
        );
        let server_tree = write_and_stage(&server, "file0.txt", "remote\n");
        let server_tip = make_commit(
            &server,
            &sig(),
            "remote edit",
            server_tree,
            &[head_oid(&server)],
        );
        let before = head_oid(&local);
        local
            .find_remote("origin")
            .unwrap()
            .fetch(&["main"], None, None)
            .unwrap();
        let annotated = local.find_annotated_commit(server_tip).unwrap();
        local.merge(&[&annotated], None, None).unwrap();
        drop(annotated);
        assert!(local.index().unwrap().has_conflicts());
        let conflicted_content = fs::read(local_path.join("file0.txt")).unwrap();
        let tracked_before = local
            .find_reference("refs/remotes/origin/main")
            .unwrap()
            .target()
            .unwrap();
        let newer_tree = write_and_stage(&server, "newer.txt", "newer\n");
        make_commit(
            &server,
            &sig(),
            "newer remote commit",
            newer_tree,
            &[head_oid(&server)],
        );

        for stash in [false, true] {
            let err = pull_with_options(
                &mut local,
                "origin",
                rebase_opts(stash),
                None,
                None,
                None,
                "test-req",
            )
            .expect_err("unmerged index must refuse pull");
            assert_eq!(err.code(), codes::git::PULL_UNMERGED_INDEX);
            assert_eq!(head_oid(&local), before);
            assert!(local.index().unwrap().has_conflicts());
            assert_eq!(
                fs::read(local_path.join("file0.txt")).unwrap(),
                conflicted_content
            );
            assert_eq!(
                local
                    .find_reference("refs/remotes/origin/main")
                    .unwrap()
                    .target()
                    .unwrap(),
                tracked_before,
                "pull must not fetch while conflicts are unresolved"
            );
            assert!(crate::stash::list_stashes(&mut local).unwrap().is_empty());
        }

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn pull_refuses_merge_in_progress_with_resolved_index() {
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let server_tip = diverge(&server, &local);
        local
            .find_remote("origin")
            .unwrap()
            .fetch(&["main"], None, None)
            .unwrap();
        let annotated = local.find_annotated_commit(server_tip).unwrap();
        local.merge(&[&annotated], None, None).unwrap();
        drop(annotated);
        assert!(!local.index().unwrap().has_conflicts());
        assert_eq!(local.state(), git2::RepositoryState::Merge);

        let err = pull_with_options(
            &mut local,
            "origin",
            rebase_opts(true),
            None,
            None,
            None,
            "test-req",
        )
        .expect_err("unfinished merge must refuse pull");
        assert_eq!(err.code(), codes::git::PULL_OPERATION_IN_PROGRESS);
        assert_eq!(local.state(), git2::RepositoryState::Merge);

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn pull_rebase_fast_forwards_when_local_is_behind() {
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let tree = write_and_stage(&server, "file1.txt", "v1\n");
        let server_tip = make_commit(&server, &sig(), "commit 1", tree, &[head_oid(&server)]);

        pull_with_options(
            &mut local,
            "origin",
            rebase_opts(false),
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();

        assert_eq!(
            head_oid(&local),
            server_tip,
            "rebase pull must fast-forward"
        );
        assert_eq!(
            fs::read_to_string(local_path.join("file1.txt")).unwrap(),
            "v1\n"
        );
        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn pull_rebase_rewrites_diverged_local_commits() {
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let _local_tip = head_oid(&local);
        let server_tip = diverge(&server, &local);

        pull_with_options(
            &mut local,
            "origin",
            rebase_opts(false),
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();

        let head = local.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(
            head.parent(0).unwrap().id(),
            server_tip,
            "the local commit must sit on the server tip"
        );
        assert_ne!(head.id(), _local_tip, "the local commit must be rewritten");
        assert_eq!(
            fs::read_to_string(local_path.join("local.txt")).unwrap(),
            "local\n"
        );
        assert_eq!(
            fs::read_to_string(local_path.join("file1.txt")).unwrap(),
            "v1\n"
        );
        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn pull_rebase_refuses_dirty_worktree() {
        let (server_path, local_path, server, mut local) = cloned_from_server();
        diverge(&server, &local);
        fs::write(local.workdir().unwrap().join("local.txt"), "dirty\n").unwrap();
        let before = head_oid(&local);

        let err = pull_with_options(
            &mut local,
            "origin",
            rebase_opts(false),
            None,
            None,
            None,
            "test-req",
        )
        .expect_err("dirty worktree must refuse");

        assert_eq!(err.category(), "Protocol");
        assert_eq!(head_oid(&local), before, "HEAD must not move");
        assert_eq!(
            fs::read_to_string(local_path.join("local.txt")).unwrap(),
            "dirty\n"
        );
        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn pull_rebase_refuses_dirty_worktree_even_when_fast_forwardable() {
        // Regression for the guard order: a fast-forwardable pull with
        // rebase checked must refuse before its force checkout, not clobber
        // the dirty file.
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let tree = write_and_stage(&server, "file1.txt", "v1\n");
        make_commit(&server, &sig(), "commit 1", tree, &[head_oid(&server)]);
        fs::write(local.workdir().unwrap().join("file0.txt"), "dirty\n").unwrap();
        let before = head_oid(&local);

        let err = pull_with_options(
            &mut local,
            "origin",
            rebase_opts(false),
            None,
            None,
            None,
            "test-req",
        )
        .expect_err("dirty worktree must refuse even when fast-forwardable");

        assert_eq!(err.category(), "Protocol");
        assert_eq!(head_oid(&local), before, "HEAD must not move");
        assert_eq!(
            fs::read_to_string(local_path.join("file0.txt")).unwrap(),
            "dirty\n"
        );
        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn pull_uses_the_full_ref_mapped_by_fetch() {
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let tree = write_and_stage(&server, "file1.txt", "v1\n");
        make_commit(&server, &sig(), "commit 1", tree, &[head_oid(&server)]);
        local
            .config()
            .unwrap()
            .set_str("remote.origin.fetch", "+refs/heads/*:refs/remotes/custom/*")
            .unwrap();
        let old_head = local.head().unwrap().peel_to_commit().unwrap();
        local.branch("origin/main", &old_head, false).unwrap();
        drop(old_head);

        let options = PullOptions {
            branch: Some("main".into()),
            ..PullOptions::default()
        };
        pull_with_options(&mut local, "origin", options, None, None, None, "test-req").unwrap();

        assert_eq!(head_oid(&local), head_oid(&server));
        assert_eq!(
            local.refname_to_id("refs/remotes/custom/main").unwrap(),
            head_oid(&server)
        );
        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn pull_fast_forward_refuses_dirty_worktree() {
        // Plain pull shares the guard: a fast-forward's force checkout must
        // not drop uncommitted changes either.
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let tree = write_and_stage(&server, "file1.txt", "v1\n");
        make_commit(&server, &sig(), "commit 1", tree, &[head_oid(&server)]);
        fs::write(local.workdir().unwrap().join("file0.txt"), "dirty\n").unwrap();
        let before = head_oid(&local);

        let opts = PullOptions {
            branch: Some("main".into()),
            rebase: false,
            stash: false,
            expected_destination: None,
        };
        let err = pull_with_options(&mut local, "origin", opts, None, None, None, "test-req")
            .expect_err("dirty worktree must refuse plain pull too");

        assert_eq!(err.category(), "Protocol");
        assert_eq!(head_oid(&local), before, "HEAD must not move");
        assert_eq!(
            fs::read_to_string(local_path.join("file0.txt")).unwrap(),
            "dirty\n"
        );
        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn pull_rebase_with_stash_keeps_local_changes() {
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let server_tip = diverge(&server, &local);
        // Keep the same byte length as the committed "local\n" so this covers
        // racy same-size/same-mtime stash saves against the index stamp.
        fs::write(local.workdir().unwrap().join("local.txt"), "dirty\n").unwrap();

        pull_with_options(
            &mut local,
            "origin",
            rebase_opts(true),
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();

        assert_eq!(
            local
                .head()
                .unwrap()
                .peel_to_commit()
                .unwrap()
                .parent(0)
                .unwrap()
                .id(),
            server_tip
        );
        assert_eq!(
            fs::read_to_string(local_path.join("local.txt")).unwrap(),
            "dirty\n",
            "stashed change must be reapplied"
        );
        assert_eq!(
            fs::read_to_string(local_path.join("file1.txt")).unwrap(),
            "v1\n"
        );
        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn pull_prunes_stale_remote_tracking_refs() {
        let (server_path, local_path, server, mut local) = cloned_from_server();
        let base = head_oid(&server);
        server
            .reference("refs/heads/cursor/stale", base, true, "stale branch")
            .unwrap();
        fetch(
            &local,
            "origin",
            SyncOperation::Fetch,
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();
        assert!(
            local
                .find_reference("refs/remotes/origin/cursor/stale")
                .is_ok()
        );

        server
            .find_reference("refs/heads/cursor/stale")
            .unwrap()
            .delete()
            .unwrap();
        let tree = write_and_stage(&server, "upstream.txt", "next\n");
        let next_tip = make_commit(&server, &sig(), "upstream", tree, &[base]);

        pull_with_options(
            &mut local,
            "origin",
            PullOptions {
                branch: Some("main".into()),
                rebase: false,
                stash: false,
                expected_destination: None,
            },
            None,
            None,
            None,
            "test-req",
        )
        .unwrap();

        assert_eq!(head_oid(&local), next_tip);
        assert!(
            local
                .find_reference("refs/remotes/origin/cursor/stale")
                .is_err(),
            "pull must prune stale tracking refs via fetch"
        );

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    fn http_pkt_line(data: &str) -> String {
        format!("{:04x}{data}", data.len() + 4)
    }

    fn spawn_mock_http_tag_server(
        responses: Vec<(&'static str, &'static str, Vec<u8>)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let origin = format!("http://{addr}");
        let handle = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (status, headers, body) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let n = stream.read(&mut chunk).unwrap();
                    assert!(n > 0);
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
                let content_len = head
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while buf.len() < header_end + content_len {
                    let n = stream.read(&mut chunk).unwrap();
                    assert!(n > 0);
                    buf.extend_from_slice(&chunk[..n]);
                }
                requests.push(String::from_utf8_lossy(&buf).into_owned());
                let reply = format!(
                    "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
                stream.flush().unwrap();
            }
            requests
        });
        (origin, handle)
    }

    #[test]
    fn delete_remote_tag_deletes_lightweight_and_annotated_tags_on_local_bare_remote() {
        let server_dir = tempfile::tempdir().unwrap();
        let server = Repository::init_bare(server_dir.path()).unwrap();
        let (local_path, local) = build_linear_repo(1);
        let head = head_oid(&local);
        local
            .remote("origin", server_dir.path().to_str().unwrap())
            .unwrap();
        local
            .tag_lightweight("lw-tag", &local.find_object(head, None).unwrap(), false)
            .unwrap();
        local
            .tag(
                "ann-tag",
                &local.find_object(head, None).unwrap(),
                &sig(),
                "annotated\n",
                false,
            )
            .unwrap();
        local
            .find_remote("origin")
            .unwrap()
            .push(
                &[
                    "refs/heads/main:refs/heads/main",
                    "refs/tags/lw-tag:refs/tags/lw-tag",
                    "refs/tags/ann-tag:refs/tags/ann-tag",
                ],
                None,
            )
            .unwrap();
        assert!(server.find_reference("refs/tags/lw-tag").is_ok());
        assert!(server.find_reference("refs/tags/ann-tag").is_ok());

        let lw = delete_remote_tag(&local, "origin", "lw-tag", None, None).unwrap();
        assert_eq!(lw, RemoteDeleteOutcome::Deleted);
        assert!(server.find_reference("refs/tags/lw-tag").is_err());

        let ann = delete_remote_tag(&local, "origin", "ann-tag", None, None).unwrap();
        assert_eq!(ann, RemoteDeleteOutcome::Deleted);
        assert!(server.find_reference("refs/tags/ann-tag").is_err());

        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn delete_remote_tag_is_idempotent_when_absent_on_remote() {
        let (server_path, local_path, _server, local) = cloned_from_server();
        let outcome = delete_remote_tag(&local, "origin", "does-not-exist", None, None).unwrap();
        assert_eq!(outcome, RemoteDeleteOutcome::AlreadyAbsent);

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn delete_remote_tag_respects_cancel_flag() {
        let (server_path, local_path, server, local) = cloned_from_server();
        let head = head_oid(&server);
        server
            .tag_lightweight("keep-me", &server.find_object(head, None).unwrap(), false)
            .unwrap();
        let cancel = Arc::new(AtomicBool::new(true));
        let err = delete_remote_tag(&local, "origin", "keep-me", Some(cancel), None).unwrap_err();
        assert_eq!(err.code(), codes::git::SYNC_CANCELLED);
        assert!(server.find_reference("refs/tags/keep-me").is_ok());

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn delete_remote_tag_over_http_handles_present_absent_rejection_and_auth() {
        let (server_path, local_path, _server, local) = cloned_from_server();
        let oid = head_oid(&local).to_string();

        // 1. Present tag -> Deleted
        let adv = format!(
            "{}0000{}{}0000",
            http_pkt_line("# service=git-receive-pack\n"),
            http_pkt_line(&format!("{oid} refs/heads/main\0report-status\n")),
            http_pkt_line(&format!("{oid} refs/tags/v1.0.0\n")),
        )
        .into_bytes();
        let ok_report = format!(
            "{}{}0000",
            http_pkt_line("unpack ok\n"),
            http_pkt_line("ok refs/tags/v1.0.0\n"),
        )
        .into_bytes();
        let (origin, handle) = spawn_mock_http_tag_server(vec![
            (
                "200 OK",
                "Content-Type: application/x-git-receive-pack-advertisement\r\n",
                adv.clone(),
            ),
            (
                "200 OK",
                "Content-Type: application/x-git-receive-pack-result\r\n",
                ok_report,
            ),
        ]);
        local
            .remote_set_pushurl("origin", Some(&format!("{origin}/repo.git")))
            .unwrap();
        let mut cfg = local.config().unwrap();
        cfg.set_str(&format!("http.{origin}/repo.git.proxy"), "")
            .unwrap();

        let auth = InlineAuth::new("alice".into(), "secret".into(), false)
            .for_remote_origin(origin.clone());
        let outcome = delete_remote_tag(&local, "origin", "v1.0.0", None, Some(&auth)).unwrap();
        assert_eq!(outcome, RemoteDeleteOutcome::Deleted);
        let reqs = handle.join().unwrap();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[1].contains(&format!("{oid} {} refs/tags/v1.0.0\0", Oid::ZERO_SHA1)));

        // 2. Absent tag -> AlreadyAbsent without POST
        let absent_adv = format!(
            "{}0000{}0000",
            http_pkt_line("# service=git-receive-pack\n"),
            http_pkt_line(&format!("{oid} refs/heads/main\0report-status\n")),
        )
        .into_bytes();
        let (origin, handle) = spawn_mock_http_tag_server(vec![(
            "200 OK",
            "Content-Type: application/x-git-receive-pack-advertisement\r\n",
            absent_adv,
        )]);
        local
            .remote_set_pushurl("origin", Some(&format!("{origin}/repo.git")))
            .unwrap();
        local
            .config()
            .unwrap()
            .set_str(&format!("http.{origin}/repo.git.proxy"), "")
            .unwrap();
        let auth = InlineAuth::new("alice".into(), "secret".into(), false)
            .for_remote_origin(origin.clone());
        let outcome = delete_remote_tag(&local, "origin", "v1.0.0", None, Some(&auth)).unwrap();
        assert_eq!(outcome, RemoteDeleteOutcome::AlreadyAbsent);
        assert_eq!(handle.join().unwrap().len(), 1);

        // 3. Server rejects protected tag -> DELETE_REMOTE_TAG_FAILED with server reason
        let ng_report = format!(
            "{}{}0000",
            http_pkt_line("unpack ok\n"),
            http_pkt_line("ng refs/tags/v1.0.0 protected tag\n"),
        )
        .into_bytes();
        let (origin, handle) = spawn_mock_http_tag_server(vec![
            (
                "200 OK",
                "Content-Type: application/x-git-receive-pack-advertisement\r\n",
                adv,
            ),
            (
                "200 OK",
                "Content-Type: application/x-git-receive-pack-result\r\n",
                ng_report,
            ),
        ]);
        local
            .remote_set_pushurl("origin", Some(&format!("{origin}/repo.git")))
            .unwrap();
        local
            .config()
            .unwrap()
            .set_str(&format!("http.{origin}/repo.git.proxy"), "")
            .unwrap();
        let auth = InlineAuth::new("alice".into(), "secret".into(), false)
            .for_remote_origin(origin.clone());
        let err = delete_remote_tag(&local, "origin", "v1.0.0", None, Some(&auth)).unwrap_err();
        assert_eq!(err.code(), codes::git::DELETE_REMOTE_TAG_FAILED);
        assert!(err.message().contains("protected tag"));
        handle.join().unwrap();

        // 4. HTTP 401 -> PUSH_AUTH_FAILED with remote + credential_origin
        let (origin, handle) = spawn_mock_http_tag_server(vec![(
            "401 Unauthorized",
            "WWW-Authenticate: Basic realm=\"test\"\r\n",
            Vec::new(),
        )]);
        local
            .remote_set_pushurl("origin", Some(&format!("{origin}/repo.git")))
            .unwrap();
        local
            .config()
            .unwrap()
            .set_str(&format!("http.{origin}/repo.git.proxy"), "")
            .unwrap();
        let auth = InlineAuth::new("alice".into(), "wrong".into(), false)
            .for_remote_origin(origin.clone());
        let err = delete_remote_tag(&local, "origin", "v1.0.0", None, Some(&auth)).unwrap_err();
        assert_eq!(err.code(), codes::git::PUSH_AUTH_FAILED);
        assert!(
            err.params()
                .iter()
                .any(|(k, v)| *k == "remote" && v == "origin")
        );
        assert!(
            err.params()
                .iter()
                .any(|(k, v)| *k == "credential_origin" && v == &origin)
        );
        handle.join().unwrap();

        // 5. Origin mismatch on InlineAuth is rejected without sending HTTP requests
        let wrong_origin_auth = InlineAuth::new("alice".into(), "secret".into(), false)
            .for_remote_origin("https://other.example.com".into());
        let err = delete_remote_tag(&local, "origin", "v1.0.0", None, Some(&wrong_origin_auth))
            .unwrap_err();
        assert_eq!(err.code(), codes::git::PUSH_AUTH_FAILED);

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn delete_remote_tag_validates_tag_name_and_supports_file_url() {
        let server_dir = tempfile::tempdir().unwrap();
        let server = Repository::init_bare(server_dir.path()).unwrap();
        let (local_path, local) = build_linear_repo(1);
        let head = head_oid(&local);
        let file_url = reqwest::Url::from_file_path(server_dir.path())
            .unwrap()
            .to_string();
        local.remote("origin", &file_url).unwrap();
        local
            .tag_lightweight("file-tag", &local.find_object(head, None).unwrap(), false)
            .unwrap();
        local
            .find_remote("origin")
            .unwrap()
            .push(&["refs/tags/file-tag:refs/tags/file-tag"], None)
            .unwrap();

        assert_eq!(
            delete_remote_tag(&local, "origin", "  ", None, None)
                .unwrap_err()
                .code(),
            codes::git::TAG_NAME_EMPTY
        );
        assert_eq!(
            delete_remote_tag(&local, "origin", "bad tag", None, None)
                .unwrap_err()
                .code(),
            codes::git::DELETE_REMOTE_TAG_FAILED
        );
        let outcome = delete_remote_tag(&local, "origin", "file-tag", None, None).unwrap();
        assert_eq!(outcome, RemoteDeleteOutcome::Deleted);
        assert!(server.find_reference("refs/tags/file-tag").is_err());

        let _ = fs::remove_dir_all(&local_path);
    }

    #[test]
    fn delete_remote_tag_over_http_accepts_outer_flush_and_rejects_extra_report_packets() {
        let (server_path, local_path, _server, local) = cloned_from_server();
        let oid = head_oid(&local).to_string();
        let adv = format!(
            "{}0000{}{}0000",
            http_pkt_line("# service=git-receive-pack\n"),
            http_pkt_line(&format!("{oid} refs/heads/main\0report-status\n")),
            http_pkt_line(&format!("{oid} refs/tags/v1.0.0\n")),
        )
        .into_bytes();

        // 1. Trailing outer flush packet (00000000, as sent by GitHub) succeeds
        let double_flush_report = format!(
            "{}{}00000000",
            http_pkt_line("unpack ok\n"),
            http_pkt_line("ok refs/tags/v1.0.0\n"),
        )
        .into_bytes();
        let (origin, handle) = spawn_mock_http_tag_server(vec![
            (
                "200 OK",
                "Content-Type: application/x-git-receive-pack-advertisement\r\n",
                adv.clone(),
            ),
            (
                "200 OK",
                "Content-Type: application/x-git-receive-pack-result\r\n",
                double_flush_report,
            ),
        ]);
        local
            .remote_set_pushurl("origin", Some(&format!("{origin}/repo.git")))
            .unwrap();
        local
            .config()
            .unwrap()
            .set_str(&format!("http.{origin}/repo.git.proxy"), "")
            .unwrap();
        let auth = InlineAuth::new("alice".into(), "secret".into(), false)
            .for_remote_origin(origin.clone());
        let outcome = delete_remote_tag(&local, "origin", "v1.0.0", None, Some(&auth)).unwrap();
        assert_eq!(outcome, RemoteDeleteOutcome::Deleted);
        handle.join().unwrap();

        // 2. Unexpected extra pkt-line before terminating flush still fails
        let extra_pkt_report = format!(
            "{}{}{}0000",
            http_pkt_line("unpack ok\n"),
            http_pkt_line("ok refs/tags/v1.0.0\n"),
            http_pkt_line("ok refs/tags/unexpected\n"),
        )
        .into_bytes();
        let (origin, handle) = spawn_mock_http_tag_server(vec![
            (
                "200 OK",
                "Content-Type: application/x-git-receive-pack-advertisement\r\n",
                adv,
            ),
            (
                "200 OK",
                "Content-Type: application/x-git-receive-pack-result\r\n",
                extra_pkt_report,
            ),
        ]);
        local
            .remote_set_pushurl("origin", Some(&format!("{origin}/repo.git")))
            .unwrap();
        local
            .config()
            .unwrap()
            .set_str(&format!("http.{origin}/repo.git.proxy"), "")
            .unwrap();
        let auth = InlineAuth::new("alice".into(), "secret".into(), false)
            .for_remote_origin(origin.clone());
        let err = delete_remote_tag(&local, "origin", "v1.0.0", None, Some(&auth)).unwrap_err();
        assert_eq!(err.code(), codes::git::DELETE_REMOTE_TAG_FAILED);
        assert!(
            err.message()
                .contains("the server sent an unexpected Git deletion report")
        );
        handle.join().unwrap();

        let _ = fs::remove_dir_all(&server_path);
        let _ = fs::remove_dir_all(&local_path);
    }
}
