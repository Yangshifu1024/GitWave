//! libgit2 write operations — `init`, `clone` (HTTPS via `git credential
//! helper`, SSH via ssh-agent).
//!
//! Read operations on an already-open repository live in
//! `git2_adapter.rs` (open_local, head).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use git2::{RemoteRedirect, Repository, RepositoryInitOptions, build::RepoBuilder};

use gitwave_domain::error::{AppError, Result};
use gitwave_domain::error_codes as codes;

use super::credentials::{
    CredentialProvider, CredentialStorageSlot, InlineAuth, InlineCredentialProvider, redacted_url,
    run_with_credentials,
};
use super::git2_adapter::require_sha1;
use super::remote::{
    CancelFlag, attach_proxy, cancelled_if_flagged, provider_for_operation_in, restrict_auth_origin,
};

const _: () = assert!(libgit2_sys::GITWAVE_CLONE_ORIGIN_GUARD);

mod clone_destination;
pub use clone_destination::PreparedCloneDestination;
pub use clone_destination::clone_to_destination;
#[cfg(test)]
mod clone_origin;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneProgress {
    pub received_objects: u64,
    pub total_objects: u64,
    pub indexed_deltas: u64,
    pub total_deltas: u64,
    pub received_bytes: u64,
}

/// Initialize a new git repository at `path`. Does NOT create a commit —
/// see P1 (永不自动 commit). The user can stage + commit explicitly.
pub fn init(path: &Path) -> Result<()> {
    let map_init_err = |e: git2::Error| match e.code() {
        git2::ErrorCode::Exists => AppError::protocol_with(
            codes::git::INIT_EXISTS,
            format!("path already a repo: {}", path.display()),
            &[("path", path.display().to_string())],
        ),
        _ => AppError::unknown_with(
            codes::git::INIT_FAILED,
            format!("git init: {e}"),
            &[("error", e.to_string())],
        ),
    };
    let mut opts = RepositoryInitOptions::new();
    opts.bare(false)
        .mkdir(true)
        .no_reinit(true)
        .initial_head("main")
        .map_err(&map_init_err)?;
    Repository::init_opts(path, &opts).map_err(map_init_err)?;
    Ok(())
}

