use super::*;

#[test]
fn working_writes_keep_explicit_repo_after_active_selection_changes() {
    let (a_path, _a) = build_linear_repo(1);
    let (b_path, _b) = build_linear_repo(1);
    let (ctx, ws) = workspace_fixture("Workbench");
    let ar = add_fixture_repo(&ctx, &ws, &a_path);
    let br = add_fixture_repo(&ctx, &ws, &b_path);
    fs::write(a_path.join("pending.txt"), "repo A").unwrap();
    fs::write(b_path.join("pending.txt"), "repo B").unwrap();
    set_active_repo(&ctx, ws.id.clone(), Some(br.id)).unwrap();
    stage_files(&ctx, &ws.id, Some(&ar.id), vec!["pending.txt".into()]).unwrap();
    assert!(git2::Repository::open(&a_path)
        .unwrap()
        .index()
        .unwrap()
        .get_path(std::path::Path::new("pending.txt"), 0)
        .is_some());
    assert!(git2::Repository::open(&b_path)
        .unwrap()
        .index()
        .unwrap()
        .get_path(std::path::Path::new("pending.txt"), 0)
        .is_none());
    unstage_files(&ctx, &ws.id, Some(&ar.id), vec!["pending.txt".into()]).unwrap();
    assert!(git2::Repository::open(&a_path)
        .unwrap()
        .index()
        .unwrap()
        .get_path(std::path::Path::new("pending.txt"), 0)
        .is_none());
    ignore_path(&ctx, &ws.id, Some(&ar.id), "*.cache".into()).unwrap();
    assert!(a_path.join(".gitignore").exists());
    assert!(!b_path.join(".gitignore").exists());
    discard_changes(&ctx, &ws.id, Some(&ar.id), vec!["pending.txt".into()]).unwrap();
    assert!(!a_path.join("pending.txt").exists());
    assert_eq!(
        fs::read_to_string(b_path.join("pending.txt")).unwrap(),
        "repo B"
    );
    let other_ws = create_workspace(&ctx, "Other".into()).unwrap();
    assert!(stage_files(&ctx, &other_ws.id, Some(&ar.id), vec!["pending.txt".into()]).is_err());
    cleanup(&a_path);
    cleanup(&b_path);
}

#[test]
fn save_stash_checks_the_active_target_before_waiting_for_sync() {
    let (ctx, ws) = workspace_fixture("Stash before sync");
    let sync_lock = workspace_sync_lock(&ws.id);
    let guard = sync_lock.lock().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        send.send(save_stash(&ctx, &ws.id, None, None, true))
            .unwrap();
    });
    let result = receive.recv_timeout(std::time::Duration::from_secs(3));
    drop(guard);
    worker.join().unwrap();
    let error = result
        .expect("target validation before the sync lock")
        .unwrap_err();
    assert_eq!(error.code(), codes::usecases::NO_ACTIVE_REPO);
}

#[test]
fn stash_save_list_and_diff_use_the_selected_repository() {
    let (atlas_path, atlas) = build_linear_repo(1);
    let (beacon_path, beacon) = build_linear_repo(1);
    let (ctx, ws) = workspace_fixture("Stash scope");
    let selected = add_fixture_repo(&ctx, &ws, &atlas_path);
    let active = add_fixture_repo(&ctx, &ws, &beacon_path);
    set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();

    let atlas_head = atlas.head().unwrap().target().unwrap();
    let beacon_head = beacon.head().unwrap().target().unwrap();
    for (repo, name, content) in [
        (&atlas, "atlas-only.txt", "staged Atlas change\n"),
        (&beacon, "beacon-only.txt", "staged Beacon change\n"),
    ] {
        fs::write(repo.workdir().unwrap().join(name), content).unwrap();
        let mut index = repo.index().unwrap();
        index
            .read_tree(&repo.head().unwrap().peel_to_tree().unwrap())
            .unwrap();
        index.add_path(std::path::Path::new(name)).unwrap();
        index.write().unwrap();
    }
    fs::write(atlas_path.join("notes.txt"), "untracked Atlas change\n").unwrap();
    let beacon_index = fs::read(beacon.path().join("index")).unwrap();

    let error = save_stash(&ctx, &ws.id, Some("unknown repository"), None, true).unwrap_err();
    assert_eq!(error.code(), codes::usecases::REPO_NOT_FOUND);
    assert!(atlas.find_reference("refs/stash").is_err());
    assert!(beacon.find_reference("refs/stash").is_err());

    let oid = save_stash(
        &ctx,
        &ws.id,
        Some(&selected.id),
        Some("Atlas fixture".into()),
        true,
    )
    .unwrap();
    let stash = atlas
        .find_commit(git2::Oid::from_str(&oid).unwrap())
        .unwrap();
    assert_eq!(stash.parent_id(0).unwrap(), atlas_head);
    assert!(stash.message().unwrap().contains("Atlas fixture"));
    assert!(stash
        .parent(1)
        .unwrap()
        .tree()
        .unwrap()
        .get_name("atlas-only.txt")
        .is_some());
    assert!(stash
        .parent(2)
        .unwrap()
        .tree()
        .unwrap()
        .get_name("notes.txt")
        .is_some());
    assert_eq!(atlas.refname_to_id("refs/stash").unwrap(), stash.id());
    assert!(!atlas_path.join("atlas-only.txt").exists());
    assert!(!atlas_path.join("notes.txt").exists());
    assert_eq!(beacon.head().unwrap().target().unwrap(), beacon_head);
    assert!(beacon.find_reference("refs/stash").is_err());
    assert_eq!(fs::read(beacon.path().join("index")).unwrap(), beacon_index);
    assert_eq!(
        fs::read_to_string(beacon_path.join("beacon-only.txt")).unwrap(),
        "staged Beacon change\n"
    );
    let entries = list_stashes(&ctx, &ws.id, Some(&selected.id)).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].oid, oid);
    assert!(list_stashes(&ctx, &ws.id, None).unwrap().is_empty());
    let unknown = list_stashes(&ctx, &ws.id, Some("unknown repository")).unwrap_err();
    assert_eq!(unknown.code(), codes::usecases::REPO_NOT_FOUND);
    let diff = get_stash_diff(&ctx, &ws.id, Some(&selected.id), &oid, None).unwrap();
    assert!(diff.files.iter().any(|file| file.path == "atlas-only.txt"));
    assert!(diff
        .files
        .iter()
        .any(|file| file.path == "notes.txt" && file.untracked == Some(true)));
    let tracked = get_stash_diff(&ctx, &ws.id, Some(&selected.id), &oid, Some(false)).unwrap();
    assert_eq!(tracked.files.len(), 1);
    assert_eq!(tracked.files[0].path, "atlas-only.txt");
    assert!(get_stash_diff(&ctx, &ws.id, Some(&active.id), &oid, None).is_err());
    assert_eq!(
        get_workspace(&ctx, ws.id).unwrap().last_active_repo_id,
        Some(active.id)
    );

    drop(stash);
    drop(atlas);
    drop(beacon);
    cleanup(&atlas_path);
    cleanup(&beacon_path);
}

