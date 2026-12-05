use super::*;

#[test]
fn prepared_revert_preserves_authorship_and_creates_an_empty_repeat_commit() {
    use crate::application::branch_checkout::commit_rewrite::{prepare_revert, rewrite_prepared};

    let (path, repo) = build_linear_repo(2);
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let source = repo.refname_to_id("HEAD").unwrap();
    let previous_tree = repo
        .find_commit(source)
        .unwrap()
        .parent(0)
        .unwrap()
        .tree_id();
    let mut config = repo.config().unwrap();
    config.set_str("user.name", "Fixture Reverter").unwrap();
    config
        .set_str("user.email", "reverter@example.invalid")
        .unwrap();
    repo.reference("refs/heads/keep", source, false, "fixture")
        .unwrap();
    let (ctx, workspace) = workspace_fixture("Prepared Revert");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = || prepare_revert(&ctx, &workspace.id, &selected.id, &source.to_string());

    let first: git2::Oid = rewrite_prepared(&ctx, &prepare().unwrap())
        .unwrap()
        .parse()
        .unwrap();
    let commit = repo.find_commit(first).unwrap();
    assert_eq!(commit.tree_id(), previous_tree);
    assert_eq!(commit.parent_id(0).unwrap(), source);
    assert_eq!(commit.author().name().unwrap(), "Fixture Reverter");
    assert_eq!(commit.author().email().unwrap(), "reverter@example.invalid");
    assert_eq!(
        commit.committer().name().unwrap(),
        commit.author().name().unwrap()
    );
    assert_eq!(
        commit.message().unwrap().trim_end(),
        format!("Revert \"commit 1\"\n\nThis reverts commit {source}.")
    );
    assert!(!path.join("file1.txt").exists());
    let log = repo.reflog("HEAD").unwrap();
    assert_eq!(
        log.get(0).unwrap().message().unwrap(),
        Some("commit: Revert \"commit 1\"")
    );
    let index = fs::read(repo.path().join("index")).unwrap();
    let repeat: git2::Oid = rewrite_prepared(&ctx, &prepare().unwrap())
        .unwrap()
        .parse()
        .unwrap();
    let repeated = repo.find_commit(repeat).unwrap();
    assert_eq!(repeated.parent_id(0).unwrap(), first);
    assert_eq!(repeated.tree_id(), previous_tree);
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), repeat);

    repo.set_head_detached(source).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let detached: git2::Oid = rewrite_prepared(&ctx, &prepare().unwrap())
        .unwrap()
        .parse()
        .unwrap();
    assert!(repo.head_detached().unwrap());
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), detached);
    assert_eq!(
        repo.find_commit(detached).unwrap().parent_id(0).unwrap(),
        source
    );
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), repeat);
    assert_eq!(repo.refname_to_id("refs/heads/keep").unwrap(), source);
    assert!(repo.statuses(None).unwrap().is_empty());
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
    drop((commit, repeated, log, config));
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_revert_keeps_git_state_on_conflict_and_checks_the_confirmed_head() {
    use crate::application::branch_checkout::commit_rewrite::{prepare_revert, rewrite_prepared};
    use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};

    let (path, repo) = build_linear_repo(2);
    let source = repo.refname_to_id("HEAD").unwrap();
    let root = repo.find_commit(source).unwrap().parent_id(0).unwrap();
    let (ctx, workspace) = workspace_fixture("Revert rejection");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = |oid: git2::Oid| {
        prepare_revert(&ctx, &workspace.id, &selected.id, &oid.to_string()).unwrap()
    };
    let stale = prepare(source);
    let sig = git2::Signature::now("Fixture Editor", "editor@example.invalid").unwrap();
    let edited = b"Newer content to keep\n";
    let tree = write_and_stage(&repo, "file1.txt", std::str::from_utf8(edited).unwrap());
    let tip = make_commit(
        &repo,
        &sig,
        "Edit file before reverting its addition",
        tree,
        &[source],
    );
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    assert_eq!(
        rewrite_prepared(&ctx, &stale).unwrap_err().code(),
        codes::git::REVERT_TARGET_CHANGED
    );
    let tree = repo.find_tree(tree).unwrap();
    let merge = repo
        .commit(
            None,
            &sig,
            &sig,
            "Two parents",
            &tree,
            &[
                &repo.find_commit(tip).unwrap(),
                &repo.find_commit(root).unwrap(),
            ],
        )
        .unwrap();
    let index = fs::read(repo.path().join("index")).unwrap();
    for (oid, code, message) in [
        (source, codes::git::REVERT_CONFLICTS, "file1.txt"),
        (root, codes::git::GIT_ERROR, "parent 0"),
        (
            merge,
            codes::git::REVERT_MERGE_COMMIT,
            "explicit reverse merge",
        ),
    ] {
        let error = rewrite_prepared(&ctx, &prepare(oid)).unwrap_err();
        assert_eq!(error.code(), code);
        assert!(error.to_string().contains(message), "{error}");
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), tip);
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        assert_eq!(fs::read(path.join("file1.txt")).unwrap(), edited);
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        assert!(repo.statuses(None).unwrap().is_empty());
    }
    fs::write(path.join("file0.txt"), b"Existing staged change\n").unwrap();
    stage_paths_for_checkout_fixture(&repo, "file0.txt");
    let dirty_index = fs::read(repo.path().join("index")).unwrap();
    assert_eq!(
        rewrite_prepared(&ctx, &prepare(source)).unwrap_err().code(),
        codes::git::DIRTY_WORKTREE
    );
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), dirty_index);
    assert_eq!(
        fs::read(path.join("file0.txt")).unwrap(),
        b"Existing staged change\n"
    );
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), tip);
    drop((stale, tree));
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_rewrites_follow_locked_branch_aliases_and_preserve_their_links() {
    use crate::application::branch_checkout::commit_rewrite::{
        prepare_cherry_pick, prepare_revert, rewrite_prepared,
    };

    let (path, repo, source, base) = cherry_pick_fixture();
    const OUTER: &str = "refs/heads/rewrite-outer";
    const INNER: &str = "refs/heads/rewrite-inner";
    const TERMINAL: &str = "refs/heads/main";
    const OTHER: &str = "refs/heads/other";
    repo.reference_symbolic(INNER, TERMINAL, false, "fixture")
        .unwrap();
    repo.reference_symbolic(OUTER, INNER, false, "fixture")
        .unwrap();
    repo.reference_symbolic("HEAD", OUTER, true, "fixture")
        .unwrap();
    repo.reference(OTHER, base, false, "fixture").unwrap();

    let (ctx, workspace) = workspace_fixture("Prepared symbolic rewrite");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let source = source.to_string();
    let pick = || prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source).unwrap();
    let stale = pick();
    repo.reference_symbolic(INNER, OTHER, true, "external change")
        .unwrap();
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
    assert_eq!(
        rewrite_prepared(&ctx, &stale).unwrap_err().code(),
        codes::git::CHERRY_PICK_TARGET_CHANGED
    );
    assert_eq!(repo.refname_to_id(TERMINAL).unwrap(), base);
    assert!(!path.join("file1.txt").exists());
    repo.reference_symbolic(INNER, TERMINAL, true, "fixture")
        .unwrap();

    let plan = pick();
    let lock = repo.path().join(format!("{INNER}.lock"));
    fs::write(&lock, b"held elsewhere").unwrap();
    assert!(rewrite_prepared(&ctx, &plan).is_err());
    assert_eq!(fs::read(&lock).unwrap(), b"held elsewhere");
    fs::remove_file(lock).unwrap();
    let alias_logs = [OUTER, INNER].map(|name| fs::read(repo.path().join("logs").join(name)).ok());
    let picked: git2::Oid = rewrite_prepared(&ctx, &plan).unwrap().parse().unwrap();
    assert_eq!(repo.refname_to_id(TERMINAL).unwrap(), picked);
    assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"v1\n");
    let revert = prepare_revert(&ctx, &workspace.id, &selected.id, &source).unwrap();
    let reverted: git2::Oid = rewrite_prepared(&ctx, &revert).unwrap().parse().unwrap();
    assert!(!path.join("file1.txt").exists());
    assert_eq!(
        repo.find_commit(reverted).unwrap().parent_id(0).unwrap(),
        picked
    );
    assert_eq!(repo.refname_to_id(TERMINAL).unwrap(), reverted);
    assert_eq!(repo.refname_to_id(OTHER).unwrap(), base);
    for (from, to) in [("HEAD", OUTER), (OUTER, INNER), (INNER, TERMINAL)] {
        let reference = repo.find_reference(from).unwrap();
        assert_eq!(reference.symbolic_target().unwrap(), Some(to));
        assert_eq!(repo.refname_to_id(from).unwrap(), reverted);
    }
    for (name, original) in [OUTER, INNER].into_iter().zip(alias_logs) {
        assert_eq!(fs::read(repo.path().join("logs").join(name)).ok(), original);
    }
    for name in ["HEAD", TERMINAL] {
        let log = repo.reflog(name).unwrap();
        assert_eq!(log.get(0).unwrap().id_new(), reverted);
        assert_eq!(log.get(1).unwrap().id_new(), picked);
    }
    assert!(repo.statuses(None).unwrap().is_empty());
    drop((plan, stale, revert, repo));
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_rewrite_protects_an_alias_checked_out_in_another_worktree() {
    use crate::application::branch_checkout::commit_rewrite::{
        prepare_cherry_pick, rewrite_prepared,
    };
    use crate::infrastructure::git::worktree::add_worktree;

    let (path, repo, source, base) = cherry_pick_fixture();
    const ALIAS: &str = "refs/heads/rewrite-alias";
    repo.reference_symbolic(ALIAS, "refs/heads/main", false, "fixture")
        .unwrap();
    repo.reference_symbolic("HEAD", ALIAS, true, "fixture")
        .unwrap();
    repo.reference("refs/heads/other", base, false, "fixture")
        .unwrap();
    let linked_path = path.with_extension("linked-rewrite-alias");
    add_worktree(&repo, "linked", &linked_path, "other", false, None).unwrap();
    let linked = git2::Repository::open(&linked_path).unwrap();
    linked
        .reference_symbolic("HEAD", ALIAS, true, "fixture")
        .unwrap();
    let index = fs::read(linked.path().join("index")).unwrap();
    let (ctx, workspace) = workspace_fixture("Rewrites protect shared aliases");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let plan = prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source.to_string()).unwrap();
    assert_eq!(
        rewrite_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::CHERRY_PICK_BLOCKED
    );
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
    assert_eq!(linked.refname_to_id("HEAD").unwrap(), base);
    assert_eq!(fs::read(linked.path().join("index")).unwrap(), index);
    assert!(!path.join("file1.txt").exists() && !linked_path.join("file1.txt").exists());
    drop((plan, linked, repo));
    let _ = fs::remove_dir_all(linked_path);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_cherry_pick_preserves_metadata_and_targets_branch_or_detached_head() {
    use crate::application::branch_checkout::commit_rewrite::{
        prepare_cherry_pick, rewrite_prepared,
    };

    let (path, repo, source, base) = cherry_pick_fixture();
    let (other_path, other) = build_linear_repo(1);
    let other_tip = other.refname_to_id("HEAD").unwrap();
    let (ctx, workspace) = workspace_fixture("Prepared Cherry-pick");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let other_id = add_fixture_repo(&ctx, &workspace, &other_path).id;
    set_active_repo(&ctx, workspace.id.clone(), Some(other_id)).unwrap();
    let prepare = || prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source.to_string());

    let plan = prepare().unwrap();
    let new_tip = rewrite_prepared(&ctx, &plan).unwrap();
    let result = repo.find_commit(new_tip.parse().unwrap()).unwrap();
    let original = repo.find_commit(source).unwrap();
    assert_ne!(result.id(), source);
    assert_eq!(result.parent_id(0).unwrap(), base);
    assert_eq!(result.parent_count(), 1);
    assert_eq!(result.author().name(), original.author().name());
    assert_eq!(result.author().email(), original.author().email());
    assert_eq!(result.author().when(), original.author().when());
    assert_eq!(result.tree_id(), original.tree_id());
    assert!(result
        .message()
        .unwrap()
        .starts_with(&format!("commit 1\n\n(cherry picked from commit {source})")));
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), result.id());
    assert_eq!(
        repo.refname_to_id("refs/heads/pick-source").unwrap(),
        source
    );
    assert_eq!(other.refname_to_id("HEAD").unwrap(), other_tip);
    assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"v1\n");
    assert!(repo.statuses(None).unwrap().is_empty());
    for name in ["HEAD", "refs/heads/main"] {
        let log = repo.reflog(name).unwrap();
        let entry = log.get(0).unwrap();
        assert_eq!((entry.id_old(), entry.id_new()), (base, result.id()));
        assert_eq!(entry.message().unwrap(), Some("commit: commit 1"));
    }

    let index = fs::read(repo.path().join("index")).unwrap();
    assert_eq!(
        rewrite_prepared(&ctx, &prepare().unwrap())
            .unwrap_err()
            .code(),
        codes::git::CHERRY_PICK_NO_CHANGES
    );
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);

    repo.set_head_detached(base).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let detached = rewrite_prepared(&ctx, &prepare().unwrap()).unwrap();
    assert!(repo.head_detached().unwrap());
    assert_eq!(repo.refname_to_id("HEAD").unwrap().to_string(), detached);
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), result.id());
    assert_eq!(
        repo.refname_to_id("refs/heads/pick-source").unwrap(),
        source
    );
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
    assert!(repo.statuses(None).unwrap().is_empty());
    assert!(!repo.path().join("MERGE_MSG").exists());
    assert!(!repo.path().join("CHERRY_PICK_HEAD").exists());

    let linked_root = tempfile::tempdir().unwrap();
    let linked_path = linked_root.path().join("linked");
    let branch = repo
        .reference("refs/heads/linked", base, false, "linked fixture")
        .unwrap();
    let mut options = git2::WorktreeAddOptions::new();
    options.reference(Some(&branch));
    let linked = repo
        .worktree("linked", &linked_path, Some(&options))
        .unwrap();
    let linked_repo = git2::Repository::open_from_worktree(&linked).unwrap();
    let linked_selection = add_fixture_repo(&ctx, &workspace, &linked_path);
    let linked_plan = prepare_cherry_pick(
        &ctx,
        &workspace.id,
        &linked_selection.id,
        &source.to_string(),
    )
    .unwrap();
    let linked_result = rewrite_prepared(&ctx, &linked_plan).unwrap();
    assert_eq!(
        linked_repo.refname_to_id("HEAD").unwrap().to_string(),
        linked_result
    );
    assert_eq!(
        repo.refname_to_id("refs/heads/linked").unwrap().to_string(),
        linked_result
    );
    assert_eq!(repo.refname_to_id("HEAD").unwrap().to_string(), detached);
    assert_eq!(fs::read(linked_path.join("file1.txt")).unwrap(), b"v1\n");
    assert_eq!(
        linked_repo
            .reflog("HEAD")
            .unwrap()
            .get(0)
            .unwrap()
            .message()
            .unwrap(),
        Some("commit: commit 1")
    );
    drop((linked_plan, linked_repo, linked, options));
    drop(branch);

    drop((plan, original, result));
    drop((repo, other));
    let _ = fs::remove_dir_all(path);
    let _ = fs::remove_dir_all(other_path);
}

