use super::*;

#[test]
fn dirty_checkout_revalidates_contents_and_keeps_ignored_siblings() {
    use crate::application::branch_checkout::{
        checkout_dirty, prepare_checkout, CheckoutChoice, CheckoutPreparation, CheckoutStash,
    };
    use crate::domain::branch::BranchKind;
    let (path, repo) = build_linear_repo(2);
    repo.config()
        .unwrap()
        .set_bool("core.ignorecase", true)
        .unwrap();
    let mut repo = git2::Repository::open(&path).unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let head = repo.refname_to_id("HEAD").unwrap();
    let prior = repo.find_commit(head).unwrap().parent_id(0).unwrap();
    repo.reference("refs/heads/same", head, false, "fixture")
        .unwrap();
    repo.reference("refs/heads/older", prior, false, "fixture")
        .unwrap();
    fs::write(path.join("other-stash.txt"), "independent change\n").unwrap();
    let other_stash =
        crate::infrastructure::git::stash::save_stash(&mut repo, Some("unrelated"), true).unwrap();
    fs::write(
        repo.path().join("info/exclude"),
        "mixed/secret.key\nmixed/nested/\n",
    )
    .unwrap();
    fs::create_dir_all(path.join("mixed/nested")).unwrap();
    let nested = git2::Repository::init(path.join("mixed/nested")).unwrap();
    fs::write(path.join("mixed/nested/data"), "nested private data").unwrap();
    fs::write(path.join("mixed/secret.key"), "private bytes").unwrap();
    fs::write(path.join("mixed/public"), "public bytes").unwrap();
    fs::write(path.join("file0.txt"), "staged A\n").unwrap();
    stage_paths_for_checkout_fixture(&repo, "file0.txt");
    fs::write(path.join("file1.txt"), "worktree A\n").unwrap();

    let (ctx, workspace) = workspace_fixture("Dirty checkout");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let plan =
        |name| match prepare_checkout(&ctx, &workspace.id, &selected.id, BranchKind::Local, name)
            .unwrap()
        {
            CheckoutPreparation::Ready(plan) => plan,
            other => panic!("dirty checkout should prepare: {other:?}"),
        };
    let old = plan("same");
    assert_eq!(old.change_count(), 3);
    fs::write(path.join("file1.txt"), "worktree B\n").unwrap();
    assert_eq!(
        checkout_dirty(&ctx, &old, CheckoutChoice::Discard, "backup")
            .unwrap_err()
            .code(),
        codes::git::CHECKOUT_CHANGED,
    );
    fs::write(path.join("file0.txt"), "staged B\n").unwrap();
    stage_paths_for_checkout_fixture(&repo, "file0.txt");
    fs::write(path.join("file1.txt"), "worktree A\n").unwrap();
    assert_eq!(
        checkout_dirty(&ctx, &old, CheckoutChoice::StashAndSwitch, "backup")
            .unwrap_err()
            .code(),
        codes::git::CHECKOUT_CHANGED,
    );
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
    assert_eq!(
        crate::infrastructure::git::stash::list_stashes(&mut repo)
            .unwrap()
            .len(),
        1
    );
    let result = checkout_dirty(
        &ctx,
        &plan("same"),
        CheckoutChoice::StashAndSwitch,
        "backup",
    )
    .unwrap();
    assert!(
        matches!(result.stash, CheckoutStash::Reapplied),
        "{result:?}"
    );
    assert_eq!(repo.head().unwrap().name().unwrap(), "refs/heads/same");
    assert_eq!(
        fs::read_to_string(path.join("file0.txt")).unwrap(),
        "staged B\n"
    );
    assert_eq!(
        fs::read_to_string(path.join("file1.txt")).unwrap(),
        "worktree A\n"
    );
    assert_eq!(
        fs::read_to_string(path.join("mixed/public")).unwrap(),
        "public bytes"
    );
    let copy = crate::infrastructure::git::working_copy::status(&repo, &selected.id).unwrap();
    assert_eq!(copy.files.len(), 3);
    assert!(copy.files.iter().all(|file| !file.staged));
    let result = checkout_dirty(&ctx, &plan("older"), CheckoutChoice::Discard, "backup").unwrap();
    assert!(
        matches!(result.stash, CheckoutStash::Discarded),
        "{result:?}"
    );
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), prior);
    assert!(!path.join("mixed/public").exists());
    assert!(!path.join("file1.txt").exists());
    assert_eq!(
        fs::read_to_string(path.join("mixed/secret.key")).unwrap(),
        "private bytes"
    );
    assert_eq!(
        fs::read_to_string(path.join("mixed/nested/data")).unwrap(),
        "nested private data"
    );
    let stashes = crate::infrastructure::git::stash::list_stashes(&mut repo).unwrap();
    assert_eq!(stashes.len(), 1);
    assert_eq!(stashes[0].oid, other_stash);
    crate::infrastructure::git::worktree_guard::ensure_clean(&repo).unwrap();
    drop((repo, nested));
    let _ = fs::remove_dir_all(path);
}

