use super::*;

#[test]
fn workspace_fetch_lock_is_per_workspace() {
    let a1 = workspace_sync_lock("ws-lock-a");
    let a2 = workspace_sync_lock("ws-lock-a");
    let b = workspace_sync_lock("ws-lock-b");
    assert!(Arc::ptr_eq(&a1, &a2), "same workspace must share one lock");
    assert!(!Arc::ptr_eq(&a1, &b), "workspaces must not share locks");
}

#[test]
fn fetch_without_remote_updates_every_remote() {
    let (origin_path, origin) = build_linear_repo(1);
    let (gitlab_path, gitlab) = build_linear_repo(1);
    let local_path = origin_path.with_extension("clone");
    let local = git2::Repository::clone(origin_path.to_str().unwrap(), &local_path).unwrap();
    crate::infrastructure::git::remote::add_remote(&local, "gitlab", gitlab_path.to_str().unwrap())
        .unwrap();

    // A new commit on origin (child of what local cloned) plus gitlab's
    // own unrelated tip; neither is known to local before the fetch.
    let base = local.head().unwrap().peel_to_commit().unwrap().id();
    let tree = write_and_stage(&origin, "from-origin.txt", "o\n");
    let origin_tip = make_commit(&origin, &uc_sig(), "origin tip", tree, &[base]);
    let gitlab_tip = gitlab.head().unwrap().peel_to_commit().unwrap().id();

    let (ctx, ws) = workspace_fixture("Default");
    let repo_ref = add_local_repo(
        &ctx,
        ws.id.clone(),
        local_path.to_string_lossy().to_string(),
    )
    .expect("add_local_repo");
    set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id)).unwrap();

    fetch(&ctx, &ws.id, None, None, None, None, None, "test-req")
        .expect("fetch without a remote name");

    let local = git2::Repository::open(&local_path).unwrap();
    assert_eq!(
        local
            .find_reference("refs/remotes/origin/main")
            .unwrap()
            .target()
            .unwrap(),
        origin_tip,
        "origin's remote-tracking ref must advance"
    );
    assert_eq!(
        local
            .find_reference("refs/remotes/gitlab/main")
            .unwrap()
            .target()
            .unwrap(),
        gitlab_tip,
        "the second remote (gitlab) must be fetched too"
    );

    let _ = fs::remove_dir_all(&origin_path);
    let _ = fs::remove_dir_all(&gitlab_path);
    let _ = fs::remove_dir_all(&local_path);
}

#[test]
fn fetch_targets_the_explicit_repo_even_if_another_repo_is_active() {
    let (origin_path, origin) = build_linear_repo(1);
    let atlas_path = origin_path.with_extension("atlas");
    let beacon_path = origin_path.with_extension("beacon");
    let atlas = git2::Repository::clone(origin_path.to_str().unwrap(), &atlas_path).unwrap();
    let beacon = git2::Repository::clone(origin_path.to_str().unwrap(), &beacon_path).unwrap();
    let initial_head = atlas.head().unwrap().target().unwrap();
    let beacon_head = beacon.head().unwrap().target().unwrap();
    let tree = write_and_stage(&origin, "upstream.txt", "fixture upstream\n");
    let remote_tip = make_commit(&origin, &uc_sig(), "upstream tip", tree, &[initial_head]);

    let (ctx, ws) = workspace_fixture("Fetch scope");
    let selected = add_fixture_repo(&ctx, &ws, &atlas_path);
    let active = add_fixture_repo(&ctx, &ws, &beacon_path);
    set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();
    assert_eq!(
        atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
        initial_head
    );

    let missing = fetch(
        &ctx,
        &ws.id,
        Some("missing repo"),
        None,
        None,
        None,
        None,
        "invalid-target",
    )
    .unwrap_err();
    assert_eq!(missing.code(), codes::usecases::REPO_NOT_FOUND);
    assert_eq!(
        atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
        initial_head
    );
    fetch(
        &ctx,
        &ws.id,
        Some(&selected.id),
        None,
        None,
        None,
        None,
        "atlas-fetch",
    )
    .unwrap();
    assert_eq!(
        atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
        remote_tip
    );
    assert_eq!(atlas.head().unwrap().target().unwrap(), initial_head);
    assert_eq!(beacon.head().unwrap().target().unwrap(), beacon_head);
    assert_eq!(
        beacon.refname_to_id("refs/remotes/origin/main").unwrap(),
        beacon_head
    );
    assert!(!atlas_path.join("upstream.txt").exists());
    assert_eq!(
        get_workspace(&ctx, ws.id).unwrap().last_active_repo_id,
        Some(active.id)
    );

    drop(atlas);
    drop(beacon);
    drop(origin);
    cleanup(&atlas_path);
    cleanup(&beacon_path);
    cleanup(&origin_path);
}

