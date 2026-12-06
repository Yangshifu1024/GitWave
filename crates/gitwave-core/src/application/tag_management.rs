//! Tag management on the commit and repository captured when the dialog opens.
use gitwave_git::git2_adapter::raw_git_error;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

use gitwave_git::backend::{
    Error, ErrorClass, ErrorCode, Oid, Reference, ReferenceFormat, Repository, Transaction,
};
use same_file::Handle;

use super::{
    branch_config::{filesystem_error, lock_file},
    ref_reflog::{read_file, remove_old_reflog},
    use_cases::{selected_repo_path, workspace_sync_lock, AppContext},
};
use crate::{
    domain::{
        error::{AppError, Result},
        error_codes::git::{
            DELETE_LOCAL_TAG_AFTER_REMOTE_FAILED, SYNC_CANCELLED, TAG_CHANGED, TAG_NAME_EMPTY,
        },
    },
    infrastructure::git::{
        credentials::InlineAuth,
        git2_adapter::commit_signature,
        remote::{
            delete_remote_tag, effective_push_url, list_remotes, CancelFlag, RemoteDeleteOutcome,
        },
        tag::{describe_tag, map_git_err, TagInfo, TagTarget},
    },
};

const TAG_REFS: &str = "refs/tags/";
const MAX_SYMBOLIC_REF_DEPTH: usize = 16;

#[derive(Debug)]
pub struct TagPlan {
    tip: Oid,
    snapshot: TagSnapshot,
}

#[derive(Debug)]
struct TagSnapshot {
    workspace: String,
    repo_id: String,
    path: String,
    identity: Handle,
    git_directory: Handle,
    references: HashMap<String, TagTarget>,
    tags: Vec<TagInfo>,
    remotes: Vec<String>,
    remote_urls: HashMap<String, Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagDeleteOutcome {
    LocalOnly,
    LocalAndRemote {
        remote: String,
        remote_already_absent: bool,
    },
}

fn default_remote_name(remotes: &[String]) -> Option<&str> {
    if remotes.iter().any(|name| name == "origin") {
        Some("origin")
    } else {
        remotes.first().map(String::as_str)
    }
}

impl TagPlan {
    pub fn tip(&self) -> Oid {
        self.tip
    }

    pub fn tags(&self) -> &[TagInfo] {
        &self.snapshot.tags
    }

    pub fn remotes(&self) -> &[String] {
        &self.snapshot.remotes
    }

    pub fn default_remote(&self) -> Option<&str> {
        default_remote_name(&self.snapshot.remotes)
    }
}

impl TagSnapshot {
    fn open_checked(&self, ctx: &AppContext) -> Result<Repository> {
        if selected_repo_path(ctx, &self.workspace, &self.repo_id)? != self.path {
            return Err(changed());
        }
        let repo = ctx.open_repo(&self.path).map_err(|_| changed())?;
        if Handle::from_path(repo.commondir()).is_ok_and(|directory| directory == self.identity)
            && Handle::from_path(repo.path()).is_ok_and(|directory| directory == self.git_directory)
        {
            Ok(repo)
        } else {
            Err(changed())
        }
    }
}

pub fn prepare_tags(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    tip: &str,
) -> Result<TagPlan> {
    let (tip, snapshot) = prepare_snapshot(ctx, workspace, repo_id, Some(tip), None)?;
    Ok(TagPlan {
        tip: tip.ok_or_else(changed)?,
        snapshot,
    })
}

/// A tag row can point to an object other than a commit. Capture its actual
/// reference before showing confirmation so the delete can reject retargeting.
pub fn prepare_tag_deletion(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    displayed: &TagInfo,
) -> Result<TagDeletion> {
    if matches!(
        &displayed.target,
        None | Some(TagTarget::Symbolic {
            resolved: Err(_),
            ..
        })
    ) {
        return Err(changed());
    }
    let (_, snapshot) = prepare_snapshot(ctx, workspace, repo_id, None, Some(&displayed.name))?;
    if !snapshot.tags.contains(displayed) {
        return Err(changed());
    }
    Ok(TagDeletion {
        name: displayed.name.clone(),
        snapshot,
    })
}

pub struct TagDeletion {
    name: String,
    snapshot: TagSnapshot,
}

impl TagDeletion {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn remotes(&self) -> &[String] {
        &self.snapshot.remotes
    }

