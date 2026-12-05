use super::*;

fn occupied_dest(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "gitwave-clone-guard-{label}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dest");
    fs::write(dir.join("existing.txt"), "user data\n").expect("seed dest");
    dir
}

#[test]
fn clone_refuses_nonempty_dest_without_replace() {
    let ctx = fresh_ctx();
    let ws = create_workspace(&ctx, "Ws".into()).expect("create");
    let dest = occupied_dest("refuse");
    let dest_str = dest.to_string_lossy().to_string();
    let err = clone_repo(
        &ctx,
        ws.id,
        "https://github.com/o/r.git".into(),
        dest_str.clone(),
        false,
        None,
        None,
        None,
    )
    .unwrap_err();
    assert_eq!(err.code(), codes::usecases::CLONE_DEST_NOT_EMPTY);
    // Nothing deleted: the user's data is intact, no network touched.
    assert_eq!(
        fs::read_to_string(dest.join("existing.txt")).unwrap(),
        "user data\n"
    );
    cleanup(&dest);
}

#[test]
fn clone_replace_clears_dest_before_cloning() {
    let ctx = fresh_ctx();
    let ws = create_workspace(&ctx, "Ws".into()).expect("create");
    let dest = occupied_dest("replace");
    let dest_str = dest.to_string_lossy().to_string();
    // Unroutable host: fails fast in clone_remote, AFTER the guard and
    // the explicit clear — proving replace_dest really clears.
    let err = clone_repo(
        &ctx,
        ws.id,
        "https://invalid.invalid/o/r.git".into(),
        dest_str,
        true,
        None,
        None,
        None,
    )
    .unwrap_err();
    assert_ne!(err.code(), codes::usecases::CLONE_DEST_NOT_EMPTY);
    assert!(
        !dest.join("existing.txt").exists(),
        "confirmed retry must clear the dest first"
    );
    cleanup(&dest);
}

#[test]
fn create_then_list() {
    let ctx = fresh_ctx();
    let ws = create_workspace(&ctx, "Default".into()).expect("create");
    assert_eq!(ws.name, "Default");
    assert!(ws.id.starts_with("ws-"));
    let list = list_workspaces(&ctx).expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, ws.id);
}

#[test]
fn update_settings_normalizes_blank_templates_to_default() {
    let ctx = fresh_ctx();
    let ws = create_workspace(&ctx, "Ws".into()).expect("create");
    let mut settings = WorkspaceSettings::default();
    settings.prompt_templates.commit = Some("   ".into());
    settings.prompt_templates.pr = Some("Custom PR prompt.".into());
    update_workspace_settings(&ctx, ws.id.clone(), settings).expect("update");
    let stored = get_workspace(&ctx, ws.id).expect("get").settings;
    assert_eq!(stored.prompt_templates.commit, None, "blank means default");
    assert_eq!(
        stored.prompt_templates.pr.as_deref(),
        Some("Custom PR prompt.")
    );
}

#[test]
fn empty_name_rejected() {
    let ctx = fresh_ctx();
    let err = create_workspace(&ctx, "   ".into()).expect_err("empty");
    assert_eq!(err.category(), "Protocol");
}

#[test]
fn rename_then_delete() {
    let (ctx, ws) = workspace_fixture("Default");
    let renamed = rename_workspace(&ctx, ws.id.clone(), "  Renamed  ".into()).expect("rename");
    let ws_after = ctx.workspaces.lock().unwrap().get(&ws.id).unwrap().unwrap();
    assert_eq!(ws_after.name, "Renamed");
    assert_eq!(renamed.id, ws_after.id);
    assert_eq!(renamed.name, ws_after.name);
    assert_eq!(renamed.updated_at, ws_after.updated_at);
    delete_workspace(&ctx, ws.id.clone()).expect("delete");
    let after = ctx.workspaces.lock().unwrap().get(&ws.id).unwrap();
    assert!(after.is_none());
}

#[test]
fn workspace_import_returns_saved_repository_rows_in_transfer_order() {
    let context = fresh_ctx();
    let directory = tempfile::tempdir().unwrap();
    let atlas = directory.path().join("Atlas");
    let beacon = directory.path().join("Beacon");
    git2::Repository::init(&atlas).unwrap();
    git2::Repository::init(&beacon).unwrap();
    let path = directory.path().join("workspace.json");
    let repos = [&atlas, &directory.path().join("Missing"), &beacon]
        .into_iter()
        .map(|path| path.to_str().unwrap().to_owned())
        .collect();
    let transfer = WorkspaceTransfer {
        version: 1,
        name: "Import".into(),
        repos,
    };
    std::fs::write(&path, serde_json::to_vec(&transfer).unwrap()).unwrap();

    let workspace = import_workspace_with_repos(&context, path.to_str().unwrap(), None).unwrap();
    assert_eq!(workspace.name, "Import");
    assert_eq!(
        workspace
            .repos
            .iter()
            .map(|repo| repo.path.as_str())
            .collect::<Vec<_>>(),
        [atlas.to_str().unwrap(), beacon.to_str().unwrap()]
    );
    assert_eq!(
        workspace,
        get_workspace(&context, workspace.id.clone()).unwrap()
    );
}