#[test]
fn prepared_cherry_pick_rejects_dirty_conflicted_and_stale_destinations() {
    use crate::application::branch_checkout::commit_rewrite::{
        prepare_cherry_pick, rewrite_prepared,
    };
    use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};

    let (path, repo, source, base) = cherry_pick_fixture();
    let (ctx, workspace) = workspace_fixture("Cherry-pick rejection");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = || prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source.to_string());
    let plan = prepare().unwrap();
    for name in [
        "HEAD.lock",
        "refs/heads/main.lock",
        "index.lock",
        "logs/HEAD.lock",
        "logs/refs/heads/main.lock",
    ] {
        let lock = repo.path().join(name);
        fs::write(&lock, b"other writer").unwrap();
        assert!(rewrite_prepared(&ctx, &plan).is_err(), "{name}");
        assert_eq!(fs::read(&lock).unwrap(), b"other writer");
        fs::remove_file(lock).unwrap();
        assert!(!path.join("file1.txt").exists());
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
    }

    let merge_head = repo.path().join("MERGE_HEAD");
    let merge_marker = format!("{source}\n");
    fs::write(&merge_head, &merge_marker).unwrap();
    assert_eq!(
        rewrite_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::CHERRY_PICK_BLOCKED
    );
    assert_eq!(fs::read_to_string(&merge_head).unwrap(), merge_marker);
    fs::remove_file(merge_head).unwrap();
    let sequencer = repo.path().join("sequencer");
    let todo = format!("pick {source} fixture\n");
    fs::create_dir(&sequencer).unwrap();
    fs::write(sequencer.join("todo"), &todo).unwrap();
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
    assert_eq!(
        rewrite_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::CHERRY_PICK_BLOCKED
    );
    assert_eq!(fs::read_to_string(sequencer.join("todo")).unwrap(), todo);
    fs::remove_dir_all(sequencer).unwrap();
    let exclude = repo.path().join("info/exclude");
    let previous_excludes = fs::read(&exclude).unwrap();
    fs::write(&exclude, b"file1.txt\n").unwrap();
    let ignored = path.join("file1.txt");
    fs::write(&ignored, b"ignored bytes\n").unwrap();
    assert_eq!(
        rewrite_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::CHECKOUT_PROTECTED_PATH
    );
    assert_eq!(fs::read(&ignored).unwrap(), b"ignored bytes\n");
    fs::remove_file(ignored).unwrap();
    fs::write(&exclude, previous_excludes).unwrap();

    let dirty = path.join("file0.txt");
    fs::write(&dirty, b"existing work\n").unwrap();
    stage_paths_for_checkout_fixture(&repo, "file0.txt");
    let index = fs::read(repo.path().join("index")).unwrap();
    assert_eq!(
        rewrite_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::DIRTY_WORKTREE
    );
    assert_eq!(fs::read(&dirty).unwrap(), b"existing work\n");
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);

    let tree = write_and_stage(&repo, "file1.txt", "different addition\n");
    let sig = git2::Signature::now("Destination Author", "destination@example.invalid").unwrap();
    let destination = make_commit(&repo, &sig, "Different addition", tree, &[base]);
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    assert_eq!(
        rewrite_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::CHERRY_PICK_TARGET_CHANGED
    );
    drop(plan);
    let plan = prepare().unwrap();
    let index = fs::read(repo.path().join("index")).unwrap();
    let error = rewrite_prepared(&ctx, &plan).unwrap_err();
    assert_eq!(error.code(), codes::git::CHERRY_PICK_CONFLICTS);
    assert!(error.to_string().contains("file1.txt"));
    assert_eq!(
        fs::read(path.join("file1.txt")).unwrap(),
        b"different addition\n"
    );
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), destination);
    assert_eq!(repo.state(), git2::RepositoryState::Clean);
    assert!(repo.statuses(None).unwrap().is_empty());
    assert!(!repo.path().join("MERGE_MSG").exists());
    assert!(!repo.path().join("CHERRY_PICK_HEAD").exists());

    repo.set_head_detached(destination).unwrap();
    assert_eq!(
        rewrite_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::CHERRY_PICK_TARGET_CHANGED
    );
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), destination);
    drop((plan, repo));
    let _ = fs::remove_dir_all(path);
}

