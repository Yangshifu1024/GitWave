//! Submodule management (S1 / roadmap v0.1; full support in v0.2):
//! list, init, update (recursive), add, deinit.

use git2::{ObjectFormat, RemoteRedirect, Repository};
use same_file::Handle;
use serde::Serialize;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use gitwave_domain::error::{AppError, Result};
use gitwave_domain::error_codes as codes;

use super::credentials::{
    CredentialProvider, InlineAuth, InlineCredentialProvider, http_credential_origin, redacted_url,
    run_with_credentials,
};
use super::git2_adapter::{map_git_err, map_git_err_ref, open_local};
use crate::proxy::{self, ProxySnapshot};

use super::remote::{CancelFlag, attach_proxy, provider_for_operation, restrict_auth_origin};

fn auth_failure(url: &str, error: &git2::Error) -> AppError {
    let safe_url = redacted_url(url);
    AppError::credential_with(
        codes::git::SUBMODULE_AUTH_FAILED,
        format!("submodule auth failed for {safe_url}: {error}"),
        &[("url", safe_url), ("error", error.to_string())],
    )
}

fn cancelled(cancel: &Option<CancelFlag>) -> bool {
    cancel
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Acquire))
}

fn check_cancelled(cancel: &Option<CancelFlag>) -> Result<()> {
    if cancelled(cancel) {
        return Err(AppError::protocol(
            codes::git::SYNC_CANCELLED,
            "submodule operation cancelled",
        ));
    }
    Ok(())
}

/// Drive one submodule fetch-backed operation through the same credential
/// strategy as fetch/push/clone: the provider's callbacks go into the
/// options (F012 in-app credentials win, SSH keeps ssh-agent, HTTPS falls
/// through helper-without-interaction → app keyring) and the outcome drives
/// helper approve/reject. `Auth` maps to the dedicated credential code the
/// frontend's F012 prompt keys on; without all this an authenticated
/// submodule remote failed with a bare libgit2 error and no recovery path.
/// `cancel` is observed both at the credential-fill wait and at transfer
/// progress — the run_sync_op timeout flips it, and an in-flight transfer
/// aborts at the next callback instead of running to network completion.
fn update_with_credentials<T>(
    url: &str,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
    proxy: &ProxySnapshot,
    build: impl FnOnce(&mut git2::SubmoduleUpdateOptions) -> std::result::Result<T, git2::Error>,
    other_error: impl FnOnce(&git2::Error) -> AppError,
) -> Result<T> {
    check_cancelled(&cancel)?;
    let provider: Arc<dyn CredentialProvider> = match auth {
        Some(auth) if http_credential_origin(url).is_some() => Arc::new(
            InlineCredentialProvider::for_operation(url.to_owned(), auth, proxy.clone())
                .remember_only_if_issued(),
        ),
        _ => provider_for_operation(url, cancel.clone(), auth, proxy),
    };
    // `.fetch` implies allow_fetch(true), matching `git submodule update`.
    let mut opts = git2::SubmoduleUpdateOptions::new();
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout.allow_conflicts(true);
    let mut cb = provider.callbacks();
    if let Some(flag) = &cancel {
        let flag = Arc::clone(flag);
        cb.transfer_progress(move |_stats| !flag.load(Ordering::Relaxed));
    }
    let mut fo = git2::FetchOptions::new();
    if auth.is_some() {
        fo.follow_redirects(RemoteRedirect::None);
    }
    fo.remote_callbacks(cb);
    fo.prune(git2::FetchPrune::On);
    if let Err(error) = attach_proxy(&mut fo, proxy) {
        return Err(other_error(&error));
    }
    opts.fetch(fo).checkout(checkout);
    let result = run_with_credentials(
        &*provider,
        || {
            let result = build(&mut opts);
            if cancelled(&cancel) {
                return Err(git2::Error::from_str("submodule operation cancelled"));
            }
            result
        },
        |error| auth_failure(url, error),
        other_error,
    );
    check_cancelled(&cancel)?;
    result
}

