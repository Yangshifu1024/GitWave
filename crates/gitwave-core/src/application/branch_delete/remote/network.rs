//! Prepared deletion over Git's smart network transports.
use gitwave_git::git2_adapter::raw_git_error;
use std::collections::HashMap;

use gitwave_git::backend::{ErrorCode, Repository};
use same_file::Handle;

use super::{
    check_cancel, filesystem_error, lock_source_config, owns_tracking_ref, read_target,
    remote_changed, remote_delete_config_supported, remove_matching_tracking_ref, tracks_branch,
    BranchTarget, HistoryRemoteRef,
};
use crate::{
    application::use_cases::{selected_repo_path, workspace_sync_lock, AppContext},
    domain::error::Result,
    infrastructure::git::{
        credentials::InlineAuth,
        remote::{
            delete_advertised_remote_branch, effective_push_url, validate_delete_push_url,
            CancelFlag,
        },
    },
};

pub(super) struct HistoryNetworkDeletePlan {
    workspace: String,
    repo_id: String,
    path: String,
    source: Handle,
    selected: HistoryRemoteRef,
    fetch_url: String,
    push_url: String,
}

impl HistoryNetworkDeletePlan {
    pub(super) fn prepare(
        repo: &Repository,
        workspace: &str,
        repo_id: &str,
        path: String,
        selected: HistoryRemoteRef,
        fetch_url: String,
        push_url: String,
    ) -> Result<Self> {
        validate_delete_push_url(&push_url)?;
        let plan = Self {
            workspace: workspace.to_owned(),
            repo_id: repo_id.to_owned(),
            path,
            source: Handle::from_path(repo.commondir()).map_err(filesystem_error)?,
            fetch_url,
            push_url,
            selected,
        };
        if !plan.matches_source(repo)? {
            return Err(remote_changed(plan.remote()));
        }
        Ok(plan)
    }

    pub fn remote(&self) -> &str {
        &self.selected.remote
    }

    pub fn execute(
        &self,
        ctx: &AppContext,
        cancel: Option<CancelFlag>,
        auth: Option<&InlineAuth>,
    ) -> Result<()> {
        let workspace = workspace_sync_lock(&self.workspace);
        let _serialized = workspace
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        check_cancel(&cancel)?;
        self.check_registration(ctx)?;
        let repo = ctx.open_repo(&self.path)?;
        let mut config_locks = HashMap::new();
        lock_source_config(&repo, &mut config_locks)?;
        let mut tracking = repo.transaction().map_err(raw_git_error)?;
        tracking
            .lock_ref(&self.selected.tracking)
            .map_err(raw_git_error)?;
        if !self.matches_source(&repo)? {
            return Err(remote_changed(self.remote()));
        }
        self.check_registration(ctx)?;

        delete_advertised_remote_branch(
            &repo,
            self.remote(),
            &self.push_url,
            &self.selected.reference,
            self.selected.tip,
            cancel,
            auth,
        )?;

        drop((tracking, config_locks));
        if let Err(error) = remove_matching_tracking_ref(
            &repo,
            &self.selected.tracking,
            self.selected.tip,
            &self.source,
            self.remote(),
            |repo| self.matches_source(repo),
        ) {
            tracing::warn!(%error, remote = self.remote(), "remote branch was deleted but its tracking ref could not be pruned");
        }
        Ok(())
    }

    fn check_registration(&self, ctx: &AppContext) -> Result<()> {
        if selected_repo_path(ctx, &self.workspace, &self.repo_id)? != self.path {
            return Err(remote_changed(self.remote()));
        }
        Ok(())
    }

    fn matches_source(&self, repo: &Repository) -> Result<bool> {
        let selected = &self.selected;
        if Handle::from_path(repo.commondir()).map_err(filesystem_error)? != self.source
            || !remote_delete_config_supported(
                &repo.config().map_err(raw_git_error)?,
                self.remote(),
            )?
        {
            return Ok(false);
        }
        let remote = match repo.find_remote(self.remote()) {
            Ok(remote) => remote,
            Err(error) if error.code() == ErrorCode::NotFound => return Ok(false),
            Err(error) => return Err(raw_git_error(error)),
        };
        Ok(remote.url().map_err(raw_git_error)? == self.fetch_url
            && effective_push_url(&remote, self.remote())? == self.push_url
            && owns_tracking_ref(repo, self.remote(), &selected.tracking)
            && tracks_branch(&remote, &selected.tracking, &selected.reference)?
            && read_target(repo, &selected.tracking)? == Some(BranchTarget::Direct(selected.tip)))
    }
}

pub(super) fn is_network_url(url: &str) -> bool {
    if url.contains("://") {
        return reqwest::Url::parse(url).is_ok_and(|parsed| {
            parsed.host().is_some() && matches!(parsed.scheme(), "http" | "https" | "ssh" | "git")
        });
    }
    // Git's SCP-like SSH forms, including bracketed IPv6. A one-character
    // host prefix is ambiguous with a Windows drive and may be local.
    let parts = url
        .find("]:")
        .map(|end| (&url[..=end], &url[end + 2..]))
        .or_else(|| url.split_once(':'));
    parts.is_some_and(|(host, path)| {
        host.len() > 1
            && !host.contains(['/', '\\'])
            && !host
                .chars()
                .any(|character| character.is_control() || character.is_whitespace())
            && !path.is_empty()
            && !path.starts_with(':')
    })
}