#[test]
fn pull_fast_forwards_only_the_explicit_repo() {
    let (origin_path, origin) = build_linear_repo(1);
    let atlas_path = origin_path.with_extension("atlas");
    let beacon_path = origin_path.with_extension("beacon");
    let atlas = git2::Repository::clone(origin_path.to_str().unwrap(), &atlas_path).unwrap();
    let beacon = git2::Repository::clone(origin_path.to_str().unwrap(), &beacon_path).unwrap();
    let initial_head = atlas.head().unwrap().target().unwrap();
    let tree = write_and_stage(&origin, "upstream.txt", "fixture upstream\n");
    let tip = make_commit(&origin, &uc_sig(), "upstream tip", tree, &[initial_head]);

    let (ctx, ws) = workspace_fixture("Pull scope");
    let selected = add_fixture_repo(&ctx, &ws, &atlas_path);
    let active = add_fixture_repo(&ctx, &ws, &beacon_path);
    set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();

    let missing = pull(
        &ctx,
        &ws.id,
        Some("missing repo"),
        None,
        PullOptions::default(),
        None,
        None,
        None,
        "invalid-target",
    )
    .unwrap_err();
    assert_eq!(missing.code(), codes::usecases::REPO_NOT_FOUND);
    assert_eq!(
        atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
        initial_head
    );
    assert_eq!(atlas.head().unwrap().target().unwrap(), initial_head);

    let changed = pull(
        &ctx,
        &ws.id,
        Some(&selected.id),
        None,
        PullOptions {
            expected_destination: Some("last-shown-branch".into()),
            ..PullOptions::default()
        },
        None,
        None,
        None,
        "changed-destination",
    )
    .unwrap_err();
    assert_eq!(changed.code(), codes::git::PULL_DESTINATION_CHANGED);
    assert_eq!(
        atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
        initial_head
    );

    pull(
        &ctx,
        &ws.id,
        Some(&selected.id),
        Some("origin".to_owned()),
        PullOptions {
            branch: Some("main".to_owned()),
            expected_destination: Some("main".to_owned()),
            ..PullOptions::default()
        },
        None,
        None,
        None,
        "atlas-pull",
    )
    .unwrap();
    assert_eq!(
        atlas.refname_to_id("refs/remotes/origin/main").unwrap(),
        tip
    );
    assert_eq!(atlas.head().unwrap().target().unwrap(), tip);
    let worktree = fs::read_to_string(atlas_path.join("upstream.txt")).unwrap();
    assert!(worktree.lines().eq(["fixture upstream"]));
    assert_eq!(
        beacon.refname_to_id("refs/remotes/origin/main").unwrap(),
        initial_head
    );
    assert_eq!(beacon.head().unwrap().target().unwrap(), initial_head);
    assert!(!beacon_path.join("upstream.txt").exists());
    assert_eq!(
        get_workspace(&ctx, ws.id).unwrap().last_active_repo_id,
        Some(active.id)
    );

    drop(atlas);
    drop(beacon);
    drop(origin);
    cleanup(&atlas_path);
    cleanup(&beacon_path);
    cleanup(&origin_path);
}

