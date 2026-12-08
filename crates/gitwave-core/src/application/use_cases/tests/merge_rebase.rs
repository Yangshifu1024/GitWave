use super::*;

#[test]
fn interactive_rebase_plan_is_bound_to_the_selected_repo_and_both_ref_chains() {
    use crate::application::branch_checkout::rebase::prepare_interactive_rebase;
    use crate::infrastructure::git::test_helpers::build_linear_repo;

    let (ctx, workspace) = workspace_fixture("Interactive rebase plan");
    let (path, repo) = build_linear_repo(3);
    let (other_path, other) = build_linear_repo(1);
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let other_ref = add_fixture_repo(&ctx, &workspace, &other_path);
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    let parent = head.parent(0).unwrap();
    let base = parent.parent_id(0).unwrap();
    for branch in ["refs/heads/base", "refs/heads/same-base"] {
        repo.reference(branch, base, false, "fixture").unwrap();
    }
    repo.reference_symbolic("refs/heads/upstream", "refs/heads/base", false, "fixture")
        .unwrap();
    other
        .reference(
            "refs/heads/upstream",
            other.refname_to_id("HEAD").unwrap(),
            false,
            "fixture",
        )
        .unwrap();
    let mut index = repo.index().unwrap();
    index.read_tree(&head.tree().unwrap()).unwrap();
    index.write().unwrap();
    drop(index);
    let original_index = fs::read(repo.path().join("index")).unwrap();
    set_active_repo(&ctx, workspace.id.clone(), Some(other_ref.id)).unwrap();

    let plan = prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "upstream").unwrap();
    let todo_ids: Vec<_> = plan.todos().iter().map(|todo| todo.oid.as_str()).collect();
    assert_eq!(todo_ids, [parent.id().to_string(), head.id().to_string()]);
    plan.recheck(&ctx).unwrap();

    let mut reordered = plan.todos().to_vec();
    reordered.swap(0, 1);
    let result = plan.calculate(&ctx, &reordered).unwrap();
    let crate::infrastructure::git::interactive_rebase::RebaseReplay::Complete { tip } = result
    else {
        panic!("prepared rebase did not finish computing");
    };
    assert_eq!(repo.find_commit(tip).unwrap().message(), parent.message());
    assert_eq!(repo.find_commit(tip).unwrap().tree_id(), head.tree_id());
    reordered[0] = reordered[1].clone();
    assert_eq!(
        plan.calculate(&ctx, &reordered).unwrap_err().code(),
        codes::git::IREBASE_TODOS_CHANGED
    );

    let shallow_file = repo.path().join("shallow");
    fs::write(&shallow_file, format!("{}\n", head.id())).unwrap();
    assert_eq!(
        plan.recheck(&ctx).unwrap_err().code(),
        codes::git::IREBASE_TARGET_CHANGED
    );
    let shallow =
        prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "upstream").unwrap();
    assert_eq!(shallow.todos().len(), 1);
    fs::remove_file(shallow_file).unwrap();
    assert_eq!(
        shallow.recheck(&ctx).unwrap_err().code(),
        codes::git::IREBASE_TARGET_CHANGED
    );
    plan.recheck(&ctx).unwrap();
    drop(shallow);

    repo.reference_symbolic(
        "refs/heads/upstream",
        "refs/heads/same-base",
        true,
        "external change",
    )
    .unwrap();
    assert_eq!(
        plan.recheck(&ctx).unwrap_err().code(),
        codes::git::IREBASE_TARGET_CHANGED
    );
    repo.reference_symbolic(
        "refs/heads/upstream",
        "refs/heads/base",
        true,
        "restore fixture",
    )
    .unwrap();
    plan.recheck(&ctx).unwrap();

    let signature = repo.signature().unwrap();
    repo.tag(
        "tagged-base",
        &repo.find_object(base, None).unwrap(),
        &signature,
        "base",
        false,
    )
    .unwrap();
    repo.reference_symbolic(
        "refs/heads/tag-alias",
        "refs/tags/tagged-base",
        false,
        "fixture",
    )
    .unwrap();
    let tagged =
        prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "tag-alias").unwrap();
    assert_eq!(
        tagged
            .todos()
            .iter()
            .map(|todo| todo.oid.as_str())
            .collect::<Vec<_>>(),
        todo_ids
    );
    drop(tagged);

    repo.reference("refs/heads/same-head", head.id(), false, "fixture")
        .unwrap();
    repo.set_head("refs/heads/same-head").unwrap();
    assert_eq!(
        plan.recheck(&ctx).unwrap_err().code(),
        codes::git::IREBASE_TARGET_CHANGED
    );
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), head.id());
    assert_eq!(fs::read(repo.path().join("index")).unwrap(), original_index);
    assert_eq!(
        other.refname_to_id("HEAD").unwrap(),
        other.refname_to_id("refs/heads/upstream").unwrap()
    );
    assert!(!repo.path().join("gitwave-interactive-rebase.json").exists());

    drop((plan, parent, head));
    drop((repo, other));
    fs::remove_dir_all(path).unwrap();
    fs::remove_dir_all(other_path).unwrap();
}