fn clone_failure(error: String) -> AppError {
    AppError::unknown_with(
        codes::git::SUBMODULE_CLONE_FAILED,
        format!(
            "submodule clone failed: {error} — review the submodule directory and .gitmodules before trying again"
        ),
        &[("error", error)],
    )
}

fn add_failure(error: impl ToString) -> AppError {
    let error = error.to_string();
    AppError::unknown_with(
        codes::git::SUBMODULE_ADD_FAILED,
        format!("submodule add: {error}"),
        &[("error", error)],
    )
}

fn real_directory(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    metadata.is_dir() && !metadata.file_type().is_symlink()
}

fn checked_destination(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = root.to_path_buf();
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(add_failure("enter a relative submodule path"));
        };
        if name.to_string_lossy().eq_ignore_ascii_case(".git") {
            return Err(add_failure("the submodule path cannot contain .git"));
        }
        path.push(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if real_directory(&meta) => {}
            Ok(_) => return Err(add_failure("the submodule path must use real directories")),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(add_failure(error)),
        }
    }
    Ok(path)
}

fn existing_checkout(path: &Path, url: &str, format: ObjectFormat) -> Result<Option<Repository>> {
    let mut entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(add_failure(error)),
    };
    if entries.next().transpose().map_err(add_failure)?.is_none() {
        return Ok(None);
    }
    let direct_marker =
        fs::symlink_metadata(path.join(".git")).is_ok_and(|meta| !meta.file_type().is_symlink());
    if direct_marker
        && let Ok(checkout) = open_local(path)
        && checkout.object_format() == format
        && checkout
            .workdir()
            .is_some_and(|workdir| same_directory(workdir, path))
        && checkout
            .head()
            .and_then(|head| head.peel_to_commit())
            .is_ok()
        && checkout
            .config()
            .and_then(|config| config.get_string("remote.origin.url"))
            .is_ok_and(|configured| configured == url)
    {
        return Ok(Some(checkout));
    }
    Err(add_failure(
        "choose a new or empty directory, or an existing checkout of this remote",
    ))
}

fn same_directory(left: &Path, right: &Path) -> bool {
    fs::canonicalize(left)
        .ok()
        .zip(fs::canonicalize(right).ok())
        .is_some_and(|(left, right)| left == right)
}

fn remove_failed_checkout(root: &Path, relative: &Path, owned: Handle) {
    if let Ok(destination) = checked_destination(root, relative)
        && fs::symlink_metadata(&destination).is_ok_and(|metadata| real_directory(&metadata))
        && Handle::from_path(&destination).is_ok_and(|current| current == owned)
    {
        drop(owned);
        // libgit2 cleans the checkout contents on clone failure. Remove
        // its leftover root only if no files or subdirectories remain.
        let _ = fs::remove_dir(destination);
    }
}

fn check_child_checkout(
    child: &Repository,
    destination: &Path,
    admin: &Path,
    format: ObjectFormat,
) -> Result<()> {
    if child.object_format() != format
        || !same_directory(child.path(), admin)
        || !child
            .workdir()
            .is_some_and(|workdir| same_directory(workdir, destination))
    {
        return Err(add_failure(
            "the submodule checkout changed or has an incompatible object format",
        ));
    }
    Ok(())
}

/// One submodule of the active repository.
#[derive(Debug, Clone, Serialize)]
pub struct SubmoduleInfo {
    pub name: String,
    /// Path relative to the repo root.
    pub path: String,
    pub url: Option<String>,
    /// Whether the submodule is registered in `.git/config` (init'ed).
    pub initialized: bool,
    /// Checked-out HEAD sha, `None` when the submodule worktree is absent.
    pub head_sha: Option<String>,
    /// Whether the checked-out HEAD matches the sha recorded in the parent
    /// index (the gitlink) — false means the submodule needs an update.
    pub in_sync: bool,
}