#[test]
fn dirty_checkout_protects_index_hidden_files_and_discards_renames() {
    use crate::application::branch_checkout::{
        checkout_dirty, prepare_checkout, CheckoutChoice, CheckoutPreparation, CheckoutStash,
    };
    use crate::domain::branch::BranchKind;
    let (path, repo) = build_linear_repo(2);
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let head = repo.refname_to_id("HEAD").unwrap();
    repo.reference("refs/heads/same", head, false, "fixture")
        .unwrap();
    let (ctx, workspace) = workspace_fixture("Hidden changes");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let plan =
        || match prepare_checkout(&ctx, &workspace.id, &selected.id, BranchKind::Local, "same")
            .unwrap()
        {
            CheckoutPreparation::Ready(plan) => plan,
            other => panic!("dirty checkout should prepare: {other:?}"),
        };

    let hidden = std::path::Path::new("file0.txt");
    let worktree_file = path.join(hidden);
    let mut index = repo.index().unwrap();
    let mut original = index.get_path(hidden, 0).unwrap();
    let saved_flags = (original.flags, original.flags_extended);
    fs::write(&worktree_file, b"private content").unwrap();
    fs::write(path.join("untracked"), b"other file").unwrap();
    fs::write(repo.path().join("info/exclude"), "file0.txt\n").unwrap();
    index.remove_path(hidden).unwrap();
    index.write().unwrap();
    let protected = |plan| {
        let error =
            checkout_dirty(&ctx, &plan, CheckoutChoice::Discard, "saved changes").unwrap_err();
        assert_eq!(error.code(), codes::git::CHECKOUT_PROTECTED_PATH);
        assert_eq!(fs::read(&worktree_file).unwrap(), b"private content");
        assert!(repo.find_reference("refs/stash").is_err());
    };
    protected(*plan());
    let assume_valid = git2::IndexEntryFlag::VALID.bits();
    let extended = git2::IndexEntryFlag::EXTENDED.bits();
    let skip_worktree = git2::IndexEntryExtendedFlag::SKIP_WORKTREE.bits();
    for (flags, flags_extended) in [(assume_valid, 0), (extended, skip_worktree)] {
        original.flags = saved_flags.0 | flags;
        original.flags_extended = saved_flags.1 | flags_extended;
        index.add(&original).unwrap();
        index.write().unwrap();
        protected(*plan());
    }
    (original.flags, original.flags_extended) = saved_flags;
    index.add(&original).unwrap();
    index.write().unwrap();
    assert_eq!(repo.head().unwrap().target(), Some(head));

    fs::rename(path.join("file1.txt"), path.join("renamed")).unwrap();
    fs::write(path.join("added"), b"staged content").unwrap();
    stage_paths_for_checkout_fixture(&repo, "added");
    fs::remove_file(path.join("added")).unwrap();
    let outcome = checkout_dirty(&ctx, &plan(), CheckoutChoice::Discard, "saved changes").unwrap();
    assert!(
        matches!(outcome.stash, CheckoutStash::Discarded),
        "{outcome:?}"
    );
    assert!(!path.join("renamed").exists());
    assert_eq!(repo.head().unwrap().name().unwrap(), "refs/heads/same");
    crate::infrastructure::git::worktree_guard::ensure_clean(&repo).unwrap();
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn dirty_checkout_refuses_to_replace_a_directory_with_ignored_files() {
    use crate::application::branch_checkout::{
        checkout_dirty, prepare_checkout, CheckoutChoice, CheckoutPreparation,
    };
    use crate::domain::branch::BranchKind;
    use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};
    let (path, repo) = build_linear_repo(1);
    let base = repo.refname_to_id("HEAD").unwrap();
    let tree = write_and_stage(&repo, "mixed", "destination file\n");
    let dest = make_commit(
        &repo,
        &git2::Signature::now("Test", "test@local").unwrap(),
        "Replace directory",
        tree,
        &[base],
    );
    repo.reference("refs/heads/destination", dest, false, "fixture")
        .unwrap();
    repo.reset(
        &repo.find_object(base, None).unwrap(),
        git2::ResetType::Hard,
        None,
    )
    .unwrap();
    fs::write(repo.path().join("info/exclude"), "mixed/secret.key\n").unwrap();
    fs::create_dir(path.join("mixed")).unwrap();
    fs::write(path.join("mixed/public"), b"untracked draft").unwrap();
    fs::write(path.join("mixed/secret.key"), b"ignored data").unwrap();
    let (ctx, workspace) = workspace_fixture("Protected checkout");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let CheckoutPreparation::Ready(plan) = prepare_checkout(
        &ctx,
        &workspace.id,
        &selected.id,
        BranchKind::Local,
        "destination",
    )
    .unwrap() else {
        panic!("dirty checkout should prepare");
    };
    let outcome = checkout_dirty(&ctx, &plan, CheckoutChoice::Discard, "saved changes");
    assert!(matches!(outcome, Err(error) if error.code() == codes::git::CHECKOUT_PROTECTED_PATH));
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
    assert!(repo.find_reference("refs/stash").is_err());
    assert_eq!(
        fs::read(path.join("mixed/public")).unwrap(),
        b"untracked draft"
    );
    assert_eq!(
        fs::read(path.join("mixed/secret.key")).unwrap(),
        b"ignored data"
    );
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn dirty_checkout_keeps_the_stash_on_restore_conflict() {
    use crate::application::branch_checkout::{
        checkout_dirty, prepare_checkout, CheckoutChoice, CheckoutPreparation, CheckoutStash,
    };
    use crate::domain::branch::BranchKind;
    use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};
    let (path, mut repo) = build_linear_repo(1);
    let base = repo.refname_to_id("HEAD").unwrap();
    let tree = write_and_stage(&repo, "file0.txt", "destination version\n");
    let dest = make_commit(
        &repo,
        &git2::Signature::now("Test", "test@local").unwrap(),
        "Destination",
        tree,
        &[base],
    );
    repo.reference("refs/heads/destination", dest, false, "fixture")
        .unwrap();
    repo.reset(
        &repo.find_object(base, None).unwrap(),
        git2::ResetType::Hard,
        None,
    )
    .unwrap();
    fs::write(path.join("file0.txt"), "local version\n").unwrap();
    stage_paths_for_checkout_fixture(&repo, "file0.txt");
    fs::write(path.join("note.txt"), "local untracked\n").unwrap();
    let (ctx, workspace) = workspace_fixture("Conflicted checkout");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let CheckoutPreparation::Ready(plan) = prepare_checkout(
        &ctx,
        &workspace.id,
        &selected.id,
        BranchKind::Local,
        "destination",
    )
    .unwrap() else {
        panic!("dirty checkout should prepare");
    };
    let result = checkout_dirty(
        &ctx,
        &plan,
        CheckoutChoice::StashAndSwitch,
        "original changes",
    )
    .unwrap();
    assert!(
        matches!(result.stash, CheckoutStash::Kept(error) if error.code() == codes::git::STASH_APPLY_CONFLICTS)
    );
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), dest);
    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    assert!(index.has_conflicts());
    let stash = crate::infrastructure::git::stash::list_stashes(&mut repo).unwrap();
    assert_eq!(stash.len(), 1);
    let backup = repo
        .find_commit(git2::Oid::from_str(&stash[0].oid).unwrap())
        .unwrap();
    assert_eq!(backup.parent_count(), 3);
    assert_eq!(backup.parent_id(0).unwrap(), base);
    let original = backup
        .tree()
        .unwrap()
        .get_path(std::path::Path::new("file0.txt"))
        .unwrap();
    assert_eq!(
        repo.find_blob(original.id()).unwrap().content(),
        b"local version\n"
    );
    drop(backup);
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
fn prepared_detached_checkout_locks_source_and_uses_selected_repository() {
    use crate::application::branch_checkout::{
        checkout_clean, prepare_commit_checkout, CheckoutPreparation,
    };

    let (atlas_path, atlas) = build_linear_repo(2);
    let (beacon_path, beacon) = build_linear_repo(1);
    atlas
        .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let head = atlas.refname_to_id("HEAD").unwrap();
    let older = atlas.find_commit(head).unwrap().parent_id(0).unwrap();
    let beacon_head = beacon.refname_to_id("HEAD").unwrap();
    atlas
        .reference_symbolic("refs/heads/alias", "refs/heads/main", false, "fixture")
        .unwrap();
    atlas
        .reference_symbolic("HEAD", "refs/heads/alias", true, "fixture")
        .unwrap();
    let (ctx, workspace) = workspace_fixture("Detached checkout");
    let selected = add_fixture_repo(&ctx, &workspace, &atlas_path);
    let active = add_fixture_repo(&ctx, &workspace, &beacon_path);
    assert!(matches!(
        prepare_commit_checkout(&ctx, &workspace.id, &selected.id, &head.to_string()).unwrap(),
        CheckoutPreparation::Current
    ));
    let CheckoutPreparation::Ready(plan) =
        prepare_commit_checkout(&ctx, &workspace.id, &selected.id, &older.to_string()).unwrap()
    else {
        panic!("older commit should be ready");
    };
    assert_eq!(plan.change_count(), 0);
    assert_eq!(plan.local_name(), &older.to_string()[..7]);
    set_active_repo(&ctx, workspace.id.clone(), Some(active.id)).unwrap();
    let index = fs::read(atlas.path().join("index")).unwrap();
    let source = fs::read(atlas_path.join("file1.txt")).unwrap();
    for name in [
        "refs/heads/main.lock",
        "HEAD.lock",
        "index.lock",
        "logs/HEAD.lock",
    ] {
        let lock = atlas.path().join(name);
        fs::write(&lock, b"other writer").unwrap();
        assert!(checkout_clean(&ctx, &plan).is_err(), "{name}");
        assert_eq!(fs::read(&lock).unwrap(), b"other writer");
        fs::remove_file(lock).unwrap();
        assert_eq!(atlas.refname_to_id("HEAD").unwrap(), head);
        assert_eq!(fs::read(atlas.path().join("index")).unwrap(), index);
        assert_eq!(fs::read(atlas_path.join("file1.txt")).unwrap(), source);
    }
    let result = checkout_clean(&ctx, &plan).unwrap();
    assert!(!result.created);
    assert!(atlas.head_detached().unwrap());
    assert_eq!(atlas.refname_to_id("HEAD").unwrap(), older);
    assert_eq!(atlas.refname_to_id("refs/heads/main").unwrap(), head);
    assert_eq!(atlas.refname_to_id("refs/heads/alias").unwrap(), head);
    assert_eq!(beacon.refname_to_id("HEAD").unwrap(), beacon_head);
    assert!(!atlas_path.join("file1.txt").exists());
    let mut current_index = atlas.index().unwrap();
    current_index.read(true).unwrap();
    assert_eq!(
        current_index.write_tree().unwrap(),
        atlas.find_commit(older).unwrap().tree_id()
    );
    let log = atlas.reflog("HEAD").unwrap();
    let entry = log.get(0).unwrap();
    assert_eq!((entry.id_old(), entry.id_new()), (head, older));
    assert_eq!(
        entry.message().unwrap(),
        Some(format!("checkout: moving from alias to {older}").as_str())
    );
    drop(log);
    drop((plan, atlas, beacon));
    let _ = fs::remove_dir_all(atlas_path);
    let _ = fs::remove_dir_all(beacon_path);
}