#[test]
fn stash_actions_reject_a_replaced_row_and_use_the_selected_repo() {
    let (atlas_path, atlas) = build_linear_repo(1);
    let (beacon_path, beacon) = build_linear_repo(1);
    let (ctx, ws) = workspace_fixture("Stash action scope");
    let selected = add_fixture_repo(&ctx, &ws, &atlas_path);
    let active = add_fixture_repo(&ctx, &ws, &beacon_path);
    set_active_repo(&ctx, ws.id.clone(), Some(active.id.clone())).unwrap();
    let selection = Some(selected.id.as_str());

    let first_file = atlas_path.join("first.txt");
    let second_file = atlas_path.join("second.txt");
    fs::write(&first_file, "First stash\n").unwrap();
    let first = save_stash(&ctx, &ws.id, selection, Some("first".into()), true).unwrap();
    let stale = list_stashes(&ctx, &ws.id, selection).unwrap().remove(0);
    fs::write(&second_file, "Second stash\n").unwrap();
    let second = save_stash(&ctx, &ws.id, selection, Some("second".into()), true).unwrap();
    let entries = list_stashes(&ctx, &ws.id, selection).unwrap();
    assert_eq!(
        entries.iter().map(|e| e.oid.as_str()).collect::<Vec<_>>(),
        [&second, &first]
    );

    for action in [StashAction::Apply, StashAction::Pop, StashAction::Drop] {
        let error = update_stash(&ctx, &ws.id, &selected.id, &stale, action).unwrap_err();
        assert_eq!(error.code(), codes::git::STASH_LIST_CHANGED);
    }
    assert!(!first_file.exists() && !second_file.exists());
    assert_eq!(list_stashes(&ctx, &ws.id, selection).unwrap(), entries);

    update_stash(&ctx, &ws.id, &selected.id, &entries[1], StashAction::Apply).unwrap();
    assert_eq!(fs::read_to_string(&first_file).unwrap(), "First stash\n");
    assert_eq!(list_stashes(&ctx, &ws.id, selection).unwrap(), entries);
    fs::remove_file(&first_file).unwrap();
    update_stash(&ctx, &ws.id, &selected.id, &entries[1], StashAction::Pop).unwrap();
    assert_eq!(fs::read_to_string(&first_file).unwrap(), "First stash\n");
    assert_eq!(list_stashes(&ctx, &ws.id, selection).unwrap(), entries[..1]);
    update_stash(&ctx, &ws.id, &selected.id, &entries[0], StashAction::Drop).unwrap();
    assert!(!second_file.exists());
    assert!(list_stashes(&ctx, &ws.id, selection).unwrap().is_empty());
    assert!(list_stashes(&ctx, &ws.id, None).unwrap().is_empty());
    assert!(!beacon_path.join("first.txt").exists());

    drop(atlas);
    drop(beacon);
    cleanup(&atlas_path);
    cleanup(&beacon_path);
}
