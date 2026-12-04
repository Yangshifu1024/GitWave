//! Prepare and apply upstream changes for a single repository and local branch.
use std::{collections::HashMap, fs, io};

use git2::{BranchType, Config, ConfigLevel, Direction, ErrorCode, Oid, Repository};

use super::{
    branch_config::{filesystem_error, lock_file},
    use_cases::{selected_repo_path, workspace_sync_lock, AppContext},
};
use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git as errors,
    },
    infrastructure::git::{branch::utf8_branch_name, history::is_remote_head},
};

#[derive(Debug)]
pub struct TrackingPlan {
    workspace: String,
    repo_id: String,
    path: String,
    name: String,
    tip: Oid,
    original: [Vec<TrackingEntry>; 2],
    current: Option<String>,
    current_ref: Option<String>,
    remotes: Vec<RemoteBranch>,
}

#[derive(Debug, PartialEq, Eq)]
struct TrackingEntry {
    value: Vec<u8>,
    level: ConfigLevel,
    include_depth: u32,
}

#[derive(Debug)]
struct RemoteBranch {
    name: String,
    mapping: Option<[String; 2]>,
}

impl TrackingPlan {
    pub fn local_name(&self) -> &str {
        &self.name
    }

    pub fn current_upstream(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn current_is_remote(&self) -> bool {
        self.current_ref
            .as_deref()
            .is_some_and(|name| name.starts_with("refs/remotes/"))
    }

    pub fn remote_branches(&self) -> impl ExactSizeIterator<Item = &str> {
        self.remotes.iter().map(|branch| branch.name.as_str())
    }
}

pub fn prepare_tracking(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    name: &str,
) -> Result<TrackingPlan> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let local = repo.find_branch(name, BranchType::Local)?;
    let tip = local.get().resolve()?.target().ok_or_else(changed)?;
    let original = tracking_entries(&repo.config()?, &tracking_keys(name))?;
    let upstream = local.upstream().ok();
    let current = upstream
        .as_ref()
        .and_then(|branch| branch.name().ok().map(str::to_owned));
    let current_ref = upstream
        .as_ref()
        .and_then(|branch| branch.get().name().ok().map(str::to_owned));
    let mut remotes = Vec::new();
    for remote in repo.branches(Some(BranchType::Remote))? {
        let (branch, _) = remote?;
        if let Some(name) = utf8_branch_name(&branch)?.filter(|name| !is_remote_head(name)) {
            remotes.push(RemoteBranch {
                name: name.to_owned(),
                mapping: upstream_config(&repo, &format!("refs/remotes/{name}")).ok(),
            });
        }
    }
    Ok(TrackingPlan {
        workspace: workspace.into(),
        repo_id: repo_id.into(),
        path,
        name: name.into(),
        tip,
        original,
        current,
        current_ref,
        remotes,
    })
}

pub fn set_tracking(ctx: &AppContext, plan: &TrackingPlan, upstream: Option<&str>) -> Result<()> {
    update_tracking(ctx, plan, TrackingUpdate::Set(upstream))
}

/// Revalidate the prepared upstream and keep the existing configuration.
pub fn keep_tracking(ctx: &AppContext, plan: &TrackingPlan) -> Result<()> {
    update_tracking(ctx, plan, TrackingUpdate::Keep)
}

enum TrackingUpdate<'a> {
    Keep,
    Set(Option<&'a str>),
}

