//! Tag management: list / create (lightweight + annotated) / delete (S3).

use git2::{ErrorCode, Oid, Reference, Repository, Signature};
use serde::Serialize;

use crate::domain::error::{AppError, Result};
use crate::domain::error_codes as codes;
use crate::infrastructure::git::git2_adapter::commit_signature;

pub(crate) fn map_git_err(e: git2::Error) -> AppError {
    AppError::unknown_with(
        codes::git::GIT_ERROR,
        format!("git: {e}"),
        &[("error", e.to_string())],
    )
}

/// One tag in the repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TagInfo {
    pub name: String,
    /// Commit the tag points at (peeled through tag objects).
    pub sha: String,
    /// Annotation text; `None` for lightweight tags.
    pub annotation: Option<String>,
    /// Exact reference seen while listing, including unpeeled tag objects.
    #[serde(skip)]
    pub(crate) target: Option<TagTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TagTarget {
    Direct(Oid),
    Symbolic {
        destination: Vec<u8>,
        resolved: std::result::Result<Option<Oid>, ErrorCode>,
    },
}

impl TagTarget {
    pub(crate) fn read(reference: &Reference<'_>) -> Option<Self> {
        if let Some(destination) = reference.symbolic_target_bytes() {
            let resolved = match reference.resolve() {
                Ok(resolved) => Ok(resolved.target()),
                Err(error) if error.code() == ErrorCode::NotFound => Ok(None),
                Err(error) => Err(error.code()),
            };
            Some(Self::Symbolic {
                destination: destination.to_owned(),
                resolved,
            })
        } else {
            reference.target().map(Self::Direct)
        }
    }

    pub(crate) fn object(&self) -> Option<Oid> {
        match self {
            Self::Direct(oid) => Some(*oid),
            Self::Symbolic { resolved, .. } => resolved.as_ref().copied().ok().flatten(),
        }
    }
}

pub(crate) fn describe_tag(repo: &Repository, name: String, target: Option<TagTarget>) -> TagInfo {
    let object = target
        .as_ref()
        .and_then(TagTarget::object)
        .and_then(|oid| repo.find_object(oid, None).ok());
    let sha = object
        .as_ref()
        .and_then(|object| object.peel_to_commit().ok())
        .map(|commit| commit.id().to_string())
        .unwrap_or_default();
    let annotation = object
        .as_ref()
        .and_then(|object| object.peel_to_tag().ok())
        .and_then(|tag| tag.message().ok().flatten().map(str::to_owned));
    TagInfo {
        name,
        sha,
        annotation,
        target,
    }
}

/// All tags, sorted by name.
pub fn list_tags(repo: &Repository) -> Result<Vec<TagInfo>> {
    let mut names: Vec<String> = repo
        .tag_names(None)
        .iter()
        .flatten()
        .flatten()
        .map(str::to_string)
        .collect();
    names.sort();

    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let target = repo
            .find_reference(&format!("refs/tags/{name}"))
            .ok()
            .as_ref()
            .and_then(TagTarget::read);
        out.push(describe_tag(repo, name, target));
    }
    Ok(out)
}

/// Create a tag on `target_oid` (defaults to HEAD). With `message` an
/// annotated tag is created (signed with the configured identity), without
/// it a lightweight ref.
pub fn create_tag(
    repo: &Repository,
    name: &str,
    target_oid: Option<&str>,
    message: Option<&str>,
) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::protocol(
            codes::git::TAG_NAME_EMPTY,
            "tag name cannot be empty",
        ));
    }
    let target = match target_oid {
        Some(oid) => repo
            .find_commit(git2::Oid::from_str(oid).map_err(|e| {
                AppError::protocol_with(
                    codes::git::INVALID_OID,
                    format!("invalid oid: {e}"),
                    &[("error", e.to_string())],
                )
            })?)
            .map_err(|_| {
                AppError::protocol_with(
                    codes::git::COMMIT_NOT_FOUND,
                    format!("commit not found: {oid}"),
                    &[("oid", oid.to_string())],
                )
            })?
            .into_object(),
        None => repo
            .head()
            .map_err(map_git_err)?
            .peel_to_commit()
            .map_err(map_git_err)?
            .into_object(),
    };

    let force = true; // re-tagging an existing name replaces it, mirroring `git tag -f`
    let oid = match message.map(str::trim).filter(|m| !m.is_empty()) {
        Some(msg) => {
            let tagger: Signature<'_> = commit_signature(repo)?;
            repo.tag(name, &target, &tagger, msg, force)
        }
        None => repo.tag_lightweight(name, &target, force),
    }
    .map_err(map_git_err)?;
    Ok(oid.to_string())
}

/// Delete a tag by short name (refs/tags/<name>).
pub fn delete_tag(repo: &Repository, name: &str) -> Result<()> {
    repo.tag_delete(name).map_err(map_git_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::git::test_helpers::build_linear_repo;
    use std::fs;

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn create_list_delete_lightweight_and_annotated() {
        let (path, repo) = build_linear_repo(2);
        let tip = repo.head().unwrap().peel_to_commit().unwrap();
        let tip_sha = tip.id().to_string();
        let prev = tip.parent(0).unwrap().id().to_string();

        create_tag(&repo, "v1.0", Some(&prev), None).unwrap();
        create_tag(&repo, "v2.0", None, Some("release notes\n")).unwrap();

        let tags = list_tags(&repo).unwrap();
        assert_eq!(tags.len(), 2);
        let lw = tags.iter().find(|t| t.name == "v1.0").unwrap();
        assert_eq!(lw.sha, prev);
        assert!(lw.annotation.is_none());
        let ann = tags.iter().find(|t| t.name == "v2.0").unwrap();
        assert_eq!(ann.sha, tip_sha);
        assert_eq!(
            ann.annotation.as_deref().map(str::trim_end),
            Some("release notes")
        );

        delete_tag(&repo, "v1.0").unwrap();
        assert_eq!(list_tags(&repo).unwrap().len(), 1);
        cleanup(&path);
    }

    #[test]
    fn create_tag_rejects_empty_name() {
        let (path, repo) = build_linear_repo(1);
        let err = create_tag(&repo, "  ", None, None).unwrap_err();
        assert_eq!(err.category(), "Protocol");
        cleanup(&path);
    }
}