    pub fn default_remote(&self) -> Option<&str> {
        default_remote_name(&self.snapshot.remotes)
    }

    pub fn execute(mut self, ctx: &AppContext) -> Result<()> {
        self.execute_with_remote(ctx, None, None, None).map(|_| ())
    }

    /// Delete the captured tag locally, and optionally on `remote` first.
    /// Remote deletion is idempotent when the tag is already absent upstream;
    /// if remote deletion fails or is cancelled, the local tag is preserved.
    pub fn execute_with_remote(
        &mut self,
        ctx: &AppContext,
        remote: Option<&str>,
        cancel: Option<CancelFlag>,
        auth: Option<&InlineAuth>,
    ) -> Result<TagDeleteOutcome> {
        delete_from_snapshot_with_remote(ctx, &mut self.snapshot, &self.name, remote, cancel, auth)
    }
}

fn prepare_snapshot(
    ctx: &AppContext,
    workspace: &str,
    repo_id: &str,
    tip: Option<&str>,
    selected_tag: Option<&str>,
) -> Result<(Option<Oid>, TagSnapshot)> {
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let identity = Handle::from_path(repo.commondir()).map_err(filesystem_error)?;
    let git_directory = Handle::from_path(repo.path()).map_err(filesystem_error)?;
    let tip = tip
        .map(|tip| -> Result<_> {
            Ok(repo
                .find_commit(Oid::from_str(tip).map_err(raw_git_error)?)
                .map_err(raw_git_error)?
                .id())
        })
        .transpose()?;
    let sha = tip.map(|tip| tip.to_string());
    let mut references = HashMap::new();
    let mut tags = Vec::new();
    for reference in repo.references_glob("refs/tags/*").map_err(raw_git_error)? {
        let reference = reference.map_err(raw_git_error)?;
        let Ok(reference_name) = reference.name() else {
            continue;
        };
        let Some(name) = reference_name.strip_prefix(TAG_REFS) else {
            continue;
        };
        let target = TagTarget::read(&reference).ok_or_else(changed)?;
        if selected_tag.is_none_or(|selected| selected == name) {
            let tag = describe_tag(&repo, name.to_owned(), Some(target.clone()));
            if sha.as_ref() == Some(&tag.sha) || selected_tag == Some(name) {
                tags.push(tag);
            }
        }
        references.insert(reference_name.to_owned(), target);
    }
    tags.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let remotes = list_remotes(&repo)?;
    let mut remote_urls = HashMap::with_capacity(remotes.len());
    for remote_name in &remotes {
        let push_url = repo
            .find_remote(remote_name)
            .ok()
            .and_then(|remote| effective_push_url(&remote, remote_name).ok());
        remote_urls.insert(remote_name.clone(), push_url);
    }
    let snapshot = TagSnapshot {
        workspace: workspace.to_owned(),
        repo_id: repo_id.to_owned(),
        path,
        identity,
        git_directory,
        references,
        tags,
        remotes,
        remote_urls,
    };
    snapshot.open_checked(ctx)?;
    Ok((tip, snapshot))
}

pub fn create_prepared(
    ctx: &AppContext,
    plan: &TagPlan,
    name: &str,
    annotation: Option<&str>,
) -> Result<Oid> {
    let tip = plan.tip;
    let plan = &plan.snapshot;
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::protocol(
            TAG_NAME_EMPTY,
            "tag name cannot be empty",
        ));
    }
    if name.starts_with('-') || name == "HEAD" {
        return Err(map_git_err(Error::new(
            ErrorCode::InvalidSpec,
            ErrorClass::Tag,
            format!("'{name}' is not a valid tag name"),
        )));
    }
    let reference =
        Reference::normalize_name(&format!("{TAG_REFS}{name}"), ReferenceFormat::NORMAL)
            .map_err(map_git_err)?;
    let scope = workspace_sync_lock(&plan.workspace);
    let _guard = scope
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let repo = plan.open_checked(ctx)?;
    let commit = repo.find_commit(tip).map_err(raw_git_error)?;
    let mut transaction = repo.transaction().map_err(raw_git_error)?;
    transaction.lock_ref(&reference).map_err(map_git_err)?;
    // A transaction only checks the loose path. Guard the packed namespace
    // while checking for existing parents or children of the destination.
    let mut packed_locks = HashMap::new();
    lock_file(repo.commondir(), "packed-refs", &mut packed_locks)?;
    let current = plan.open_checked(ctx)?;
    require_target(&current, plan, &reference)?;
    require_available_path(&current, &reference)?;
    let _symbolic_locks = lock_symbolic_chain(&repo, plan, &reference)?;
    let target = if let Some(message) = annotation.map(str::trim).filter(|text| !text.is_empty()) {
        let tagger = commit_signature(&repo)?;
        repo.tag_annotation_create(name, commit.as_object(), &tagger, message)
            .map_err(map_git_err)?
    } else {
        tip
    };
    transaction
        .set_target(&reference, target, None, "")
        .map_err(map_git_err)?;
    require_target(&plan.open_checked(ctx)?, plan, &reference)?;
    transaction.commit().map_err(map_git_err)?;
    Ok(target)
}

