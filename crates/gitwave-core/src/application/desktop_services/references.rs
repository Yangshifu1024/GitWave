//! Reference, remote and sync preparation operations used by the desktop.

use std::{collections::HashMap, path::Path};

use super::{PushDestination, PushTag, ReflogEntry, RemoteInfo};
use crate::{
    application::{
        branch_checkout::{
            checkout_clean, prepare_checkout_at_tip, CheckoutBlock, CheckoutPreparation,
        },
        use_cases::{selected_repo_path, PaletteIntent},
        AppContext,
    },
    domain::{
        branch::{BranchInfo, BranchKind},
        error::{AppError, Result},
        error_codes::usecases,
        workspace::RepoRef,
    },
    infrastructure::git::{
        branch,
        git2_adapter::{open_local, raw_git_error},
        history::{list_branches, resolve_ref_oid},
        reflog, remote,
        remote::{list_remotes, prepare_branch_push_destination, push_tip_tags},
        stash, tag,
    },
};

pub fn head_commit(target: &RepoRef) -> Result<(String, Option<String>)> {
    let repository = open_local(Path::new(&target.path))?;
    let head = repository.head().map_err(raw_git_error)?;
    let sha = head
        .peel_to_commit()
        .map_err(raw_git_error)?
        .id()
        .to_string();
    let branch = head
        .shorthand()
        .ok()
        .filter(|name| *name != "HEAD")
        .map(ToOwned::to_owned);
    Ok((sha, branch))
}

pub fn repository_remotes(context: &AppContext, target: &RepoRef) -> Result<Vec<RemoteInfo>> {
    let path = selected_repo_path(context, &target.workspace_id, &target.id)?;
    remote::list_remote_details(&context.open_repo(&path)?)
}

pub fn edit_repository_remote(
    context: &AppContext,
    workspace: &str,
    id: &str,
    edit: RemoteEdit,
) -> Result<()> {
    let path = selected_repo_path(context, workspace, id)?;
    let repo = context.open_repo(&path)?;
    match edit {
        RemoteEdit::Add { name, url } => remote::add_remote(&repo, &name, &url),
        RemoteEdit::Update {
            original,
            name,
            fetch_url,
            push_url,
        } => remote::edit_remote(&repo, &original, &name, &fetch_url, push_url.as_deref()),
        RemoteEdit::Remove(original) => remote::remove_remote_checked(&repo, &original),
    }
}

pub fn head_reflog(
    context: &AppContext,
    target: &RepoRef,
) -> Result<(Option<String>, Result<Vec<ReflogEntry>>)> {
    let path = checked_reflog_path(context, target)?;
    let repo = context.open_repo(&path)?;
    let branch = repo
        .head()
        .ok()
        .filter(|head| head.is_branch())
        .and_then(|head| head.shorthand().ok().map(str::to_owned));
    Ok((branch, reflog::list_reflog(&repo, "HEAD")))
}

pub fn list_reflog(
    context: &AppContext,
    target: &RepoRef,
    reference: &str,
) -> Result<Vec<ReflogEntry>> {
    let path = checked_reflog_path(context, target)?;
    reflog::list_reflog(&context.open_repo(&path)?, reference)
}

pub fn recover_branch(
    context: &AppContext,
    target: &RepoRef,
    name: &str,
    commit: &str,
) -> Result<()> {
    let path = checked_reflog_path(context, target)?;
    branch::create_branch(&context.open_repo(&path)?, name, commit, false)
}

pub enum RemoteEdit {
    Add {
        name: String,
        url: String,
    },
    Update {
        original: RemoteInfo,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    },
    Remove(RemoteInfo),
}