/// All `.gitmodules` entries with their state. Read-only — the previous
/// `sm.init(false)` probe silently re-registered deinit'ed submodules.
pub fn list_submodules(repo: &Repository) -> Result<Vec<SubmoduleInfo>> {
    let mut out = Vec::new();
    for sm in repo.submodules().map_err(map_git_err)? {
        let name = sm.name().unwrap_or("").to_string();
        // Initialized = the repo's local config carries the submodule's
        // settings (`git submodule init` / `add` writes them there).
        let initialized = {
            let cfg = repo.config().map_err(map_git_err)?;
            cfg.get_string(&format!("submodule.{name}.url")).is_ok()
        };
        let head_sha = sm
            .open()
            .ok()
            .and_then(|sub_repo| sub_repo.head().ok()?.target().map(|o| o.to_string()));
        // The gitlink recorded in the parent index is what a checkout of
        // the parent expects the submodule HEAD to be.
        let index_sha = repo.index().ok().and_then(|index| {
            index
                .get_path(Path::new(sm.path()), 0)
                .map(|entry| entry.id.to_string())
        });
        let in_sync = match (&head_sha, index_sha) {
            (Some(head), Some(recorded)) => *head == recorded,
            _ => false,
        };
        out.push(SubmoduleInfo {
            name,
            path: sm.path().to_string_lossy().into_owned(),
            url: sm.url().ok().flatten().map(str::to_string),
            initialized,
            head_sha,
            in_sync,
        });
    }
    Ok(out)
}

fn find<'repo>(repo: &'repo Repository, name: &str) -> Result<git2::Submodule<'repo>> {
    repo.find_submodule(name).map_err(|_| {
        AppError::protocol_with(
            codes::git::SUBMODULE_NOT_FOUND,
            format!("submodule not found: {name}"),
            &[("name", name.to_string())],
        )
    })
}

/// Register a submodule in `.git/config` (`git submodule init`).
pub fn init_submodule(repo: &Repository, name: &str) -> Result<()> {
    find(repo, name)?.init(true).map_err(map_git_err)?;
    Ok(())
}

/// Clone / fetch / checkout the submodule worktree
/// (`git submodule update --init`); with `recursive`, repeat for every
/// nested submodule of the freshly checked-out worktree.
pub fn update_submodule(
    repo: &Repository,
    name: &str,
    recursive: bool,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
) -> Result<()> {
    update_submodule_in(repo, name, recursive, cancel, auth, &proxy::snapshot())
}

fn update_submodule_in(
    repo: &Repository,
    name: &str,
    recursive: bool,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
    proxy: &ProxySnapshot,
) -> Result<()> {
    let mut sm = find(repo, name)?;
    let url = sm.url().ok().flatten().unwrap_or_default().to_string();
    update_with_credentials(
        &url,
        cancel.clone(),
        auth,
        proxy,
        |opts| sm.update(true, Some(opts)),
        map_git_err_ref,
    )?;
    if recursive {
        // Open the submodule's worktree and update whatever it declares.
        let sub_repo = sm.open().map_err(map_git_err)?;
        let nested: Vec<String> = sub_repo
            .submodules()
            .map_err(map_git_err)?
            .iter_mut()
            .map(|s| s.name().unwrap_or("").to_string())
            .collect();
        for nested_name in nested {
            update_submodule_in(&sub_repo, &nested_name, true, cancel.clone(), auth, proxy)?;
        }
    }
    Ok(())
}