#[test]
fn push_targets_only_the_explicit_repo_and_its_tip_tags() {
    let (source_path, source) = build_linear_repo(1);
    let origin_path = source_path.with_extension("origin");
    let atlas_path = source_path.with_extension("atlas");
    let beacon_path = source_path.with_extension("beacon");
    let origin = git2::build::RepoBuilder::new()
        .bare(true)
        .clone(source_path.to_str().unwrap(), &origin_path)
        .unwrap();
    let atlas = git2::Repository::clone(origin_path.to_str().unwrap(), &atlas_path).unwrap();
    let beacon = git2::Repository::clone(origin_path.to_str().unwrap(), &beacon_path).unwrap();
    let initial = origin.refname_to_id("refs/heads/main").unwrap();
    let tree = write_and_stage(&atlas, "atlas.txt", "from Atlas\n");
    let atlas_tip = make_commit(&atlas, &uc_sig(), "Atlas tip", tree, &[initial]);
    let beacon_tree = write_and_stage(&beacon, "beacon.txt", "from Beacon\n");
    let beacon_tip = make_commit(&beacon, &uc_sig(), "Beacon tip", beacon_tree, &[initial]);
    let annotated = atlas
        .tag(
            "fixture-tip",
            &atlas.find_object(atlas_tip, None).unwrap(),
            &uc_sig(),
            "Atlas fixture release",
            false,
        )
        .unwrap();
    atlas
        .tag_lightweight(
            "fixture-older",
            &atlas.find_object(initial, None).unwrap(),
            false,
        )
        .unwrap();

    let (ctx, ws) = workspace_fixture("Push scope");
    let selected = add_fixture_repo(&ctx, &ws, &atlas_path);
    let active = add_fixture_repo(&ctx, &ws, &beacon_path);
    set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();

    let missing = push(
        &ctx,
        &ws.id,
        Some("unknown repository"),
        None,
        PushRequest::default(),
        None,
        None,
        None,
        "missing-push",
    )
    .unwrap_err();
    assert_eq!(missing.code(), codes::usecases::REPO_NOT_FOUND);
    assert_eq!(origin.refname_to_id("refs/heads/main").unwrap(), initial);

    push(
        &ctx,
        &ws.id,
        Some(&selected.id),
        Some("origin".into()),
        PushRequest::default(),
        None,
        None,
        None,
        "atlas-push",
    )
    .unwrap();
    assert_eq!(origin.refname_to_id("refs/heads/main").unwrap(), atlas_tip);
    assert!(origin.find_reference("refs/tags/fixture-tip").is_err());
    atlas
        .branch("side", &atlas.find_commit(initial).unwrap(), false)
        .unwrap();
    atlas.set_head("refs/heads/side").unwrap();
    atlas
        .checkout_head(Some(git2::build::CheckoutBuilder::default().force()))
        .unwrap();
    push(
        &ctx,
        &ws.id,
        Some(&selected.id),
        Some("origin".into()),
        PushRequest {
            tags: true,
            branch: Some("main".into()),
            ..PushRequest::default()
        },
        None,
        None,
        None,
        "atlas-tip-tag",
    )
    .unwrap();
    assert_eq!(
        origin.refname_to_id("refs/tags/fixture-tip").unwrap(),
        annotated
    );
    assert_eq!(
        origin
            .find_object(annotated, None)
            .unwrap()
            .peel_to_commit()
            .unwrap()
            .id(),
        atlas_tip
    );
    assert_eq!(atlas.head().unwrap().shorthand().unwrap(), "side");
    assert!(origin.find_reference("refs/heads/side").is_err());
    assert!(origin.find_reference("refs/tags/fixture-older").is_err());
    assert_eq!(beacon.head().unwrap().target().unwrap(), beacon_tip);
    assert_eq!(
        beacon.refname_to_id("refs/remotes/origin/main").unwrap(),
        initial
    );
    assert_eq!(
        get_workspace(&ctx, ws.id).unwrap().last_active_repo_id,
        Some(active.id)
    );

    drop(atlas);
    drop(beacon);
    drop(origin);
    drop(source);
    cleanup(&atlas_path);
    cleanup(&beacon_path);
    cleanup(&origin_path);
    cleanup(&source_path);
}

#[test]
fn fetch_without_remote_succeeds_on_repo_without_remotes() {
    let (ctx, ws) = workspace_fixture("Default");
    let tmp = std::env::temp_dir().join(format!("gitwave-uc-noremote-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    crate::infrastructure::git::repo_adapter::init(&tmp).expect("init");
    let repo_ref = add_local_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string())
        .expect("add_local_repo");
    set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id)).unwrap();

    fetch(&ctx, &ws.id, None, None, None, None, None, "test-req")
        .expect("no remotes means a silent no-op");
    cleanup(&tmp);
}

