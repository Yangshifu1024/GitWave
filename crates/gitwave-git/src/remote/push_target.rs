//! Bind a branch sidebar confirmation to the chosen source and destination.

use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

use git2::{Direction, ErrorCode, Oid, Remote, Repository};
use percent_encoding::percent_decode_str;
use same_file::Handle;

use super::{ConfirmedPush, effective_push_url, map_git_err};
use crate::git2_adapter::raw_git_error;
use gitwave_domain::{
    error::{AppError, Result},
    error_codes::git::PUSH_CHANGED,
};

#[derive(Clone)]
pub struct PushDestination {
    name: String,
    url: String,
    branch: String,
    tip: Oid,
    source: Arc<Handle>,
    local: Option<LocalPush>,
}

#[derive(Clone)]
struct LocalPush {
    directory: Arc<Handle>,
    path: PathBuf,
    transport: String,
}

impl fmt::Debug for PushDestination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushDestination")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

pub fn prepare_branch_push_destination(
    repo: &Repository,
    remote: &str,
    branch: &str,
    tip: &str,
) -> Result<PushDestination> {
    let tip = Oid::from_str(tip).map_err(|_| changed())?;
    require_branch_tip(repo, branch, tip)?;
    let selected = repo.find_remote(remote).map_err(map_git_err)?;
    let url = effective_push_url(&selected, remote)?;
    let source = Handle::from_path(repo.commondir()).map_err(|_| changed())?;
    let local = file_push_path(repo, &url)
        .map(|path| -> Result<LocalPush> {
            let physical = path.canonicalize().map_err(|_| changed())?;
            let directory = Arc::new(Handle::from_path(&physical).map_err(|_| changed())?);
            let transport = reqwest::Url::from_directory_path(&physical)
                .map_err(|_| changed())?
                .to_string();
            Ok(LocalPush {
                directory,
                path: physical,
                transport,
            })
        })
        .transpose()?;
    Ok(PushDestination {
        name: remote.to_owned(),
        url,
        branch: branch.to_owned(),
        tip,
        source: Arc::new(source),
        local,
    })
}

impl PushDestination {
    pub(super) fn check(
        &self,
        repo: &Repository,
        remote: &str,
        url: &str,
        branch: Option<&str>,
        confirmed: Option<&ConfirmedPush>,
    ) -> Result<()> {
        if remote != self.name
            || url != self.url
            || branch != Some(self.branch.as_str())
            || confirmed.and_then(|confirmed| Oid::from_str(&confirmed.tip).ok()) != Some(self.tip)
            || !Handle::from_path(repo.commondir())
                .is_ok_and(|current| &current == self.source.as_ref())
            || self.local.as_ref().is_some_and(|captured| {
                !file_push_path(repo, url)
                    .and_then(|path| Handle::from_path(path).ok())
                    .is_some_and(|current| &current == captured.directory.as_ref())
            })
        {
            return Err(changed());
        }
        require_branch_tip(repo, &self.branch, self.tip)
    }