pub fn delete_prepared(ctx: &AppContext, plan: &mut TagPlan, name: &str) -> Result<()> {
    delete_prepared_with_remote(ctx, plan, name, None, None, None).map(|_| ())
}

/// Delete `name` from `plan` locally, and optionally on `remote` first.
/// Remote deletion is idempotent when the tag is already absent upstream;
/// if remote deletion fails or is cancelled, the local tag is preserved.
pub fn delete_prepared_with_remote(
    ctx: &AppContext,
    plan: &mut TagPlan,
    name: &str,
    remote: Option<&str>,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
) -> Result<TagDeleteOutcome> {
    delete_from_snapshot_with_remote(ctx, &mut plan.snapshot, name, remote, cancel, auth)
}

fn delete_from_snapshot_with_remote(
    ctx: &AppContext,
    plan: &mut TagSnapshot,
    name: &str,
    remote: Option<&str>,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
) -> Result<TagDeleteOutcome> {
    let scope = workspace_sync_lock(&plan.workspace);
    let _guard = scope
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(remote_name) = remote {
        if cancel
            .as_deref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
        {
            return Err(AppError::network(SYNC_CANCELLED, "sync cancelled by user"));
        }
        let Some(expected_push_url) = plan.remote_urls.get(remote_name) else {
            return Err(changed());
        };
        if !plan.tags.iter().any(|tag| tag.name == name) {
            return Err(changed());
        }
        let repo = plan.open_checked(ctx)?;
        let reference = format!("{TAG_REFS}{name}");
        require_target(&repo, plan, &reference)?;
        let current_push_url = repo
            .find_remote(remote_name)
            .ok()
            .and_then(|remote| effective_push_url(&remote, remote_name).ok());
        if current_push_url.as_ref() != expected_push_url.as_ref() {
            return Err(changed());
        }
        let outcome = delete_remote_tag(&repo, remote_name, name, cancel, auth)?;
        match delete_local_locked(ctx, plan, name) {
            Ok(()) => Ok(TagDeleteOutcome::LocalAndRemote {
                remote: remote_name.to_owned(),
                remote_already_absent: outcome == RemoteDeleteOutcome::AlreadyAbsent,
            }),
            Err(error) if outcome == RemoteDeleteOutcome::Deleted => Err(AppError::protocol_with(
                DELETE_LOCAL_TAG_AFTER_REMOTE_FAILED,
                format!(
                    "deleted remote tag on {remote_name}, but deleting the local tag failed: {error}"
                ),
                &[
                    ("remote", remote_name.to_owned()),
                    ("error", error.to_string()),
                ],
            )),
            Err(error) => Err(error),
        }
    } else {
        delete_local_locked(ctx, plan, name)?;
        Ok(TagDeleteOutcome::LocalOnly)
    }
}