#[cfg(unix)]
#[test]
fn prepared_cherry_pick_keeps_git_metadata_inside_the_confirmed_repository() {
    use crate::application::branch_checkout::commit_rewrite::{
        prepare_cherry_pick, rewrite_prepared,
    };
    use std::os::unix::fs::symlink;

    let (path, repo, source, base) = cherry_pick_fixture();
    let outside = tempfile::tempdir().unwrap();
    let (ctx, workspace) = workspace_fixture("Cherry-pick metadata paths");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = || prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source.to_string());
    let plan = prepare().unwrap();

    for name in ["index", "logs/HEAD"] {
        let local = repo.path().join(name);
        let foreign = outside.path().join(local.file_name().unwrap());
        let original = fs::read(&local).unwrap();
        fs::write(&foreign, &original).unwrap();
        fs::remove_file(&local).unwrap();
        symlink(&foreign, &local).unwrap();
        assert_eq!(
            rewrite_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::FS_ERROR
        );
        assert!(fs::symlink_metadata(&local).unwrap().is_symlink());
        assert_eq!(fs::read(foreign).unwrap(), original);
        assert!(!path.join("file1.txt").exists());
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
        fs::remove_file(&local).unwrap();
        fs::write(local, original).unwrap();
    }

    let foreign_ref = outside.path().join("main");
    fs::write(&foreign_ref, format!("{base}\n")).unwrap();
    symlink(outside.path(), repo.path().join("refs/heads/outside")).unwrap();
    fs::write(repo.path().join("HEAD"), b"ref: refs/heads/outside/main\n").unwrap();
    assert_eq!(prepare().unwrap_err().code(), codes::git::FS_ERROR);
    assert_eq!(
        fs::read_to_string(foreign_ref).unwrap(),
        format!("{base}\n")
    );
    assert!(!outside.path().join("main.lock").exists());
    drop((plan, repo));
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_cherry_pick_records_gitlinks_without_changing_the_submodule_worktree() {
    use crate::application::branch_checkout::commit_rewrite::{
        prepare_cherry_pick, rewrite_prepared,
    };
    use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};
    use std::path::Path;

    let (path, repo) = build_linear_repo(1);
    let sig = git2::Signature::now("Test", "test@local").unwrap();
    let nested_path = path.join("library");
    let nested = git2::Repository::init(&nested_path).unwrap();
    nested
        .config()
        .unwrap()
        .set_bool("core.autocrlf", false)
        .unwrap();
    let tree = write_and_stage(&nested, "nested.txt", "original\n");
    let first = make_commit(&nested, &sig, "Original", tree, &[]);
    let tree = write_and_stage(&nested, "nested.txt", "incoming\n");
    let second = make_commit(&nested, &sig, "Incoming", tree, &[first]);
    nested
        .reset(
            &nested.find_object(first, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();

    let tree = write_and_stage(
        &repo,
        ".gitmodules",
        "[submodule \"library\"]\n\tpath = library\n\turl = https://example.invalid/library.git\n",
    );
    let with_gitlink = |tree, oid, extra_file: Option<_>| {
        let tree = repo.find_tree(tree).unwrap();
        let mut builder = repo.treebuilder(Some(&tree)).unwrap();
        builder
            .insert("library", oid, i32::from(git2::FileMode::Commit))
            .unwrap();
        if let Some(blob) = extra_file {
            builder
                .insert("picked.txt", blob, i32::from(git2::FileMode::Blob))
                .unwrap();
        }
        builder.write().unwrap()
    };
    let base_tree = with_gitlink(tree, first, None);
    let parent = repo.refname_to_id("HEAD").unwrap();
    let base = make_commit(&repo, &sig, "Submodule base", base_tree, &[parent]);
    let base_tree = repo.find_tree(base_tree).unwrap();
    let restore_index = || {
        let mut index = repo.index().unwrap();
        index.read_tree(&base_tree).unwrap();
        index.write().unwrap();
    };
    restore_index();
    assert!(repo.statuses(None).unwrap().is_empty());
    let add_file = repo.blob(b"incoming file\n").unwrap();

    let (ctx, workspace) = workspace_fixture("Cherry-pick submodule");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    for extra_file in [None, Some(add_file)] {
        let target_tree = with_gitlink(base_tree.id(), second, extra_file);
        let source = repo
            .commit(
                None,
                &sig,
                &sig,
                "Update gitlink",
                &repo.find_tree(target_tree).unwrap(),
                &[&repo.find_commit(base).unwrap()],
            )
            .unwrap();
        let plan =
            prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source.to_string()).unwrap();
        rewrite_prepared(&ctx, &plan).unwrap();
        let new_head = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(new_head.parent_id(0).unwrap(), base);
        assert_eq!(new_head.tree_id(), target_tree);
        let mut index = repo.index().unwrap();
        index.read(true).unwrap();
        assert_eq!(index.get_path(Path::new("library"), 0).unwrap().id, second);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), new_head.id());
        assert_eq!(nested.refname_to_id("HEAD").unwrap(), first);
        assert_eq!(
            fs::read(nested_path.join("nested.txt")).unwrap(),
            b"original\n"
        );
        let picked_file = path.join("picked.txt");
        if extra_file.is_some() {
            assert_eq!(fs::read(&picked_file).unwrap(), b"incoming file\n");
            fs::remove_file(picked_file).unwrap();
        } else {
            assert!(!picked_file.exists());
        }
        repo.reference("refs/heads/main", base, true, "restore fixture")
            .unwrap();
        restore_index();
    }
    drop(base_tree);
    drop((repo, nested));
    let _ = fs::remove_dir_all(path);
}