fn update_tracking(
    ctx: &AppContext,
    plan: &TrackingPlan,
    choice: TrackingUpdate<'_>,
) -> Result<()> {
    let workspace = workspace_sync_lock(&plan.workspace);
    let _guard = workspace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if selected_repo_path(ctx, &plan.workspace, &plan.repo_id)? != plan.path {
        return Err(changed());
    }
    let repo = ctx.open_repo(&plan.path)?;
    let local_ref = format!("refs/heads/{}", plan.name);
    let mut locked_refs = repo.transaction()?;
    // The effective configuration can depend on HEAD through includeIf.
    locked_refs.lock_ref("HEAD")?;
    locked_refs.lock_ref(&local_ref)?;
    if repo.refname_to_id(&local_ref).ok() != Some(plan.tip) {
        return Err(changed());
    }

    let mut locks = HashMap::new();
    let target = lock_file(repo.commondir(), "config", &mut locks)?;
    let config = repo.config()?;
    let worktree_alias = config.open_level(ConfigLevel::Worktree).is_ok()
        && lock_file(repo.path(), "config.worktree", &mut locks)? == target;
    let keys = tracking_keys(&plan.name);
    let mut original = tracking_entries(&config, &keys)?;
    if original != plan.original {
        return Err(changed());
    }
    if worktree_alias {
        // Both levels enumerate the same direct entries. Keep the local
        // copy, and keep all entries supplied by includes in either level.
        for entries in &mut original {
            entries
                .retain(|entry| entry.level != ConfigLevel::Worktree || entry.include_depth != 0);
        }
    }
    let values = match choice {
        TrackingUpdate::Keep => {
            let expected = plan.current_ref.as_deref().ok_or_else(changed)?;
            if expected != local_ref {
                locked_refs.lock_ref(expected)?;
            }
            let branch = repo.find_branch(&plan.name, BranchType::Local)?;
            if branch
                .upstream()
                .ok()
                .as_ref()
                .and_then(|branch| branch.get().name().ok())
                != Some(expected)
            {
                return Err(changed());
            }
            return Ok(());
        }
        TrackingUpdate::Set(Some(name)) => {
            let prepared = plan
                .remotes
                .iter()
                .find(|branch| branch.name == name)
                .ok_or_else(changed)?;
            let remote_ref = format!("refs/remotes/{name}");
            locked_refs.lock_ref(&remote_ref)?;
            if repo.find_reference(&remote_ref).is_err() {
                return Err(changed());
            }
            let mapping = upstream_config(&repo, &remote_ref)?;
            if prepared.mapping.as_ref() != Some(&mapping) {
                return Err(changed());
            }
            mapping.map(Some)
        }
        TrackingUpdate::Set(None) => [None, None],
    };
    if original.iter().any(|entries| entries.len() > 1) {
        return Err(config_conflict());
    }
    if original
        .each_ref()
        .map(|entries| entries.first().map(|entry| entry.value.as_slice()))
        == values
            .each_ref()
            .map(|value| value.as_deref().map(str::as_bytes))
    {
        return Ok(());
    }

    if original
        .iter()
        .flatten()
        .any(|entry| entry.level != ConfigLevel::Local || entry.include_depth != 0)
    {
        return Err(config_conflict());
    }

    let temp = tempfile::Builder::new()
        .prefix(".gitwave-config-")
        .tempfile_in(repo.commondir())
        .map_err(filesystem_error)?
        .into_temp_path();
    match fs::copy(&target, &temp) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(filesystem_error(error)),
    }
    // Edit the private copy so a failed second key never publishes half of
    // the tracking relationship. The original config and ref locks stay held.
    let mut updated = Config::open(&temp)?;
    for (key, value) in keys.iter().zip(values) {
        if let Some(value) = value {
            updated.set_str(key, &value)?;
        } else if let Err(error) = updated.remove(key)
            && error.code() != ErrorCode::NotFound
        {
            return Err(error.into());
        }
    }
    drop(updated);
    locks
        .get_mut(&target)
        .expect("config target is locked")
        .publish(&temp, &target)
        .map_err(filesystem_error)
}

fn tracking_keys(name: &str) -> [String; 2] {
    [
        format!("branch.{name}.remote"),
        format!("branch.{name}.merge"),
    ]
}

fn tracking_entries(config: &Config, keys: &[String; 2]) -> Result<[Vec<TrackingEntry>; 2]> {
    let mut tracking = [Vec::new(), Vec::new()];
    let mut entries = config.entries(None)?;
    while let Some(entry) = entries.next() {
        let entry = entry?;
        if let Some(slot) = keys
            .iter()
            .position(|key| key.as_bytes() == entry.name_bytes())
        {
            tracking[slot].push(TrackingEntry {
                value: if entry.has_value() {
                    entry.value_bytes().to_vec()
                } else {
                    Vec::new()
                },
                level: entry.level(),
                include_depth: entry.include_depth(),
            });
        }
    }
    Ok(tracking)
}

fn upstream_config(repo: &Repository, remote_ref: &str) -> Result<[String; 2]> {
    let remote_name = repo.branch_remote_name(remote_ref)?;
    let remote_name = remote_name.as_str().map_err(|_| changed())?;
    let remote = repo.find_remote(remote_name)?;
    let fetch = remote
        .refspecs()
        .find(|spec| spec.direction() == Direction::Fetch && spec.dst_matches(remote_ref))
        .ok_or_else(changed)?;
    let upstream = fetch.rtransform(remote_ref)?;
    Ok([
        remote_name.to_owned(),
        upstream.as_str().map_err(|_| changed())?.to_owned(),
    ])
}

fn changed() -> AppError {
    AppError::version_conflict(
        errors::TRACKING_CHANGED,
        "The branch or its upstream changed. Open Tracking again before saving.",
    )
}

fn config_conflict() -> AppError {
    AppError::protocol(
        errors::TRACKING_CONFIG_CONFLICT,
        "Upstream settings have multiple values or come from another configuration file.",
    )
}
