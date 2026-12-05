//! libgit2 adapter — open local repository, read HEAD, build signatures.
//!
//! Used by Sprint 1's Workspace CRUD to verify that a repo path is a valid
//! git working tree before adding it.

use std::path::Path;

use git2::{Error, ErrorClass, ErrorCode, ObjectFormat, Repository, Signature};

use gitwave_domain::error::{AppError, Result};
use gitwave_domain::error_codes as codes;

/// Open a local repository at `path`.
pub fn open_local(path: &Path) -> Result<Repository> {
    open_sha1(path).map_err(|e| match e.code() {
        ErrorCode::NotFound => AppError::protocol_with(
            codes::git::NOT_A_REPO,
            format!("not a git repository: {}", path.display()),
            &[("path", path.display().to_string())],
        ),
        _ => AppError::unknown_with(
            codes::git::OPEN_FAILED,
            format!("git open {}: {e}", path.display()),
            &[
                ("path", path.display().to_string()),
                ("error", e.to_string()),
            ],
        ),
    })
}

pub fn open_sha1(path: impl AsRef<Path>) -> std::result::Result<Repository, Error> {
    Repository::open(path).and_then(require_sha1)
}

pub(super) fn require_sha1(repo: Repository) -> std::result::Result<Repository, Error> {
    // GitWave's persisted IDs and Git actions still use SHA-1 OIDs.
    if repo.object_format() == ObjectFormat::Sha1 {
        Ok(repo)
    } else {
        Err(Error::new(
            ErrorCode::Invalid,
            ErrorClass::Repository,
            "GitWave requires a SHA-1 repository",
        ))
    }
}

/// A lightweight read of HEAD commit — `(sha, summary)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadSummary {
    pub sha: String,
    pub summary: String,
}

/// Read HEAD commit summary from an open repository.
pub fn head(repo: &Repository) -> Result<HeadSummary> {
    let head = repo.head().map_err(map_git_err)?;
    let commit = head.peel_to_commit().map_err(map_git_err)?;
    Ok(HeadSummary {
        sha: commit.id().to_string(),
        summary: commit.summary().ok().flatten().unwrap_or("").to_string(),
    })
}

/// Build a default signature for environments without git config set.
pub fn default_signature() -> Result<Signature<'static>> {
    Signature::now("GitWave", "noreply@gitwave.local").map_err(map_git_err)
}

/// Signature for commits created by the app, using the user's configured
/// identity (repo config, then global) with a stable placeholder fallback
/// so the GUI never fails to create commits on a machine without git config.
pub fn commit_signature(repo: &Repository) -> Result<Signature<'static>> {
    match repo.signature() {
        Ok(sig) => Ok(sig),
        Err(_) => {
            // Audited fallback: commits would otherwise carry a fabricated
            // identity with no trace of why. Once per process — every commit
            // would spam the log on unconfigured machines.
            static WARNED: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                tracing::warn!(
                    "no git user.name/user.email configured; committing as GitWave <noreply@gitwave.local>"
                );
            }
            default_signature()
        }
    }
}

pub fn map_git_err(e: git2::Error) -> AppError {
    map_git_err_ref(&e)
}

/// Wrap libgit2's original diagnostic for interpolation into localized errors.
pub fn raw_git_error(error: Error) -> AppError {
    AppError::unknown_with(
        codes::git::RAW,
        format!("git: {error}"),
        &[("detail", error.to_string())],
    )
}

pub(super) fn map_git_err_ref(e: &git2::Error) -> AppError {
    AppError::unknown_with(
        codes::git::GIT_ERROR,
        format!("git: {e}"),
        &[("error", e.to_string())],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn open_local_repo_and_read_head() {
        let tmp = std::env::temp_dir().join(format!("gitwave-git2-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create tmp dir");

        // Init repo via libgit2 directly (no subprocess).
        let repo = Repository::init(&tmp).expect("init repo");
        let sig = default_signature().expect("signature");

        std::fs::write(tmp.join("README.md"), "hello\n").expect("write readme");
        let mut index = repo.index().expect("index");
        index
            .add_path(std::path::Path::new("README.md"))
            .expect("add path");
        index.write().expect("write index");
        let tree_id = index.write_tree().expect("write tree");
        let tree = repo.find_tree(tree_id).expect("find tree");
        repo.commit(Some("HEAD"), &sig, &sig, "initial commit", &tree, &[])
            .expect("commit");

        let repo = open_local(&tmp).expect("open local");
        let h = head(&repo).expect("head");
        assert_eq!(h.summary, "initial commit");
        assert_eq!(h.sha.len(), 40, "git sha is 40 hex chars");

        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn open_rejects_sha256_repository() {
        let dir = crate::test_helpers::build_sha256_repo();
        let error = open_local(dir.path())
            .err()
            .expect("SHA-256 is unsupported");
        assert_eq!(error.code(), codes::git::OPEN_FAILED);
    }

    #[test]
    fn open_non_repo_errors_protocol() {
        let tmp = std::env::temp_dir().join(format!("gitwave-git2-nonrepo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create tmp dir");
        // No init — directory exists but isn't a git repo.

        let err = open_local(&tmp).err().expect("should fail");
        assert_eq!(err.category(), "Protocol");
    }
}
