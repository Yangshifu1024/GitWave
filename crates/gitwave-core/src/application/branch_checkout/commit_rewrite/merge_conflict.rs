use super::{
    checkout_error, filesystem_error, require_git_file, restore_worktree, verify_literal_source,
    workspace_sync_lock, worktree_paths, AppError, Changes, CheckoutBuilder, GitFileLock,
    Repository, Result, StateFile, WorktreePublication, WorktreeRecovery,
};
use crate::{
    application::branch_checkout::merge::ConflictCandidate,
    infrastructure::git::merge::{MergeKind, MergeResult},
};
use gitwave_git::git2_adapter::raw_git_error;
use std::{collections::BTreeSet, fs};

pub(in crate::application::branch_checkout) fn publish(
    worktree: WorktreePublication<'_>,
    open_checked: impl Fn() -> Result<Repository>,
    check_directory: impl Fn(&Repository) -> Result<()>,
    changed: impl Fn() -> AppError,
    calculate: impl FnOnce(&Repository) -> Result<ConflictCandidate>,
    conflicts: Vec<String>,
) -> Result<MergeResult> {
    let workspace = workspace_sync_lock(worktree.workspace);
    let _serialized = workspace
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let refs = Repository::open(open_checked()?.path()).map_err(raw_git_error)?;
    let (_retained, _head) = worktree.lock_target(&refs, &changed)?;
    let repo = open_checked()?;
    let index_path = repo.path().join("index");
    require_git_file(repo.path(), &index_path)?;
    let index_lock = GitFileLock::acquire(&index_path).map_err(filesystem_error)?;
    require_git_file(repo.path(), &index_path)?;
    let mut index = repo.index().map_err(raw_git_error)?;
    if index.path() != Some(index_path.as_path()) {
        return Err(changed());
    }
    index.read(true).map_err(raw_git_error)?;
    drop(index);
    worktree.check_operation(&repo, None)?;
    let source_tip = worktree.source_tree(&repo)?;
    let source = repo.find_tree(source_tip).map_err(raw_git_error)?;
    let candidate = calculate(&repo)?;
    let target = repo
        .find_tree(candidate.materialized_tree(&repo, &source)?)
        .map_err(raw_git_error)?;
    Changes::read_reset(&repo, &source, &target)?.guard_rewrite_paths(&repo, &source, &target)?;
    let paths = worktree_paths(
        &repo
            .diff_tree_to_tree(Some(&source), Some(&target), None)
            .map_err(raw_git_error)?,
    );
    let mut backup = WorktreeRecovery::prepare(&repo, &source, &paths, &candidate.output)?;

    // Prepare all metadata and the full conflict-stage index before touching
    // the selected worktree. Publish the index last.
    let mut state = ["ORIG_HEAD", "MERGE_HEAD", "MERGE_MODE", "MERGE_MSG"]
        .into_iter()
        .map(|name| {
            let bytes = fs::read(candidate.repo.path().join(name)).map_err(filesystem_error)?;
            StateFile::prepare(&repo, name, bytes, name != "ORIG_HEAD")
        })
        .collect::<Result<Vec<_>>>()?;
    let pending_index = candidate.repo.path().join("publish-index");
    fs::copy(candidate.repo.path().join("index"), &pending_index).map_err(filesystem_error)?;

    open_checked()?;
    worktree.check_source(&repo, source_tip, &changed)?;
    worktree.check_operation(&repo, None)?;
    verify_literal_source(&repo, &paths, &source)?;
    let mut written = BTreeSet::new();
    let applied = (|| -> Result<()> {
        for file in &mut state {
            file.install(&repo)?;
        }
        if !paths.is_empty() {
            // The temporary checkout already resolved path collisions and
            // produced the exact marker bytes. Install that tree literally.
            let mut options = CheckoutBuilder::new();
            options
                .safe()
                .overwrite_ignored(false)
                .disable_filters(true)
                .disable_pathspec_match(true)
                .update_index(false)
                .progress(|path, _, _| {
                    if let Some(path) = path {
                        written.insert(path.to_owned());
                    }
                });
            for path in &paths {
                options.path(path).map_err(raw_git_error)?;
            }
            repo.checkout_tree(target.as_object(), Some(&mut options))
                .map_err(raw_git_error)?;
        }
        backup.verify_output(&repo, &paths)?;
        open_checked()?;
        for file in &state {
            file.verify(&repo)?;
        }
        require_git_file(repo.path(), &index_path)?;
        index_lock
            .replace_locked(&pending_index, &index_path)
            .map_err(filesystem_error)?;
        Ok(())
    })();

    if let Err(error) = applied {
        let recovery = check_directory(&repo).and_then(|_| {
            let restored =
                restore_worktree(&repo, &source, &target, &paths, Some((&backup, &written)));
            let mut metadata_restored = Ok(());
            for file in state.iter().rev() {
                // A replaced marker must not prevent restoring unrelated files.
                let undone = file.undo(&repo);
                metadata_restored = metadata_restored.and(undone);
            }
            restored.and(metadata_restored)
        });
        return Err(checkout_error(error, backup.retain_on_error(recovery)));
    }
    Ok(MergeResult {
        kind: MergeKind::ThreeWay,
        conflicts,
        new_head: worktree.head.tip.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        application::branch_checkout::{reference_chain::ReferenceChain, CheckoutDirectory},
        domain::error_codes as codes,
        infrastructure::git::test_helpers::{build_linear_repo, make_commit, write_and_stage},
    };
    use std::cell::Cell;

    #[test]
    fn rolls_back_to_the_pinned_worktree_if_workspace_selection_changes_after_checkout() {
        let (path, repo) = build_linear_repo(1);
        let base = repo.head().unwrap().peel_to_commit().unwrap();
        let signature = repo.signature().unwrap();
        let mut builder = repo.treebuilder(Some(&base.tree().unwrap())).unwrap();
        builder
            .insert("file0.txt", repo.blob(b"incoming\n").unwrap(), 0o100644)
            .unwrap();
        let incoming = repo
            .commit(
                None,
                &signature,
                &signature,
                "Incoming",
                &repo.find_tree(builder.write().unwrap()).unwrap(),
                &[&base],
            )
            .unwrap();
        repo.reference("refs/heads/incoming", incoming, false, "fixture")
            .unwrap();
        let tree = write_and_stage(&repo, "file0.txt", "local\n");
        let head = make_commit(&repo, &signature, "Local", tree, &[base.id()]);
        repo.checkout_head(Some(CheckoutBuilder::new().force()))
            .unwrap();

        let changed = || AppError::version_conflict(codes::git::MERGE_TARGET_CHANGED, "Relinked");
        let original = repo.path().join("ORIG_HEAD");
        fs::write(&original, format!("{}\n", base.id())).unwrap();
        let saved_index = fs::read(repo.path().join("index")).unwrap();
        let saved_orig = fs::read(&original).unwrap();
        let directory = CheckoutDirectory::read(&repo).unwrap();
        let head_chain = ReferenceChain::read(&repo, "HEAD", changed).unwrap();
        let observed = Cell::new(false);
        let conflicts = ["file0.txt".to_owned()];

        let error = publish(
            WorktreePublication {
                workspace: "merge rollback",
                head: &head_chain,
                extra_refs: &["refs/heads/incoming".to_owned()],
                existing_pause: None,
                blocked_code: codes::git::MERGE_BLOCKED,
                blocked_message: "Blocked",
            },
            || {
                if repo.path().join("MERGE_HEAD").exists() {
                    observed.set(true);
                    let file = fs::read_to_string(path.join("file0.txt")).unwrap();
                    assert!(file.starts_with("<<<<<<< HEAD\nlocal\n"));
                    assert_eq!(fs::read_to_string(&original).unwrap(), format!("{head}\n"));
                    return Err(changed());
                }
                Ok(Repository::open(&path).unwrap())
            },
            |opened| {
                if CheckoutDirectory::read(opened).is_ok_and(|value| value == directory) {
                    Ok(())
                } else {
                    Err(changed())
                }
            },
            changed,
            |repo| ConflictCandidate::calculate(repo, head, incoming, "incoming", &conflicts),
            conflicts.to_vec(),
        )
        .unwrap_err();
        assert!(observed.get());
        assert_eq!(error.code(), codes::git::MERGE_TARGET_CHANGED);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), saved_index);
        assert_eq!(fs::read(&original).unwrap(), saved_orig);
        assert_eq!(fs::read(path.join("file0.txt")).unwrap(), b"local\n");
        for name in ["MERGE_HEAD", "MERGE_MODE", "MERGE_MSG"] {
            assert!(!repo.path().join(name).exists());
        }
        assert!(repo.statuses(None).unwrap().is_empty());
        drop((builder, base));
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }
}