#[test]
fn fetch_without_remote_tries_all_and_reports_first_failure() {
    let (origin_path, origin) = build_linear_repo(1);
    let local_path = origin_path.with_extension("clone");
    let local = git2::Repository::clone(origin_path.to_str().unwrap(), &local_path).unwrap();
    // A remote whose URL is not a repository, listed before origin.
    crate::infrastructure::git::remote::add_remote(
        &local,
        "bad",
        local_path.with_extension("missing").to_str().unwrap(),
    )
    .unwrap();

    let base = local.head().unwrap().peel_to_commit().unwrap().id();
    let tree = write_and_stage(&origin, "still.txt", "o\n");
    let origin_tip = make_commit(&origin, &uc_sig(), "origin tip", tree, &[base]);

    let (ctx, ws) = workspace_fixture("Default");
    let repo_ref = add_local_repo(
        &ctx,
        ws.id.clone(),
        local_path.to_string_lossy().to_string(),
    )
    .expect("add_local_repo");
    set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id)).unwrap();

    let err = fetch(&ctx, &ws.id, None, None, None, None, None, "test-req")
        .expect_err("bad remote must fail the batch");
    assert_eq!(err.category(), "Network");

    // Best-effort semantics: origin was still fetched despite "bad".
    let local = git2::Repository::open(&local_path).unwrap();
    assert_eq!(
        local
            .find_reference("refs/remotes/origin/main")
            .unwrap()
            .target()
            .unwrap(),
        origin_tip,
        "remaining remotes must still be fetched after a failure"
    );

    let _ = fs::remove_dir_all(&origin_path);
    let _ = fs::remove_dir_all(&local_path);
}

#[test]
fn fetch_all_remotes_stops_immediately_when_cancelled() {
    // A cancelled "fetch all" must abort at the first remote instead of
    // grinding through the batch (the cancel button / timeout path).
    let (origin_path, origin) = build_linear_repo(1);
    let local_path = origin_path.with_extension("clone");
    let local = git2::Repository::clone(origin_path.to_str().unwrap(), &local_path).unwrap();
    // A remote whose URL is not a repository, listed before origin.
    crate::infrastructure::git::remote::add_remote(
        &local,
        "bad",
        local_path.with_extension("missing").to_str().unwrap(),
    )
    .unwrap();

    let base = local.head().unwrap().peel_to_commit().unwrap().id();
    let tree = write_and_stage(&origin, "still.txt", "o\n");
    let origin_tip = make_commit(&origin, &uc_sig(), "origin tip", tree, &[base]);

    let (ctx, ws) = workspace_fixture("Default");
    let repo_ref = add_local_repo(
        &ctx,
        ws.id.clone(),
        local_path.to_string_lossy().to_string(),
    )
    .expect("add_local_repo");
    set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id)).unwrap();

    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(true)); // pre-set
    let err = fetch(
        &ctx,
        &ws.id,
        None,
        None,
        None,
        Some(cancel),
        None,
        "test-req",
    )
    .expect_err("cancelled batch must fail");
    assert_eq!(err.code(), crate::domain::error_codes::git::SYNC_CANCELLED);

    // The batch stopped at the first remote; origin was never reached.
    let local = git2::Repository::open(&local_path).unwrap();
    assert_ne!(
        local
            .find_reference("refs/remotes/origin/main")
            .unwrap()
            .target()
            .unwrap(),
        origin_tip,
        "cancel must stop the batch before origin is fetched"
    );

    let _ = fs::remove_dir_all(&origin_path);
    let _ = fs::remove_dir_all(&local_path);
}