    pub(super) fn file_transport<'repo>(
        &self,
        repo: &'repo Repository,
    ) -> Result<Option<Remote<'repo>>> {
        let Some(local) = &self.local else {
            return Ok(None);
        };
        if !Handle::from_path(&local.path).is_ok_and(|current| &current == local.directory.as_ref())
        {
            return Err(changed());
        }
        // The named local transport opens its fetch URL when writing. A
        // single canonical URL makes discovery and publication use one repo.
        let remote = repo
            .remote_anonymous(&local.transport)
            .map_err(map_git_err)?;
        if remote.url().map_err(raw_git_error)? != local.transport
            || effective_push_url(&remote, &self.name)? != local.transport
        {
            return Err(changed());
        }
        Ok(Some(remote))
    }

    pub(super) fn tracking_update(
        &self,
        repo: &Repository,
        remote: &Remote<'_>,
    ) -> Result<Option<TrackingUpdate>> {
        let source = format!("refs/heads/{}", self.branch);
        let Some(mapped) = tracking_name(remote, &source)? else {
            return Ok(None);
        };
        if repo
            .branch_remote_name(&mapped)
            .map_err(raw_git_error)?
            .as_str()
            .ok()
            != Some(&self.name)
        {
            return Ok(None);
        }
        let previous = match repo.find_reference(&mapped) {
            Ok(reference) => match reference.target() {
                Some(target) => Some(target),
                None => return Ok(None),
            },
            Err(error) if error.code() == ErrorCode::NotFound => None,
            Err(error) => return Err(raw_git_error(error)),
        };
        Ok(Some(TrackingUpdate {
            reference: mapped,
            previous,
        }))
    }

    pub(super) fn update_tracking(&self, repo: &Repository, update: TrackingUpdate) -> Result<()> {
        if update.previous == Some(self.tip) {
            return Ok(());
        }
        let mut transaction = repo.transaction().map_err(raw_git_error)?;
        transaction
            .lock_ref(&update.reference)
            .map_err(raw_git_error)?;
        let remote = repo.find_remote(&self.name).map_err(raw_git_error)?;
        let current = self.tracking_update(repo, &remote)?;
        if current.as_ref() != Some(&update)
            || effective_push_url(&remote, &self.name)? != self.url
            || !Handle::from_path(repo.commondir())
                .is_ok_and(|source| &source == self.source.as_ref())
        {
            return Ok(());
        }
        transaction
            .set_target(&update.reference, self.tip, None, "update by push")
            .map_err(raw_git_error)?;
        transaction.commit().map_err(raw_git_error)?;
        Ok(())
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct TrackingUpdate {
    reference: String,
    previous: Option<Oid>,
}

pub(super) fn tracking_name(remote: &Remote<'_>, branch: &str) -> Result<Option<String>> {
    for spec in remote.refspecs() {
        if spec.direction() == Direction::Fetch && spec.src_matches(branch) {
            let destination = spec.transform(branch).map_err(raw_git_error)?;
            if let Ok(destination) = destination.as_str() {
                return Ok(destination
                    .strip_prefix("refs/remotes/")
                    .map(|_| destination.to_owned()));
            }
        }
    }
    Ok(None)
}

fn require_branch_tip(repo: &Repository, branch: &str, tip: Oid) -> Result<()> {
    if repo.refname_to_id(&format!("refs/heads/{branch}")).ok() != Some(tip) {
        return Err(changed());
    }
    Ok(())
}

fn changed() -> AppError {
    AppError::version_conflict(
        PUSH_CHANGED,
        "the local branch or selected push destination changed",
    )
}

pub fn file_push_path(repo: &Repository, url: &str) -> Option<PathBuf> {
    if let Some(uri) = url.strip_prefix("file://") {
        let encoded = uri.strip_prefix("localhost").unwrap_or(uri);
        let remainder = encoded.strip_prefix('/')?;
        if remainder.is_empty() || remainder.starts_with('/') {
            return None;
        }
        let file = if cfg!(windows) { remainder } else { encoded };
        let bytes: Vec<_> = percent_decode_str(file).collect();
        if bytes.contains(&0) {
            return None;
        }
        let path = make_native_path(bytes)?;
        return path.is_absolute().then_some(path);
    }
    let path = Path::new(url);
    if url.contains(':') && !(cfg!(windows) && path.is_absolute() && !url.contains("://")) {
        return None;
    }
    Some(repo.workdir().unwrap_or_else(|| repo.path()).join(path))
}

#[cfg(unix)]
fn make_native_path(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    Some(OsString::from_vec(bytes).into())
}

#[cfg(not(unix))]
fn make_native_path(bytes: Vec<u8>) -> Option<PathBuf> {
    String::from_utf8(bytes).ok().map(PathBuf::from)
}
