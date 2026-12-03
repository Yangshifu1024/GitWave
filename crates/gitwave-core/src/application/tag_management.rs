//! Tag management on the commit and repository captured when the dialog opens.
use std::collections::{HashMap, HashSet};

use git2::{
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
        error_codes::git::{TAG_CHANGED, TAG_NAME_EMPTY},
    },
    infrastructure::git::{
        git2_adapter::commit_signature,
        tag::{describe_tag, map_git_err, TagInfo},
    },
};

const TAG_REFS: &str = "refs/tags/";
const MAX_SYMBOLIC_REF_DEPTH: usize = 16;

#[derive(Debug, PartialEq, Eq)]
enum TagTarget {
    Direct(Oid),
    Symbolic {
        destination: Vec<u8>,
        resolved: std::result::Result<Option<Oid>, ErrorCode>,
    },
}

impl TagTarget {
    fn read(reference: &Reference<'_>) -> Result<Self> {
        if let Some(destination) = reference.symbolic_target_bytes() {
            let resolved = match reference.resolve() {
                Ok(resolved) => Ok(resolved.target()),
                Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
                Err(error) => Err(error.code()),
            };
            Ok(Self::Symbolic {
                destination: destination.to_owned(),
                resolved,
            })
        } else {
            reference.target().map(Self::Direct).ok_or_else(changed)
        }
    }

    fn object(&self) -> Option<Oid> {
        match self {
            Self::Direct(oid) => Some(*oid),
            Self::Symbolic { resolved, .. } => resolved.as_ref().copied().ok().flatten(),
        }
    }
}

#[derive(Debug)]
pub struct TagPlan {
    workspace: String,
    repo_id: String,
    path: String,
    identity: Handle,
    git_directory: Handle,
    tip: Oid,
    references: HashMap<String, TagTarget>,
    tags: Vec<TagInfo>,
}

impl TagPlan {
    pub fn tip(&self) -> Oid {
        self.tip
    }

    pub fn tags(&self) -> &[TagInfo] {
        &self.tags
    }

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
    let path = selected_repo_path(ctx, workspace, repo_id)?;
    let repo = ctx.open_repo(&path)?;
    let identity = Handle::from_path(repo.commondir()).map_err(filesystem_error)?;
    let git_directory = Handle::from_path(repo.path()).map_err(filesystem_error)?;
    let tip = repo.find_commit(Oid::from_str(tip)?)?.id();
    let sha = tip.to_string();
    let mut references = HashMap::new();
    let mut tags = Vec::new();
    for reference in repo.references_glob("refs/tags/*")? {
        let reference = reference?;
        let Ok(reference_name) = reference.name() else {
            continue;
        };
        let Some(name) = reference_name.strip_prefix(TAG_REFS) else {
            continue;
        };
        let target = TagTarget::read(&reference)?;
        let object = target
            .object()
            .and_then(|oid| repo.find_object(oid, None).ok());
        let tag = describe_tag(name.to_owned(), object);
        if tag.sha == sha {
            tags.push(tag);
        }
        references.insert(reference_name.to_owned(), target);
    }
    tags.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let plan = TagPlan {
        workspace: workspace.to_owned(),
        repo_id: repo_id.to_owned(),
        path,
        identity,
        git_directory,
        tip,
        references,
        tags,
    };
    plan.open_checked(ctx)?;
    Ok(plan)
}

pub fn create_prepared(
    ctx: &AppContext,
    plan: &TagPlan,
    name: &str,
    annotation: Option<&str>,
) -> Result<Oid> {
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
    let commit = repo.find_commit(plan.tip)?;
    let mut transaction = repo.transaction()?;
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
        plan.tip
    };
    transaction
        .set_target(&reference, target, None, "")
        .map_err(map_git_err)?;
    require_target(&plan.open_checked(ctx)?, plan, &reference)?;
    transaction.commit().map_err(map_git_err)?;
    Ok(target)
}

pub fn delete_prepared(ctx: &AppContext, plan: &mut TagPlan, name: &str) -> Result<()> {
    let Some(row) = plan.tags.iter().position(|tag| tag.name == name) else {
        return Err(changed());
    };
    let reference = format!("{TAG_REFS}{name}");
    let scope = workspace_sync_lock(&plan.workspace);
    let _guard = scope
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let repo = plan.open_checked(ctx)?;
    let mut transaction = repo.transaction()?;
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
    plan: &TagPlan,
    reference: &str,
) -> Result<Option<Transaction<'repo>>> {
    let Some(TagTarget::Symbolic { destination, .. }) = plan.references.get(reference) else {
        return Ok(None);
    };
    // Commit may release read-only ref locks before applying a writer in the
    // same transaction. Keep the alias chain locked in a separate transaction.
    let mut guards = repo.transaction()?;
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

fn require_target(repo: &Repository, plan: &TagPlan, reference: &str) -> Result<()> {
    let current = match repo.find_reference(reference) {
        Ok(reference) => Some(TagTarget::read(&reference)?),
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
    for entry in repo.references_glob("refs/tags/*")? {
        let entry = entry?;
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