pub fn checked_reflog_path(context: &AppContext, target: &RepoRef) -> Result<String> {
    let path = selected_repo_path(context, &target.workspace_id, &target.id)?;
    if path != target.path {
        return Err(AppError::protocol(
            usecases::REPO_NOT_FOUND,
            "Repository path changed. Reopen the reflog.",
        ));
    }
    Ok(path)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SyncAction {
    Fetch,
    Pull,
    Push,
    DeleteRemote,
}

#[derive(Clone)]
pub struct SyncPlan {
    pub action: SyncAction,
    pub repo: RepoRef,
    pub remotes: Vec<String>,
    pub selected_remote: String,
    pub upstream_remote: Option<String>,
    pub upstream_branch: Option<String>,
    pub remote_branches: Vec<String>,
    pub branch: String,
    pub tip: String,
    pub tags: Vec<PushTag>,
    pub destinations: HashMap<String, Result<PushDestination>>,
}

impl SyncPlan {
    pub fn load(
        context: &AppContext,
        selected: RepoRef,
        action: SyncAction,
        source: Option<BranchInfo>,
    ) -> Result<Option<Self>> {
        let repo = context.open_repo(&selected.path)?;
        let remotes = list_remotes(&repo)?;
        if remotes.is_empty() {
            return Ok(None);
        }
        let (branch, tip) = if let Some(source) = source {
            (source.name, source.last_commit_sha)
        } else {
            let head = repo.head().map_err(raw_git_error)?;
            if !head.is_branch() {
                return Err(AppError::protocol(
                    "git.sync.branch_required",
                    "Check out a local branch first.",
                ));
            }
            (
                head.shorthand().map_err(raw_git_error)?.to_owned(),
                head.peel_to_commit()
                    .map_err(raw_git_error)?
                    .id()
                    .to_string(),
            )
        };
        let config = repo.config().map_err(raw_git_error)?;
        let upstream_remote = config.get_string(&format!("branch.{branch}.remote")).ok();
        let upstream_branch = config
            .get_string(&format!("branch.{branch}.merge"))
            .ok()
            .and_then(|name| name.strip_prefix("refs/heads/").map(str::to_owned));
        let push_remote = (action == SyncAction::Push)
            .then(|| {
                config
                    .get_string(&format!("branch.{branch}.pushRemote"))
                    .or_else(|_| config.get_string("remote.pushDefault"))
                    .ok()
            })
            .flatten();
        let selected_remote = push_remote
            .as_ref()
            .or(upstream_remote.as_ref())
            .filter(|name| remotes.contains(name))
            .or_else(|| remotes.iter().find(|name| *name == "origin"))
            .unwrap_or(&remotes[0])
            .clone();
        let remote_branches = if action == SyncAction::Pull {
            list_branches(&repo)?
                .into_iter()
                .filter(|branch| branch.kind == BranchKind::Remote)
                .map(|branch| branch.name)
                .collect()
        } else {
            Vec::new()
        };
        let (tags, destinations) = if action == SyncAction::Push {
            let tags = push_tip_tags(&repo, &tip)?;
            let destinations = remotes
                .iter()
                .map(|remote| {
                    (
                        remote.clone(),
                        prepare_branch_push_destination(&repo, remote, &branch, &tip),
                    )
                })
                .collect();
            (tags, destinations)
        } else {
            (Vec::new(), HashMap::new())
        };
        Ok(Some(Self {
            action,
            repo: selected,
            remotes,
            selected_remote,
            upstream_remote,
            upstream_branch,
            remote_branches,
            branch,
            tip,
            tags,
            destinations,
        }))
    }

    pub fn default_pull_branch(&self, remote: &str) -> String {
        self.upstream_branch
            .as_ref()
            .filter(|_| self.upstream_remote.as_deref() == Some(remote))
            .unwrap_or(&self.branch)
            .clone()
    }
}

pub enum PaletteOutcome {
    Locate(String),
    Explain(String),
    CreatedBranch(String),
    CheckedOut(String),
    CreatedTag(String),
    Stashed,
}

fn repository_changed(repo: &RepoRef) -> AppError {
    AppError::protocol_with(
        usecases::REPO_NOT_FOUND,
        "The selected repository changed",
        &[("id", repo.id.clone())],
    )
}

pub fn apply_palette(
    context: &AppContext,
    selected: &RepoRef,
    intent: &PaletteIntent,
) -> Result<PaletteOutcome> {
    let path = selected_repo_path(context, &selected.workspace_id, &selected.id)?;
    if path != selected.path {
        return Err(repository_changed(selected));
    }
    let mut repo = context.open_repo(&path)?;
    let param = |key: &str| {
        intent.params[key]
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    let name = param("name").unwrap_or_default();
    match intent.action.as_str() {
        "locate_commit" | "explain_commit" => {
            let sha = resolve_ref_oid(&repo, param("sha").unwrap_or_default())?.to_string();
            Ok(if intent.action == "locate_commit" {
                PaletteOutcome::Locate(sha)
            } else {
                PaletteOutcome::Explain(sha)
            })
        }
        "create_branch" => {
            let tip = resolve_ref_oid(&repo, param("from").unwrap_or("HEAD"))?;
            branch::create_branch(&repo, name, &tip.to_string(), false)?;
            Ok(PaletteOutcome::CreatedBranch(name.to_owned()))
        }
        "checkout_branch" => {
            let tip = resolve_ref_oid(&repo, &format!("refs/heads/{name}"))?.to_string();
            match prepare_checkout_at_tip(
                context,
                &selected.workspace_id,
                &selected.id,
                BranchKind::Local,
                name,
                &tip,
            )? {
                CheckoutPreparation::Current => Ok(PaletteOutcome::CheckedOut(name.to_owned())),
                CheckoutPreparation::Blocked { reason, .. } => Err(checkout_blocked(reason)),
                CheckoutPreparation::Ready(plan) => {
                    if plan.repo_path() != path {
                        return Err(repository_changed(selected));
                    }
                    if plan.change_count() > 0 {
                        return Err(AppError::protocol(
                            "git.branch.checkout_blocked",
                            "Stash or commit working copy changes before switching branches.",
                        ));
                    }
                    Ok(PaletteOutcome::CheckedOut(
                        checkout_clean(context, &plan)?.local_name,
                    ))
                }
            }
        }
        "create_tag" => {
            let target = param("sha")
                .map(|sha| resolve_ref_oid(&repo, sha).map(|oid| oid.to_string()))
                .transpose()?;
            tag::create_tag(&repo, name, target.as_deref(), None)?;
            Ok(PaletteOutcome::CreatedTag(name.to_owned()))
        }
        "stash_changes" => {
            stash::save_stash(&mut repo, param("message"), true)?;
            Ok(PaletteOutcome::Stashed)
        }
        _ => Err(AppError::protocol(
            usecases::PALETTE_ACTION_FORBIDDEN,
            "This action is unavailable in the command palette",
        )),
    }
}
pub fn checkout_blocked(reason: CheckoutBlock) -> AppError {
    let message = match reason {
        CheckoutBlock::Merge => "Finish or abort the merge first.".into(),
        CheckoutBlock::Rebase => "Finish or abort the rebase first.".into(),
        CheckoutBlock::Worktree(name) => format!("Branch is checked out in worktree {name}."),
        CheckoutBlock::Unmerged => "Resolve the conflicting files first.".into(),
        CheckoutBlock::Operation => "Finish the current Git operation first.".into(),
    };
    AppError::unknown("git.branch.checkout_blocked", message)
}