#[test]
fn workspace_import_rejects_transfer_files_larger_than_64_mib() {
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().set_len(64 * 1024 * 1024 + 1).unwrap();
    let error = read_workspace_transfer(file.path().to_str().unwrap()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("64 MiB"));
}

#[test]
fn set_active_repo_roundtrip() {
    let (ctx, ws) = workspace_fixture("Default");
    set_active_repo(&ctx, ws.id.clone(), Some("r-1".into())).unwrap();
    let after = ctx.workspaces.lock().unwrap().get(&ws.id).unwrap().unwrap();
    assert_eq!(after.last_active_repo_id.as_deref(), Some("r-1"));
    set_active_repo(&ctx, ws.id.clone(), None).unwrap();
    let after = ctx.workspaces.lock().unwrap().get(&ws.id).unwrap().unwrap();
    assert_eq!(after.last_active_repo_id, None);
}

// ─── Repo use case tests ─────────────────────────────────────────────

#[test]
fn init_repo_creates_and_persists() {
    let (ctx, ws) = workspace_fixture("Default");
    let tmp = std::env::temp_dir().join(format!("gitwave-uc-init-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    let repo =
        init_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string()).expect("init_repo");
    assert_eq!(repo.workspace_id, ws.id);
    assert!(tmp.join(".git").exists());

    let list = list_repos(&ctx, ws.id).expect("list_repos");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, repo.id);

    fs::remove_dir_all(&tmp).ok();
}