#[test]
fn fetch_workspace_repos_fetches_every_repo() {
    let (origin_a_path, origin_a) = build_linear_repo(1);
    let (origin_b_path, origin_b) = build_linear_repo(1);
    let local_a_path = origin_a_path.with_extension("clone");
    let local_b_path = origin_b_path.with_extension("clone");
    let local_a = git2::Repository::clone(origin_a_path.to_str().unwrap(), &local_a_path).unwrap();
    let local_b = git2::Repository::clone(origin_b_path.to_str().unwrap(), &local_b_path).unwrap();

    // A fresh commit on each origin that the clones do not know yet.
    let a_base = local_a.head().unwrap().peel_to_commit().unwrap().id();
    let a_tree = write_and_stage(&origin_a, "a-new.txt", "a\n");
    let a_tip = make_commit(&origin_a, &uc_sig(), "a tip", a_tree, &[a_base]);
    let b_base = local_b.head().unwrap().peel_to_commit().unwrap().id();
    let b_tree = write_and_stage(&origin_b, "b-new.txt", "b\n");
    let b_tip = make_commit(&origin_b, &uc_sig(), "b tip", b_tree, &[b_base]);

    let (ctx, ws) = workspace_fixture("Default");
    add_local_repo(
        &ctx,
        ws.id.clone(),
        local_a_path.to_string_lossy().to_string(),
    )
    .unwrap();
    add_local_repo(
        &ctx,
        ws.id.clone(),
        local_b_path.to_string_lossy().to_string(),
    )
    .unwrap();

    let summary =
        fetch_workspace_repos(&ctx, &ws.id, None, None, None, "test-req").expect("sweep succeeds");
    assert_eq!(summary.total, 2);
    assert_eq!(summary.succeeded, 2);
    assert_eq!(summary.failed, 0);

    let local_a = git2::Repository::open(&local_a_path).unwrap();
    assert_eq!(
        local_a
            .find_reference("refs/remotes/origin/main")
            .unwrap()
            .target()
            .unwrap(),
        a_tip,
        "first repo's remote-tracking ref must advance"
    );
    let local_b = git2::Repository::open(&local_b_path).unwrap();
    assert_eq!(
        local_b
            .find_reference("refs/remotes/origin/main")
            .unwrap()
            .target()
            .unwrap(),
        b_tip,
        "second repo's remote-tracking ref must advance"
    );

    let _ = fs::remove_dir_all(&origin_a_path);
    let _ = fs::remove_dir_all(&origin_b_path);
    let _ = fs::remove_dir_all(&local_a_path);
    let _ = fs::remove_dir_all(&local_b_path);
}

#[test]
fn fetch_workspace_repos_skips_failing_repo() {
    // A good repo cloned from origin, plus a repo whose only remote points
    // at a missing path. The sweep fetches the good one and counts the
    // other as failed — never aborting the batch.
    let (origin_path, origin) = build_linear_repo(1);
    let good_path = origin_path.with_extension("clone");
    let good = git2::Repository::clone(origin_path.to_str().unwrap(), &good_path).unwrap();

    let (bad_root, bad) = init_empty_repo();
    crate::infrastructure::git::remote::add_remote(
        &bad,
        "bad",
        bad_root.with_extension("missing").to_str().unwrap(),
    )
    .unwrap();

    let base = good.head().unwrap().peel_to_commit().unwrap().id();
    let tree = write_and_stage(&origin, "advanced.txt", "o\n");
    let origin_tip = make_commit(&origin, &uc_sig(), "origin tip", tree, &[base]);

    let (ctx, ws) = workspace_fixture("Default");
    add_local_repo(&ctx, ws.id.clone(), good_path.to_string_lossy().to_string()).unwrap();
    add_local_repo(&ctx, ws.id.clone(), bad_root.to_string_lossy().to_string()).unwrap();

    let summary = fetch_workspace_repos(&ctx, &ws.id, None, None, None, "test-req")
        .expect("best-effort sweep still returns a summary");
    assert_eq!(summary.total, 2);
    assert_eq!(summary.succeeded, 1);
    assert_eq!(summary.failed, 1);

    let good = git2::Repository::open(&good_path).unwrap();
    assert_eq!(
        good.find_reference("refs/remotes/origin/main")
            .unwrap()
            .target()
            .unwrap(),
        origin_tip,
        "the good repo must still be fetched after the other fails"
    );

    let _ = fs::remove_dir_all(&origin_path);
    let _ = fs::remove_dir_all(&good_path);
    let _ = fs::remove_dir_all(&bad_root);
}

#[test]
fn fetch_workspace_repos_skips_missing_repos() {
    let (origin_path, _origin) = build_linear_repo(1);
    let local_path = origin_path.with_extension("clone");
    git2::Repository::clone(origin_path.to_str().unwrap(), &local_path).unwrap();

    let (ctx, ws) = workspace_fixture("Default");
    add_local_repo(
        &ctx,
        ws.id.clone(),
        local_path.to_string_lossy().to_string(),
    )
    .unwrap();

    // Remove the working tree: the presence sweep flags the repo Missing,
    // so the sweep must skip it instead of counting a failure.
    let _ = fs::remove_dir_all(&local_path);

    let summary = fetch_workspace_repos(&ctx, &ws.id, None, None, None, "test-req")
        .expect("sweep succeeds with only missing repos");
    assert_eq!(summary.total, 0);
    assert_eq!(summary.succeeded, 0);
    assert_eq!(summary.failed, 0);

    let _ = fs::remove_dir_all(&origin_path);
}