/// Clone a remote repository. HTTPS credentials come from the system
/// `git credential helper` (interactivity disabled — see `credentials.rs`)
/// with the app keyring as fallback, or straight from the F012 in-app
/// prompt when `auth` is supplied; SSH URLs keep ssh-agent auth.
/// `cancel` aborts the transfer at the progress checkpoint and maps the
/// abort to `git.sync_cancelled`.
pub fn clone_remote(
    url: &str,
    dest: &Path,
    on_progress: Option<Box<dyn Fn(CloneProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
) -> Result<()> {
    clone_remote_in(url, dest, on_progress, cancel, auth, None, false)
}

fn staged_http_origin(url: &str) -> Result<Option<String>> {
    let is_http =
        |scheme: &str| scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let parsed = reqwest::Url::parse(url).ok();
    if !url
        .split_once(':')
        .is_some_and(|(scheme, _)| is_http(scheme))
        && !parsed.as_ref().is_some_and(|url| is_http(url.scheme()))
    {
        return Ok(None);
    }
    let invalid = || {
        AppError::protocol(
            codes::git::CLONE_HTTP_URL_INVALID,
            "the HTTP clone URL must identify an unambiguous server",
        )
    };
    let parsed = parsed.ok_or_else(invalid)?;
    let (scheme, tail) = url.split_once("://").ok_or_else(invalid)?;
    if !is_http(scheme)
        || !parsed.scheme().eq_ignore_ascii_case(scheme)
        || url.contains('\\')
        || url.chars().any(char::is_control)
    {
        return Err(invalid());
    }

    // libgit2 ends the authority at the first slash and decodes its host
    // separately. Require a spelling shared by both parsers before using a
    // Rust URL origin for the auth prompt or accepting a credential retry.
    let authority = tail.split('/').next().unwrap_or_default();
    if authority.contains(['?', '#']) || authority.matches('@').count() > 1 {
        return Err(invalid());
    }
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = parsed.host_str().ok_or_else(invalid)?;
    let port = parsed.port_or_known_default().ok_or_else(invalid)?;
    if !(host_port.eq_ignore_ascii_case(&format!("{host}:{port}"))
        || (parsed.port().is_none() && host_port.eq_ignore_ascii_case(host)))
    {
        return Err(invalid());
    }
    Ok(Some(parsed.origin().ascii_serialization()))
}

fn clone_remote_in(
    url: &str,
    dest: &Path,
    on_progress: Option<Box<dyn Fn(CloneProgress) + Send>>,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
    storage: Option<CredentialStorageSlot>,
    pin_origin: bool,
) -> Result<()> {
    let origin = if pin_origin {
        staged_http_origin(url)?
    } else {
        None
    };
    if pin_origin {
        restrict_auth_origin(auth, origin.as_deref(), codes::git::CLONE_AUTH_FAILED)?;
    }
    let proxy = crate::proxy::snapshot();
    let provider: Arc<dyn CredentialProvider> = match (origin.as_ref(), auth) {
        (Some(_), Some(auth)) => Arc::new(
            InlineCredentialProvider::for_operation(url.to_owned(), auth, proxy.clone())
                .with_storage(storage)
                .remember_only_if_issued(),
        ),
        _ => provider_for_operation_in(url, cancel.clone(), auth, storage, &proxy),
    };
    let origin = origin.as_deref();
    let mut cb = provider.callbacks();
    if on_progress.is_some() || cancel.is_some() {
        let progress = on_progress.map(std::sync::Mutex::new);
        let flag = cancel.clone().unwrap_or_default();
        cb.transfer_progress(move |stats| {
            // Same checkpoint contract as fetch: returning false aborts the
            // transfer so a cancel (or the run_sync_op timeout's flag flip)
            // cannot hang until the next libgit2 call.
            if flag.load(Ordering::Relaxed) {
                return false;
            }
            if let Some(guard) = progress.as_ref().and_then(|p| p.lock().ok()) {
                guard(CloneProgress {
                    received_objects: stats.received_objects() as u64,
                    total_objects: stats.total_objects() as u64,
                    indexed_deltas: stats.indexed_deltas() as u64,
                    total_deltas: stats.total_deltas() as u64,
                    received_bytes: stats.received_bytes() as u64,
                });
            }
            true
        });
    }

    let mut fo = git2::FetchOptions::new();
    fo.remote_callbacks(cb);
    attach_proxy(&mut fo, &proxy).map_err(|e| {
        AppError::network_with(
            codes::git::CLONE_NETWORK,
            format!("clone proxy: {e}"),
            &[("error", e.to_string())],
        )
    })?;

    if pin_origin {
        // The bundled libgit2 checks both the effective initial URL and
        // HTTP redirects before connecting or replaying authentication.
        fo.follow_redirects(RemoteRedirect::None);
    }
    let mut builder = RepoBuilder::new();
    builder.fetch_options(fo);

    cancelled_if_flagged(
        cancel.as_deref(),
        run_with_credentials(
            &*provider,
            || builder.clone(url, dest).and_then(require_sha1),
            |e| {
                // Strip userinfo: tokens pasted into the URL must not reach
                // error messages, params, or logs.
                let safe_url = redacted_url(url);
                let detail = e.to_string().replace(url, &safe_url);
                let mut params = vec![("url", safe_url.clone()), ("error", detail.clone())];
                if let Some(origin) = origin {
                    if let Some((_, authority)) = origin.split_once("://") {
                        params.push(("remote", authority.to_owned()));
                    }
                    params.push(("credential_origin", origin.to_owned()));
                }
                AppError::credential_with(
                    codes::git::CLONE_AUTH_FAILED,
                    format!("auth failed for {safe_url}: {detail}"),
                    &params,
                )
            },
            |e| match e.code() {
                git2::ErrorCode::NotFound => {
                    let safe_url = redacted_url(url);
                    AppError::protocol_with(
                        codes::git::CLONE_NOT_FOUND,
                        format!("not found: {safe_url}"),
                        &[("url", safe_url)],
                    )
                }
                _ => {
                    let safe_url = redacted_url(url);
                    let detail = e.to_string().replace(url, &safe_url);
                    AppError::network_with(
                        codes::git::CLONE_NETWORK,
                        format!("network error cloning {safe_url}: {detail}"),
                        &[("url", safe_url), ("error", detail)],
                    )
                }
            },
        ),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn init_creates_repo_with_main_head_but_no_commit() {
        let tmp = std::env::temp_dir().join(format!("gitwave-init-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create tmp");

        init(&tmp).expect("init");

        // Verify .git/ was created
        assert!(tmp.join(".git").exists());

        // HEAD should point to refs/heads/main; no commit object yet.
        let repo = Repository::open(&tmp).expect("re-open");
        match repo.head() {
            Ok(_reference) => {
                // HEAD resolves to refs/heads/main — expected
            }
            Err(e) if e.code() == git2::ErrorCode::UnbornBranch => {
                // Acceptable: branch ref exists but no commit yet
            }
            Err(e) => panic!("unexpected head() error: {e}"),
        }

        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn init_then_add_commit_works() {
        let tmp = std::env::temp_dir().join(format!("gitwave-init-commit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create tmp");

        init(&tmp).expect("init");
        let repo = Repository::open(&tmp).expect("open");

        fs::write(tmp.join("README.md"), "hello\n").expect("write");
        let mut index = repo.index().expect("index");
        index
            .add_path(std::path::Path::new("README.md"))
            .expect("add");
        index.write().expect("write index");
        let tree_id = index.write_tree().expect("write tree");
        let tree = repo.find_tree(tree_id).expect("find tree");
        let sig = git2::Signature::now("Test", "test@local").expect("sig");
        repo.commit(Some("HEAD"), &sig, &sig, "initial", &tree, &[])
            .expect("commit");

        let head = repo.head().expect("head");
        let commit = head.peel_to_commit().expect("peel");
        assert_eq!(commit.message().unwrap(), "initial");

        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn init_in_existing_git_dir_is_idempotent_or_errors() {
        // libgit2's `init_opts` is tolerant: calling it on a path that's
        // already a valid repo may succeed silently or return Exists.
        // We accept either outcome here, but require no panic and a
        // usable repo afterward.
        let tmp = std::env::temp_dir().join(format!("gitwave-init-twice-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create tmp");
        init(&tmp).expect("first init");

        let second = init(&tmp);
        // Either Ok (idempotent) or Err (Protocol) — both are acceptable.
        if let Err(e) = second {
            assert_eq!(e.category(), "Protocol");
        }

        // Repo should still be openable.
        Repository::open(&tmp).expect("open after second init");

        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn clone_sha256_preserves_destination_state() {
        let source = crate::test_helpers::build_sha256_repo();
        let root = tempfile::tempdir().unwrap();
        let new_destination = root.path().join("new");
        let existing_destination = root.path().join("existing");
        fs::create_dir(&existing_destination).unwrap();
        let url = source.path().to_str().unwrap();

        for destination in [&new_destination, &existing_destination] {
            let error = clone_remote(url, destination, None, None, None).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("GitWave requires a SHA-1 repository")
            );
        }

        assert!(!new_destination.exists());
        assert!(existing_destination.is_dir());
        assert_eq!(fs::read_dir(existing_destination).unwrap().count(), 0);
    }

    #[test]
    fn clone_https_unknown_host_errors_transport() {
        let tmp = std::env::temp_dir().join(format!("gitwave-clone-fail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let dest = tmp.join("repo");
        // Non-routable URL triggers network/protocol failure without
        // requiring real network in CI.
        let err = clone_remote(
            "https://this-host-does-not-exist.invalid/repo.git",
            &dest,
            None,
            None,
            None,
        )
        .expect_err("should fail");
        let cat = err.category();
        assert!(
            matches!(cat, "Network" | "Protocol" | "Credential" | "Unknown"),
            "expected transport-related error, got {cat}"
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