#[test]
fn add_local_repo_requires_valid_git_path() {
    let (ctx, ws) = workspace_fixture("Default");
    let tmp = std::env::temp_dir().join(format!("gitwave-uc-local-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let err = add_local_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string())
        .expect_err("not a repo");
    assert_eq!(err.category(), "Protocol");

    fs::remove_dir_all(&tmp).ok();
}

#[test]
fn add_local_repo_then_remove() {
    let (ctx, ws) = workspace_fixture("Default");
    let tmp = std::env::temp_dir().join(format!("gitwave-uc-addremove-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    crate::infrastructure::git::repo_adapter::init(&tmp).expect("init");

    let repo = add_local_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string())
        .expect("add_local_repo");
    assert_eq!(list_repos(&ctx, ws.id.clone()).unwrap().len(), 1);

    remove_repo(&ctx, ws.id.clone(), repo.id).expect("remove_repo");
    assert_eq!(list_repos(&ctx, ws.id).unwrap().len(), 0);

    fs::remove_dir_all(&tmp).ok();
}

#[test]
fn list_repos_marks_missing_when_path_deleted() {
    let (ctx, ws) = workspace_fixture("Default");
    let tmp = std::env::temp_dir().join(format!("gitwave-uc-missing-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    crate::infrastructure::git::repo_adapter::init(&tmp).expect("init");

    add_local_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string()).expect("add");
    fs::remove_dir_all(&tmp).expect("delete path");

    let list = list_repos(&ctx, ws.id.clone()).expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].status, RepoStatus::Missing);

    // Restore path → list should flip back to Active
    fs::create_dir_all(&tmp).unwrap();
    crate::infrastructure::git::repo_adapter::init(&tmp).expect("re-init");
    let list = list_repos(&ctx, ws.id).expect("list after restore");
    assert_eq!(list[0].status, RepoStatus::Active);

    fs::remove_dir_all(&tmp).ok();
}

#[test]
fn add_local_repos_adds_all_in_order() {
    let (a_path, _a) = build_linear_repo(1);
    let (b_path, _b) = build_linear_repo(1);
    let (ctx, ws) = workspace_fixture("Default");

    let summary = add_local_repos(
        &ctx,
        &ws.id,
        vec![
            a_path.to_string_lossy().to_string(),
            b_path.to_string_lossy().to_string(),
        ],
    )
    .unwrap();
    assert_eq!(summary.added.len(), 2);
    assert!(summary.skipped.is_empty());
    assert!(summary.failed.is_empty());

    let listed: Vec<String> = list_repos(&ctx, ws.id.clone())
        .unwrap()
        .iter()
        .map(|r| r.path.clone())
        .collect();
    assert_eq!(
        listed,
        vec![
            a_path.to_string_lossy().to_string(),
            b_path.to_string_lossy().to_string(),
        ],
        "tabs must follow selection order"
    );

    let _ = fs::remove_dir_all(&a_path);
    let _ = fs::remove_dir_all(&b_path);
}

#[test]
fn add_local_repos_skips_existing_and_batch_duplicates() {
    let (existing_path, _existing) = build_linear_repo(1);
    let (new_path, _new) = build_linear_repo(1);
    let (ctx, ws) = workspace_fixture("Default");
    add_local_repo(
        &ctx,
        ws.id.clone(),
        existing_path.to_string_lossy().to_string(),
    )
    .expect("seed repo");

    let existing = existing_path.to_string_lossy().to_string();
    let new = new_path.to_string_lossy().to_string();
    let summary = add_local_repos(
        &ctx,
        &ws.id,
        vec![existing.clone(), new.clone(), new.clone()],
    )
    .unwrap();

    assert_eq!(summary.added.len(), 1);
    assert_eq!(summary.added[0].path, new);
    assert_eq!(summary.skipped, vec![existing, new]);
    assert!(summary.failed.is_empty());
    assert_eq!(list_repos(&ctx, ws.id.clone()).unwrap().len(), 2);

    let _ = fs::remove_dir_all(&existing_path);
    let _ = fs::remove_dir_all(&new_path);
}

#[test]
fn add_local_repos_reports_invalid_without_aborting() {
    let (a_path, _a) = build_linear_repo(1);
    let (b_path, _b) = build_linear_repo(1);
    let bad_path = std::env::temp_dir().join(format!("gitwave-uc-bad-add-{}", std::process::id()));
    let _ = fs::remove_dir_all(&bad_path);
    fs::create_dir_all(&bad_path).unwrap();

    let (ctx, ws) = workspace_fixture("Default");
    let bad = bad_path.to_string_lossy().to_string();
    let summary = add_local_repos(
        &ctx,
        &ws.id,
        vec![
            a_path.to_string_lossy().to_string(),
            bad.clone(),
            b_path.to_string_lossy().to_string(),
        ],
    )
    .unwrap();

    assert_eq!(
        summary.added.len(),
        2,
        "valid paths on both sides must be added"
    );
    assert_eq!(summary.failed.len(), 1);
    assert_eq!(summary.failed[0].path, bad);
    assert_eq!(summary.failed[0].error.category(), "Protocol");
    assert!(summary.skipped.is_empty());
    assert_eq!(list_repos(&ctx, ws.id.clone()).unwrap().len(), 2);

    let _ = fs::remove_dir_all(&a_path);
    let _ = fs::remove_dir_all(&b_path);
    let _ = fs::remove_dir_all(&bad_path);
}

#[test]
fn relink_repo_updates_path() {
    let (ctx, ws) = workspace_fixture("Default");
    let old = std::env::temp_dir().join(format!("gitwave-uc-old-{}", std::process::id()));
    let new_p = std::env::temp_dir().join(format!("gitwave-uc-new-{}", std::process::id()));
    let _ = fs::remove_dir_all(&old);
    let _ = fs::remove_dir_all(&new_p);
    fs::create_dir_all(&old).unwrap();
    crate::infrastructure::git::repo_adapter::init(&old).expect("init old");
    fs::create_dir_all(&new_p).unwrap();
    crate::infrastructure::git::repo_adapter::init(&new_p).expect("init new");

    let repo = add_local_repo(&ctx, ws.id.clone(), old.to_string_lossy().to_string())
        .expect("add_local_repo");
    relink_repo(
        &ctx,
        ws.id.clone(),
        repo.id.clone(),
        new_p.to_string_lossy().to_string(),
    )
    .expect("relink");

    let list = list_repos(&ctx, ws.id).unwrap();
    assert_eq!(list[0].path, new_p.to_string_lossy().to_string());

    fs::remove_dir_all(&old).ok();
    fs::remove_dir_all(&new_p).ok();
}

#[test]
fn relink_repo_stores_replacement_path_and_marks_active() {
    use std::path::PathBuf;

    struct TempTree(PathBuf);
    impl TempTree {
        fn create(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("gitwave-uc-relink-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let old = TempTree::create("missing");
    let replacement = TempTree::create("replacement");
    let kept = TempTree::create("kept");
    crate::infrastructure::git::repo_adapter::init(&old.0).expect("init missing checkout");
    crate::infrastructure::git::repo_adapter::init(&replacement.0)
        .expect("init replacement checkout");
    crate::infrastructure::git::repo_adapter::init(&kept.0).expect("init kept checkout");

    let (ctx, ws) = workspace_fixture("Default");
    let missing_path = old.0.to_string_lossy().into_owned();
    let replacement_path = replacement.0.to_string_lossy().into_owned();
    let kept_path = kept.0.to_string_lossy().into_owned();
    assert_ne!(missing_path, replacement_path);

    let repo = add_local_repo(&ctx, ws.id.clone(), missing_path.clone()).expect("add missing");
    let kept_repo = add_local_repo(&ctx, ws.id.clone(), kept_path.clone()).expect("add kept");
    fs::remove_dir_all(&old.0).expect("delete the original checkout");

    let missing = list_repos(&ctx, ws.id.clone()).expect("mark missing");
    assert_eq!(missing.len(), 2);
    assert_eq!(missing[0].id, repo.id);
    assert_eq!(missing[0].path, missing_path);
    assert_eq!(missing[0].status, RepoStatus::Missing);
    assert!(missing[0].missing_since.is_some());
    assert_eq!(missing[1].id, kept_repo.id);
    assert_eq!(missing[1].path, kept_path);
    assert_eq!(missing[1].status, RepoStatus::Active);

    relink_repo(
        &ctx,
        ws.id.clone(),
        repo.id.clone(),
        replacement_path.clone(),
    )
    .expect("relink");

    let stored = get_workspace(&ctx, ws.id.clone())
        .expect("read stored catalog")
        .repos;
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0].id, repo.id);
    assert_eq!(stored[0].path, replacement_path);
    assert_eq!(stored[0].status, RepoStatus::Active);
    assert!(stored[0].missing_since.is_none());
    assert_eq!(stored[1].id, kept_repo.id);
    assert_eq!(stored[1].path, kept_path);
    assert_eq!(stored[1].status, RepoStatus::Active);

    let listed = list_repos(&ctx, ws.id).expect("refresh after relink");
    assert_eq!(listed[0].id, repo.id);
    assert_eq!(listed[0].path, replacement_path);
    assert_eq!(listed[0].status, RepoStatus::Active);
    assert!(listed[0].missing_since.is_none());
    assert_eq!(listed[1].id, kept_repo.id);
    assert_eq!(listed[1].path, kept_path);
    assert_eq!(listed[1].status, RepoStatus::Active);
}

#[test]
fn add_worktree_in_repo_ignores_a_later_active_repository() {
    let (active_path, active) = build_linear_repo(1);
    let (selected_path, selected) = build_linear_repo(1);
    let (ctx, workspace) = workspace_fixture("Pinned worktree");
    let active_entry = add_local_repo(
        &ctx,
        workspace.id.clone(),
        active_path.to_string_lossy().into_owned(),
    )
    .unwrap();
    let selected_entry = add_local_repo(
        &ctx,
        workspace.id.clone(),
        selected_path.to_string_lossy().into_owned(),
    )
    .unwrap();
    set_active_repo(&ctx, workspace.id.clone(), Some(active_entry.id)).unwrap();
    let before: Vec<_> = list_repos(&ctx, workspace.id.clone())
        .unwrap()
        .into_iter()
        .map(|repo| repo.path)
        .collect();
    let destination = selected_path
        .parent()
        .unwrap()
        .join(format!("gitwave-pinned-wt-{}", std::process::id()));
    let _ = fs::remove_dir_all(&destination);

    let info = add_worktree_in_repo(
        &ctx,
        &workspace.id,
        &selected_entry.id,
        "pinned".into(),
        destination.to_string_lossy().into_owned(),
        "pinned".into(),
        true,
        None,
    )
    .unwrap();
    let linked = git2::Repository::open(&destination).unwrap();
    let linked_branch = linked.head().unwrap().shorthand().unwrap().to_string();
    let selected_head = selected.head().unwrap().shorthand().unwrap().to_string();
    let selected_has_branch = selected
        .find_branch("pinned", git2::BranchType::Local)
        .is_ok();
    let active_has_branch = active
        .find_branch("pinned", git2::BranchType::Local)
        .is_ok();
    let after: Vec<_> = list_repos(&ctx, workspace.id.clone())
        .unwrap()
        .into_iter()
        .map(|repo| repo.path)
        .collect();
    drop(linked);
    let _ = fs::remove_dir_all(&active_path);
    let _ = fs::remove_dir_all(&selected_path);
    let _ = fs::remove_dir_all(&destination);

    assert_eq!(info.branch.as_deref(), Some("pinned"));
    assert_eq!(linked_branch, "pinned");
    assert_eq!(selected_head, "main");
    assert!(selected_has_branch);
    assert!(!active_has_branch);
    assert_eq!(before, after);
}