#[test]
fn prepared_detached_checkout_keeps_recovery_stash_on_conflicts() {
    use crate::application::branch_checkout::{
        checkout_dirty, prepare_commit_checkout, CheckoutChoice, CheckoutPreparation, CheckoutStash,
    };
    use crate::infrastructure::git::stash::list_stashes;

    let (path, mut repo) = build_linear_repo(2);
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let head = repo.refname_to_id("HEAD").unwrap();
    let older = repo.find_commit(head).unwrap().parent_id(0).unwrap();
    let (ctx, workspace) = workspace_fixture("Detached checkout conflicts");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = |oid: git2::Oid| {
        let CheckoutPreparation::Ready(plan) =
            prepare_commit_checkout(&ctx, &workspace.id, &selected.id, &oid.to_string()).unwrap()
        else {
            panic!("checkout plan expected");
        };
        plan
    };

    fs::write(path.join("local-only.txt"), b"restore this").unwrap();
    let success = checkout_dirty(
        &ctx,
        &prepare(older),
        CheckoutChoice::StashAndSwitch,
        "backup",
    )
    .unwrap();
    assert!(matches!(success.stash, CheckoutStash::Reapplied));
    assert!(list_stashes(&mut repo).unwrap().is_empty());
    assert_eq!(
        fs::read(path.join("local-only.txt")).unwrap(),
        b"restore this"
    );
    let discard = checkout_dirty(&ctx, &prepare(head), CheckoutChoice::Discard, "backup").unwrap();
    assert!(matches!(discard.stash, CheckoutStash::Discarded));
    assert!(repo.head_detached().unwrap());
    assert!(!path.join("local-only.txt").exists());
    assert!(list_stashes(&mut repo).unwrap().is_empty());
    {
        let log = repo.reflog("HEAD").unwrap();
        assert_eq!(
            log.get(0).unwrap().message().unwrap(),
            Some(format!("checkout: moving from {older} to {head}").as_str())
        );
    }

    let edited = path.join("file1.txt");
    fs::write(&edited, b"local edit A\n").unwrap();
    let pending = prepare(older);
    fs::write(&edited, b"local edit B\n").unwrap();
    assert_eq!(
        checkout_dirty(&ctx, &pending, CheckoutChoice::Discard, "backup")
            .unwrap_err()
            .code(),
        codes::git::CHECKOUT_CHANGED
    );
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
    assert_eq!(fs::read(&edited).unwrap(), b"local edit B\n");
    let conflict = checkout_dirty(
        &ctx,
        &prepare(older),
        CheckoutChoice::StashAndSwitch,
        "backup",
    )
    .unwrap();
    let CheckoutStash::Kept(error) = conflict.stash else {
        panic!("stash conflict must retain backup: {conflict:?}");
    };
    assert_eq!(error.code(), codes::git::STASH_APPLY_CONFLICTS);
    assert!(repo.head_detached().unwrap());
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), older);
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), head);
    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    assert!(index.has_conflicts());
    let stashes = list_stashes(&mut repo).unwrap();
    assert_eq!(stashes.len(), 1);
    let saved = repo
        .find_commit(stashes[0].oid.parse().unwrap())
        .unwrap()
        .tree()
        .unwrap();
    let entry = saved.get_path(std::path::Path::new("file1.txt")).unwrap();
    assert_eq!(
        repo.find_blob(entry.id()).unwrap().content(),
        b"local edit B\n"
    );
    drop((entry, saved, index, pending));
    drop(repo);
    let _ = fs::remove_dir_all(path);
}