fn delete_local_locked(ctx: &AppContext, plan: &mut TagSnapshot, name: &str) -> Result<()> {
    let Some(row) = plan.tags.iter().position(|tag| tag.name == name) else {
        return Err(changed());
    };
    let reference = format!("{TAG_REFS}{name}");
    let repo = plan.open_checked(ctx)?;
    let mut transaction = repo.transaction().map_err(raw_git_error)?;
    transaction.lock_ref(&reference).map_err(map_git_err)?;
    require_target(&plan.open_checked(ctx)?, plan, &reference)?;
    let _symbolic_locks = lock_symbolic_chain(&repo, plan, &reference)?;
    let log = repo.commondir().join("logs").join(&reference);
    let original_log = read_file(&log)?;
    transaction.remove(&reference).map_err(map_git_err)?;
    require_target(&plan.open_checked(ctx)?, plan, &reference)?;
    if let Err(error) = transaction.commit() {
        let current = plan.open_checked(ctx)?;
        if !matches!(current.find_reference(&reference), Err(failure) if failure.code() == ErrorCode::NotFound)
        {
            return Err(map_git_err(error));
        }
        tracing::warn!(%error, tag = %name, "tag was removed before Git reported an error");
    }
    if let Some(Err(error)) = original_log.as_deref().map(|original| {
        remove_old_reflog(&repo, &reference, &log, original, || {
            plan.open_checked(ctx).map(drop)
        })
    }) {
        tracing::warn!(%error, tag = %name, "deleted tag reflog could not be removed");
    }
    plan.references.remove(&reference);
    plan.tags.remove(row);
    Ok(())
}

fn lock_symbolic_chain<'repo>(
    repo: &'repo Repository,
    plan: &TagSnapshot,
    reference: &str,
) -> Result<Option<Transaction<'repo>>> {
    let Some(TagTarget::Symbolic { destination, .. }) = plan.references.get(reference) else {
        return Ok(None);
    };
    // Commit may release read-only ref locks before applying a writer in the
    // same transaction. Keep the alias chain locked in a separate transaction.
    let mut guards = repo.transaction().map_err(raw_git_error)?;
    let mut visited = HashSet::from([reference.to_owned()]);
    let mut destination = destination.clone();
    for _ in 0..MAX_SYMBOLIC_REF_DEPTH {
        let text = str::from_utf8(&destination).map_err(|_| changed())?;
        let name = Reference::normalize_name(text, ReferenceFormat::ALLOW_ONELEVEL)
            .map_err(map_git_err)?;
        if !visited.insert(name.clone()) {
            return Err(changed());
        }
        guards.lock_ref(&name).map_err(map_git_err)?;
        match repo.find_reference(&name) {
            Ok(next) => match next.symbolic_target_bytes() {
                Some(target) => destination = target.to_vec(),
                None => return Ok(Some(guards)),
            },
            Err(error) if error.code() == ErrorCode::NotFound => return Ok(Some(guards)),
            Err(error) => return Err(map_git_err(error)),
        }
    }
    Err(changed())
}

fn require_target(repo: &Repository, plan: &TagSnapshot, reference: &str) -> Result<()> {
    let current = match repo.find_reference(reference) {
        Ok(reference) => Some(TagTarget::read(&reference).ok_or_else(changed)?),
        Err(error) if error.code() == ErrorCode::NotFound => None,
        Err(error) => return Err(map_git_err(error)),
    };
    if current.as_ref() != plan.references.get(reference) {
        return Err(changed());
    }
    if let Some(TagTarget::Symbolic {
        resolved: Err(code),
        ..
    }) = current
    {
        return Err(map_git_err(Error::new(
            code,
            ErrorClass::Tag,
            format!("cannot resolve tag reference '{reference}'"),
        )));
    }
    Ok(())
}