#[test]
fn read_only_workspace_fetch_skips_a_stale_entry_and_fetches_available_repos() {
    let fixture = tempfile::tempdir().unwrap();
    let catalog = fixture.path().join("state.db");
    let open_context = |connection| {
        AppContext::new(
            Arc::new(Mutex::new(SqliteWorkspaceRepo::new(connection))),
            Arc::new(Mutex::new(SqliteAppSettingsRepo::open_in_memory().unwrap())),
        )
    };
    let writable = Connection::open(&catalog).unwrap();
    migrations::apply(&writable).unwrap();
    let ctx = open_context(writable);
    let workspace = create_workspace(&ctx, "Read-only refresh".into()).unwrap();
    let (origin_path, origin) = build_linear_repo(1);
    let missing = fixture.path().join("missing");
    let present = fixture.path().join("present");
    for path in [&missing, &present] {
        git2::Repository::clone(origin_path.to_str().unwrap(), path).unwrap();
        add_fixture_repo(&ctx, &workspace, path);
    }
    drop(ctx);
    fs::remove_dir_all(missing).unwrap();
    let tip = origin.head().unwrap().peel_to_commit().unwrap().id();
    origin
        .reference("refs/heads/refresh-marker", tip, false, "fixture")
        .unwrap();
    let before = fs::read(&catalog).unwrap();
    let read_only =
        Connection::open_with_flags(&catalog, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let ctx = open_context(read_only);
    let summary = fetch_workspace_repos_read_only(&ctx, &workspace.id, None, "test-req").unwrap();
    assert_eq!(summary.total, 1);
    assert_eq!(summary.succeeded, 1);
    let present = git2::Repository::open(present).unwrap();
    assert_eq!(
        present
            .find_reference("refs/remotes/origin/refresh-marker")
            .unwrap()
            .target(),
        Some(tip)
    );
    assert_eq!(fs::read(&catalog).unwrap(), before);
    let _ = fs::remove_dir_all(origin_path);
}

#[test]
fn fetch_invalidates_history_cache_after_pruning_slashed_remote_branch() {
    let (origin_path, origin) = build_linear_repo(1);
    let local_path = origin_path.with_extension("clone");
    git2::Repository::clone(origin_path.to_str().unwrap(), &local_path).unwrap();
    let tip = origin.head().unwrap().peel_to_commit().unwrap().id();
    origin
        .reference(
            "refs/heads/cursor/stale-cache-branch",
            tip,
            false,
            "fixture",
        )
        .unwrap();

    let (ctx, ws) = workspace_fixture("History cache prune");
    let repo_ref = add_fixture_repo(&ctx, &ws, &local_path);
    fetch(
        &ctx,
        &ws.id,
        Some(&repo_ref.id),
        None,
        None,
        None,
        None,
        "fetch-before-delete",
    )
    .unwrap();

    let (page, branches) = crate::application::catalog::load_repository(&local_path).unwrap();
    assert!(
        branches
            .iter()
            .any(|branch| branch.name == "origin/cursor/stale-cache-branch"),
        "branch list must include fetched slashed branch: {branches:?}"
    );
    assert!(
        page.commits.iter().any(|commit| {
            commit
                .refs
                .iter()
                .any(|r| r.name == "origin/cursor/stale-cache-branch")
        }),
        "history page must decorate commit with fetched slashed branch"
    );

    origin
        .find_reference("refs/heads/cursor/stale-cache-branch")
        .unwrap()
        .delete()
        .unwrap();
    fetch(
        &ctx,
        &ws.id,
        Some(&repo_ref.id),
        None,
        None,
        None,
        None,
        "fetch-after-delete",
    )
    .unwrap();

    let (page, branches) = crate::application::catalog::load_repository(&local_path).unwrap();
    assert!(
        !branches
            .iter()
            .any(|branch| branch.name == "origin/cursor/stale-cache-branch"),
        "branch list must drop pruned slashed branch: {branches:?}"
    );
    assert!(
        !page.commits.iter().any(|commit| {
            commit
                .refs
                .iter()
                .any(|r| r.name == "origin/cursor/stale-cache-branch")
        }),
        "history cache must invalidate and drop pruned branch decoration"
    );

    cleanup(&origin_path);
    cleanup(&local_path);
}