#[test]
#[cfg(unix)]
fn prepared_detached_checkout_rejects_a_replacement_at_the_same_path() {
    use crate::application::branch_checkout::{
        checkout_clean, prepare_commit_checkout, CheckoutPreparation,
    };
    let (path, repo) = build_linear_repo(2);
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let head = repo.refname_to_id("HEAD").unwrap();
    let older = repo.find_commit(head).unwrap().parent_id(0).unwrap();
    let (ctx, workspace) = workspace_fixture("Replacing a checkout directory");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare = || {
        let CheckoutPreparation::Ready(plan) =
            prepare_commit_checkout(&ctx, &workspace.id, &selected.id, &older.to_string()).unwrap()
        else {
            panic!("expected the older commit to be ready");
        };
        plan
    };
    let original_plan = prepare();
    assert_eq!(original_plan.change_count(), 0);
    drop(repo);
    let temp = tempfile::tempdir().unwrap();
    let replacement = temp.path().join("replacement");
    drop(git2::Repository::clone(path.to_str().unwrap(), &replacement).unwrap());
    fs::rename(&path, temp.path().join("original")).unwrap();
    fs::rename(replacement, &path).unwrap();
    let repo = git2::Repository::open(&path).unwrap();
    let index = fs::read(repo.path().join("index")).unwrap();
    assert_eq!(
        checkout_clean(&ctx, &original_plan).unwrap_err().code(),
        codes::git::CHECKOUT_CHANGED
    );
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), head);
    assert!(!repo.head_detached().unwrap());
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
    checkout_clean(&ctx, &prepare()).unwrap();
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), older);
    assert!(repo.head_detached().unwrap());
    drop((original_plan, repo));
    let _ = fs::remove_dir_all(path);
}