/// Add a submodule at `path` cloning from `url`, staging the gitlink and
/// `.gitmodules` entry (`git submodule add` semantics). Changes are
/// staged, NOT committed — the user commits them through the normal flow.
pub fn add_submodule(
    repo: &Repository,
    url: &str,
    path: &str,
    cancel: Option<CancelFlag>,
    auth: Option<&InlineAuth>,
) -> Result<()> {
    if url.trim().is_empty() || path.trim().is_empty() {
        return Err(AppError::protocol(
            codes::git::SUBMODULE_ARGS_REQUIRED,
            "submodule URL and path are required",
        ));
    }
    if path.contains("..") || Path::new(path).is_absolute() {
        return Err(AppError::protocol(
            codes::git::SUBMODULE_PATH_INVALID,
            "submodule path must be a relative path inside the repository",
        ));
    }
    restrict_auth_origin(
        auth,
        http_credential_origin(url).as_deref(),
        codes::git::SUBMODULE_AUTH_FAILED,
    )?;
    let root = repo
        .workdir()
        .ok_or_else(|| add_failure("the repository has no working directory"))?;
    let relative = Path::new(path);
    let destination = checked_destination(root, relative)?;
    let format = repo.object_format();
    let existing = existing_checkout(&destination, url, format)?;
    let admin = if let Some(checkout) = &existing {
        checkout.path().to_owned()
    } else {
        let admin = checked_destination(repo.commondir(), &Path::new("modules").join(path))?;
        match fs::symlink_metadata(&admin) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(add_failure(error)),
            Ok(_) => return Err(add_failure("the submodule path already has Git metadata")),
        }
        admin
    };
    check_cancelled(&cancel)?;
    let new_destination =
        fs::symlink_metadata(&destination).is_err_and(|error| error.kind() == ErrorKind::NotFound);
    let mut sm = repo.submodule(url, relative, true).map_err(add_failure)?;
    check_child_checkout(
        &sm.open().map_err(add_failure)?,
        &destination,
        &admin,
        format,
    )?;
    if existing.is_none() {
        // libgit2 can clean out the destination when a clone fails. Only
        // clone into the fresh checkout created by the setup above.
        for entry in fs::read_dir(&destination).map_err(add_failure)? {
            let entry = entry.map_err(add_failure)?;
            if entry.file_name() != ".git" || !entry.file_type().map_err(add_failure)?.is_file() {
                return Err(add_failure(
                    "files appeared in the submodule directory during setup",
                ));
            }
        }
        let owned = new_destination
            .then(|| Handle::from_path(&destination).ok())
            .flatten();
        let result = update_with_credentials(
            url,
            cancel.clone(),
            auth,
            &proxy::snapshot(),
            |opts| sm.clone(Some(opts)).map(|_| ()),
            |error| clone_failure(error.to_string()),
        );
        if let Err(error) = result {
            if let Some(owned) = owned {
                remove_failed_checkout(root, relative, owned);
            }
            // Setup has already written metadata. Stop rather than offering
            // a retry that would collide with the now-existing submodule.
            return Err(if error.code() == codes::git::SUBMODULE_AUTH_FAILED {
                clone_failure(error.to_string())
            } else {
                error
            });
        }
    }
    check_child_checkout(
        &sm.open().map_err(add_failure)?,
        &destination,
        &admin,
        format,
    )?;
    check_cancelled(&cancel)?;
    sm.add_finalize().map_err(map_git_err)?;
    Ok(())
}