#[test]
fn prepared_merge_reads_the_selected_repository_and_binds_the_preview() {
    use crate::{
        application::branch_checkout::merge::prepare_merge,
        infrastructure::git::test_helpers::{make_commit, write_and_stage},
    };

    let (path, repo, incoming, base) = cherry_pick_fixture();
    let (other_path, other, _, _) = cherry_pick_fixture();
    let tree = write_and_stage(&repo, "file1.txt", "local change\n");
    let local = make_commit(
        &repo,
        &repo.signature().unwrap(),
        "Local change",
        tree,
        &[base],
    );
    repo.reset(
        &repo.find_object(local, None).unwrap(),
        git2::ResetType::Hard,
        None,
    )
    .unwrap();

    let (ctx, workspace) = workspace_fixture("Merge preview");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let other_selection = add_fixture_repo(&ctx, &workspace, &other_path);
    set_active_repo(&ctx, workspace.id.clone(), Some(other_selection.id)).unwrap();

    let index = repo.path().join("index");
    let reflog = repo.path().join("logs/HEAD");
    let preimage = (fs::read(&index).unwrap(), fs::read(&reflog).unwrap());
    let plan = prepare_merge(
        &ctx,
        &workspace.id,
        &selected.id,
        ("main", &local.to_string()),
        ("pick-source", &incoming.to_string()),
    )
    .unwrap();
    let preview = plan.preview();
    assert_eq!(preview.conflicts, ["file1.txt"]);
    assert!(!preview.fast_forward && !preview.up_to_date);
    plan.verify(&ctx).unwrap();
    assert_eq!(fs::read(&index).unwrap(), preimage.0);
    assert_eq!(fs::read(&reflog).unwrap(), preimage.1);
    assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"local change\n");
    assert!(!repo.path().join("MERGE_HEAD").exists());
    assert_eq!(repo.state(), git2::RepositoryState::Clean);

    repo.reference("refs/heads/pick-source", base, true, "incoming changed")
        .unwrap();
    assert_eq!(
        plan.verify(&ctx).unwrap_err().code(),
        codes::git::MERGE_TARGET_CHANGED
    );
    repo.reference(
        "refs/heads/pick-source",
        incoming,
        true,
        "incoming restored",
    )
    .unwrap();
    repo.reference("refs/heads/another", local, false, "same tip")
        .unwrap();
    repo.set_head("refs/heads/another").unwrap();
    assert_eq!(
        plan.verify(&ctx).unwrap_err().code(),
        codes::git::MERGE_TARGET_CHANGED
    );
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), local);

    drop((plan, repo, other));
    fs::remove_dir_all(path).unwrap();
    fs::remove_dir_all(other_path).unwrap();
}