#[cfg(target_os = "linux")]
#[test]
fn prepared_rewrite_recovers_after_a_reflog_io_failure() {
    use crate::application::branch_checkout::commit_rewrite::{
        prepare_cherry_pick, prepare_revert, rewrite_prepared,
    };
    use crate::application::branch_checkout::merge::prepare_merge;
    use crate::application::branch_checkout::rebase::prepare_interactive_rebase;
    use crate::infrastructure::git::{
        interactive_rebase::InteractiveRebaseAction,
        test_helpers::{make_commit, write_and_stage},
    };
    use std::os::unix::fs::PermissionsExt as _;

    const CHILD: &str = "GITWAVE_REWRITE_FILE_LIMIT_CHILD";
    let Ok(mode) = std::env::var(CHILD) else {
        let module = module_path!().split_once("::").unwrap().1;
        let test = format!("{module}::prepared_rewrite_recovers_after_a_reflog_io_failure");
        for mode in ["direct", "alias", "detached", "pause", "merge"] {
            let outcome = std::process::Command::new("sh")
                .args([
                    "-c",
                    "umask 022 && ulimit -f 16 && trap '' XFSZ && exec \"$@\"",
                    "sh",
                ])
                .arg(std::env::current_exe().unwrap())
                .args(["--exact", &test, "--nocapture"])
                .env(CHILD, mode)
                .env("LC_ALL", "C")
                .output()
                .unwrap();
            assert!(
                outcome.status.success()
                    && String::from_utf8_lossy(&outcome.stdout).contains("running 1 test"),
                "{mode}: {}\n{}",
                String::from_utf8_lossy(&outcome.stdout),
                String::from_utf8_lossy(&outcome.stderr)
            );
        }
        return;
    };

    let limit = fs::read_to_string("/proc/self/limits").unwrap();
    let limit: usize = limit
        .lines()
        .find_map(|line| line.strip_prefix("Max file size"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let (path, repo, mut source, base) = cherry_pick_fixture();
    let tracked = path.join("file0.txt");
    if mode == "merge" {
        let current = repo.find_commit(source).unwrap();
        let tree = current.tree().unwrap();
        let mut builder = repo.treebuilder(Some(&tree)).unwrap();
        let blob = repo.blob(b"incoming change\n").unwrap();
        builder.insert("file0.txt", blob, 0o100644).unwrap();
        let signature = repo.signature().unwrap();
        source = repo
            .commit(
                None,
                &signature,
                &signature,
                "Update file0",
                &repo.find_tree(builder.write().unwrap()).unwrap(),
                &[&current],
            )
            .unwrap();
        repo.reference("refs/heads/pick-source", source, true, "fixture")
            .unwrap();
        fs::set_permissions(&tracked, fs::Permissions::from_mode(0o700)).unwrap();
        stage_paths_for_checkout_fixture(&repo, "file0.txt");
    }
    let original = if matches!(mode.as_str(), "pause" | "merge") {
        let tree = write_and_stage(&repo, "topic.txt", "edit me\n");
        let topic = make_commit(&repo, &repo.signature().unwrap(), "topic", tree, &[base]);
        repo.reset(
            &repo.find_object(topic, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();
        topic
    } else {
        base
    };
    let original_head_file = repo.path().join("ORIG_HEAD");
    let prior_original_head = format!("{source}\n");
    if mode == "merge" {
        fs::set_permissions(&tracked, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(&original_head_file, &prior_original_head).unwrap();
    }
    let alias = "refs/heads/rewrite-alias";
    if mode == "alias" {
        repo.reference_symbolic(alias, "refs/heads/main", false, "fixture")
            .unwrap();
        repo.reference_symbolic("HEAD", alias, true, "fixture")
            .unwrap();
    } else if mode == "detached" {
        repo.set_head_detached(base).unwrap();
    }
    let head = fs::read(repo.path().join("HEAD")).unwrap();
    let log = repo.path().join("logs/HEAD");
    let mut prior_head_log = fs::read(&log).unwrap();
    prior_head_log.resize(limit - 24, b'x');
    fs::write(&log, &prior_head_log).unwrap();
    let branch_log = repo.path().join("logs/refs/heads/main");
    let prior_branch_log = fs::read(&branch_log).unwrap();
    let index = repo.path().join("index");
    let prior_index = fs::read(&index).unwrap();
    let (ctx, workspace) = workspace_fixture("Rewrite log failure");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let assert_restored = |error: AppError| {
        assert!(error.to_string().contains("File too large"), "{error}");
        assert_eq!(fs::read(&log).unwrap(), prior_head_log);
        assert_eq!(fs::read(&branch_log).unwrap(), prior_branch_log);
        assert_eq!(fs::read(&index).unwrap(), prior_index);
        assert_eq!(fs::read(repo.path().join("HEAD")).unwrap(), head);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), original);
        assert!(!path.join("file1.txt").exists());
        assert!(!repo.path().join("gitwave-interactive-rebase.json").exists());
        // The rollback restores the on-disk index through a separate repository handle.
        let reopened = git2::Repository::open(&path).unwrap();
        let statuses = reopened.statuses(None).unwrap();
        let changes: Vec<_> = statuses
            .iter()
            .map(|entry| (entry.path().map(str::to_owned), entry.status()))
            .collect();
        assert!(changes.is_empty(), "worktree after rollback: {changes:?}");
    };
    if mode == "pause" {
        let plan =
            prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "pick-source").unwrap();
        let mut todos = plan.todos().to_vec();
        assert_eq!(todos.len(), 1);
        todos[0].action = InteractiveRebaseAction::Edit;
        assert_restored(plan.execute(&ctx, &todos).unwrap_err());
        assert_eq!(fs::read(path.join("topic.txt")).unwrap(), b"edit me\n");
    } else if mode == "merge" {
        let plan = prepare_merge(
            &ctx,
            &workspace.id,
            &selected.id,
            ("main", &original.to_string()),
            ("pick-source", &source.to_string()),
        )
        .unwrap();
        assert!(plan.preview().conflicts.is_empty());
        repo.config()
            .unwrap()
            .set_bool("core.autocrlf", true)
            .unwrap();
        fs::remove_file(&tracked).unwrap();
        {
            let view = git2::Repository::open(&path).unwrap();
            let mut checkout = git2::build::CheckoutBuilder::new();
            checkout.force();
            checkout.path("file0.txt").unwrap();
            view.checkout_head(Some(&mut checkout)).unwrap();
            assert_eq!(fs::read(&tracked).unwrap(), b"v0\r\n");
            assert!(view.statuses(None).unwrap().is_empty());
        }
        assert_eq!(
            plan.execute_clean(&ctx, false).unwrap_err().code(),
            codes::git::CHECKOUT_PROTECTED_PATH,
        );
        assert_eq!(fs::read(&tracked).unwrap(), b"v0\r\n");
        repo.config()
            .unwrap()
            .set_bool("core.autocrlf", false)
            .unwrap();
        fs::write(&tracked, b"v0\n").unwrap();
        fs::set_permissions(&tracked, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(&index, &prior_index).unwrap();
        assert_restored(plan.execute_clean(&ctx, false).unwrap_err());
        assert_eq!(
            fs::read_to_string(original_head_file).unwrap(),
            prior_original_head
        );
        assert_eq!(fs::read(&tracked).unwrap(), b"v0\n");
        assert_eq!(
            fs::metadata(tracked).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(fs::read(path.join("topic.txt")).unwrap(), b"edit me\n");
    } else {
        let source = source.to_string();
        // Cherry-pick adds file1. Revert has an empty result because file1 is already absent.
        for plan in [
            prepare_cherry_pick(&ctx, &workspace.id, &selected.id, &source).unwrap(),
            prepare_revert(&ctx, &workspace.id, &selected.id, &source).unwrap(),
        ] {
            assert_restored(rewrite_prepared(&ctx, &plan).unwrap_err());
        }
    }
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_reset_moves_only_the_confirmed_branch_and_keeps_untracked_files() {
    use crate::application::branch_checkout::reset::{prepare_reset, reset_prepared, ResetOutcome};
    use crate::infrastructure::git::stash::{list_stashes, save_stash};

    let (atlas_path, mut atlas) = build_linear_repo(2);
    atlas
        .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let (beacon_path, beacon) = build_linear_repo(1);
    let old = atlas.refname_to_id("HEAD").unwrap();
    let target = atlas.find_commit(old).unwrap().parent_id(0).unwrap();
    let beacon_head = beacon.refname_to_id("HEAD").unwrap();
    atlas
        .reference("refs/heads/keep", old, false, "fixture")
        .unwrap();
    fs::write(atlas_path.join("earlier-stash.txt"), b"earlier backup").unwrap();
    let existing_stash = save_stash(&mut atlas, Some("earlier"), true).unwrap();
    fs::write(atlas_path.join("file0.txt"), b"staged changes\n").unwrap();
    stage_paths_for_checkout_fixture(&atlas, "file0.txt");
    fs::write(atlas_path.join("file1.txt"), b"unstaged changes\n").unwrap();
    fs::write(atlas_path.join("local-only.txt"), b"keep untracked").unwrap();
    let nested = git2::Repository::init(atlas_path.join("nested")).unwrap();
    fs::write(atlas_path.join("nested/scratch"), b"keep nested bytes").unwrap();

    let (ctx, workspace) = workspace_fixture("Prepared reset");
    let selected = add_fixture_repo(&ctx, &workspace, &atlas_path);
    let active = add_fixture_repo(&ctx, &workspace, &beacon_path);
    let plan = prepare_reset(
        &ctx,
        &workspace.id,
        &selected.id,
        "main",
        &target.to_string(),
    )
    .unwrap();
    assert_eq!(plan.branch(), "main");
    assert_eq!(plan.target(), target);
    set_active_repo(&ctx, workspace.id.clone(), Some(active.id)).unwrap();
    assert!(matches!(
        reset_prepared(&ctx, &plan).unwrap(),
        ResetOutcome::Complete
    ));

    assert_eq!(
        atlas
            .find_reference("HEAD")
            .unwrap()
            .symbolic_target()
            .unwrap(),
        Some("refs/heads/main")
    );
    assert_eq!(atlas.refname_to_id("HEAD").unwrap(), target);
    assert_eq!(atlas.refname_to_id("refs/heads/keep").unwrap(), old);
    assert_eq!(beacon.refname_to_id("HEAD").unwrap(), beacon_head);
    let mut index = atlas.index().unwrap();
    index.read(true).unwrap();
    assert_eq!(
        index.write_tree().unwrap(),
        atlas.find_commit(target).unwrap().tree_id()
    );
    assert_eq!(fs::read(atlas_path.join("file0.txt")).unwrap(), b"v0\n");
    assert!(!atlas_path.join("file1.txt").exists());
    assert_eq!(
        fs::read(atlas_path.join("local-only.txt")).unwrap(),
        b"keep untracked"
    );
    assert_eq!(
        fs::read(atlas_path.join("nested/scratch")).unwrap(),
        b"keep nested bytes"
    );
    let stashes = list_stashes(&mut atlas).unwrap();
    assert_eq!(
        stashes
            .iter()
            .map(|entry| entry.oid.as_str())
            .collect::<Vec<_>>(),
        [existing_stash]
    );
    for reference in ["HEAD", "refs/heads/main"] {
        let log = atlas.reflog(reference).unwrap();
        let entry = log.get(0).unwrap();
        assert_eq!((entry.id_old(), entry.id_new()), (old, target));
        assert_eq!(
            entry.message().unwrap(),
            Some(format!("reset: moving to {target}").as_str())
        );
    }
    drop((plan, index, nested, atlas, beacon));
    let _ = fs::remove_dir_all(atlas_path);
    let _ = fs::remove_dir_all(beacon_path);
}

#[test]
fn prepared_reset_rechecks_branch_git_locks_and_dirty_bytes() {
    use crate::application::branch_checkout::reset::{prepare_reset, reset_prepared};

    let (path, repo) = build_linear_repo(2);
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let old = repo.refname_to_id("HEAD").unwrap();
    let target = repo.find_commit(old).unwrap().parent_id(0).unwrap();
    let file = path.join("file1.txt");
    let (ctx, workspace) = workspace_fixture("Stale reset");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = || {
        prepare_reset(
            &ctx,
            &workspace.id,
            &selected.id,
            "main",
            &target.to_string(),
        )
    };
    fs::write(&file, b"change A\n").unwrap();
    let plan = prepare().unwrap();
    fs::write(&file, b"change B\n").unwrap();
    assert_eq!(
        reset_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::RESET_TARGET_CHANGED
    );
    assert_eq!(fs::read(&file).unwrap(), b"change B\n");
    let plan = prepare().unwrap();
    let index = fs::read(repo.path().join("index")).unwrap();
    for name in [
        "HEAD.lock",
        "refs/heads/main.lock",
        "index.lock",
        "logs/HEAD.lock",
        "logs/refs/heads/main.lock",
    ] {
        let lock = repo.path().join(name);
        fs::write(&lock, b"other writer").unwrap();
        assert!(reset_prepared(&ctx, &plan).is_err(), "{name}");
        assert_eq!(fs::read(&lock).unwrap(), b"other writer");
        fs::remove_file(lock).unwrap();
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        assert_eq!(fs::read(&file).unwrap(), b"change B\n");
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), old);
    }
    fs::write(repo.path().join("MERGE_HEAD"), target.to_string()).unwrap();
    assert_eq!(
        reset_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::RESET_BLOCKED
    );
    assert!(repo.path().join("MERGE_HEAD").exists());
    fs::remove_file(repo.path().join("MERGE_HEAD")).unwrap();
    repo.set_head_detached(old).unwrap();
    assert_eq!(
        prepare().unwrap_err().code(),
        codes::git::RESET_DETACHED_HEAD
    );
    assert_eq!(
        reset_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::RESET_TARGET_CHANGED
    );
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
    assert_eq!(fs::read(&file).unwrap(), b"change B\n");
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), old);
    drop((plan, repo));
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_reset_validates_untracked_source_path_after_staged_rename() {
    use crate::application::branch_checkout::reset::{prepare_reset, reset_prepared, ResetOutcome};
    let (path, repo) = build_linear_repo(2);
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let old = repo.refname_to_id("HEAD").unwrap();
    let target = repo.find_commit(old).unwrap().parent_id(0).unwrap();
    let source = path.join("file1.txt");
    fs::rename(&source, path.join("moved.txt")).unwrap();
    let mut index = repo.index().unwrap();
    index
        .remove_path(std::path::Path::new("file1.txt"))
        .unwrap();
    index.add_path(std::path::Path::new("moved.txt")).unwrap();
    index.write().unwrap();
    fs::write(&source, b"untracked A\n").unwrap();

    let (ctx, workspace) = workspace_fixture("Reset after rename");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = || {
        prepare_reset(
            &ctx,
            &workspace.id,
            &selected.id,
            "main",
            &target.to_string(),
        )
        .unwrap()
    };
    let plan = prepare();
    fs::write(&source, b"untracked B\n").unwrap();
    assert_eq!(
        reset_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::RESET_TARGET_CHANGED
    );
    assert_eq!(fs::read(&source).unwrap(), b"untracked B\n");
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), old);
    assert!(matches!(
        reset_prepared(&ctx, &prepare()).unwrap(),
        ResetOutcome::Complete
    ));
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), target);
    assert!(!path.join("moved.txt").exists());
    assert!(!source.exists());
    drop((plan, index, repo));
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_reset_preserves_untracked_case_aliases() {
    use crate::application::branch_checkout::reset::{prepare_reset, reset_prepared, ResetOutcome};
    let (path, repo) = build_linear_repo(2);
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let old = repo.refname_to_id("HEAD").unwrap();
    let target = repo.find_commit(old).unwrap().parent_id(0).unwrap();
    let source = path.join("file1.txt");
    let alias = path.join("FILE1.txt");
    fs::rename(&source, path.join("moved.txt")).unwrap();
    let mut index = repo.index().unwrap();
    index
        .remove_path(std::path::Path::new("file1.txt"))
        .unwrap();
    index.add_path(std::path::Path::new("moved.txt")).unwrap();
    index.write().unwrap();
    fs::write(&alias, b"preserve this untracked file").unwrap();
    let folded = source.exists();

    let (ctx, workspace) = workspace_fixture("Reset filename spelling");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let plan = prepare_reset(
        &ctx,
        &workspace.id,
        &selected.id,
        "main",
        &target.to_string(),
    )
    .unwrap();
    let result = reset_prepared(&ctx, &plan);
    if folded {
        assert_eq!(
            result.unwrap_err().code(),
            codes::git::CHECKOUT_PROTECTED_PATH
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), old);
    } else {
        assert!(matches!(result.unwrap(), ResetOutcome::Complete));
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), target);
    }
    assert_eq!(fs::read(&alias).unwrap(), b"preserve this untracked file");
    drop((plan, index, repo));
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_reset_protects_other_worktrees_using_the_branch_through_aliases() {
    use crate::application::branch_checkout::reset::{prepare_reset, reset_prepared, ResetOutcome};
    use crate::infrastructure::git::worktree::add_worktree;
    let (path, main) = build_linear_repo(2);
    main.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let old = main.refname_to_id("HEAD").unwrap();
    let target = main.find_commit(old).unwrap().parent_id(0).unwrap();
    main.reference("refs/heads/other", old, false, "fixture")
        .unwrap();
    let linked_path = path.with_extension("linked-reset-fixture");
    add_worktree(&main, "linked", &linked_path, "other", false, None).unwrap();
    let linked = git2::Repository::open(&linked_path).unwrap();
    let (ctx, workspace) = workspace_fixture("Reset protected worktrees");
    let primary = add_fixture_repo(&ctx, &workspace, &path);
    let secondary = add_fixture_repo(&ctx, &workspace, &linked_path);
    let prepare = |id: &str, branch| {
        prepare_reset(&ctx, &workspace.id, id, branch, &target.to_string()).unwrap()
    };

    main.reference_symbolic("refs/heads/alias-main", "refs/heads/main", false, "fixture")
        .unwrap();
    linked
        .reference_symbolic("HEAD", "refs/heads/alias-main", true, "fixture")
        .unwrap();
    let plan = prepare(&primary.id, "main");
    assert_eq!(
        reset_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::RESET_BLOCKED
    );
    assert_eq!(main.refname_to_id("HEAD").unwrap(), old);
    assert_eq!(linked.refname_to_id("HEAD").unwrap(), old);
    assert!(path.join("file1.txt").exists() && linked_path.join("file1.txt").exists());

    main.reference_symbolic(
        "refs/heads/alias-private",
        "refs/worktree/selected",
        false,
        "fixture",
    )
    .unwrap();
    linked
        .reference_symbolic(
            "refs/worktree/selected",
            "refs/heads/main",
            false,
            "fixture",
        )
        .unwrap();
    linked
        .reference_symbolic("HEAD", "refs/heads/alias-private", true, "fixture")
        .unwrap();
    assert_eq!(linked.refname_to_id("HEAD").unwrap(), old);
    assert!(main.find_reference("refs/worktree/selected").is_err());
    assert_eq!(
        reset_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::RESET_BLOCKED
    );
    assert_eq!(main.refname_to_id("HEAD").unwrap(), old);

    linked
        .reference_symbolic("HEAD", "refs/heads/other", true, "fixture")
        .unwrap();
    main.reference_symbolic(
        "refs/heads/alias-other",
        "refs/heads/other",
        false,
        "fixture",
    )
    .unwrap();
    main.reference_symbolic("HEAD", "refs/heads/alias-other", true, "fixture")
        .unwrap();
    let plan = prepare(&secondary.id, "other");
    assert_eq!(
        reset_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::RESET_BLOCKED
    );
    main.reference_symbolic("HEAD", "refs/heads/main", true, "fixture")
        .unwrap();
    #[cfg(unix)]
    {
        let head_path = main.path().join("HEAD");
        let original = fs::read(&head_path).unwrap();
        fs::remove_file(&head_path).unwrap();
        std::os::unix::fs::symlink("refs/heads/other", &head_path).unwrap();
        assert_eq!(
            reset_prepared(&ctx, &plan).unwrap_err().code(),
            codes::git::RESET_BLOCKED
        );
        assert_eq!(linked.refname_to_id("HEAD").unwrap(), old);
        fs::remove_file(&head_path).unwrap();
        fs::write(&head_path, original).unwrap();
    }
    fs::write(main.path().join("BISECT_START"), "alias-other\n").unwrap();
    assert_eq!(
        reset_prepared(&ctx, &plan).unwrap_err().code(),
        codes::git::RESET_BLOCKED
    );
    fs::remove_file(main.path().join("BISECT_START")).unwrap();
    assert!(matches!(
        reset_prepared(&ctx, &plan).unwrap(),
        ResetOutcome::Complete
    ));
    assert_eq!(main.refname_to_id("HEAD").unwrap(), old);
    assert_eq!(linked.refname_to_id("HEAD").unwrap(), target);
    assert!(path.join("file1.txt").exists());
    assert!(!linked_path.join("file1.txt").exists());
    drop((plan, linked, main));
    let _ = fs::remove_dir_all(linked_path);
    let _ = fs::remove_dir_all(path);
}
