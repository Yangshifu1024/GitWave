use super::*;

#[test]
fn get_commit_log_linear_repo() {
    let (ctx, ws) = workspace_fixture("Default");
    let tmp = std::env::temp_dir().join(format!("gitwave-history-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    // Set up a workspace with an active repo
    init_repo(&ctx, ws.id.clone(), tmp.to_string_lossy().to_string()).unwrap();
    let repos = list_repos(&ctx, ws.id.clone()).unwrap();
    let repo_ref = &repos[0];
    set_active_repo(&ctx, ws.id.clone(), Some(repo_ref.id.clone())).unwrap();

    // Build commits using git2 directly
    let git_repo = ctx.open_repo(&tmp.to_string_lossy()).unwrap();
    let sig = git2::Signature::now("Test", "test@local").unwrap();
    for i in 0..3u32 {
        let path = tmp.join(format!("file{i}.txt"));
        fs::write(&path, format!("v{i}\n")).unwrap();
        let mut index = git_repo.index().unwrap();
        index
            .add_path(std::path::Path::new(&format!("file{i}.txt")))
            .unwrap();
        let tree_oid = index.write_tree().unwrap();
        let tree = git_repo.find_tree(tree_oid).unwrap();
        let parent = if i == 0 {
            None
        } else {
            Some(git_repo.head().unwrap().peel_to_commit().unwrap())
        };
        let parents: Vec<&git2::Commit> = parent.iter().collect();
        git_repo
            .commit(
                Some("HEAD"),
                &sig,
                &sig,
                &format!("commit {i}"),
                &tree,
                &parents,
            )
            .unwrap();
    }

    let log = get_commit_log(&ctx, &ws.id, 10, None).expect("get_commit_log");
    cleanup(&tmp);

    assert_eq!(log.len(), 3, "expected 3 commits");
    for c in &log {
        assert!(!c.sha.is_empty());
    }
}