#[test]
fn prepared_merge_publishes_fixed_commits_or_standard_conflict_state() {
    use crate::{
        application::branch_checkout::merge::prepare_merge,
        infrastructure::git::{
            merge::MergeKind,
            test_helpers::{make_commit, write_and_stage},
        },
    };

    for (topic, no_ff, expected) in [
        (None, false, MergeKind::FastForward),
        (None, true, MergeKind::ThreeWay),
        (Some("topic.txt"), false, MergeKind::ThreeWay),
        (Some("file1.txt"), false, MergeKind::ThreeWay),
    ] {
        let (path, repo, incoming, base) = cherry_pick_fixture();
        let head = if let Some(file) = topic {
            let tree = write_and_stage(&repo, file, "local change\n");
            let local = make_commit(
                &repo,
                &repo.signature().unwrap(),
                "Local change",
                tree,
                &[base],
            );
            repo.reset(
                &repo.find_object(local, None).unwrap(),
                git2::ResetType::Hard,
                None,
            )
            .unwrap();
            local
        } else {
            base
        };
        let (ctx, workspace) = workspace_fixture("Publish clean merge");
        let selected = add_fixture_repo(&ctx, &workspace, &path);
        let prepare = |current: git2::Oid| {
            prepare_merge(
                &ctx,
                &workspace.id,
                &selected.id,
                ("main", &current.to_string()),
                ("pick-source", &incoming.to_string()),
            )
            .unwrap()
        };
        let plan = prepare(head);

        let orig_head = repo.path().join("ORIG_HEAD");
        let index = repo.path().join("index");
        let head_log = repo.path().join("logs/HEAD");
        let old_original = format!("{incoming}\n").into_bytes();
        fs::write(&orig_head, &old_original).unwrap();
        let before = (fs::read(&index).unwrap(), fs::read(&head_log).unwrap());
        let dirty = path.join("untracked.txt");
        fs::write(&dirty, b"keep me\n").unwrap();
        assert_eq!(
            plan.execute_clean(&ctx, no_ff).unwrap_err().code(),
            codes::git::DIRTY_WORKTREE
        );
        assert_eq!(fs::read(&dirty).unwrap(), b"keep me\n");
        fs::remove_file(&dirty).unwrap();

        let original_head_lock = repo.path().join("ORIG_HEAD.lock");
        if topic == Some("topic.txt") {
            fs::write(&original_head_lock, b"another Git command").unwrap();
            assert!(plan.execute_clean(&ctx, no_ff).is_err());
            assert_eq!(
                fs::read(&original_head_lock).unwrap(),
                b"another Git command"
            );
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
            assert_eq!(fs::read(&index).unwrap(), before.0);
            assert_eq!(fs::read(&orig_head).unwrap(), old_original);
            fs::remove_file(&original_head_lock).unwrap();
        }

        let result = plan.execute_clean(&ctx, no_ff).unwrap();
        assert_eq!(result.kind, expected);
        let current = repo.head().unwrap().peel_to_commit().unwrap();
        assert_eq!(current.id().to_string(), result.new_head);
        if topic == Some("file1.txt") {
            assert_eq!(result.conflicts, ["file1.txt"]);
            assert_eq!(current.id(), head);
            assert_eq!(fs::read(&index).unwrap(), before.0);
            assert_eq!(fs::read(&head_log).unwrap(), before.1);
            assert_eq!(fs::read(&orig_head).unwrap(), old_original);
            assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"local change\n");

            let lock = repo.path().join("MERGE_HEAD.lock");
            fs::write(&lock, b"another Git command").unwrap();
            assert!(plan.execute(&ctx, no_ff).is_err());
            assert_eq!(fs::read(&lock).unwrap(), b"another Git command");
            assert_eq!(fs::read(&index).unwrap(), before.0);
            assert_eq!(fs::read(&orig_head).unwrap(), old_original);
            assert!(!repo.path().join("MERGE_HEAD").exists());
            assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"local change\n");
            fs::remove_file(lock).unwrap();

            let pending = plan.execute(&ctx, no_ff).unwrap();
            assert_eq!(pending.conflicts, ["file1.txt"]);
            assert_eq!(pending.new_head, head.to_string());
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
            assert_eq!(repo.state(), git2::RepositoryState::Merge);
            assert_eq!(fs::read(&head_log).unwrap(), before.1);
            assert_eq!(
                fs::read(&orig_head).unwrap(),
                format!("{head}\n").as_bytes()
            );
            assert_eq!(
                fs::read(repo.path().join("MERGE_HEAD")).unwrap(),
                format!("{incoming}\n").as_bytes(),
            );
            assert_eq!(fs::read(repo.path().join("MERGE_MODE")).unwrap(), b"no-ff");
            assert_eq!(
                fs::read(repo.path().join("MERGE_MSG")).unwrap(),
                b"Merge branch \"pick-source\"\n",
            );
            assert_eq!(
                fs::read(path.join("file1.txt")).unwrap(),
                format!("<<<<<<< HEAD\nlocal change\n=======\nv1\n>>>>>>> {incoming}\n").as_bytes(),
            );
            let mut staged = repo.index().unwrap();
            staged.read(true).unwrap();
            let conflict = staged
                .conflict_get(std::path::Path::new("file1.txt"))
                .unwrap();
            assert!(conflict.ancestor.is_none());
            assert_eq!(
                repo.find_blob(conflict.our.unwrap().id).unwrap().content(),
                b"local change\n",
            );
            assert_eq!(
                repo.find_blob(conflict.their.unwrap().id)
                    .unwrap()
                    .content(),
                b"v1\n",
            );
            drop(staged);
            crate::infrastructure::git::conflict::abort_merge_preserving_worktree(&repo).unwrap();
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
            assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"local change\n");
        } else {
            assert!(result.conflicts.is_empty());
            assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"v1\n");
            let reflog = repo.reflog("HEAD").unwrap();
            let entry = reflog.get(0).unwrap();
            let message = entry.message().unwrap();
            if expected == MergeKind::FastForward {
                assert_eq!(current.id(), incoming);
                assert_eq!(fs::read(&orig_head).unwrap(), old_original);
                assert_eq!(message, Some("gitwave: merge"));
            } else {
                assert_eq!(current.parent_count(), 2);
                assert_eq!(current.parent_id(0).unwrap(), head);
                assert_eq!(current.parent_id(1).unwrap(), incoming);
                assert_eq!(
                    current.summary().unwrap(),
                    Some("Merge branch \"pick-source\"")
                );
                assert_eq!(
                    message,
                    Some("commit (merge): Merge branch \"pick-source\"")
                );
                if topic.is_some() {
                    assert_eq!(fs::read(path.join("topic.txt")).unwrap(), b"local change\n");
                    assert_eq!(
                        fs::read(&orig_head).unwrap(),
                        format!("{head}\n").as_bytes()
                    );
                } else {
                    assert_eq!(
                        current.tree_id(),
                        repo.find_commit(incoming).unwrap().tree_id()
                    );
                    assert_eq!(fs::read(&orig_head).unwrap(), old_original);
                }
            }
            fs::write(&dirty, b"still untracked").unwrap();
            let shallow_lock = repo.path().join("shallow.lock");
            fs::write(&shallow_lock, b"unrelated fetch").unwrap();
            let log = fs::read(&head_log).unwrap();
            assert_eq!(
                prepare(current.id())
                    .execute_clean(&ctx, true)
                    .unwrap()
                    .kind,
                MergeKind::AlreadyUpToDate
            );
            assert_eq!(log, fs::read(&head_log).unwrap());
            assert_eq!(fs::read(&shallow_lock).unwrap(), b"unrelated fetch");
            assert_eq!(fs::read(&dirty).unwrap(), b"still untracked");
            fs::remove_file(&shallow_lock).unwrap();
            fs::remove_file(&dirty).unwrap();
        }
        assert!(!original_head_lock.exists());
        assert_eq!(
            repo.refname_to_id("refs/heads/pick-source").unwrap(),
            incoming
        );
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        assert!(repo.statuses(None).unwrap().is_empty());
        drop(current);
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn prepared_modify_delete_merge_preserves_unchanged_conflict_file_bytes() {
    use crate::{
        application::branch_checkout::merge::prepare_merge,
        infrastructure::git::test_helpers::{make_commit, write_and_stage},
    };
    let (path, repo) = build_linear_repo(1);
    let initial = repo.refname_to_id("HEAD").unwrap();
    let sig = repo.signature().unwrap();
    let attributes = write_and_stage(&repo, ".gitattributes", "*.win text eol=crlf\n");
    let base = make_commit(
        &repo,
        &sig,
        "Set checkout attributes",
        attributes,
        &[initial],
    );
    let base = repo.find_commit(base).unwrap();
    let canonical = repo.blob(b"incoming text\n").unwrap();
    let incoming_tree = {
        let mut builder = repo.treebuilder(Some(&base.tree().unwrap())).unwrap();
        builder.remove("file0.txt").unwrap();
        builder.insert("library", base.id(), 0o160000).unwrap();
        builder.insert("incoming.win", canonical, 0o100644).unwrap();
        repo.find_tree(builder.write().unwrap()).unwrap()
    };
    let incoming = repo
        .commit(
            None,
            &sig,
            &sig,
            "Delete file0 and add a gitlink",
            &incoming_tree,
            &[&base],
        )
        .unwrap();
    repo.reference("refs/heads/incoming", incoming, false, "fixture")
        .unwrap();
    let tree = write_and_stage(&repo, "file0.txt", "local text\n");
    let head = make_commit(&repo, &sig, "Edit file0", tree, &[base.id()]);
    let file = path.join("file0.txt");
    repo.config()
        .unwrap()
        .set_bool("core.autocrlf", true)
        .unwrap();
    fs::remove_file(&file).unwrap();
    {
        let view = git2::Repository::open(&path).unwrap();
        view.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"local text\r\n");
    }
    repo.config()
        .unwrap()
        .set_str("core.autocrlf", "input")
        .unwrap();
    assert!(git2::Repository::open(&path)
        .unwrap()
        .statuses(None)
        .unwrap()
        .is_empty());

    let (ctx, workspace) = workspace_fixture("Modify/delete merge");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let plan = prepare_merge(
        &ctx,
        &workspace.id,
        &selected.id,
        ("main", &head.to_string()),
        ("incoming", &incoming.to_string()),
    )
    .unwrap();
    assert_eq!(plan.preview().conflicts, ["file0.txt"]);
    let result = plan.execute(&ctx, false).unwrap();
    assert_eq!(result.conflicts, ["file0.txt"]);
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), head);
    assert_eq!(repo.state(), git2::RepositoryState::Merge);
    assert_eq!(fs::read(&file).unwrap(), b"local text\r\n");
    let mut index = repo.index().unwrap();
    index.read(true).unwrap();
    let conflict = index
        .conflict_get(std::path::Path::new("file0.txt"))
        .unwrap();
    assert!(conflict.ancestor.is_some());
    assert!(conflict.our.is_some());
    assert!(conflict.their.is_none());
    let library = path.join("library");
    assert!(library.is_dir());
    assert!(fs::read_dir(library).unwrap().next().is_none());
    let gitlink = index.get_path(std::path::Path::new("library"), 0).unwrap();
    assert_eq!(gitlink.mode, 0o160000);
    assert_eq!(gitlink.id, base.id());
    assert_eq!(
        fs::read(path.join("incoming.win")).unwrap(),
        b"incoming text\r\n"
    );
    assert_eq!(
        index
            .get_path(std::path::Path::new("incoming.win"), 0)
            .unwrap()
            .id,
        canonical,
    );
    drop((index, incoming_tree, base));
    drop(repo);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn prepared_regular_rebase_lands_successes_and_leaves_conflicts_unpublished() {
    use crate::application::branch_checkout::rebase::prepare_rebase;
    use crate::infrastructure::git::{
        rebase::RebaseKind,
        test_helpers::{make_commit, write_and_stage},
    };

    for (topic, expected) in [
        (None, RebaseKind::FastForward),
        (Some("topic.txt"), RebaseKind::Clean),
        (Some("file1.txt"), RebaseKind::Conflicts),
    ] {
        let (path, repo, upstream, base) = cherry_pick_fixture();
        let original = if let Some(file) = topic {
            let sig = repo.signature().unwrap();
            let tree = write_and_stage(&repo, file, "topic contents\n");
            let oid = make_commit(&repo, &sig, "Topic commit", tree, &[base]);
            repo.reset(
                &repo.find_object(oid, None).unwrap(),
                git2::ResetType::Hard,
                None,
            )
            .unwrap();
            oid
        } else {
            base
        };
        let (ctx, workspace) = workspace_fixture("Prepared regular rebase");
        let selected = add_fixture_repo(&ctx, &workspace, &path);
        let prepare = |current: git2::Oid| {
            prepare_rebase(
                &ctx,
                &workspace.id,
                &selected.id,
                ("main", &current.to_string()),
                ("pick-source", &upstream.to_string()),
            )
            .unwrap()
        };
        let plan = prepare(original);

        repo.reference("refs/heads/pick-source", base, true, "fixture moved")
            .unwrap();
        assert_eq!(
            plan.execute(&ctx).unwrap_err().code(),
            codes::git::REBASE_TARGET_CHANGED
        );
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
        repo.reference("refs/heads/pick-source", upstream, true, "fixture restored")
            .unwrap();
        let mut lock = repo.transaction().unwrap();
        lock.lock_ref("refs/heads/pick-source").unwrap();
        assert!(plan.execute(&ctx).is_err());
        drop(lock);

        let dirty = path.join("untracked.txt");
        fs::write(&dirty, "keep me\n").unwrap();
        assert_eq!(
            plan.execute(&ctx).unwrap_err().code(),
            codes::usecases::REBASE_DIRTY_WORKTREE
        );
        assert_eq!(fs::read_to_string(&dirty).unwrap(), "keep me\n");
        fs::remove_file(dirty).unwrap();

        let index = repo.path().join("index");
        let log = repo.path().join("logs/HEAD");
        let preimages = (fs::read(&index).unwrap(), fs::read(&log).unwrap());
        let result = plan.execute(&ctx).unwrap();
        assert_eq!(result.kind, expected);
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        match expected {
            RebaseKind::FastForward => assert_eq!(head.id(), upstream),
            RebaseKind::Clean => {
                assert_eq!(head.parent_id(0).unwrap(), upstream);
                assert_eq!(head.summary().unwrap(), Some("Topic commit"));
                assert_eq!(
                    fs::read_to_string(path.join("topic.txt")).unwrap(),
                    "topic contents\n"
                );
            }
            RebaseKind::Conflicts => {
                assert_eq!(result.conflicts, ["file1.txt"]);
                assert_eq!(head.id(), original);
                assert_eq!(fs::read(&index).unwrap(), preimages.0);
                assert_eq!(fs::read(&log).unwrap(), preimages.1);
                assert_eq!(
                    fs::read_to_string(path.join("file1.txt")).unwrap(),
                    "topic contents\n"
                );
            }
            _ => unreachable!(),
        }
        if expected != RebaseKind::Conflicts {
            let log_before = fs::read(&log).unwrap();
            assert_eq!(
                prepare(head.id()).execute(&ctx).unwrap().kind,
                RebaseKind::AlreadyUpToDate
            );
            assert_eq!(fs::read(log).unwrap(), log_before);
            assert_eq!(fs::read_to_string(path.join("file1.txt")).unwrap(), "v1\n");
        }
        assert_eq!(
            repo.refname_to_id("refs/heads/pick-source").unwrap(),
            upstream
        );
        assert!(repo.statuses(None).unwrap().is_empty());
        assert_eq!(repo.state(), git2::RepositoryState::Clean);
        drop(head);
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn prepared_regular_rebase_binds_symbolic_upstream_and_linked_shallow_boundary() {
    use crate::{
        application::branch_checkout::rebase::prepare_rebase,
        infrastructure::git::{history::list_branches, rebase::RebaseKind},
    };

    let (path, repo, upstream, base) = cherry_pick_fixture();
    let linked_root = tempfile::tempdir().unwrap();
    let linked_path = linked_root.path().join("topic");
    let linked = {
        let branch = repo
            .reference("refs/heads/topic", base, false, "fixture")
            .unwrap();
        let mut options = git2::WorktreeAddOptions::new();
        options.reference(Some(&branch));
        repo.worktree("topic", &linked_path, Some(&options))
            .unwrap()
    };
    let linked_repo = git2::Repository::open_from_worktree(&linked).unwrap();
    let upstream_alias = "refs/heads/upstream";
    repo.reference_symbolic(upstream_alias, "refs/heads/pick-source", false, "fixture")
        .unwrap();
    let displayed = list_branches(&linked_repo)
        .unwrap()
        .into_iter()
        .find(|branch| branch.name == "upstream")
        .unwrap();
    assert_eq!(displayed.last_commit_sha, upstream.to_string());

    let (ctx, workspace) = workspace_fixture("Rebase a linked worktree");
    let selected = add_fixture_repo(&ctx, &workspace, &linked_path);
    let prepare = |tip: &str| {
        prepare_rebase(
            &ctx,
            &workspace.id,
            &selected.id,
            ("topic", &base.to_string()),
            ("upstream", tip),
        )
    };
    assert_eq!(
        prepare("").unwrap_err().code(),
        codes::git::REBASE_TARGET_CHANGED
    );
    repo.reference_symbolic(upstream_alias, "refs/heads/main", true, "fixture moved")
        .unwrap();
    assert_eq!(
        prepare(&displayed.last_commit_sha).unwrap_err().code(),
        codes::git::REBASE_TARGET_CHANGED
    );
    repo.reference_symbolic(
        upstream_alias,
        "refs/heads/pick-source",
        true,
        "fixture restored",
    )
    .unwrap();
    let plan = prepare(&displayed.last_commit_sha).unwrap();

    let shallow = linked_repo.path().join("shallow");
    fs::write(&shallow, format!("{base}\n")).unwrap();
    assert_eq!(
        plan.execute(&ctx).unwrap_err().code(),
        codes::git::REBASE_TARGET_CHANGED
    );
    assert_eq!(linked_repo.refname_to_id("HEAD").unwrap(), base);
    fs::remove_file(shallow).unwrap();

    let shallow_lock = linked_repo.path().join("shallow.lock");
    fs::write(&shallow_lock, b"concurrent fetch").unwrap();
    assert!(plan.execute(&ctx).is_err());
    assert_eq!(fs::read(&shallow_lock).unwrap(), b"concurrent fetch");
    assert!(!repo.path().join("shallow.lock").exists());
    assert_eq!(linked_repo.refname_to_id("HEAD").unwrap(), base);
    fs::remove_file(&shallow_lock).unwrap();

    assert_eq!(plan.execute(&ctx).unwrap().kind, RebaseKind::FastForward);
    assert_eq!(linked_repo.refname_to_id("HEAD").unwrap(), upstream);
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), base);
    assert!(!shallow_lock.exists());
    assert!(!repo.path().join("shallow.lock").exists());
    drop((plan, linked_repo, linked, repo));
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn prepared_interactive_rebase_publishes_to_the_bound_branch() {
    use crate::application::branch_checkout::rebase::prepare_interactive_rebase;
    use crate::infrastructure::git::{
        interactive_rebase::{InteractiveRebaseAction, InteractiveRebaseKind},
        test_helpers::{make_commit, write_and_stage},
    };

    let (path, repo, upstream, base) = cherry_pick_fixture();
    let tree = write_and_stage(&repo, "topic.txt", "topic change\n");
    let topic = make_commit(&repo, &repo.signature().unwrap(), "topic", tree, &[base]);
    repo.reset(
        &repo.find_object(topic, None).unwrap(),
        git2::ResetType::Hard,
        None,
    )
    .unwrap();
    repo.reference_symbolic(
        "refs/heads/topic-alias",
        "refs/heads/main",
        false,
        "fixture",
    )
    .unwrap();
    repo.reference_symbolic("HEAD", "refs/heads/topic-alias", true, "fixture")
        .unwrap();
    repo.reference_symbolic(
        "refs/heads/upstream",
        "refs/heads/pick-source",
        false,
        "fixture",
    )
    .unwrap();
    let linked_root = tempfile::tempdir().unwrap();
    let linked_path = linked_root.path().join("upstream");
    let upstream_branch = repo.find_reference("refs/heads/pick-source").unwrap();
    let mut options = git2::WorktreeAddOptions::new();
    options.reference(Some(&upstream_branch));
    let linked = repo
        .worktree("upstream", &linked_path, Some(&options))
        .unwrap();
    let linked_repo = git2::Repository::open_from_worktree(&linked).unwrap();
    linked_repo
        .reference_symbolic("HEAD", "refs/heads/upstream", true, "fixture")
        .unwrap();
    let linked_index = fs::read(linked_repo.path().join("index")).unwrap();
    let (ctx, workspace) = workspace_fixture("Prepared interactive rebase");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let prepare =
        || prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "upstream").unwrap();
    let plan = prepare();
    let mut todos = plan.todos().to_vec();
    assert_eq!(todos.len(), 1);
    todos[0].action = InteractiveRebaseAction::Reword;
    todos[0].message = Some("reworded topic".into());
    let index = fs::read(repo.path().join("index")).unwrap();
    for name in ["refs/heads/upstream", "refs/heads/pick-source"] {
        let mut lock = repo.transaction().unwrap();
        lock.lock_ref(name).unwrap();
        assert!(plan.execute(&ctx, &todos).is_err());
        assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), topic);
        assert_eq!(fs::read(repo.path().join("index")).unwrap(), index);
        assert!(!path.join("file1.txt").exists());
    }

    let executed = plan.execute(&ctx, &todos).unwrap();
    assert_eq!(executed.kind, InteractiveRebaseKind::Clean);
    let tip = repo
        .find_commit(executed.new_head.unwrap().parse().unwrap())
        .unwrap();
    assert_eq!(tip.parent_id(0).unwrap(), upstream);
    assert_eq!(tip.message().unwrap(), "reworded topic");
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), tip.id());
    assert_eq!(
        repo.find_reference("HEAD")
            .unwrap()
            .symbolic_target()
            .unwrap(),
        Some("refs/heads/topic-alias")
    );
    assert_eq!(
        repo.find_reference("refs/heads/topic-alias")
            .unwrap()
            .symbolic_target()
            .unwrap(),
        Some("refs/heads/main")
    );
    assert_eq!(
        repo.find_reference("refs/heads/upstream")
            .unwrap()
            .symbolic_target()
            .unwrap(),
        Some("refs/heads/pick-source")
    );
    assert_eq!(
        repo.refname_to_id("refs/heads/pick-source").unwrap(),
        upstream
    );
    assert_eq!(linked_repo.refname_to_id("HEAD").unwrap(), upstream);
    assert_eq!(
        fs::read(linked_repo.path().join("index")).unwrap(),
        linked_index
    );
    assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"v1\n");
    assert_eq!(fs::read(path.join("topic.txt")).unwrap(), b"topic change\n");
    assert!(repo.statuses(None).unwrap().is_empty());
    for name in ["HEAD", "refs/heads/main"] {
        let log = repo.reflog(name).unwrap();
        let entry = log.get(0).unwrap();
        assert_eq!((entry.id_old(), entry.id_new()), (topic, tip.id()));
        assert_eq!(entry.message().unwrap(), Some("commit: reworded topic"));
    }
    assert_eq!(
        plan.execute(&ctx, &todos).unwrap_err().code(),
        codes::git::IREBASE_TARGET_CHANGED
    );

    let drop_plan = prepare();
    let mut dropped = drop_plan.todos().to_vec();
    assert_eq!(dropped.len(), 1);
    dropped[0].action = InteractiveRebaseAction::Drop;
    let executed = drop_plan.execute(&ctx, &dropped).unwrap();
    assert_eq!(executed.kind, InteractiveRebaseKind::Clean);
    assert_eq!(executed.new_head, Some(upstream.to_string()));
    assert_eq!(repo.refname_to_id("refs/heads/main").unwrap(), upstream);
    assert!(!path.join("topic.txt").exists());
    assert!(repo.statuses(None).unwrap().is_empty());
    assert!(!repo.path().join("gitwave-interactive-rebase.json").exists());
    drop((tip, linked_repo, linked, upstream_branch));
    drop(repo);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn prepared_interactive_rebase_conflict_preserves_git_state() {
    use crate::application::branch_checkout::rebase::prepare_interactive_rebase;
    use crate::infrastructure::git::{
        interactive_rebase::{InteractiveRebaseAction, InteractiveRebaseKind},
        test_helpers::{make_commit, write_and_stage},
    };

    let (path, repo, upstream, base) = cherry_pick_fixture();
    let tree = write_and_stage(&repo, "file1.txt", "topic change\n");
    let topic = make_commit(&repo, &repo.signature().unwrap(), "topic", tree, &[base]);
    repo.reset(
        &repo.find_object(topic, None).unwrap(),
        git2::ResetType::Hard,
        None,
    )
    .unwrap();
    let (ctx, workspace) = workspace_fixture("Conflicting prepared rebase");
    let selected = add_fixture_repo(&ctx, &workspace, &path);
    let plan =
        prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "pick-source").unwrap();
    let paths = [
        "HEAD",
        "index",
        "refs/heads/main",
        "logs/HEAD",
        "logs/refs/heads/main",
    ];
    let state = || paths.map(|name| fs::read(repo.path().join(name)).unwrap());
    let before = state();
    let mut edit = plan.todos().to_vec();
    assert_eq!(edit.len(), 1);
    edit[0].action = InteractiveRebaseAction::Edit;
    let pause = repo.path().join("gitwave-interactive-rebase.json");
    fs::write(&pause, b"{}").unwrap();
    assert_eq!(
        plan.execute(&ctx, plan.todos()).unwrap_err().code(),
        codes::git::IREBASE_BLOCKED
    );
    assert_eq!(fs::read(&pause).unwrap(), b"{}");
    assert_eq!(state(), before);
    fs::remove_file(&pause).unwrap();
    let result = plan.execute(&ctx, &edit).unwrap();
    assert_eq!(result.kind, InteractiveRebaseKind::AutoAborted);
    assert_eq!(result.new_head, None);
    assert!(result
        .conflicts
        .iter()
        .any(|conflict| conflict.contains("file1.txt")));
    assert_eq!(state(), before);
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), topic);
    assert_eq!(
        repo.refname_to_id("refs/heads/pick-source").unwrap(),
        upstream
    );
    assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"topic change\n");
    assert!(repo.statuses(None).unwrap().is_empty());
    assert!(!repo.path().join("gitwave-interactive-rebase.json").exists());
    drop(repo);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn prepared_interactive_rebase_publishes_a_pause_readable_by_continue_and_abort() {
    use crate::application::branch_checkout::rebase::{
        prepare_interactive_rebase, prepare_paused_rebase,
    };
    use crate::infrastructure::git::{
        interactive_rebase::{
            continue_interactive_rebase as legacy_continue, InteractiveRebaseAction,
            InteractiveRebaseKind,
        },
        test_helpers::{make_commit, write_and_stage},
    };

    for scenario in [
        "continue",
        "legacy continue",
        "discard",
        "second edit",
        "fixup",
        "interrupted",
    ] {
        let (path, repo, upstream, base) = cherry_pick_fixture();
        let signature = repo.signature().unwrap();
        let first = write_and_stage(&repo, "topic.txt", "first topic edit\n");
        let first = make_commit(&repo, &signature, "first topic edit", first, &[base]);
        let second = write_and_stage(&repo, "last.txt", "last topic edit\n");
        let original = make_commit(&repo, &signature, "last topic edit", second, &[first]);
        repo.reset(
            &repo.find_object(original, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();
        let (ctx, workspace) = workspace_fixture("Prepared paused rebase");
        let selected = add_fixture_repo(&ctx, &workspace, &path);
        let plan =
            prepare_interactive_rebase(&ctx, &workspace.id, &selected.id, "pick-source").unwrap();
        let mut todos = plan.todos().to_vec();
        assert_eq!(todos.len(), 2);
        todos[0].action = InteractiveRebaseAction::Edit;
        match scenario {
            "second edit" => todos[1].action = InteractiveRebaseAction::Edit,
            "fixup" => todos[1].action = InteractiveRebaseAction::Fixup,
            _ => {}
        }
        let marker = repo.path().join("gitwave-interactive-rebase.json");
        let lock =
            crate::infrastructure::git::worktree_guard::GitFileLock::acquire(&marker).unwrap();
        assert!(plan.execute(&ctx, &todos).is_err());
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
        assert!(!marker.exists());
        assert!(!path.join("file1.txt").exists());
        drop(lock);

        let result = plan.execute(&ctx, &todos).unwrap();
        assert_eq!(result.kind, InteractiveRebaseKind::PausedForEdit);
        let paused = repo
            .find_commit(result.new_head.unwrap().parse().unwrap())
            .unwrap();
        assert_eq!(paused.parent_id(0).unwrap(), upstream);
        assert_eq!(repo.refname_to_id("HEAD").unwrap(), paused.id());
        assert!(!path.join("last.txt").exists());
        let bytes = fs::read(&marker).unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(payload["upstream"], "refs/heads/pick-source");
        assert_eq!(payload["original_head"], original.to_string());
        assert_eq!(payload["remaining"][0]["oid"], original.to_string());

        let prepare_resume = || prepare_paused_rebase(&ctx, &workspace.id, &selected.id);
        let resume = prepare_resume().unwrap();
        repo.reference("refs/heads/other", paused.id(), false, "fixture")
            .unwrap();
        repo.set_head("refs/heads/other").unwrap();
        for code in [
            resume.continue_rebase(&ctx).unwrap_err().code(),
            resume.discard(&ctx).unwrap_err().code(),
            prepare_resume().unwrap_err().code(),
        ] {
            assert_eq!(code, codes::git::IREBASE_TARGET_CHANGED);
        }
        assert_eq!(fs::read(&marker).unwrap(), bytes);
        repo.set_head("refs/heads/main").unwrap();
        let mut external = repo.transaction().unwrap();
        external.lock_ref("refs/heads/main").unwrap();
        assert!(resume.continue_rebase(&ctx).is_err());
        assert!(resume.discard(&ctx).is_err());
        assert_eq!(fs::read(&marker).unwrap(), bytes);
        drop(external);

        if scenario == "interrupted" {
            // Preserve the installed marker and simulate checkout having
            // reached the worktree before it reached the index and HEAD.
            repo.reference("refs/heads/main", original, true, "fixture")
                .unwrap();
            let mut index = repo.index().unwrap();
            index
                .read_tree(&repo.find_commit(original).unwrap().tree().unwrap())
                .unwrap();
            index.write().unwrap();
            assert!(path.join("file1.txt").exists());
            let interrupted = prepare_resume().unwrap();
            assert_eq!(
                interrupted.continue_rebase(&ctx).unwrap_err().code(),
                codes::git::IREBASE_PAUSE_INCOMPLETE
            );
            interrupted.discard(&ctx).unwrap();
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
            assert_eq!(fs::read(path.join("file1.txt")).unwrap(), b"v1\n");
            fs::remove_file(path.join("file1.txt")).unwrap();
        } else if scenario == "discard" {
            let local = path.join("local.txt");
            fs::write(&local, b"an untracked file").unwrap();
            fs::write(path.join("last.txt"), b"a colliding untracked file").unwrap();
            assert_eq!(
                resume.discard(&ctx).unwrap_err().code(),
                codes::git::CHECKOUT_PROTECTED_PATH
            );
            assert_eq!(
                fs::read(path.join("last.txt")).unwrap(),
                b"a colliding untracked file"
            );
            assert_eq!(fs::read(&marker).unwrap(), bytes);
            fs::remove_file(path.join("last.txt")).unwrap();
            repo.config()
                .unwrap()
                .set_str("core.autocrlf", "input")
                .unwrap();
            fs::write(path.join("topic.txt"), b"filtered edit\r\n").unwrap();
            assert_eq!(
                resume.discard(&ctx).unwrap_err().code(),
                codes::git::CHECKOUT_PROTECTED_PATH
            );
            assert_eq!(
                fs::read(path.join("topic.txt")).unwrap(),
                b"filtered edit\r\n"
            );
            assert_eq!(fs::read(&marker).unwrap(), bytes);
            fs::write(path.join("topic.txt"), b"a staged edit").unwrap();
            repo.index().unwrap().read(true).unwrap();
            stage_paths_for_checkout_fixture(&repo, "topic.txt");
            fs::write(path.join("topic.txt"), b"another unstaged edit").unwrap();
            resume.discard(&ctx).unwrap();
            assert_eq!(fs::read(&local).unwrap(), b"an untracked file");
            assert_eq!(
                fs::read(path.join("topic.txt")).unwrap(),
                b"first topic edit\n"
            );
            fs::remove_file(local).unwrap();
            assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
            assert!(!path.join("file1.txt").exists());
        } else {
            fs::write(path.join("topic.txt"), "amended stage at pause\n").unwrap();
            repo.index().unwrap().read(true).unwrap();
            stage_paths_for_checkout_fixture(&repo, "topic.txt");
            let continued = if scenario == "legacy continue" {
                legacy_continue(&repo).unwrap()
            } else {
                resume.continue_rebase(&ctx).unwrap()
            };
            assert_eq!(
                fs::read(path.join("topic.txt")).unwrap(),
                b"amended stage at pause\n"
            );
            if scenario == "second edit" {
                assert_eq!(continued.kind, InteractiveRebaseKind::PausedForEdit);
                let bytes = fs::read(&marker).unwrap();
                let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                let second_tip: git2::Oid = continued.new_head.unwrap().parse().unwrap();
                assert_eq!(payload["remaining"], serde_json::json!([]));
                assert_eq!(payload["binding"]["head"], second_tip.to_string());
                let second_pause = prepare_resume().unwrap();
                repo.reference("refs/heads/other", second_tip, true, "fixture")
                    .unwrap();
                repo.set_head("refs/heads/other").unwrap();
                assert_eq!(
                    second_pause.discard(&ctx).unwrap_err().code(),
                    codes::git::IREBASE_TARGET_CHANGED
                );
                assert_eq!(fs::read(&marker).unwrap(), bytes);
                repo.set_head("refs/heads/main").unwrap();
                second_pause.discard(&ctx).unwrap();
                assert_eq!(repo.refname_to_id("HEAD").unwrap(), original);
            } else {
                assert_eq!(continued.kind, InteractiveRebaseKind::Clean);
                if scenario == "fixup" {
                    assert_eq!(
                        repo.head()
                            .unwrap()
                            .peel_to_commit()
                            .unwrap()
                            .parent_id(0)
                            .unwrap(),
                        upstream
                    );
                }
            }
        }
        assert_eq!(
            fs::read(path.join("last.txt")).unwrap(),
            b"last topic edit\n"
        );
        assert!(!marker.exists());
        assert!(repo.statuses(None).unwrap().is_empty());
        drop(paused);
        drop(repo);
        fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn prepare_fixup_autosquash_preserves_pushed_prefix_and_handles_pause_and_detached_head() {
    use crate::application::branch_checkout::rebase::{
        prepare_fixup_autosquash, prepare_paused_rebase,
    };
    use crate::infrastructure::git::{
        interactive_rebase::{autosquash_todos, InteractiveRebaseAction, InteractiveRebaseKind},
        test_helpers::{build_linear_repo, make_commit, write_and_stage},
    };

    // 1. Standard branch: pushed prefix + local commit + fixup! local commit.
    //    `prepare_fixup_autosquash` stops the rebase base right at `pushed_oid`
    //    so already-pushed commits stay outside the rewritten range.
    let (path, repo) = build_linear_repo(1);
    let sig = repo.signature().unwrap();
    let root = repo.refname_to_id("HEAD").unwrap();
    let t_pushed = write_and_stage(&repo, "pushed.txt", "pushed\n");
    let pushed_oid = make_commit(&repo, &sig, "feat: pushed", t_pushed, &[root]);
    repo.reference("refs/remotes/origin/main", pushed_oid, true, "remote")
        .unwrap();
    let t_local = write_and_stage(&repo, "local.txt", "v1\n");
    let local_oid = make_commit(&repo, &sig, "feat: local", t_local, &[pushed_oid]);
    let t_fixup = write_and_stage(&repo, "local.txt", "v2\n");
    let fixup_oid = make_commit(&repo, &sig, "fixup! feat: local", t_fixup, &[local_oid]);
    repo.reset(
        &repo.find_object(fixup_oid, None).unwrap(),
        git2::ResetType::Hard,
        None,
    )
    .unwrap();

    let (ctx, workspace) = workspace_fixture("Fixup autosquash");
    let selected = add_fixture_repo(&ctx, &workspace, &path);

    let plan = prepare_fixup_autosquash(&ctx, &workspace.id, &selected.id).unwrap();
    assert!(plan.autosquash_default());
    assert_eq!(plan.fast_forwardable_prefix(), 2);
    assert!(plan.pushed_oids().is_empty());
    let squashed = autosquash_todos(plan.todos());
    assert_eq!(squashed.len(), 2);
    assert_eq!(squashed[1].action, InteractiveRebaseAction::Fixup);

    // 2. Edit pause + continue and discard via commit-OID pause_upstream.
    let mut paused_todos = squashed.clone();
    paused_todos[0].action = InteractiveRebaseAction::Edit;
    let paused_res = plan.execute(&ctx, &paused_todos).unwrap();
    assert_eq!(paused_res.kind, InteractiveRebaseKind::PausedForEdit);
    let resume = prepare_paused_rebase(&ctx, &workspace.id, &selected.id).unwrap();
    resume.discard(&ctx).unwrap();
    assert_eq!(repo.refname_to_id("HEAD").unwrap(), fixup_oid);

    let plan = prepare_fixup_autosquash(&ctx, &workspace.id, &selected.id).unwrap();
    let mut paused_todos = autosquash_todos(plan.todos());
    paused_todos[0].action = InteractiveRebaseAction::Edit;
    let paused_res = plan.execute(&ctx, &paused_todos).unwrap();
    assert_eq!(paused_res.kind, InteractiveRebaseKind::PausedForEdit);
    let resume = prepare_paused_rebase(&ctx, &workspace.id, &selected.id).unwrap();
    let continued = resume.continue_rebase(&ctx).unwrap();
    assert_eq!(continued.kind, InteractiveRebaseKind::Clean);
    let new_head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(new_head.parent_id(0).unwrap(), pushed_oid);
    assert_eq!(fs::read_to_string(path.join("local.txt")).unwrap(), "v2\n");

    // 3. Detached HEAD: add a fixup! targeting pushed_oid (pushed commit) and apply.
    let detached_base = new_head.id();
    repo.set_head_detached(detached_base).unwrap();
    repo.index().unwrap().read(true).unwrap();
    let t_det = write_and_stage(&repo, "pushed.txt", "pushed v2\n");
    let det_fixup = make_commit(&repo, &sig, "fixup! feat: pushed", t_det, &[detached_base]);
    repo.set_head_detached(det_fixup).unwrap();
    repo.reset(
        &repo.find_object(det_fixup, None).unwrap(),
        git2::ResetType::Hard,
        None,
    )
    .unwrap();

    let det_plan = prepare_fixup_autosquash(&ctx, &workspace.id, &selected.id).unwrap();
    assert!(det_plan.pushed_oids().contains(&pushed_oid.to_string()));
    assert_eq!(det_plan.fast_forwardable_prefix(), 3);
    let det_squashed = autosquash_todos(det_plan.todos());
    let det_res = det_plan.execute(&ctx, &det_squashed).unwrap();
    assert_eq!(det_res.kind, InteractiveRebaseKind::Clean);
    assert!(repo.head_detached().unwrap());
    assert_eq!(
        fs::read_to_string(path.join("pushed.txt")).unwrap(),
        "pushed v2\n"
    );

    // 4. Merge commit boundary stops linear fixup scan.
    let head_after_det = repo.head().unwrap().peel_to_commit().unwrap().id();
    repo.reference("refs/heads/main", head_after_det, true, "reattach")
        .unwrap();
    repo.set_head("refs/heads/main").unwrap();
    repo.index().unwrap().read(true).unwrap();
    let t_side = write_and_stage(&repo, "side.txt", "side\n");
    let side_oid = repo
        .commit(
            None,
            &sig,
            &sig,
            "feat: side",
            &repo.find_tree(t_side).unwrap(),
            &[&repo.find_commit(root).unwrap()],
        )
        .unwrap();
    let t_merge = write_and_stage(&repo, "merge.txt", "merge\n");
    let merge_oid = make_commit(
        &repo,
        &sig,
        "merge side",
        t_merge,
        &[head_after_det, side_oid],
    );
    let t_post_merge = write_and_stage(&repo, "after.txt", "after\n");
    let post_merge_fixup = make_commit(
        &repo,
        &sig,
        "fixup! feat: local",
        t_post_merge,
        &[merge_oid],
    );
    repo.reset(
        &repo.find_object(post_merge_fixup, None).unwrap(),
        git2::ResetType::Hard,
        None,
    )
    .unwrap();
    let err = prepare_fixup_autosquash(&ctx, &workspace.id, &selected.id).unwrap_err();
    assert_eq!(err.code(), codes::git::FIXUP_NO_FIXUPS);

    drop(new_head);
    drop(repo);
    fs::remove_dir_all(path).unwrap();
}