fn require_available_path(repo: &Repository, reference: &str) -> Result<()> {
    fn contains_child(parent: &[u8], child: &[u8]) -> bool {
        child
            .strip_prefix(parent)
            .is_some_and(|suffix| suffix.starts_with(b"/"))
    }

    let path = reference.as_bytes();
    for entry in repo.references_glob("refs/tags/*").map_err(raw_git_error)? {
        let entry = entry.map_err(raw_git_error)?;
        let existing = entry.name_bytes();
        if contains_child(existing, path) || contains_child(path, existing) {
            return Err(map_git_err(Error::new(
                ErrorCode::Exists,
                ErrorClass::Reference,
                format!("path to reference '{reference}' collides with existing one"),
            )));
        }
    }
    Ok(())
}

fn changed() -> AppError {
    AppError::protocol(
        TAG_CHANGED,
        "the repository or tag changed since the dialog opened",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::use_cases::{add_local_repo, create_workspace, tests::fresh_ctx};
    use crate::infrastructure::git::tag::list_tags;

    #[test]
    fn deleting_a_non_commit_tag_rejects_retargeting_before_and_after_preparation() {
        let directory = tempfile::tempdir().unwrap();
        let repo = Repository::init(directory.path()).unwrap();
        let old = repo.blob(b"old").unwrap();
        let new = repo.blob(b"new").unwrap();
        let reference = "refs/tags/blob";
        repo.reference(reference, old, false, "fixture").unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tags".into()).unwrap();
        let selected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            directory.path().to_string_lossy().into(),
        )
        .unwrap();
        let listed = list_tags(&repo).unwrap();
        let [tag] = listed.as_slice() else {
            panic!("expected one tag")
        };
        assert!(tag.sha.is_empty());
        let plan = prepare_tag_deletion(&ctx, &workspace.id, &selected.id, tag).unwrap();
        repo.reference(reference, new, true, "external move")
            .unwrap();
        let updated = list_tags(&repo).unwrap();
        assert_eq!(tag.name, updated[0].name);
        assert_eq!(tag.sha, updated[0].sha);
        assert_eq!(tag.annotation, updated[0].annotation);
        assert_eq!(
            prepare_tag_deletion(&ctx, &workspace.id, &selected.id, tag)
                .err()
                .expect("a retargeted list row must be refreshed")
                .code(),
            TAG_CHANGED,
        );
        assert_eq!(plan.execute(&ctx).unwrap_err().code(), TAG_CHANGED);
        assert_eq!(repo.refname_to_id(reference).unwrap(), new);

        let plan = prepare_tag_deletion(&ctx, &workspace.id, &selected.id, &updated[0]).unwrap();
        plan.execute(&ctx).unwrap();
        assert!(list_tags(&repo).unwrap().is_empty());

        let alias = "refs/tags/alias";
        let first = "refs/aliases/first";
        let second = "refs/aliases/second";
        repo.reference(first, new, false, "fixture").unwrap();
        repo.reference(second, new, false, "fixture").unwrap();
        repo.reference_symbolic(alias, first, false, "fixture")
            .unwrap();
        let listed = list_tags(&repo).unwrap();
        repo.reference_symbolic(alias, second, true, "external move")
            .unwrap();
        assert_eq!(
            prepare_tag_deletion(&ctx, &workspace.id, &selected.id, &listed[0])
                .err()
                .expect("the symbolic destination changed despite the same resolved object")
                .code(),
            TAG_CHANGED,
        );
        assert_eq!(repo.refname_to_id(alias).unwrap(), new);
    }

    fn init_repo_with_commit(path: &std::path::Path) -> (Repository, Oid) {
        let repo = Repository::init(path).unwrap();
        let sig = gitwave_git::backend::Signature::now("Tester", "tester@example.com").unwrap();
        let mut index = repo.index().unwrap();
        let tree_id = index.write_tree().unwrap();
        let tree = repo.find_tree(tree_id).unwrap();
        let oid = repo
            .commit(Some("HEAD"), &sig, &sig, "init", &tree, &[])
            .unwrap();
        drop(tree);
        (repo, oid)
    }

    #[test]
    fn remote_list_and_default_remote_selection_prefer_origin() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, oid) = init_repo_with_commit(dir.path());
        repo.tag_lightweight("v1.0", &repo.find_object(oid, None).unwrap(), false)
            .unwrap();
        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tags".into()).unwrap();
        let selected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            dir.path().to_string_lossy().into(),
        )
        .unwrap();

        // 0 remotes
        let plan = prepare_tags(&ctx, &workspace.id, &selected.id, &oid.to_string()).unwrap();
        assert!(plan.remotes().is_empty());
        assert_eq!(plan.default_remote(), None);

        // 1 custom remote ("upstream") -> falls back to upstream
        repo.remote("upstream", "https://example.com/upstream.git")
            .unwrap();
        let listed = list_tags(&repo).unwrap();
        let deletion = prepare_tag_deletion(&ctx, &workspace.id, &selected.id, &listed[0]).unwrap();
        assert_eq!(deletion.remotes(), &["upstream".to_string()]);
        assert_eq!(deletion.default_remote(), Some("upstream"));

        // Add "origin" -> prefers "origin"
        repo.remote("origin", "https://example.com/origin.git")
            .unwrap();
        let plan = prepare_tags(&ctx, &workspace.id, &selected.id, &oid.to_string()).unwrap();
        assert_eq!(plan.default_remote(), Some("origin"));
    }

    #[test]
    fn execute_with_remote_handles_local_only_remote_and_absent_idempotently() {
        let remote_dir = tempfile::tempdir().unwrap();
        let remote_repo = Repository::init_bare(remote_dir.path()).unwrap();
        let local_dir = tempfile::tempdir().unwrap();
        let (local_repo, oid) = init_repo_with_commit(local_dir.path());
        local_repo
            .remote("origin", remote_dir.path().to_str().unwrap())
            .unwrap();
        local_repo
            .tag_lightweight("v1", &local_repo.find_object(oid, None).unwrap(), false)
            .unwrap();
        local_repo
            .tag_lightweight("v2", &local_repo.find_object(oid, None).unwrap(), false)
            .unwrap();
        local_repo
            .tag_lightweight("v3", &local_repo.find_object(oid, None).unwrap(), false)
            .unwrap();
        local_repo
            .find_remote("origin")
            .unwrap()
            .push(
                &["refs/tags/v1:refs/tags/v1", "refs/tags/v2:refs/tags/v2"],
                None,
            )
            .unwrap();
        assert!(remote_repo.find_reference("refs/tags/v1").is_ok());
        assert!(remote_repo.find_reference("refs/tags/v2").is_ok());
        assert!(remote_repo.find_reference("refs/tags/v3").is_err());

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tags".into()).unwrap();
        let selected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            local_dir.path().to_string_lossy().into(),
        )
        .unwrap();
        let listed = list_tags(&local_repo).unwrap();

        // 1. Local only leaves remote tag untouched
        let mut del_v1 =
            prepare_tag_deletion(&ctx, &workspace.id, &selected.id, &listed[0]).unwrap();
        assert_eq!(
            del_v1.execute_with_remote(&ctx, None, None, None).unwrap(),
            TagDeleteOutcome::LocalOnly
        );
        assert!(local_repo.find_reference("refs/tags/v1").is_err());
        assert!(remote_repo.find_reference("refs/tags/v1").is_ok());

        // 2. Local + remote deletes both
        let mut del_v2 =
            prepare_tag_deletion(&ctx, &workspace.id, &selected.id, &listed[1]).unwrap();
        assert_eq!(
            del_v2
                .execute_with_remote(&ctx, Some("origin"), None, None)
                .unwrap(),
            TagDeleteOutcome::LocalAndRemote {
                remote: "origin".into(),
                remote_already_absent: false,
            }
        );
        assert!(local_repo.find_reference("refs/tags/v2").is_err());
        assert!(remote_repo.find_reference("refs/tags/v2").is_err());

        // 3. Remote already absent -> idempotent success, still deletes local
        let mut del_v3 =
            prepare_tag_deletion(&ctx, &workspace.id, &selected.id, &listed[2]).unwrap();
        assert_eq!(
            del_v3
                .execute_with_remote(&ctx, Some("origin"), None, None)
                .unwrap(),
            TagDeleteOutcome::LocalAndRemote {
                remote: "origin".into(),
                remote_already_absent: true,
            }
        );
        assert!(local_repo.find_reference("refs/tags/v3").is_err());
    }

    #[test]
    fn remote_delete_failure_preserves_local_tag_and_allows_retry_in_tag_plan() {
        let remote_dir = tempfile::tempdir().unwrap();
        let remote_repo = Repository::init_bare(remote_dir.path()).unwrap();
        let local_dir = tempfile::tempdir().unwrap();
        let (local_repo, oid) = init_repo_with_commit(local_dir.path());
        local_repo
            .remote("origin", remote_dir.path().to_str().unwrap())
            .unwrap();
        local_repo
            .tag_lightweight("v1", &local_repo.find_object(oid, None).unwrap(), false)
            .unwrap();
        local_repo
            .find_remote("origin")
            .unwrap()
            .push(&["refs/tags/v1:refs/tags/v1"], None)
            .unwrap();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tags".into()).unwrap();
        let selected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            local_dir.path().to_string_lossy().into(),
        )
        .unwrap();

        let mut plan = prepare_tags(&ctx, &workspace.id, &selected.id, &oid.to_string()).unwrap();

        // Pre-cancelled remote delete must fail and leave both local & remote tags intact
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let err =
            delete_prepared_with_remote(&ctx, &mut plan, "v1", Some("origin"), Some(cancel), None)
                .unwrap_err();
        assert_eq!(err.code(), SYNC_CANCELLED);
        assert!(local_repo.find_reference("refs/tags/v1").is_ok());
        assert!(remote_repo.find_reference("refs/tags/v1").is_ok());

        // Retrying on the same TagPlan succeeds and deletes both
        let outcome =
            delete_prepared_with_remote(&ctx, &mut plan, "v1", Some("origin"), None, None).unwrap();
        assert_eq!(
            outcome,
            TagDeleteOutcome::LocalAndRemote {
                remote: "origin".into(),
                remote_already_absent: false,
            }
        );
        assert!(local_repo.find_reference("refs/tags/v1").is_err());
        assert!(remote_repo.find_reference("refs/tags/v1").is_err());
        assert!(plan.tags().is_empty());
    }

    #[test]
    fn remote_url_change_after_prepare_rejects_with_tag_changed() {
        let remote_a = tempfile::tempdir().unwrap();
        let remote_b = tempfile::tempdir().unwrap();
        let bare_a = Repository::init_bare(remote_a.path()).unwrap();
        let _bare_b = Repository::init_bare(remote_b.path()).unwrap();
        let local_dir = tempfile::tempdir().unwrap();
        let (local_repo, oid) = init_repo_with_commit(local_dir.path());
        local_repo
            .remote("origin", remote_a.path().to_str().unwrap())
            .unwrap();
        local_repo
            .tag_lightweight("v1", &local_repo.find_object(oid, None).unwrap(), false)
            .unwrap();
        local_repo
            .find_remote("origin")
            .unwrap()
            .push(&["refs/tags/v1:refs/tags/v1"], None)
            .unwrap();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tags".into()).unwrap();
        let selected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            local_dir.path().to_string_lossy().into(),
        )
        .unwrap();
        let listed = list_tags(&local_repo).unwrap();
        let mut deletion =
            prepare_tag_deletion(&ctx, &workspace.id, &selected.id, &listed[0]).unwrap();

        // Retarget remote push URL after opening confirmation
        local_repo
            .remote_set_pushurl("origin", Some(remote_b.path().to_str().unwrap()))
            .unwrap();

        let err = deletion
            .execute_with_remote(&ctx, Some("origin"), None, None)
            .unwrap_err();
        assert_eq!(err.code(), TAG_CHANGED);
        assert!(bare_a.find_reference("refs/tags/v1").is_ok());
        assert!(local_repo.find_reference("refs/tags/v1").is_ok());
    }

    #[test]
    fn reports_specific_error_when_remote_deleted_but_local_delete_fails() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let local_dir = tempfile::tempdir().unwrap();
        let (local_repo, first_oid) = init_repo_with_commit(local_dir.path());
        let sig = gitwave_git::backend::Signature::now("Tester", "tester@example.com").unwrap();
        let mut index = local_repo.index().unwrap();
        let tree_id = index.write_tree().unwrap();
        let tree = local_repo.find_tree(tree_id).unwrap();
        let first_commit = local_repo.find_commit(first_oid).unwrap();
        let second_oid = local_repo
            .commit(Some("HEAD"), &sig, &sig, "second", &tree, &[&first_commit])
            .unwrap();
        drop(tree);
        drop(first_commit);
        local_repo
            .tag_lightweight(
                "v1",
                &local_repo.find_object(first_oid, None).unwrap(),
                false,
            )
            .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        local_repo
            .remote("origin", &format!("{origin}/repo.git"))
            .unwrap();
        local_repo
            .config()
            .unwrap()
            .set_str(&format!("http.{origin}/repo.git.proxy"), "")
            .unwrap();

        let ctx = fresh_ctx();
        let workspace = create_workspace(&ctx, "Tags".into()).unwrap();
        let selected = add_local_repo(
            &ctx,
            workspace.id.clone(),
            local_dir.path().to_string_lossy().into(),
        )
        .unwrap();
        let listed = list_tags(&local_repo).unwrap();
        let mut deletion =
            prepare_tag_deletion(&ctx, &workspace.id, &selected.id, &listed[0]).unwrap();

        let pkt = |s: &str| format!("{:04x}{s}", s.len() + 4);
        let oid_hex = first_oid.to_string();
        let adv = format!(
            "{}0000{}{}0000",
            pkt("# service=git-receive-pack\n"),
            pkt(&format!("{oid_hex} refs/heads/main\0report-status\n")),
            pkt(&format!("{oid_hex} refs/tags/v1\n")),
        );
        let ok = format!("{}{}0000", pkt("unpack ok\n"), pkt("ok refs/tags/v1\n"));

        let local_path_clone = local_dir.path().to_path_buf();
        let server = std::thread::spawn(move || {
            for idx in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let n = stream.read(&mut chunk).unwrap();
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
                    buf.extend_from_slice(&chunk[..n]);
                }
                let (ct, body) = if idx == 0 {
                    (
                        "application/x-git-receive-pack-advertisement",
                        adv.as_bytes(),
                    )
                } else {
                    // Mutate local tag after remote receives the delete request
                    // so local deletion fails with TAG_CHANGED.
                    let repo = Repository::open(&local_path_clone).unwrap();
                    repo.reference("refs/tags/v1", second_oid, true, "concurrent move")
                        .unwrap();
                    ("application/x-git-receive-pack-result", ok.as_bytes())
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).unwrap();
                stream.write_all(body).unwrap();
                stream.flush().unwrap();
            }
        });

        let err = deletion
            .execute_with_remote(&ctx, Some("origin"), None, None)
            .unwrap_err();
        server.join().unwrap();
        assert_eq!(err.code(), DELETE_LOCAL_TAG_AFTER_REMOTE_FAILED);
        assert!(err
            .params()
            .iter()
            .any(|(k, v)| *k == "remote" && v == "origin"));
        assert_eq!(
            local_repo.refname_to_id("refs/tags/v1").unwrap(),
            second_oid
        );
    }
}