#[test]
fn history_checkout_rejects_local_and_remote_badges_that_no_longer_point_to_their_commit() {
    use crate::application::branch_checkout::{
        checkout_clean, prepare_checkout_at_tip, CheckoutPreparation,
    };
    use crate::domain::branch::BranchKind;

    let (path, repo, original_tip, base) = cherry_pick_fixture();
    repo.remote("origin", path.to_str().unwrap()).unwrap();
    let (ctx, workspace) = workspace_fixture("History checkout badges");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    for (kind, name, full) in [
        (BranchKind::Local, "pick-source", "refs/heads/pick-source"),
        (
            BranchKind::Remote,
            "origin/pick-remote",
            "refs/remotes/origin/pick-remote",
        ),
    ] {
        repo.reference(full, original_tip, true, "fixture").unwrap();
        let prepare = || {
            prepare_checkout_at_tip(
                &ctx,
                &workspace.id,
                &selected.id,
                kind,
                name,
                &original_tip.to_string(),
            )
        };
        let CheckoutPreparation::Ready(plan) = prepare().unwrap() else {
            panic!("expected a checkout plan");
        };
        repo.reference(full, base, true, "changed outside GitWave")
            .unwrap();
        assert_eq!(prepare().unwrap_err().code(), codes::git::CHECKOUT_CHANGED);
        assert_eq!(
            checkout_clean(&ctx, &plan).unwrap_err().code(),
            codes::git::CHECKOUT_CHANGED
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
        assert!(!path.join("file1.txt").exists());
        assert!(repo.statuses(None).unwrap().is_empty());
    }
    drop(repo);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn prepared_checkout_keeps_its_repo_and_rechecks_changes_and_refs() {
    use crate::application::branch_checkout::{
        checkout_clean, prepare_checkout, CheckoutPreparation,
    };
    use crate::domain::branch::BranchKind;

    let (atlas_path, atlas) = build_linear_repo(2);
    let (beacon_path, beacon) = build_linear_repo(1);
    atlas
        .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    beacon
        .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let (ctx, workspace) = workspace_fixture("Scoped checkout");
    let selected = add_fixture_repo(&ctx, &workspace, &atlas_path);
    let active = add_fixture_repo(&ctx, &workspace, &beacon_path);
    let head = atlas.refname_to_id("HEAD").unwrap();
    let older = atlas.find_commit(head).unwrap().parent_id(0).unwrap();
    let beacon_head = beacon.refname_to_id("HEAD").unwrap();
    let target_ref = "refs/heads/topic";
    atlas
        .reference(target_ref, older, false, "fixture")
        .unwrap();
    let CheckoutPreparation::Ready(plan) = prepare_checkout(
        &ctx,
        &workspace.id,
        &selected.id,
        BranchKind::Local,
        "topic",
    )
    .unwrap() else {
        panic!("a clean local branch must prepare");
    };
    assert_eq!(plan.change_count(), 0);
    set_active_repo(&ctx, workspace.id.clone(), Some(active.id)).unwrap();
    fs::write(atlas_path.join("pending.txt"), "outside change").unwrap();
    assert_eq!(
        checkout_clean(&ctx, &plan).unwrap_err().code(),
        codes::git::DIRTY_WORKTREE
    );
    assert_eq!(atlas.refname_to_id("HEAD").unwrap(), head);
    fs::remove_file(atlas_path.join("pending.txt")).unwrap();
    atlas
        .reference(target_ref, head, true, "moved outside GitWave")
        .unwrap();
    assert_eq!(
        checkout_clean(&ctx, &plan).unwrap_err().code(),
        codes::git::CHECKOUT_CHANGED
    );
    assert_eq!(atlas.refname_to_id("HEAD").unwrap(), head);
    atlas
        .reference(target_ref, older, true, "restore fixture")
        .unwrap();
    let index = fs::read(atlas.path().join("index")).unwrap();
    let contents = fs::read(atlas_path.join("file1.txt")).unwrap();
    for path in [
        atlas.path().join("HEAD.lock"),
        atlas.path().join("index.lock"),
        atlas.path().join("logs/HEAD.lock"),
        atlas.path().join("refs/heads/topic.lock"),
    ] {
        fs::write(&path, "").unwrap();
        assert!(checkout_clean(&ctx, &plan).is_err());
        fs::remove_file(path).unwrap();
        assert_eq!(atlas.refname_to_id("HEAD").unwrap(), head);
        assert_eq!(fs::read(atlas.path().join("index")).unwrap(), index);
        assert_eq!(fs::read(atlas_path.join("file1.txt")).unwrap(), contents);
    }
    let reflog = atlas.path().join("logs/HEAD");
    let permissions = fs::metadata(&reflog).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&reflog, readonly).unwrap();
    let result = checkout_clean(&ctx, &plan);
    fs::set_permissions(&reflog, permissions).unwrap();
    assert_eq!(result.unwrap_err().code(), codes::git::FS_ERROR);
    assert_eq!(atlas.refname_to_id("HEAD").unwrap(), head);
    assert_eq!(fs::read(atlas.path().join("index")).unwrap(), index);
    assert_eq!(fs::read(atlas_path.join("file1.txt")).unwrap(), contents);
    let result = checkout_clean(&ctx, &plan).unwrap();
    assert_eq!(result.local_name, "topic");
    assert_eq!(atlas.refname_to_id("HEAD").unwrap(), older);
    assert!(!atlas_path.join("file1.txt").exists());
    let head_log = atlas.reflog("HEAD").unwrap();
    assert_eq!(
        head_log.get(0).unwrap().message().unwrap(),
        Some("checkout: moving from main to topic")
    );
    drop(head_log);
    assert_eq!(beacon.refname_to_id("HEAD").unwrap(), beacon_head);
    fs::write(atlas.path().join("info/exclude"), "file1.txt\n").unwrap();
    fs::write(atlas_path.join("file1.txt"), "ignored local data").unwrap();
    let CheckoutPreparation::Ready(back) =
        prepare_checkout(&ctx, &workspace.id, &selected.id, BranchKind::Local, "main").unwrap()
    else {
        panic!("ignored files do not count as displayed changes");
    };
    assert_eq!(back.change_count(), 0);
    assert!(checkout_clean(&ctx, &back).is_err());
    assert_eq!(atlas.refname_to_id("HEAD").unwrap(), older);
    assert_eq!(
        fs::read_to_string(atlas_path.join("file1.txt")).unwrap(),
        "ignored local data"
    );
    drop((atlas, beacon));
    let _ = fs::remove_dir_all(atlas_path);
    let _ = fs::remove_dir_all(beacon_path);
}

#[test]
fn prepared_checkout_uses_remote_prefixes_and_detects_both_worktrees() {
    use crate::application::branch_checkout::{
        checkout_clean, prepare_checkout, CheckoutBlock, CheckoutPreparation,
    };
    use crate::domain::branch::BranchKind;
    use crate::infrastructure::git::worktree::add_worktree;

    let (atlas_path, atlas) = build_linear_repo(2);
    atlas
        .checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    let linked_path = atlas_path.with_extension("linked-fixture");
    let (ctx, workspace) = workspace_fixture("Checkout worktrees");
    let main = add_fixture_repo(&ctx, &workspace, &atlas_path);
    let head = atlas.refname_to_id("HEAD").unwrap();
    let older = atlas.find_commit(head).unwrap().parent_id(0).unwrap();
    atlas
        .reference("refs/heads/other", older, false, "fixture")
        .unwrap();
    // Keep the linked worktree beside the source so it is not a dirty path in Atlas.
    add_worktree(&atlas, "linked", &linked_path, "other", false, None).unwrap();
    let linked = add_fixture_repo(&ctx, &workspace, &linked_path);
    for (repo_id, branch, expected) in [
        (&main.id, "other", "linked"),
        (&linked.id, "main", "(main)"),
    ] {
        let blocked =
            prepare_checkout(&ctx, &workspace.id, repo_id, BranchKind::Local, branch).unwrap();
        assert!(matches!(blocked, CheckoutPreparation::Blocked {
            reason: CheckoutBlock::Worktree(name), ..
        } if name == expected));
    }
    atlas
        .find_worktree("linked")
        .unwrap()
        .lock(Some("offline fixture"))
        .unwrap();
    let offline = linked_path.with_extension("offline-worktree");
    fs::rename(&linked_path, &offline).unwrap();
    let blocked =
        prepare_checkout(&ctx, &workspace.id, &main.id, BranchKind::Local, "other").unwrap();
    fs::rename(&offline, &linked_path).unwrap();
    assert!(matches!(blocked, CheckoutPreparation::Blocked {
        reason: CheckoutBlock::Worktree(name), ..
    } if name == "linked"));
    atlas.remote("origin/team", "file:///unused").unwrap();
    atlas
        .reference(
            "refs/remotes/origin/team/nested/name",
            head,
            false,
            "fixture",
        )
        .unwrap();
    let CheckoutPreparation::Ready(plan) = prepare_checkout(
        &ctx,
        &workspace.id,
        &main.id,
        BranchKind::Remote,
        "origin/team/nested/name",
    )
    .unwrap() else {
        panic!("a clean remote branch must prepare");
    };
    assert_eq!(plan.local_name(), "nested/name");
    let config = atlas.commondir().join("config.lock");
    fs::write(&config, "other process").unwrap();
    assert_eq!(
        checkout_clean(&ctx, &plan).unwrap_err().code(),
        codes::git::FS_ERROR
    );
    assert!(atlas
        .find_branch("nested/name", git2::BranchType::Local)
        .is_err());
    assert_eq!(fs::read_to_string(&config).unwrap(), "other process");
    fs::remove_file(config).unwrap();
    assert!(checkout_clean(&ctx, &plan).unwrap().created);
    let local = atlas
        .find_branch("nested/name", git2::BranchType::Local)
        .unwrap();
    assert_eq!(
        local.upstream().unwrap().name().unwrap(),
        "origin/team/nested/name"
    );
    drop(local);
    drop(atlas);
    let _ = fs::remove_dir_all(linked_path);
    let _ = fs::remove_dir_all(atlas_path);
}

#[test]
fn prepared_checkout_does_not_count_a_bare_head_as_occupied() {
    use crate::application::branch_checkout::{
        checkout_clean, prepare_checkout, CheckoutPreparation,
    };
    use crate::domain::branch::BranchKind;

    let (source_path, source) = build_linear_repo(2);
    let bare_path = source_path.with_extension("bare");
    let linked_path = source_path.with_extension("linked");
    let bare = git2::build::RepoBuilder::new()
        .bare(true)
        .clone(source_path.to_str().unwrap(), &bare_path)
        .unwrap();
    let tip = bare.refname_to_id("refs/heads/main").unwrap();
    let older = bare.find_commit(tip).unwrap().parent_id(0).unwrap();
    bare.reference("refs/heads/linked", older, false, "fixture")
        .unwrap();
    let output = std::process::Command::new("git")
        .arg("--git-dir")
        .arg(&bare_path)
        .args(["worktree", "add"])
        .arg(&linked_path)
        .arg("linked")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (ctx, workspace) = workspace_fixture("Bare checkout");
    let linked = add_fixture_repo(&ctx, &workspace, &linked_path);
    let CheckoutPreparation::Ready(plan) =
        prepare_checkout(&ctx, &workspace.id, &linked.id, BranchKind::Local, "main").unwrap()
    else {
        panic!("bare HEAD does not reserve a branch");
    };
    checkout_clean(&ctx, &plan).unwrap();
    let linked = git2::Repository::open(&linked_path).unwrap();
    assert_eq!(linked.head().unwrap().name().unwrap(), "refs/heads/main");
    assert_eq!(linked.refname_to_id("HEAD").unwrap(), tip);
    drop((source, bare, linked));
    let _ = fs::remove_dir_all(linked_path);
    let _ = fs::remove_dir_all(bare_path);
    let _ = fs::remove_dir_all(source_path);
}

#[cfg(unix)]
#[test]
fn prepared_checkout_restores_paths_written_before_a_checkout_error() {
    use crate::application::branch_checkout::{
        checkout_clean, prepare_checkout, CheckoutPreparation,
    };
    use crate::domain::branch::BranchKind;
    use crate::infrastructure::git::test_helpers::{make_commit, write_and_stage};
    use std::os::unix::fs::PermissionsExt;

    let (path, repo) = build_linear_repo(2);
    let signature = git2::Signature::now("Fixture", "checkout@local").unwrap();
    let first = repo.refname_to_id("HEAD").unwrap();
    let base_tree = write_and_stage(&repo, "z/base.txt", "original directory\n");
    let base = make_commit(&repo, &signature, "base", base_tree, &[first]);
    fs::remove_file(path.join("file1.txt")).unwrap();
    let mut index = repo.index().unwrap();
    index
        .remove_path(std::path::Path::new("file1.txt"))
        .unwrap();
    index.write().unwrap();
    drop(index);
    write_and_stage(&repo, "a-added.txt", "new file before the failing path\n");
    write_and_stage(&repo, "file0.txt", "target contents\n");
    let target_tree = write_and_stage(&repo, "z/new.txt", "cannot create this file\n");
    let target = make_commit(&repo, &signature, "target", target_tree, &[base]);
    repo.reference("refs/heads/topic", target, false, "fixture")
        .unwrap();
    let base_object = repo.find_object(base, None).unwrap();
    repo.reset(&base_object, git2::ResetType::Hard, None)
        .unwrap();
    drop(base_object);

    let (ctx, workspace) = workspace_fixture("Checkout recovery");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let CheckoutPreparation::Ready(plan) = prepare_checkout(
        &ctx,
        &workspace.id,
        &selected.id,
        BranchKind::Local,
        "topic",
    )
    .unwrap() else {
        panic!("clean checkout plan must prepare");
    };
    assert_eq!(plan.change_count(), 0);
    let index_before = fs::read(repo.path().join("index")).unwrap();
    let directory = path.join("z");
    let permissions = fs::metadata(&directory).unwrap().permissions();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o555)).unwrap();
    if tempfile::tempfile_in(&directory).is_err() {
        let error = checkout_clean(&ctx, &plan).unwrap_err();
        fs::set_permissions(&directory, permissions).unwrap();
        assert!(!error.to_string().contains("could not restore"), "{error}");
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index_before);
        assert_eq!(fs::read_to_string(path.join("file0.txt")).unwrap(), "v0\n");
        assert_eq!(fs::read_to_string(path.join("file1.txt")).unwrap(), "v1\n");
        assert!(!path.join("a-added.txt").exists());
        assert!(!path.join("z/new.txt").exists());
    } else {
        fs::set_permissions(&directory, permissions).unwrap();
    }
    drop(repo);
    let _ = fs::remove_dir_all(path);
}