/// Unregister a submodule from `.git/config` (`git submodule deinit`).
/// Milder than git's version: the submodule worktree is left untouched
/// (nothing is deleted); the entry stays in `.gitmodules` and the index.
pub fn deinit_submodule(repo: &Repository, name: &str) -> Result<()> {
    // Validate the submodule exists (name or path lookup).
    find(repo, name)?;
    // Remove through the repo's live config so its cache stays consistent —
    // editing the file behind the repo's back is invisible to lookups.
    let mut config = repo.config().map_err(map_git_err)?;
    // Collect keys in a scoped block: entries borrows config until dropped.
    let mut keys: Vec<String> = Vec::new();
    {
        let mut entries = config
            .entries(Some(&format!("submodule\\.{name}\\.")))
            .map_err(map_git_err)?;
        // ConfigEntries has a custom `next()` rather than the Iterator trait.
        while let Some(entry) = entries.next() {
            if let Ok(entry) = entry
                && let Ok(key) = entry.name()
            {
                keys.push(key.to_string());
            }
        }
    }
    if keys.is_empty() {
        return Err(AppError::protocol_with(
            codes::git::SUBMODULE_NOT_INITIALIZED,
            format!("submodule not initialized: {name}"),
            &[("name", name.to_string())],
        ));
    }
    for key in keys {
        config.remove(&key).map_err(map_git_err)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_helpers::build_linear_repo;
    use std::fs;

    fn cleanup(path: &std::path::Path) {
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn no_submodules_yields_empty_list() {
        let (path, repo) = build_linear_repo(1);
        let subs = list_submodules(&repo).unwrap();
        assert!(subs.is_empty());
        cleanup(&path);
    }

    #[test]
    fn init_and_update_missing_submodule_errors() {
        let (path, repo) = build_linear_repo(1);
        let err = init_submodule(&repo, "nope").unwrap_err();
        assert_eq!(err.category(), "Protocol");
        let err = update_submodule(&repo, "nope", false, None, None).unwrap_err();
        assert_eq!(err.category(), "Protocol");
        cleanup(&path);
    }

    #[test]
    fn add_sha256_submodule_leaves_parent_index_unchanged() {
        let child = crate::test_helpers::build_sha256_repo();
        let (parent_path, repo) = build_linear_repo(1);
        let url = reqwest::Url::from_file_path(child.path()).unwrap();
        let mut parent_index = repo.index().unwrap();
        parent_index
            .read_tree(&repo.head().unwrap().peel_to_tree().unwrap())
            .unwrap();
        parent_index.write().unwrap();
        let index = repo.path().join("index");
        let original_index = fs::read(&index).unwrap();

        let error = add_submodule(&repo, url.as_str(), "libs/child", None, None).unwrap_err();

        assert_eq!(error.code(), codes::git::SUBMODULE_CLONE_FAILED);
        assert!(
            error
                .to_string()
                .contains("GitWave requires a SHA-1 repository")
        );
        assert_eq!(fs::read(&index).unwrap(), original_index);
        assert!(!parent_path.join("libs/child").exists());

        let existing = parent_path.join("libs/existing");
        fs::create_dir(&existing).unwrap();
        let existing_identity = Handle::from_path(&existing).unwrap();
        let error = add_submodule(&repo, url.as_str(), "libs/existing", None, None).unwrap_err();
        assert_eq!(error.code(), codes::git::SUBMODULE_CLONE_FAILED);
        assert_eq!(Handle::from_path(&existing).unwrap(), existing_identity);
        assert_eq!(fs::read(index).unwrap(), original_index);
        drop(existing_identity);
        cleanup(&parent_path);
    }

    #[test]
    fn add_then_deinit_roundtrip() {
        let (child_path, _child) = build_linear_repo(1);
        let (parent_path, repo) = build_linear_repo(1);
        let url = child_path.to_str().expect("utf8 temp path");

        add_submodule(&repo, url, "libs/child", None, None).expect("add");
        let subs = list_submodules(&repo).expect("list");
        assert_eq!(subs.len(), 1, "one submodule after add: {subs:?}");
        assert_eq!(subs[0].path, "libs/child");
        assert!(subs[0].initialized, "submodule_add registers and inits");
        assert!(subs[0].head_sha.is_some(), "worktree was cloned");

        deinit_submodule(&repo, "libs/child").expect("deinit");
        let subs = list_submodules(&repo).expect("list after deinit");
        assert!(!subs[0].initialized, "deinit unregisters from .git/config");
        // Config-only deinit leaves the worktree in place, so the checkout
        // stays in sync with the index — nothing is deleted.
        assert!(subs[0].in_sync);

        // Bad paths are rejected before touching git.
        assert!(add_submodule(&repo, url, "../escape", None, None).is_err());
        assert!(add_submodule(&repo, url, "", None, None).is_err());

        cleanup(&parent_path);
        cleanup(&child_path);
    }

    #[test]
    fn add_preserves_existing_files_and_registers_a_matching_checkout() {
        let (child_path, child) = build_linear_repo(1);
        let (parent_path, repo) = build_linear_repo(1);
        let url = child_path.to_str().unwrap();
        let occupied = parent_path.join("occupied");
        fs::create_dir(&occupied).unwrap();
        fs::write(occupied.join("keep.txt"), "keep me").unwrap();
        assert!(add_submodule(&repo, url, "occupied", None, None).is_err());
        assert_eq!(
            fs::read_to_string(occupied.join("keep.txt")).unwrap(),
            "keep me"
        );
        assert!(!parent_path.join(".gitmodules").exists());

        let destination = parent_path.join("compatible");
        let cloned = Repository::clone(url, &destination).unwrap();
        fs::write(destination.join("keep.txt"), "local file").unwrap();
        add_submodule(&repo, url, "compatible", None, None).unwrap();
        let entry = repo
            .index()
            .unwrap()
            .get_path(Path::new("compatible"), 0)
            .unwrap();
        assert_eq!(entry.id, child.head().unwrap().target().unwrap());
        assert_eq!(entry.mode, 0o160000);
        assert_eq!(
            fs::read_to_string(destination.join("keep.txt")).unwrap(),
            "local file"
        );
        drop(cloned);
        cleanup(&parent_path);
        cleanup(&child_path);
    }

    #[cfg(unix)]
    #[test]
    fn add_rejects_a_symlink_ancestor_before_touching_the_repository() {
        let (child_path, _child) = build_linear_repo(1);
        let (parent_path, repo) = build_linear_repo(1);
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), parent_path.join("link")).unwrap();
        assert!(
            add_submodule(
                &repo,
                child_path.to_str().unwrap(),
                "link/child",
                None,
                None
            )
            .is_err()
        );
        assert!(!outside.path().join("child").exists());
        assert!(!parent_path.join(".gitmodules").exists());
        cleanup(&parent_path);
        cleanup(&child_path);
    }

    #[test]
    fn update_submodule_prunes_stale_remote_tracking_refs() {
        let (child_path, child) = build_linear_repo(1);
        let (parent_path, repo) = build_linear_repo(1);
        let initial_child_tip = child.head().unwrap().target().unwrap();
        child
            .reference(
                "refs/heads/stale-sub-branch",
                initial_child_tip,
                false,
                "stale branch",
            )
            .unwrap();

        let url = child_path.to_str().expect("utf8 temp path");
        add_submodule(&repo, url, "libs/child", None, None).expect("add");
        {
            let sub_repo = repo.find_submodule("libs/child").unwrap().open().unwrap();
            assert!(
                sub_repo
                    .find_reference("refs/remotes/origin/stale-sub-branch")
                    .is_ok()
            );
        }

        child
            .find_reference("refs/heads/stale-sub-branch")
            .unwrap()
            .delete()
            .unwrap();
        let tree = crate::test_helpers::write_and_stage(&child, "next.txt", "next\n");
        let sig = git2::Signature::now("Test", "test@local").unwrap();
        let next_child_tip = crate::test_helpers::make_commit(
            &child,
            &sig,
            "child next",
            tree,
            &[initial_child_tip],
        );

        // Advance the parent's gitlink entry in the index to a commit not yet in
        // the submodule's ODB so `git_submodule_update` invokes fetch+prune.
        let mut idx = repo.index().unwrap();
        let mut entry = idx.get_path(Path::new("libs/child"), 0).unwrap();
        entry.id = next_child_tip;
        idx.add(&entry).unwrap();
        idx.write().unwrap();

        update_submodule(&repo, "libs/child", false, None, None).expect("update");
        let sub_repo = repo.find_submodule("libs/child").unwrap().open().unwrap();
        assert_eq!(sub_repo.head().unwrap().target(), Some(next_child_tip));
        assert!(
            sub_repo
                .find_reference("refs/remotes/origin/stale-sub-branch")
                .is_err(),
            "submodule update fetch must prune deleted upstream branches"
        );

        cleanup(&parent_path);
        cleanup(&child_path);
    }
}
